//! Reading the committed frame corpus.
//!
//! Each entry records whether a node should match, so asset changes fail here
//! instead of mid-battle. Legacy entries default to an expected match.

use crate::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FrameRecord {
    pub file: String,
    pub node: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub digest: String,
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roi: Option<[i32; 4]>,
    #[serde(default = "default_expected_hit")]
    pub expected_hit: bool,
}

fn default_expected_hit() -> bool {
    true
}

/// PNG header carries width/height at fixed offsets; avoids an image decode.
pub fn png_size(png: &[u8]) -> (u32, u32) {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return (0, 0);
    }
    let read = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
    (read(16), read(20))
}

const CAPTURES: &str = "recordings-v1";
const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_COUNT: usize = 500;

// Recordings have their own namespace. Never rewrite index.jsonl or evict
// annotated fixtures, even if --record is pointed at a corpus directory.
struct Writer {
    _lock: File,
    entries: VecDeque<(u64, u64)>,
    bytes: u64,
    next: u64,
}

fn capture_path(dir: &Path, id: u64) -> PathBuf {
    dir.join(format!("capture-{id:020}.png"))
}

fn capture_ids(dir: &Path) -> Result<Vec<u64>> {
    let mut ids = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_prefix("capture-"))
            .and_then(|s| s.strip_suffix(".json"))
            .filter(|s| s.len() == 20 && s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        if entry.file_type()?.is_file() && capture_path(dir, id).symlink_metadata().is_ok_and(|m| m.is_file()) {
            ids.push(id);
        }
    }
    ids.sort_unstable();
    Ok(ids)
}

impl Writer {
    fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        if !dir.symlink_metadata()?.is_dir() {
            return Err("录制目录不能是符号链接".into());
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(".lock"))?;
        lock.try_lock()?;
        let mut entries = VecDeque::new();
        let mut bytes = 0;
        let mut next = 1;
        for id in capture_ids(dir)? {
            let path = capture_path(dir, id);
            let size = path.metadata()?.len() + path.with_extension("json").metadata()?.len();
            entries.push_back((id, size));
            bytes += size;
            next = id.checked_add(1).ok_or("录制编号已耗尽")?;
        }
        Ok(Self {
            _lock: lock,
            entries,
            bytes,
            next,
        })
    }

    fn save(&mut self, dir: &Path, png: &[u8], mut record: FrameRecord, limit: u64) -> Result<PathBuf> {
        let id = self.next;
        self.next = id.checked_add(1).ok_or("录制编号已耗尽")?;
        let path = capture_path(dir, id);
        let meta = path.with_extension("json");
        record.file = format!("{CAPTURES}/capture-{id:020}.png");
        let data = serde_json::to_vec(&record)?;
        let size = png.len() as u64 + data.len() as u64;
        if size > limit {
            return Err("单帧超过录制空间限制".into());
        }

        // Reserve both names without overwriting unindexed files. Remove
        // only paths derived from our own numeric IDs, never from JSON.
        let mut image = File::create_new(&path)?;
        let mut index = match File::create_new(&meta) {
            Ok(file) => file,
            Err(err) => {
                drop(image);
                let _ = fs::remove_file(path);
                return Err(err.into());
            }
        };
        let write = (|| -> std::io::Result<()> {
            while self.entries.len() >= MAX_COUNT || self.bytes > limit - size {
                let (old, len) = self.entries[0];
                let file = capture_path(dir, old);
                for victim in [file.with_extension("json"), file] {
                    if let Err(err) = fs::remove_file(victim) {
                        if err.kind() != ErrorKind::NotFound {
                            return Err(err);
                        }
                    }
                }
                self.bytes -= len;
                self.entries.pop_front();
            }
            image.write_all(png)?;
            index.write_all(&data)
        })();
        if let Err(err) = write {
            drop(image);
            drop(index);
            let _ = fs::remove_file(path);
            let _ = fs::remove_file(meta);
            return Err(err.into());
        }
        self.entries.push_back((id, size));
        self.bytes += size;
        Ok(path)
    }
}

pub struct FrameStore {
    root: PathBuf,
    writer: Mutex<Option<Writer>>,
}

