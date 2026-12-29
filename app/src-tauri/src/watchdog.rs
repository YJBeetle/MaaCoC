//! Guard the existing farming task. Never start a second controller or repost a
//! task: either would discard the skip budget and could undo a full-storage stop.
use base64::Engine as _;
use maacoc_engine::{frames::png_size, NodeEvent, Runner};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::Manager;

const GRACE: Duration = Duration::from_secs(45);
const MAX_GAP: Duration = Duration::from_secs(15);
const MAX_IMAGES: usize = 4;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    #[default]
    Starting,
    Village,
    ClanGames,
    Search,
    Battle,
    Return,
    Done,
}

#[derive(Default)]
pub struct Watchdog {
    stage: Stage,
    last: Option<Instant>,
    elapsed: Duration,
    last_tactic: Option<(usize, Option<usize>)>,
    warning: Option<String>,
    stopping: bool,
}

pub struct Alert {
    pub message: String,
    pub stopping: bool,
}

#[derive(PartialEq, Debug)]
enum Change {
    Warn,
    Recovered,
    Stop,
}

impl Watchdog {
    pub fn warning(&self) -> Option<String> {
        self.warning.clone()
    }

    // Repeated launches, scans, clicks on a stuck dialog, and WaitingEndLoop
    // are activity, not progress. Successful skips have their own hard limit.
    fn advance(&mut self, node: &str) -> bool {
        use Stage::*;
        let next = match node {
            "StorageFullStop" | "LootSkipLimit" => Done,
            "AttackStart" => Village,
            // Only the first successful action advances the clock. Reopening
            // or rescanning the same challenge must not hide a stalled loop.
            n if n.starts_with("ClanGames") => ClanGames,
            "FindMatch" | "AttackStartAgain" | "FindNext" | "LootSkip" => Search,
            "BattleReady" | "SpreadZoom" | "Deploy" | "WaitingEndLoop" => Battle,
            n if n.starts_with("Tactic") => Battle,
            "ReturnHome" => Return,
            _ => return false,
        };
        if self.stage == Done {
            return false;
        }
        // Plans can wait 60 s per step and 5 s per tap. Replaying a gate or
        // tap must not reset the timer, only advancing to a new one should.
        let tactic = node.strip_prefix("Tactic").and_then(|s| {
            if let Some(step) = s.strip_suffix("Gate") {
                return Some((step.parse().ok()?, None));
            }
            let (step, tap) = s.split_once("Tap")?;
            Some((step.parse().ok()?, Some(tap.parse().ok()?)))
        });
        let advancing_plan = tactic > self.last_tactic;
        let new_round = self.stage >= Battle && (next == Village || (self.stage == Return && next == Search));
        if new_round {
            self.last_tactic = None;
        }
        if next > self.stage || new_round || (next == Search && node == "LootSkip") || advancing_plan {
            if advancing_plan {
                self.last_tactic = tactic;
            }
            self.stage = next;
            return true;
        }
        false
    }

