use maacoc_engine::NodeEvent;
use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const ACTIVE: &str = "maacoc.log";
const TOTAL_BYTES: u64 = 32 * 1024 * 1024;
const FILE_BYTES: u64 = 4 * 1024 * 1024;

pub struct RunLog {
    dir: PathBuf,
    file: File,
    size: u64,
    _lock: File,
}

impl RunLog {
    pub fn open(dir: &Path) -> io::Result<Self> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("maacoc.lock"))?;
        lock.try_lock()?;
        // The desktop app now owns the writer. Put the old full SDK log under
        // the same retention policy as the SDK's existing backups.
        archive_sdk_log(dir)?;
        prune_backups(dir, TOTAL_BYTES - FILE_BYTES)?;
        let file = Self::open_file(dir)?;
        let size = file.metadata()?.len();
        let mut log = Self {
            dir: dir.to_owned(),
            file,
            size,
            _lock: lock,
        };
        if size >= FILE_BYTES {
            log.rotate()?;
        }
        Ok(log)
    }

    fn open_file(dir: &Path) -> io::Result<File> {
        OpenOptions::new().append(true).create(true).open(dir.join(ACTIVE))
    }

    fn rotate(&mut self) -> io::Result<()> {
        rotate_log(&self.dir, ACTIVE, "maacoc.bak")?;
        // Leave enough room for the next active file without re-scanning on
        // each write.
        prune_backups(&self.dir, TOTAL_BYTES - FILE_BYTES)?;
        self.file = Self::open_file(&self.dir)?;
        self.size = 0;
        Ok(())
    }

    fn write(&mut self, record: &impl Serialize) -> io::Result<()> {
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        let size = line.len() as u64;
        if size > FILE_BYTES {
            return Ok(());
        }
        if self.size + size > FILE_BYTES {
            self.rotate()?;
        }
        self.file.write_all(&line)?;
        self.size += size;
        Ok(())
    }

    pub fn message(&mut self, event: &str, detail: &str) -> io::Result<()> {
        self.write(&serde_json::json!({
            "time": unix_time().as_secs(), "event": event, "detail": detail,
        }))
    }

    pub fn action(&mut self, event: &NodeEvent) -> io::Result<()> {
        if event.kind != "action" || !(event.error || is_milestone(&event.node)) {
            return Ok(());
        }
        self.write(&serde_json::json!({
            "time": event.wall, "event": "action", "node": event.node,
            "ok": !event.error, "detail": event.label(),
        }))
    }
}

fn is_milestone(node: &str) -> bool {
    matches!(
        node,
        "Launch"
            | "AttackStartAgain"
            | "ClanGamesCheck"
            | "ClanGamesAccept"
            | "ReturnHome"
            | "StarBonusClaim"
            | "ConnectionLostRetry"
            | "ExceptionConfirmation"
            | "OpenBoxContinue"
            | "OpenBoxFirstTap"
            | "OpenBoxSkipConfirm"
            | "StorageFullStop"
            | "StorageReadFailed"
            | "LootReadFailed"
            | "LootSkipLimit"
            | "ArmyReadComplete"
            | "ArmyReadNotReady"
            | "ArmyComplete"
            | "ArmyFailed"
    )
}

fn unix_time() -> std::time::Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

fn archive_sdk_log(dir: &Path) -> io::Result<()> {
    let path = dir.join("maafw.log");
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return rotate_log(dir, "maafw.log", "maafw.bak");
    };
    if !meta.is_file() || meta.len() <= FILE_BYTES {
        return rotate_log(dir, "maafw.log", "maafw.bak");
    }
    // Keep recent records from a legacy log that might exceed the entire budget.
    let mut source = BufReader::new(File::open(&path)?);
    source.seek(SeekFrom::End(-(FILE_BYTES as i64)))?;
    source.skip_until(b'\n')?;
    let archive = dir.join(format!("maafw.bak.{}.log", unix_time().as_nanos()));
    let mut tail = OpenOptions::new().create_new(true).write(true).open(archive)?;
    io::copy(&mut source, &mut tail)?;
    tail.set_modified(meta.modified()?)?;
    tail.sync_all()?;
    drop(source);
    fs::remove_file(path)
}

fn rotate_log(dir: &Path, active: &str, prefix: &str) -> io::Result<()> {
    let path = dir.join(active);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if !meta.is_file() {
        return Err(io::Error::other(format!("{} 不是普通日志文件", path.display())));
    }
    let stamp = unix_time().as_nanos();
    fs::rename(path, dir.join(format!("{prefix}.{stamp}.log")))
}

// Count only files owned by the application or its previous SDK logger.
// Recordings, user files and symlinks are outside this retention policy.
fn prune_backups(dir: &Path, budget: u64) -> io::Result<()> {
    let mut backups = Vec::new();
    let mut total = 0u64;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let is_backup = name.ends_with(".log")
            && (name.starts_with("maacoc.bak.") || name.starts_with("maafw.bak.") || name == "maafw.bak.log");
        if is_backup && entry.file_type()?.is_file() {
            let meta = entry.metadata()?;
            total = total.saturating_add(meta.len());
            backups.push((meta.modified()?, entry.path(), meta.len()));
        }
    }
    backups.sort_unstable();
    for (_, path, size) in backups {
        if total <= budget {
            break;
        }
        fs::remove_file(path)?;
        total -= size;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn rotates_and_prunes_only_the_oldest_logs() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("maacoc-run-log-{}", unix_time().as_nanos()));
        fs::create_dir(&dir)?;
        let oldest = dir.join("maafw.bak.older.log");
        let newer = dir.join("maafw.bak.newer.log");
        let unrelated = dir.join("other.log");
        let old_now = SystemTime::now() - Duration::from_secs(3600);
        for (path, bytes, modified) in [
            (&oldest, TOTAL_BYTES, old_now),
            (&newer, TOTAL_BYTES - FILE_BYTES, old_now + Duration::from_secs(1)),
            (&unrelated, TOTAL_BYTES, old_now),
        ] {
            let file = File::create(path)?;
            file.set_len(bytes)?;
            file.set_modified(modified)?;
        }
        File::create(dir.join(ACTIVE))?.set_len(FILE_BYTES - 1)?;
        let mut log = RunLog::open(&dir)?;
        assert!(!oldest.exists());
        assert!(newer.exists());
        assert!(RunLog::open(&dir).is_err());
        log.message("start", "Main")?;
        assert!(!newer.exists());
        assert!(unrelated.exists());
        assert!(fs::read_to_string(dir.join(ACTIVE))?.contains("\"event\":\"start\""));
        assert!(fs::read_dir(&dir)?.any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("maacoc.bak.")));
        drop(log);
        fs::remove_dir_all(dir)
    }

    #[test]
    fn archives_the_tail_of_a_large_sdk_log() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("maacoc-sdk-log-{}", unix_time().as_nanos()));
        fs::create_dir(&dir)?;
        let mut legacy = File::create(dir.join("maafw.log"))?;
        legacy.seek(SeekFrom::Start(TOTAL_BYTES))?;
        legacy.write_all(b"partial\nlast record\n")?;
        drop(legacy);
        let log = RunLog::open(&dir)?;
        assert!(!dir.join("maafw.log").exists());
        let archive = fs::read_dir(&dir)?
            .map(|entry| entry.unwrap())
            .find(|entry| entry.file_name().to_string_lossy().starts_with("maafw.bak."))
            .unwrap();
        assert_eq!(fs::read(archive.path())?, b"last record\n");
        drop(log);
        fs::remove_dir_all(dir)
    }
}