impl FrameStore {
    pub fn open(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
            writer: Mutex::new(None),
        }
    }

    pub fn frames(&self) -> Result<Vec<FrameRecord>> {
        let index = self.root.join("index.jsonl");
        let dir = self.root.join(CAPTURES);
        let text = match fs::read_to_string(&index) {
            Ok(text) => text,
            Err(err) if err.kind() == ErrorKind::NotFound && dir.is_dir() => String::new(),
            Err(err) => return Err(format!("读不到 {} : {err}", index.display()).into()),
        };
        let mut out = Vec::new();
        for (line_no, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let record: FrameRecord =
                serde_json::from_str(line).map_err(|e| format!("第 {} 行索引损坏: {e}", line_no + 1))?;
            if self.root.join(&record.file).is_file() {
                out.push(record);
            }
        }
        if dir.is_dir() {
            for id in capture_ids(&dir)? {
                let path = capture_path(&dir, id);
                let record: FrameRecord = serde_json::from_slice(&fs::read(path.with_extension("json"))?)?;
                if self.root.join(&record.file) != path {
                    return Err(format!("录制帧路径不匹配: {}", path.display()).into());
                }
                out.push(record);
            }
        }
        Ok(out)
    }

    pub fn load_png(&self, record: &FrameRecord) -> Result<Vec<u8>> {
        Ok(std::fs::read(self.root.join(&record.file))?)
    }

    /// Scan once per recording session. A sidecar per frame permits constant
    /// cost appends and individual evictions without rewriting the corpus.
    pub fn save(&self, png: &[u8], node: &str, label: &str) -> Result<PathBuf> {
        self.save_with_limit(png, node, label, MAX_BYTES)
    }

    fn save_with_limit(&self, png: &[u8], node: &str, label: &str, limit: u64) -> Result<PathBuf> {
        let dir = self.root.join(CAPTURES);
        let mut slot = self.writer.lock().unwrap();
        if slot.is_none() {
            *slot = Some(Writer::open(&dir)?);
        }
        let (width, height) = png_size(png);
        let record = FrameRecord {
            file: String::new(),
            node: node.into(),
            label: label.into(),
            digest: String::new(),
            width,
            height,
            roi: None,
            expected_hit: true,
        };
        slot.as_mut().unwrap().save(&dir, png, record, limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static SERIAL: AtomicUsize = AtomicUsize::new(0);
            let id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let n = SERIAL.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("maacoc-record-{}-{id}-{n}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn evicts_only_recorded_frames_including_sidecar_cost_after_reopening() -> Result<()> {
        let dir = TestDir::new();
        let old = r#"{"file":"0001-Test.png","node":"Test","width":1280,"height":720,"expected_hit":false}"#;
        fs::write(dir.0.join("index.jsonl"), old)?;
        fs::write(dir.0.join("0001-Test.png"), b"manual")?;
        let png = [0u8; 512];
        let first = FrameStore::open(&dir.0).save(&png, "Test", "")?;
        let size = first.metadata()?.len() + first.with_extension("json").metadata()?.len();
        let active = FrameStore::open(&dir.0);
        let second = active.save_with_limit(&png, "Test", "", size * 2 - 1)?;
        assert!(!first.exists() && !first.with_extension("json").exists());
        assert!(second.exists());
        assert!(active.save_with_limit(&png, "Test", "", size - 1).is_err());
        assert_eq!(fs::read_to_string(dir.0.join("index.jsonl"))?, old);
        let records = active.frames()?;
        assert_eq!(records.len(), 2);
        assert!(!records[0].expected_hit);
        assert_eq!(active.load_png(&records[0])?, b"manual");
        assert_eq!(active.load_png(&records[1])?, png);
        Ok(())
    }

    #[test]
    fn bounds_count_and_never_reuses_an_active_file() -> Result<()> {
        let dir = TestDir::new();
        let store = FrameStore::open(&dir.0);
        let first = store.save(b"first", "Test", "")?;
        assert!(FrameStore::open(&dir.0).save(b"other", "Test", "").is_err());
        for n in 1..=MAX_COUNT {
            store.save(b"x", "Test", &n.to_string())?;
        }
        assert!(!first.exists());
        let remaining = store.frames()?;
        assert_eq!(remaining.len(), MAX_COUNT);
        assert_eq!(remaining[0].label, "1");
        assert_eq!(remaining[MAX_COUNT - 1].label, MAX_COUNT.to_string());
        Ok(())
    }

    #[test]
    fn legacy_frames_expect_a_match() {
        let record: FrameRecord =
            serde_json::from_str(r#"{"file":"frame.png","node":"FindUnit","width":1280,"height":720}"#).unwrap();
        assert!(record.expected_hit);
    }

    #[test]
    fn negative_frames_preserve_their_expectation() {
        let record: FrameRecord = serde_json::from_str(
            r#"{"file":"frame.png","node":"FindUnit","width":1280,"height":720,"expected_hit":false}"#,
        )
        .unwrap();
        let saved = serde_json::to_string(&record).unwrap();
        let loaded: FrameRecord = serde_json::from_str(&saved).unwrap();
        assert!(!loaded.expected_hit);
    }
}