    fn observe<'a>(&mut self, now: Instant, actions: impl Iterator<Item = &'a str>) -> Option<Change> {
        if self.stopping || self.stage == Stage::Done {
            return None;
        }
        let delta = now.saturating_duration_since(self.last.replace(now).unwrap_or(now));
        // A suspended app cannot observe progress. Exclude that interval and
        // give the pipeline another complete recovery window on wake.
        if delta <= MAX_GAP {
            self.elapsed += delta;
        } else {
            self.elapsed = Duration::ZERO;
            self.warning = None;
        }
        let mut progressed = false;
        for name in actions {
            progressed |= self.advance(name);
        }
        if progressed {
            self.elapsed = Duration::ZERO;
            return (self.warning.take().is_some() && self.stage != Stage::Done).then_some(Change::Recovered);
        }
        let limit = Duration::from_secs(if self.stage == Stage::Battle { 300 } else { 120 });
        if self.elapsed < limit {
            return None;
        }
        if self.warning.is_none() {
            self.warning = Some(format!("{} 秒未推进，等待流程自动恢复", limit.as_secs()));
            return Some(Change::Warn);
        }
        if self.elapsed >= limit + GRACE {
            self.stopping = true;
            return Some(Change::Stop);
        }
        None
    }

    pub fn tick(&mut self, events: &[NodeEvent], runner: &Runner, log_dir: &str) -> Option<Alert> {
        let actions = events
            .iter()
            .filter(|e| e.kind == "action" && e.hit && !e.error)
            .map(|e| e.node.as_str());
        let change = self.observe(Instant::now(), actions)?;
        if !runner.running() || runner.tasker().stopping() {
            return None;
        }
        let message = match change {
            Change::Warn => {
                let mut message = self.warning()?;
                if !log_dir.is_empty() {
                    if let Ok(frame) = runner.cached_screencap_png() {
                        match save(Path::new(log_dir), &frame) {
                            Ok(name) => message.push_str(&format!("，缓存画面 watchdog/{name}")),
                            Err(err) => message.push_str(&format!("，保存缓存画面失败 {err}")),
                        }
                    }
                }
                message
            }
            Change::Recovered => "挂机流程已恢复推进".into(),
            Change::Stop => {
                let detail = format!("挂机 {} 秒未推进，请检查游戏画面及网络", self.elapsed.as_secs());
                let message = match runner.tasker().post_stop() {
                    Ok(id) if id > 0 => format!("{detail}，已请求停止"),
                    Ok(_) => format!("{detail}，停止请求被拒绝，请手动停止"),
                    Err(err) => format!("{detail}，停止请求失败 {err}"),
                };
                self.warning = Some(message.clone());
                message
            }
        };
        Some(Alert {
            message,
            stopping: self.stopping,
        })
    }
}

// The viewer and retention policy use the same allowlist. A client-provided
// identifier is never interpreted as a filesystem path.
fn images(dir: &Path) -> io::Result<Vec<(u64, PathBuf, u64)>> {
    if !dir.try_exists()? {
        return Ok(Vec::new());
    }
    if !dir.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("异常画面路径不是普通目录"));
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(stamp) = name
            .to_str()
            .and_then(|s| s.strip_prefix("stall-"))
            .and_then(|s| s.strip_suffix(".png"))
            .and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        if name.to_string_lossy() == format!("stall-{stamp}.png") && entry.file_type()?.is_file() {
            let size = entry.metadata()?.len();
            files.push((stamp, entry.path(), size));
        }
    }
    files.sort_unstable();
    Ok(files)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceItem {
    id: String,
    captured_at_ms: u64,
    bytes: u64,
}

fn list(root: &Path) -> io::Result<Vec<EvidenceItem>> {
    let mut remaining = MAX_BYTES;
    Ok(images(&root.join("watchdog"))?
        .into_iter()
        .rev()
        .filter_map(|(stamp, _, bytes)| {
            if bytes == 0 || bytes > remaining {
                return None;
            }
            remaining -= bytes;
            Some(EvidenceItem {
                id: stamp.to_string(),
                captured_at_ms: stamp / 1_000_000,
                bytes,
            })
        })
        .take(MAX_IMAGES)
        .collect())
}

fn read(root: &Path, id: &str) -> io::Result<String> {
    let item = list(root)?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| io::Error::other("截图已被清理，请刷新列表"))?;
    let path = root.join("watchdog").join(format!("stall-{}.png", item.id));
    let info = path.symlink_metadata()?;
    if !info.is_file() {
        return Err(io::Error::other("截图不是普通文件"));
    }
    let file = File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let current = file.metadata()?;
        if info.dev() != current.dev() || info.ino() != current.ino() || current.nlink() != 1 {
            return Err(io::Error::other("截图文件已改变"));
        }
    }
    let mut image = Vec::new();
    file.take(item.bytes + 1).read_to_end(&mut image)?;
    let (width, height) = png_size(&image);
    if image.len() as u64 != item.bytes
        || !(1..=4096).contains(&width)
        || !(1..=4096).contains(&height)
        || !image.ends_with(b"IEND\xae\x42\x60\x82")
    {
        return Err(io::Error::other("截图不完整或尺寸无效"));
    }
    Ok(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(image)
    ))
}

#[tauri::command]
pub async fn list_evidence<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<Vec<EvidenceItem>, String> {
    list(&app.path().app_log_dir().map_err(|err| err.to_string())?).map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn read_evidence<R: tauri::Runtime>(app: tauri::AppHandle<R>, id: String) -> Result<String, String> {
    read(&app.path().app_log_dir().map_err(|err| err.to_string())?, &id).map_err(|err| err.to_string())
}

fn save(root: &Path, frame: &[u8]) -> io::Result<String> {
    let mut bytes = frame.len() as u64;
    if bytes > MAX_BYTES || frame.is_empty() {
        return Err(io::Error::other("缓存画面为空或过大"));
    }
    let dir = root.join("watchdog");
    fs::create_dir_all(&dir)?;
    let files = images(&dir)?;
    for (_, _, size) in &files {
        bytes = bytes.saturating_add(*size);
    }
    let mut remaining = files.len();
    for (_, path, size) in files {
        if remaining < MAX_IMAGES && bytes <= MAX_BYTES {
            break;
        }
        fs::remove_file(path)?;
        remaining -= 1;
        bytes -= size;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let name = format!("stall-{stamp}.png");
    File::create_new(dir.join(&name))?.write_all(frame)?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Simulation {
        guard: Watchdog,
        now: Instant,
    }

    impl Simulation {
        fn start(action: &str) -> Self {
            let now = Instant::now();
            let mut guard = Watchdog::default();
            assert_eq!(guard.observe(now, [action].into_iter()), None);
            Self { guard, now }
        }

        fn step(&mut self, seconds: u64, action: &str) -> Option<Change> {
            self.now += Duration::from_secs(seconds);
            self.guard.observe(self.now, [action].into_iter())
        }

        fn stalled(&mut self, node: &str) {
            for _ in 0..11 {
                assert_eq!(self.step(10, node), None);
            }
            assert_eq!(self.step(10, node), Some(Change::Warn));
            assert!(self.guard.warning().is_some());
        }
    }

    #[test]
    fn clan_games_advance_once_per_round_and_never_stop_a_normal_search() {
        let mut sim = Simulation::start("AttackStart");
        for _ in 0..2 {
            sim.stalled("StorageContinue");
            assert_eq!(sim.step(1, "ClanGamesOpen"), Some(Change::Recovered));
            for _ in 0..5 {
                assert_eq!(sim.step(10, "ClanGamesCheck"), None);
                assert_eq!(sim.step(10, "ClanGamesOpen"), None);
            }
            assert_eq!(sim.step(10, "ClanGamesClose"), None);
            assert_eq!(sim.step(10, "ClanGamesResume"), Some(Change::Warn));
            assert_eq!(sim.step(1, "FindMatch"), Some(Change::Recovered));
            for node in ["BattleReady", "ReturnHome", "AttackStart"] {
                assert_eq!(sim.step(1, node), None);
            }
        }
    }

    #[test]
    fn relaunch_loop_warns_once_then_stops_once() {
        let mut sim = Simulation::start("Main");
        sim.stalled("Launch");
        for _ in 0..4 {
            assert_eq!(sim.step(10, "AttackLoop"), None);
        }
        assert_eq!(sim.step(5, "Launch"), Some(Change::Stop));
        assert_eq!(sim.step(10, "Launch"), None);
    }

    #[test]
    fn skip_budget_terminal_stops_and_resume_are_respected() {
        for end in ["StorageFullStop", "LootSkipLimit"] {
            let mut sim = Simulation::start("FindNext");
            for _ in 0..30 {
                assert_eq!(sim.step(10, "LootSkip"), None);
            }
            sim.stalled("FindNext");
            assert_eq!(sim.step(3600, "Launch"), None);
            assert!(sim.guard.warning().is_none());
            sim.stalled("AttackLoop");
            assert_eq!(sim.step(5, end), None);
            for _ in 0..22 {
                assert_eq!(sim.step(10, "Launch"), None);
            }
        }
    }

    #[test]
    fn long_tactics_and_battle_are_allowed_but_wait_loop_is_bounded() {
        let mut sim = Simulation::start("BattleReady");
        for i in 0..10 {
            for _ in 0..6 {
                assert_eq!(sim.step(10, ""), None);
            }
            assert_eq!(sim.step(1, &format!("Tactic{i}Gate")), None);
        }
        for tap in 0..80 {
            assert_eq!(sim.step(5, &format!("Tactic9Tap{tap}")), None);
        }
        for _ in 0..29 {
            assert_eq!(sim.step(10, "WaitingEndLoop"), None);
        }
        assert_eq!(sim.step(10, "WaitingEndLoop"), Some(Change::Warn));
        assert_eq!(sim.step(2, "ReturnHome"), Some(Change::Recovered));
        assert!(sim.guard.warning().is_none());
        assert_eq!(sim.step(1, "AttackStart"), None);
        sim.stalled("AttackStart");
    }

    #[test]
    fn recovery_checks_blocking_dialogs_before_launching_more_actions() {
        let pipeline = maacoc_engine::pipeline::load(include_str!("../../../assets/pipeline/main.json")).unwrap();
        for node in [
            "FindMatch",
            "AttackStartAgain",
            "WaitingEndLoop",
            "TryReturnHome",
            "ReturnHome",
        ] {
            assert_eq!(pipeline[node]["next"][0], "ConnectionLostRetry", "{node}");
        }
        for node in ["TryReturnHome", "ReturnHome"] {
            let choices = pipeline[node]["next"].as_array().unwrap();
            for reward in ["StarBonusClaim", "OpenBoxContinue"] {
                let index = choices.iter().position(|item| item == reward).unwrap();
                assert!(!choices[..index].iter().any(|entry| entry == "AttackStart"));
            }
        }
    }

    #[test]
    fn viewer_only_reads_a_retained_png_by_id() -> io::Result<()> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("maacoc-evidence-{stamp}"));
        assert!(list(&root)?.is_empty());
        let dir = root.join("watchdog");
        fs::create_dir_all(&dir)?;
        let png =
            fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/frames/0003-FindUnit.png"))?;
        fs::write(dir.join("manual.png"), &png)?;
        fs::write(dir.join("stall-123000000.png"), &png)?;
        fs::write(dir.join("stall-124000000.png"), b"bad")?;
        File::create(dir.join("stall-125000000.png"))?.set_len(MAX_BYTES + 1)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("manual.png"), dir.join("stall-126000000.png"))?;
        let items = list(&root)?;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].captured_at_ms, 124);
        assert_eq!(items[1].bytes, png.len() as u64);
        let url = read(&root, &items[1].id)?;
        assert_eq!(
            url,
            format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(png)
            )
        );
        for invalid in ["../manual.png", "0123000000", "124000000", "125000000", "126000000"] {
            assert!(read(&root, invalid).is_err());
        }
        fs::remove_file(dir.join("stall-123000000.png"))?;
        assert!(read(&root, &items[1].id).is_err());
        fs::remove_dir_all(root)
    }

    #[test]
    fn evidence_is_limited_by_age_count_and_total_bytes() -> io::Result<()> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("maacoc-watchdog-{stamp}"));
        let dir = root.join("watchdog");
        fs::create_dir_all(&dir)?;
        let other = dir.join("manual.png");
        File::create(&other)?;
        for i in 0..MAX_IMAGES {
            File::create(dir.join(format!("stall-{i}.png")))?;
        }
        let saved = save(&root, &[1, 2])?;
        assert!(!dir.join("stall-0.png").exists());
        assert!(dir.join("stall-1.png").exists());
        File::open(&other)?;
        File::create(dir.join(saved))?.set_len(MAX_BYTES)?;
        let newest = save(&root, &[3])?;
        assert_eq!(fs::read_dir(&dir)?.count(), 2);
        assert_eq!(fs::read(dir.join(newest))?, vec![3]);
        assert!(other.is_file());
        fs::remove_dir_all(root)
    }
}
