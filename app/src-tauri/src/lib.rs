//! Tauri shell: a thin command layer over the engine.
//!
//! Deliberately dumb — no game logic and no layout decisions live here, so
//! everything that matters is either unit-tested in Rust or verifiable in a
//! browser against the same commands.

mod history;
mod metrics;
mod run_log;
mod saved_plans;
mod watchdog;
mod worker;

pub use worker::AppState;

use base64::Engine as _;
use maacoc_engine::{frames::FrameStore, NodeEvent, Runner, Strategy};
use run_log::RunLog;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
use tauri::{path::BaseDirectory, AppHandle, Manager, Runtime, State};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub entry: String,
    #[serde(deserialize_with = "deserialize_preferred_device")]
    pub preferred_device: Option<String>,
    pub auto_start: bool,
    pub auto_clan_games: bool,
    pub frame_interval_ms: u64,
    pub show_misses: bool,
    pub overlay_hits: bool,
    pub record_frames: bool,
    pub theme_mode: String,
    pub strategy: Strategy,
    pub tactics: maacoc_engine::tactics::Tactics,
    pub stop_when_full: bool,
    pub loot_filter: maacoc_engine::loot::LootFilter,
    pub army: maacoc_engine::army::ArmyPlan,
    pub saved_plans: Vec<saved_plans::SavedPlan>,
}

/// The device picker used to persist "model · address" as its value. Restore
/// the ADB identifier when loading that setting, including IPC saves, so an
/// existing selection can reconnect without selecting a different device.
fn deserialize_preferred_device<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(
        Option::<String>::deserialize(deserializer)?.map(|value| match value.rsplit_once(" · ") {
            Some((_, address)) if !address.is_empty() => address.to_owned(),
            _ => value,
        }),
    )
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            entry: "Main".into(),
            preferred_device: None,
            auto_start: false,
            auto_clan_games: false,
            frame_interval_ms: 1000,
            show_misses: false,
            overlay_hits: false,
            record_frames: false,
            theme_mode: "system".into(),
            strategy: Strategy::default(),
            tactics: Default::default(),
            stop_when_full: true,
            loot_filter: Default::default(),
            army: Default::default(),
            saved_plans: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Idle,
    Connecting,
    Ready,
    Running,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub task_kind: Option<TaskKind>,
    pub clan_games_status: Option<maacoc_engine::clan_auto::Status>,
    pub army_read_complete: bool,
    pub connection_failures: u8,
    pub metrics: metrics::MetricsSnapshot,
    pub watchdog_warning: Option<String>,
    pub phase: Phase,
    pub detail: String,
    /// A task can fail while its device connection remains usable.
    pub task_error: String,
    pub card_advice: Option<maacoc_engine::strategy::Recommendation>,
    pub cards_read_at: Option<u64>,
    pub battles: usize,
    pub uptime_ms: u64,
    pub current_node: String,
    /// The panel's physical and current size, as `wm size` reports them.
    pub panel: String,
    pub latest_loot: Option<maacoc_engine::loot::OpponentLoot>,
    pub placement: Option<maacoc_engine::adaptive::Placement>,
    pub resources: [Option<maacoc_engine::storage::ResourceReading>; 3],
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceItem {
    pub label: String,
    pub address: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    /// False when the device is in portrait, i.e. not showing the game at all.
    pub landscape: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskKind {
    Farming,
    ReadArmy,
    ApplyArmy,
}

#[derive(Clone, Serialize)]
struct RecognizedCard {
    id: String,
    name: String,
    score: f64,
    icon: String,
    x: usize,
    count: Option<u32>,
}

#[derive(Default)]
struct BattleCards {
    advice: Option<maacoc_engine::strategy::Recommendation>,
    catalog: maacoc_engine::battle_cards::Catalog,
    read_at: Option<u64>,
    results: Vec<RecognizedCard>,
}

impl BattleCards {
    fn observe(&mut self, event: &NodeEvent, runner: &Runner) {
        if event.kind != "action" || !event.hit {
            return;
        }
        match event.node.as_str() {
            "SpreadZoom" => (),
            "SpreadZoomAgain" | "SpreadPan" if self.results.is_empty() => (),
            _ => return,
        }
        let cards = runner.cached_battle_cards(&self.catalog);
        self.advice = maacoc_engine::strategy::recommend(&cards);
        self.results = cards
            .into_iter()
            .map(|card| RecognizedCard {
                id: card.id,
                name: card.name,
                x: card.x,
                score: card.score,
                count: card.count,
                icon: if card.icon.is_empty() {
                    String::new()
                } else {
                    format!(
                        "data:image/png;base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(card.icon)
                    )
                },
            })
            .collect();
        self.read_at = Some((event.wall * 1000.0) as u64);
    }
}

// Icons travel only when a new reading arrives, never on every status tick.
#[tauri::command]
async fn recognized_cards(state: State<'_, AppState>, read_at: u64) -> Result<Vec<RecognizedCard>, String> {
    state
        .request(move |inner| {
            Ok(if inner.cards.read_at == Some(read_at) {
                inner.cards.results.clone()
            } else {
                Vec::new()
            })
        })
        .await
}

struct Inner {
    cards: BattleCards,
    task: Option<TaskKind>,
    pending_army: Option<maacoc_engine::army::ArmyPlan>,
    metrics: metrics::Metrics,
    history: history::History,
    watchdog: watchdog::Watchdog,
    pending: VecDeque<NodeEvent>,
    clear_ui_events: bool,
    runner: Option<Runner>,
    settings: Settings,
    recorder: Option<FrameStore>,
    last_reco: i64,
    log_dir: String,
    run_log: Option<RunLog>,
    events: VecDeque<NodeEvent>,
    started: Option<Instant>,

    phase: Phase,
    detail: String,
    task_error: String,
    panel: String,
    last_connection_check: Option<Instant>,
    probe: Option<thread::JoinHandle<bool>>,
    connection_failures: u8,
    offline_since: Option<Instant>,
    last_reconnect: Option<Instant>,
    // In-memory only. Never apply an old recovery request to an arbitrary
    // device discovered on a later app launch.
    pending_resets: HashSet<String>,
}

impl Inner {
    fn log(&mut self, write: impl FnOnce(&mut RunLog) -> std::io::Result<()>) {
        if let Some(log) = self.run_log.as_mut() {
            if let Err(err) = write(log) {
                eprintln!("MaaCoC 日志写入失败: {err}");
                self.run_log = None;
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paths {
    pub log_dir: String,
}

impl Inner {
    fn new(settings: Settings, log_dir: String) -> Self {
        Self {
            cards: Default::default(),
            runner: None,
            settings,
            recorder: None,
            last_reco: 0,
            log_dir,
            run_log: None,
            events: VecDeque::new(),
            started: None,
            phase: Phase::Idle,
            detail: String::new(),
            task_error: String::new(),
            panel: String::new(),
            last_connection_check: None,
            probe: None,
            connection_failures: 0,
            offline_since: None,
            last_reconnect: None,
            pending_resets: HashSet::new(),
            task: None,
            pending_army: None,
            metrics: Default::default(),
            history: Default::default(),
            watchdog: Default::default(),
            pending: VecDeque::new(),
            clear_ui_events: false,
        }
    }

    fn started(&mut self, kind: TaskKind) {
        self.task = Some(kind);
        self.pending_army = None;
        // Never show a previous full-storage or army success after a manual stop.
        self.detail = self
            .runner
            .as_ref()
            .map(|runner| runner.label.clone())
            .unwrap_or_default();
        self.phase = Phase::Running;
        self.task_error.clear();
        self.started = Some(Instant::now());
        self.events.clear();
        self.pending.clear();
        self.clear_ui_events = true;
        self.last_reco = 0;
        if kind == TaskKind::Farming {
            self.cards.advice = None;
            self.cards.results.clear();
            self.cards.read_at = None;
            self.metrics
                .start_with_strategy(self.settings.strategy, self.settings.tactics.enabled);
            self.watchdog = Default::default();
        }
    }

    fn ended(&mut self) {
        if self.task.take() == Some(TaskKind::Farming) {
            self.metrics.finish();
            self.history.record(self.metrics.snapshot());
        }
        self.started = None;
    }

    fn ready(&self) -> Result<&Runner, String> {
        if self.connection_failures > 0 {
            return Err("设备连接异常，正在重试".into());
        }
        if self.phase == Phase::Running {
            return Err("请先停止当前流程".into());
        }
        self.runner.as_ref().ok_or_else(|| "请先连接手机".into())
    }
}

/// Where the pipeline/image assets live. Bundled apps resolve them next to the
/// resources; `tauri dev` has no resource dir, so fall back to the source tree.
fn assets_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    // Tauri also stages resources beside debug binaries. Those copies can lag
    // behind template edits, so development runs must use the source assets.
    #[cfg(debug_assertions)]
    {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        if source.join("pipeline").is_dir() {
            return Ok(source);
        }
    }
    let candidates = [
        app.path().resolve("assets", BaseDirectory::Resource).ok(),
        std::env::current_dir().ok().map(|dir| dir.join("assets")),
        Some(PathBuf::from("../../assets")),
        Some(PathBuf::from("assets")),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|dir| dir.join("pipeline").is_dir())
        .ok_or_else(|| "找不到资源目录 assets/pipeline，请确认安装完整".to_string())
}

fn settings_file<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("settings.json"))
}

fn load_settings<R: Runtime>(app: &AppHandle<R>) -> Settings {
    settings_file(app)
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Where recorded frames go. Created only when the user turns recording on.
fn frames_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("frames");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn configure_recognition_images(runner: &Runner, settings: &Settings) -> Result<(), String> {
    if runner.running() {
        return Ok(());
    }
    Runner::set_reco_cache_limit(4).map_err(|e| e.to_string())?;
    runner
        .set_debug_mode(settings.record_frames || settings.overlay_hits)
        .map_err(|e| e.to_string())
}

fn apply_recording<R: Runtime>(inner: &mut Inner, app: &AppHandle<R>) -> Result<(), String> {
    let on = inner.settings.record_frames;
    if let Some(runner) = inner.runner.as_ref() {
        configure_recognition_images(runner, &inner.settings)?;
    }
    inner.recorder = if on {
        Some(FrameStore::open(frames_dir(app)?))
    } else {
        None
    };
    Ok(())
}

#[tauri::command]
fn build_info() -> serde_json::Value {
    serde_json::json!({
        "revision": env!("MAACOC_REVISION"),
        "builtAt": env!("MAACOC_BUILD_UNIX").parse::<u64>().unwrap_or_default(),
        "version": env!("CARGO_PKG_VERSION"),
    })
}

#[tauri::command]
async fn history(state: State<'_, AppState>) -> Result<Vec<metrics::MetricsSnapshot>, String> {
    state.request(|inner| inner.history.list()).await
}

#[tauri::command]
async fn settings(state: State<'_, AppState>) -> Result<Settings, String> {
    state.request(|inner| Ok(inner.settings.clone())).await
}

/// Where the app keeps its own files, for the 关于 panel and for bug reports.
#[tauri::command]
async fn paths(state: State<'_, AppState>) -> Result<Paths, String> {
    state
        .request(|inner| {
            Ok(Paths {
                log_dir: inner.log_dir.clone(),
            })
        })
        .await
}

#[tauri::command]
async fn save_settings<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    next: Settings,
) -> Result<Settings, String> {
    state.request(move |inner| persist_settings(inner, &app, next)).await
}

fn validate_task_settings(inner: &Inner, next: &Settings) -> Result<(), String> {
    // The task captures this switch when posted. Check on the device worker
    // so a racing settings save cannot hide an active automatic challenge.
    if inner.task == Some(TaskKind::Farming) && next.auto_clan_games != inner.settings.auto_clan_games {
        return Err("请先停止挂机，再更改自动推进部落竞赛".into());
    }
    next.loot_filter.validate().map_err(|e| e.to_string())?;
    next.tactics.validate().map_err(|e| e.to_string())?;
    Ok(())
}

fn persist_settings<R: Runtime>(inner: &mut Inner, app: &AppHandle<R>, next: Settings) -> Result<Settings, String> {
    validate_task_settings(inner, &next)?;
    if !next.army.entries.is_empty() || next.saved_plans != inner.settings.saved_plans {
        let cards = read_army_cards(app)?;
        if !next.army.entries.is_empty() {
            next.army.validate(&cards).map_err(|e| e.to_string())?;
        }
        if next.saved_plans != inner.settings.saved_plans {
            saved_plans::validate(&next.saved_plans, &cards)?;
        }
    }
    let path = settings_file(app)?;
    let json = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
    let previous = std::mem::replace(&mut inner.settings, next.clone());
    let recording_changed = next.record_frames != previous.record_frames || next.overlay_hits != previous.overlay_hits;
    let result = (|| {
        if recording_changed {
            apply_recording(inner, app)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)
            .and_then(|_| std::fs::rename(tmp, path))
            .map_err(|e| e.to_string())
    })();
    if let Err(err) = result {
        inner.settings = previous;
        if recording_changed {
            apply_recording(inner, app)?;
        }
        return Err(err);
    }
    Ok(next)
}

#[tauri::command]
async fn devices() -> Result<Vec<DeviceItem>, String> {
    let found = maacoc_engine::list_devices().map_err(|e| e.to_string())?;
    Ok(found
        .into_iter()
        .map(|d| DeviceItem {
            label: format!("{} · {}", d.label, d.address),
            address: d.address,
        })
        .collect())
}

/// Pipeline node names, for the entry selector. Empty until resources load.
#[tauri::command]
async fn nodes(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    state
        .request(|inner| match inner.runner.as_ref().map(|r| r.resource().node_list()) {
            Some(list) => list.map_err(|e| e.to_string()),
            None => Ok(Vec::new()),
        })
        .await
}

fn read_army_cards<R: Runtime>(app: &AppHandle<R>) -> Result<Vec<maacoc_engine::army::ArmyCard>, String> {
    let assets = assets_dir(app)?;
    let source = std::fs::read_to_string(assets.join("army.json")).map_err(|e| e.to_string())?;
    serde_json::from_str(&source).map_err(|e| e.to_string())
}

#[tauri::command]
async fn analyze_battle<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    data_url: String,
) -> Result<maacoc_engine::battlefield::Analysis, String> {
    let assets = assets_dir(&app)?;
    let encoded = data_url
        .strip_prefix("data:image/png;base64,")
        .filter(|s| s.len() <= 6 * 1024 * 1024)
        .ok_or("无效的预览图片")?;
    let png = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| "图片解码失败")?;
    state
        .request(move |inner| {
            if inner.task.is_some() {
                return Err("请在当前任务结束后预览战术".into());
            }
            maacoc_engine::battlefield::from_png(&assets, &png).map_err(|err| err.to_string())
        })
        .await
}

#[tauri::command]
async fn army_cards<R: Runtime>(app: AppHandle<R>) -> Result<Vec<maacoc_engine::army::ArmyCard>, String> {
    let assets = assets_dir(&app)?;
    let mut cards = read_army_cards(&app)?;
    for card in &mut cards {
        let bytes = std::fs::read(assets.join("image").join(&card.preview)).map_err(|e| e.to_string())?;
        card.preview = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        );
    }
    Ok(cards)
}

#[tauri::command]
async fn read_army<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<Status, String> {
    let cards = read_army_cards(&app)?;
    state
        .request(move |inner| {
            start_task(inner, TaskKind::ReadArmy, |runner, _| runner.start_read_army(&cards))?;
            Ok(status_of(inner))
        })
        .await
}

#[tauri::command]
async fn read_army_result<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<Settings, String> {
    state
        .request(move |inner| {
            // A successful read stays local through probe failures, display
            // warnings and failed writes. Only consume it after persistence.
            let mut next = inner.settings.clone();
            next.army = inner.pending_army.clone().ok_or("读取卡组尚未成功")?;
            let saved = persist_settings(inner, &app, next)?;
            inner.pending_army = None;
            Ok(saved)
        })
        .await
}

#[tauri::command]
async fn apply_army<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<Status, String> {
    let cards = read_army_cards(&app)?;
    state
        .request(move |inner| {
            start_task(inner, TaskKind::ApplyArmy, |runner, settings| {
                runner.start_army(&settings.army, &cards)
            })?;
            Ok(status_of(inner))
        })
        .await
}

#[tauri::command]
async fn connect<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<Status, String> {
    state
        .request(move |inner| {
            if inner.runner.is_some() {
                return Err("已有设备连接，请先断开".into());
            }
            inner.phase = Phase::Connecting;
            inner.task_error.clear();
            inner.detail.clear();
            inner.panel.clear();
            inner.events.clear();
            inner.clear_ui_events = true;
            inner.last_reco = 0;
            let preferred = inner.settings.preferred_device.clone();
            let outcome = assets_dir(&app).and_then(|assets| {
                let mut runner = Runner::connect_address(&assets, preferred.as_deref()).map_err(|e| e.to_string())?;
                runner.enable_farming_history_pruning().map_err(|e| e.to_string())?;
                inner.cards.catalog = maacoc_engine::battle_cards::Catalog::load(&assets);
                Ok(runner)
            });
            match outcome {
                Ok(mut runner) => {
                    inner.log(|log| log.message("connected", &runner.label));
                    let recovering = runner
                        .device_address()
                        .and_then(|address| inner.pending_resets.take(address))
                        .is_some_and(|address| runner.resume_task_screen_reset(&address));
                    inner.detail = runner.label.clone();
                    inner.phase = Phase::Ready;
                    inner.runner = Some(runner);
                    inner.last_connection_check = None;
                    if recovering {
                        inner.detail = "已重连原设备，请手动开始".into();
                        restore_after_task(inner);
                    } else if let Some(runner) = inner.runner.as_ref() {
                        inner.panel = panel_sizes(runner).unwrap_or_default();
                    }
                    apply_recording(inner, &app)?;
                    if !recovering && inner.settings.auto_start {
                        // 连接成功就开跑；起不来仍然算连上了，把原因显示出来供手动重试。
                        if let Err(err) = begin(inner) {
                            let label = std::mem::take(&mut inner.detail);
                            inner.detail = format!("{label}（自动开始失败: {err}）");
                        }
                    }
                    Ok(status_of(inner))
                }
                Err(err) => {
                    inner.log(|log| log.message("connect_failed", &err));
                    inner.phase = Phase::Error;
                    inner.detail = err.clone();
                    Err(err)
                }
            }
        })
        .await
}

fn begin(inner: &mut Inner) -> Result<(), String> {
    start_task(inner, TaskKind::Farming, |runner, settings| {
        runner.set_auto_clan_games(settings.auto_clan_games);
        runner.start_farming_with_tactics(
            &settings.entry,
            settings.strategy,
            settings.stop_when_full,
            &settings.loot_filter,
            &settings.tactics,
        )
    })
}

fn start_task(
    inner: &mut Inner,
    kind: TaskKind,
    start: impl FnOnce(&mut Runner, &Settings) -> maacoc_engine::Result<()>,
) -> Result<(), String> {
    inner.ready()?;
    let runner = inner.runner.as_mut().ok_or("尚未连接设备")?;
    configure_recognition_images(runner, &inner.settings)?;
    if let Err(err) = start(runner, &inner.settings) {
        // Runner already attempts rollback on a failed post. Avoid another
        // shell request on a controller whose reset could not be confirmed.
        if !runner.running() {
            inner.panel = if runner.needs_task_screen_reset() {
                String::new()
            } else {
                panel_sizes(runner).unwrap_or_default()
            };
            inner.last_reco = 0;
        }
        let err = err.to_string();
        inner.task_error = err.clone();
        inner.log(|log| log.message("start_failed", &err));
        return Err(err);
    }
    if let Some(physical) = inner.panel.split(" · ").next().filter(|s| !s.is_empty()) {
        let size = maacoc_engine::DEVICE_MATCH_SIZE.replace('x', "×");
        inner.panel = format!("{physical} · 当前 {size}");
    }
    let entry = match kind {
        TaskKind::Farming => inner.settings.entry.clone(),
        TaskKind::ReadArmy => "读取手机卡组".into(),
        TaskKind::ApplyArmy => "应用卡组".into(),
    };
    inner.log(|log| log.message("start", &entry));
    inner.started(kind);
    Ok(())
}

#[tauri::command]
async fn start(state: State<'_, AppState>) -> Result<Status, String> {
    state
        .request(|inner| {
            begin(inner)?;
            Ok(status_of(inner))
        })
        .await
}

fn stop_task(inner: &mut Inner) -> Result<(), String> {
    if let Some(runner) = inner.runner.as_ref() {
        runner.stop(Duration::from_secs(15));
        if runner.running() {
            return Err("任务仍在停止，请稍后重试".into());
        }
    }
    drain_events(inner);
    inner.ended();
    inner.phase = if inner.runner.is_some() {
        Phase::Ready
    } else {
        Phase::Idle
    };
    restore_after_task(inner);
    if let Some(runner) = inner.runner.as_ref() {
        let _ = runner.tasker().clear_cache();
    }
    Ok(())
}

#[tauri::command]
async fn stop(state: State<'_, AppState>) -> Result<Status, String> {
    state
        .request(|inner| {
            stop_task(inner)?;
            let error = inner.task_error.clone();
            inner.log(|log| log.message("stopped", &error));
            Ok(status_of(inner))
        })
        .await
}

#[tauri::command]
async fn disconnect(state: State<'_, AppState>) -> Result<Status, String> {
    state
        .request(|inner| {
            stop_task(inner)?;
            close_device(inner);
            inner.phase = Phase::Idle;
            inner.detail.clear();
            inner.panel.clear();
            let error = inner.task_error.clone();
            inner.log(|log| log.message("disconnected", &error));
            Ok(status_of(inner))
        })
        .await
}

/// Read `wm size` and render it as "物理 W×H · 当前 W×H". A device with no
/// override reports the physical size once, so current equals physical.
fn panel_sizes(runner: &Runner) -> Result<String, String> {
    let size = runner.screen_size().map_err(|err| err.to_string())?;
    let physical = size.physical.replace('x', "×");
    let current = size.current().replace('x', "×");
    Ok(format!("物理 {physical} · 当前 {current}"))
}

const RESET_ERROR: &str = "恢复默认分辨率失败: ";
const REBIND_ERROR: &str = "已核实分辨率，控制通道重连失败，请重新连接设备";

fn clear_reset_error(error: &mut String) {
    if let Some((before, _)) = error.split_once(RESET_ERROR).or_else(|| error.split_once(REBIND_ERROR)) {
        error.truncate(before.strip_suffix('。').unwrap_or(before).len());
    }
}

/// `wm size` through the framework's own channel: pin the panel to the 16:9
/// logical size the assets were cropped for, or hand the phone its stock
/// geometry back. Re-reads the panel so the stage badge shows the new size.
#[tauri::command]
async fn screen_size(state: State<'_, AppState>, reset: bool) -> Result<(), String> {
    state
        .request(move |inner| {
            inner.ready()?;
            let runner = inner.runner.as_mut().ok_or("尚未连接设备")?;
            runner.set_screen_size(reset).map_err(|err| err.to_string())?;
            inner.panel = panel_sizes(runner)?;
            if reset {
                clear_reset_error(&mut inner.task_error);
            }
            inner.last_reco = 0;
            Ok(())
        })
        .await
}

fn restore_after_task(inner: &mut Inner) {
    let Some(runner) = inner.runner.as_mut().filter(|runner| runner.needs_task_screen_reset()) else {
        return;
    };
    let result = runner.restore_task_screen();
    // A failed ADB reset often means the device is offline. Do not enqueue
    // another 10s shell request on the stale controller in that case.
    inner.panel = if result.is_ok() {
        panel_sizes(runner).unwrap_or_default()
    } else {
        String::new()
    };
    let pending = runner.needs_task_screen_reset();
    record_restore_result(inner, result.map_err(|err| err.to_string()), pending);
}

fn record_restore_result(inner: &mut Inner, result: Result<bool, String>, pending: bool) {
    inner.last_reco = 0;
    clear_reset_error(&mut inner.task_error);
    if matches!(result, Ok(false)) {
        inner.detail.push_str("（已保留手机当前自定义分辨率）");
    }
    if let Err(err) = result {
        if !inner.task_error.is_empty() {
            inner.task_error.push('。');
        }
        if pending {
            inner.task_error.push_str(&format!("{RESET_ERROR}{err}"));
        } else {
            inner.task_error.push_str(&format!("{REBIND_ERROR}（{err}）"));
        }
    }
}

fn status_of(inner: &Inner) -> Status {
    let metrics = inner.metrics.snapshot();
    Status {
        card_advice: inner.cards.advice,
        cards_read_at: inner.cards.read_at,
        battles: metrics.battles,
        metrics,
        task_kind: inner.task,
        // Retain the last automatic check after stop. A manual read is
        // returned directly to its caller and never populates this field.
        clan_games_status: if inner.settings.auto_clan_games {
            inner.runner.as_ref().and_then(Runner::clan_games_status)
        } else {
            None
        },
        army_read_complete: inner.pending_army.is_some(),
        connection_failures: inner.connection_failures,
        watchdog_warning: if inner.task == Some(TaskKind::Farming) {
            inner.watchdog.warning()
        } else {
            None
        },
        phase: inner.phase,
        detail: inner.detail.clone(),
        task_error: inner.task_error.clone(),
        uptime_ms: inner.started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0),
        current_node: inner.events.back().map(|e| e.label().to_string()).unwrap_or_default(),
        panel: inner.panel.clone(),
        latest_loot: inner.runner.as_ref().and_then(|r| r.latest_loot()),
        placement: inner.runner.as_ref().and_then(|r| r.latest_placement()),
        resources: inner.runner.as_ref().map(|r| r.storage_readings()).unwrap_or([None; 3]),
    }
}

#[tauri::command]
async fn status(state: State<'_, AppState>) -> Result<Status, String> {
    Ok(state.status())
}

fn close_device(inner: &mut Inner) {
    if inner.task.is_some() {
        if let Some(runner) = inner.runner.as_ref() {
            runner.stop(Duration::from_secs(5));
        }
        drain_events(inner);
        inner.ended();
    }
    // Stop input before waiting for an outstanding transport probe. Do not
    // allow a replacement connection until both probe and controller retire.
    if let Some(handle) = inner.probe.take() {
        let _ = handle.join();
    }
    inner.connection_failures = 0;
    inner.offline_since = None;
    inner.last_reconnect = None;
    inner.last_connection_check = None;
    inner.cards = Default::default();
    inner.pending_army = None;
    if let Some(address) = inner
        .runner
        .as_ref()
        .filter(|r| r.needs_task_screen_reset())
        .and_then(Runner::device_address)
    {
        inner.pending_resets.insert(address.to_owned());
    }
    drop(inner.runner.take());
}

// On Xiaomi, MaaFramework recovered a Wi-Fi capture after about 63 seconds.
// Allow the same task to finish reconnecting without posting a second task.
const NETWORK_GRACE: Duration = Duration::from_secs(75);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(10);

fn network_farming(inner: &Inner) -> bool {
    inner.task == Some(TaskKind::Farming)
        && inner.runner.as_ref().is_some_and(|runner| {
            !runner.tasker().stopping() && runner.device_probe().is_some_and(|probe| probe.is_network())
        })
}

fn connection_result(inner: &mut Inner, online: bool) {
    connection_result_at(inner, online, network_farming(inner), Instant::now());
}

fn connection_result_at(inner: &mut Inner, online: bool, allow_grace: bool, now: Instant) {
    if online {
        if inner.connection_failures != 0 {
            inner.log(|log| log.message("device_recovered", "设备连接已恢复"));
            if inner.task.is_none() {
                restore_after_task(inner);
            }
        }
        inner.connection_failures = 0;
        inner.offline_since = None;
        inner.last_reconnect = None;
        return;
    }
    let since = *inner.offline_since.get_or_insert(now);
    inner.connection_failures = inner.connection_failures.saturating_add(1);
    if inner.connection_failures < 3 || (allow_grace && now.saturating_duration_since(since) < NETWORK_GRACE) {
        if inner.connection_failures == 1 {
            inner.log(|log| log.message("device_retry", "设备探测失败，正在重试原设备"));
        }
        return;
    }
    let reset = inner.runner.as_ref().is_some_and(Runner::needs_task_screen_reset);
    mark_device_disconnected(inner);
    if reset {
        inner.detail.push_str("，未能确认恢复默认分辨率，重连原设备后将重试");
    }
    let detail = inner.detail.clone();
    inner.log(|log| log.message("device_lost", &detail));
    close_device(inner);
}

fn check_connection(inner: &mut Inner) {
    if let Some(handle) = inner.probe.as_ref() {
        if !handle.is_finished() {
            return;
        }
        let online = inner.probe.take().unwrap().join().unwrap_or(false);
        connection_result(inner, online);
    }
    if inner
        .last_connection_check
        .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
    {
        return;
    }
    let Some(probe) = inner.runner.as_ref().and_then(Runner::device_probe) else {
        return;
    };
    let retry = inner.connection_failures == 1
        || (inner.connection_failures > 1
            && network_farming(inner)
            && inner.last_reconnect.is_none_or(|t| t.elapsed() >= RECONNECT_INTERVAL));
    if retry {
        inner.last_reconnect = Some(Instant::now());
    }
    inner.last_connection_check = Some(Instant::now());
    inner.probe = Some(thread::spawn(move || {
        probe.online(Duration::from_secs(2)) || (retry && probe.reconnect(Duration::from_secs(3)))
    }));
}

fn mark_device_disconnected(inner: &mut Inner) {
    inner.phase = Phase::Idle;
    inner.task_error.clear();
    inner.detail = "设备已断开，请连接设备后重试".into();
    inner.panel.clear();
    inner.started = None;
    inner.last_reco = 0;
    inner.last_connection_check = None;
}

#[tauri::command]
async fn events(state: State<'_, AppState>) -> Result<Vec<NodeEvent>, String> {
    Ok(state.events())
}

fn drain_events(inner: &mut Inner) {
    let fresh = match inner.runner.as_ref() {
        Some(runner) => runner.poll(),
        None => Vec::new(),
    };
    for event in &fresh {
        if inner.task == Some(TaskKind::Farming) {
            if let Some(runner) = inner.runner.as_ref() {
                inner.cards.observe(event, runner);
            }
            inner.metrics.observe(event);
        }
        if event.kind == "recognition" && event.reco_id > 0 {
            inner.last_reco = event.reco_id;
        }
        inner.log(|log| log.action(event));
    }
    if let (Some(store), Some(runner)) = (inner.recorder.as_ref(), inner.runner.as_ref()) {
        for event in &fresh {
            if !(event.hit && event.kind == "recognition") {
                continue;
            }
            // Best effort: a failed frame write must never break the timeline.
            if let Some(png) = runner.recognition_png(event.reco_id) {
                let _ = store.save(&png, &event.node, &event.focus);
            }
        }
    }
    if inner.task == Some(TaskKind::Farming) {
        if let Some(runner) = inner.runner.as_ref() {
            inner.metrics.resources(runner.storage_readings());
            let advice = inner.metrics.loot(runner.latest_loot());
            if fresh.iter().any(|e| {
                e.hit && !e.error && e.kind == "action" && matches!(e.node.as_str(), "SmartConfirm" | "SmartFallback")
            }) {
                if let Some(placement) = runner.latest_placement() {
                    let report = serde_json::to_string(&placement).unwrap_or_default();
                    inner.log(|log| log.message("placement", &report));
                }
            }
            if let Some(advice) = advice {
                use maacoc_engine::scouting::Side;
                let side = match advice.side {
                    Some(Side::Left) => "建议左侧",
                    Some(Side::Right) => "建议右侧",
                    None => "保留预设",
                };
                inner.log(|log| log.message("scouting", &format!("{side} · {}", advice.reason)));
            }
        }
    }
    inner.pending.extend(fresh.iter().cloned());
    inner.events.extend(fresh);
    let expired = inner.events.len().saturating_sub(300);
    inner.events.drain(..expired);
}

fn tick(inner: &mut Inner) {
    // Inspect idle before polling so the terminal action is in this batch.
    let finished = inner.phase == Phase::Running && inner.runner.as_ref().is_some_and(|runner| !runner.running());
    drain_events(inner);
    if finished {
        finish_task(inner);
        restore_after_task(inner);
        log_finished(inner);
        if let Some(runner) = inner.runner.as_ref() {
            let _ = runner.tasker().clear_cache();
        }
    }
    check_connection(inner);
    if inner.task == Some(TaskKind::Farming) && inner.connection_failures == 0 && inner.task_error.is_empty() {
        if let Some(runner) = inner.runner.as_ref().filter(|r| r.running()) {
            let was_warning = inner.watchdog.warning().is_some();
            let fresh = inner.pending.make_contiguous();
            if let Some(alert) = inner.watchdog.tick(fresh, runner, &inner.log_dir) {
                inner.log(|log| log.message("watchdog", &alert.message));
                if alert.stopping {
                    inner.task_error = alert.message;
                } else if was_warning && inner.watchdog.warning().is_none() {
                    inner.metrics.recovery();
                }
            }
        }
    }
}

fn log_finished(inner: &mut Inner) {
    let detail = if inner.task_error.is_empty() {
        &inner.detail
    } else {
        &inner.task_error
    }
    .clone();
    inner.log(|log| log.message("finished", &detail));
}

fn finish_task(inner: &mut Inner) {
    inner.phase = Phase::Ready;
    let task = inner.task;
    inner.ended();
    if !inner.task_error.is_empty() {
        inner.detail = inner.task_error.clone();
        return;
    }
    inner.detail = match inner.events.iter().rev().find(|e| e.hit && e.kind == "action").cloned() {
        Some(e) if e.node == "StorageFullStop" => "金币、圣水和黑油全部满仓，挂机刷资源已停止".into(),
        Some(e) if task == Some(TaskKind::ReadArmy) && e.node == "ArmyReadComplete" && !e.error => {
            inner.pending_army = inner.runner.as_ref().and_then(Runner::take_read_army);
            if inner.pending_army.is_some() {
                "已读取手机卡组".into()
            } else {
                inner.task_error = "读取卡组未返回结果，请重试".into();
                inner.task_error.clone()
            }
        }
        Some(e) if e.node == "ArmyComplete" => "配卡完成，兵种、法术和战车数量已核对".into(),
        Some(e) if matches!(e.node.as_str(), "LootSkipLimit" | "ArmyFailed" | "ArmyReadNotReady") => {
            inner.task_error = e.focus.clone();
            e.focus.clone()
        }
        _ => "任务已结束".into(),
    };
}

#[tauri::command]
async fn read_clan_games(state: State<'_, AppState>) -> Result<maacoc_engine::clan_games::Report, String> {
    state
        .request(|inner| {
            let runner = inner.ready()?;
            if runner.running() || inner.phase != Phase::Ready {
                return Err("请等待设备就绪后再读取竞赛".into());
            }
            inner.log(|log| log.message("start", "读取部落竞赛"));
            let runner = inner.runner.as_mut().ok_or("尚未连接设备")?;
            let result = runner.read_clan_games(true).map_err(|e| e.to_string());
            finish_clan_games(inner, result)
        })
        .await
}

// This synchronous operation already owns the serialized device worker.
// It must restore before replying, without entering the async task lifecycle.
fn finish_clan_games<T>(inner: &mut Inner, result: Result<T, String>) -> Result<T, String> {
    inner.last_reco = 0;
    inner.task_error = result.as_ref().err().cloned().unwrap_or_default();
    inner.detail = match &result {
        Ok(_) => "已读取部落竞赛".into(),
        Err(err) => err.clone(),
    };
    restore_after_task(inner);
    log_finished(inner);
    result.map_err(|_| inner.task_error.clone())
}

#[tauri::command]
async fn frame(state: State<'_, AppState>) -> Result<Option<Frame>, String> {
    state
        .request(|inner| {
            if inner.connection_failures > 0 {
                return Ok(None);
            }
            let Some(runner) = inner.runner.as_ref() else {
                return Ok(None);
            };
            // A running pipeline already captures frames. Only the overlay needs the
            // exact frame behind a recognition. The normal preview uses the latest capture.
            let png = if runner.running() {
                let exact = (inner.settings.overlay_hits && inner.last_reco > 0)
                    .then(|| runner.recognition_png(inner.last_reco))
                    .flatten();
                let Some(png) = exact.or_else(|| runner.cached_screencap_png().ok()) else {
                    return Ok(None);
                };
                png
            } else {
                runner.screencap_png().map_err(|e| e.to_string())?
            };
            let (width, height) = maacoc_engine::frames::png_size(&png);
            Ok(Some(Frame {
                data_url: format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&png)
                ),
                width,
                height,
                landscape: runner.is_landscape(width, height),
            }))
        })
        .await
}

#[cfg(desktop)]
mod installation;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let context = tauri::generate_context!();
    #[cfg(desktop)]
    if std::env::args_os().skip(1).any(|arg| arg == "--verify-installation") {
        installation::run(context.package_info());
    }
    tauri::Builder::default()
        .setup(|app| {
            // The SDK has no file log level. Disable its unfiltered disk log
            // and keep only bounded, user-facing milestones in the desktop log.
            maacoc_engine::set_log_dir(std::path::Path::new(""))
                .map_err(|err| std::io::Error::other(err.to_string()))?;
            let dir = app.path().app_log_dir().ok();
            let settings = load_settings(app.handle());
            let log_dir = dir
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut inner = Inner::new(settings, log_dir);
            inner.history = history::History::open(app.path().app_data_dir().ok());
            if let Some(dir) = dir {
                match std::fs::create_dir_all(&dir).and_then(|_| RunLog::open(&dir)) {
                    Ok(mut log) => {
                        let version = concat!(env!("CARGO_PKG_VERSION"), " · ", env!("MAACOC_REVISION"));
                        let _ = log.message("app_start", version);
                        inner.run_log = Some(log);
                    }
                    Err(err) => eprintln!("MaaCoC 日志初始化失败: {err}"),
                }
            }
            app.manage(AppState::spawn(inner)?);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            build_info,
            history,
            watchdog::list_evidence,
            watchdog::read_evidence,
            settings,
            save_settings,
            paths,
            devices,
            nodes,
            recognized_cards,
            read_clan_games,
            analyze_battle,
            army_cards,
            apply_army,
            read_army,
            read_army_result,
            connect,
            start,
            stop,
            disconnect,
            screen_size,
            status,
            events,
            frame
        ])
        // A battle is a resident task that keeps tapping the phone. Stopping it
        // on the way out is the difference between closing a window and a
        // device that clicks forever.
        .build(context)
        .expect("启动 MaaCoC 失败")
        .run(|app, event| {
            // Native macOS Quit (Cmd+Q) can deliver Exit directly, without
            // ExitRequested. Release MAA before AppKit calls C++ destructors.
            if matches!(event, tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit) {
                if let Some(state) = app.try_state::<AppState>() {
                    state.shutdown();
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_info_uses_binary_metadata_and_unix_seconds() {
        let info = build_info();
        assert_eq!(info["revision"], env!("MAACOC_REVISION"));
        assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(info["builtAt"], env!("MAACOC_BUILD_UNIX").parse::<u64>().unwrap());
    }

    #[test]
    fn army_read_is_not_inferred_from_status_text_or_lost_on_restore() {
        let mut inner = Inner::new(Settings::default(), String::new());
        inner.phase = Phase::Ready;
        inner.detail = "已读取手机卡组".into();
        assert!(!status_of(&inner).army_read_complete);
        inner.pending_army = Some(Default::default());
        record_restore_result(&mut inner, Ok(false), false);
        assert!(inner.detail.contains("自定义分辨率"));
        assert_eq!(
            serde_json::to_value(status_of(&inner)).unwrap()["armyReadComplete"],
            true
        );
        record_restore_result(&mut inner, Err("timeout".into()), true);
        assert!(status_of(&inner).army_read_complete);
        assert!(inner.task_error.contains(RESET_ERROR));
        inner.started(TaskKind::ApplyArmy);
        assert!(!status_of(&inner).army_read_complete);
        inner.pending_army = Some(Default::default());
        close_device(&mut inner);
        assert!(!status_of(&inner).army_read_complete);
    }

    #[test]
    fn clan_read_keeps_recognition_error_across_reset_retries_without_archiving_a_battle() {
        let mut inner = Inner::new(Settings::default(), String::new());
        inner.phase = Phase::Ready;
        inner.last_reco = 99;
        let error = finish_clan_games::<()>(&mut inner, Err("未找到竞赛".into())).unwrap_err();
        assert_eq!(error, "未找到竞赛");
        assert_eq!(inner.last_reco, 0);
        record_restore_result(&mut inner, Err("offline".into()), true);
        assert_eq!(inner.task_error, format!("{error}。{RESET_ERROR}offline"));
        record_restore_result(&mut inner, Err("rebind".into()), false);
        assert_eq!(inner.task_error, format!("{error}。{REBIND_ERROR}（rebind）"));
        record_restore_result(&mut inner, Ok(true), false);
        assert_eq!(inner.task_error, error);
        assert_eq!(finish_clan_games(&mut inner, Ok(42)).unwrap(), 42);
        assert!(inner.task_error.is_empty());
        assert_eq!(inner.phase, Phase::Ready);
        assert!(inner.task.is_none());
        assert!(inner.history.list().unwrap().is_empty());
    }

    #[test]
    fn archive_only_completed_farming_sessions_once_per_stop_or_exit() {
        let mut inner = Inner::new(Settings::default(), String::new());
        for kind in [TaskKind::ReadArmy, TaskKind::ApplyArmy] {
            inner.started(kind);
            finish_task(&mut inner);
        }
        assert!(inner.history.list().unwrap().is_empty());
        inner.started(TaskKind::Farming);
        stop_task(&mut inner).unwrap();
        close_device(&mut inner);
        assert_eq!(inner.history.list().unwrap().len(), 1);
        let mut exiting = Inner::new(Settings::default(), String::new());
        exiting.started(TaskKind::Farming);
        close_device(&mut exiting);
        close_device(&mut exiting);
        assert_eq!(exiting.history.list().unwrap().len(), 1);
    }

    #[test]
    fn background_finishes_and_bounds_events_without_an_ipc_poll() {
        let mut inner = Inner::new(Settings::default(), String::new());
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let runner = Runner::connect(&assets, maacoc_engine::DeviceTarget::Headless, None).unwrap();
        let emit = runner.bus().handle();
        for _ in 0..500 {
            emit("Node.Recognition.Failed", r#"{"name":"FindMatch"}"#);
        }
        emit("Node.Action.Succeeded", r#"{"name":"StorageFullStop"}"#);
        inner.runner = Some(runner);
        inner.started(TaskKind::Farming);
        let state = AppState::spawn(inner).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        // Read-only snapshots cannot run task finalization.
        while state.status().phase == Phase::Running && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        let status = state.status();
        assert_eq!(status.phase, Phase::Ready);
        assert!(status.detail.contains("全部满仓"));
        assert_eq!(status.task_kind, None);
        let metrics = serde_json::to_value(status.metrics).unwrap();
        assert_eq!(metrics["active"], false);
        assert_eq!(metrics["misses"], 500);
        let history = tauri::async_runtime::block_on(state.request(|inner| inner.history.list())).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(serde_json::to_value(&history[0]).unwrap(), metrics);
        let events = state.events();
        assert_eq!(events.len(), 400);
        assert_eq!(events.last().unwrap().node, "StorageFullStop");
        assert!(state.events().is_empty());
        state.shutdown();
        state.shutdown();
        assert!(tauri::async_runtime::block_on(state.request(|_| Ok(()))).is_err());
    }

    #[test]
    fn transient_loss_preserves_task_but_repeated_failures_disconnect() {
        let mut inner = Inner::new(Settings::default(), String::new());
        inner.started(TaskKind::Farming);
        connection_result(&mut inner, false);
        connection_result(&mut inner, false);
        assert_eq!(inner.connection_failures, 2);
        assert_eq!(inner.phase, Phase::Running);
        connection_result(&mut inner, true);
        assert_eq!(inner.connection_failures, 0);
        for _ in 0..3 {
            connection_result(&mut inner, false);
        }
        assert_eq!(inner.phase, Phase::Idle);
        assert!(inner.task.is_none());
        assert_eq!(inner.history.list().unwrap().len(), 1);
    }

    #[test]
    fn network_loss_preserves_the_same_farm_until_grace_expires() {
        let mut inner = Inner::new(Settings::default(), String::new());
        inner.started(TaskKind::Farming);
        let start = inner.started.unwrap();
        for seconds in [0, 2, 5, 24, 42, 62] {
            connection_result_at(&mut inner, false, true, start + Duration::from_secs(seconds));
        }
        assert_eq!(inner.phase, Phase::Running);
        assert_eq!(inner.started, Some(start));
        connection_result_at(&mut inner, true, true, start + Duration::from_secs(63));
        assert_eq!(inner.started, Some(start));
        assert_eq!(inner.connection_failures, 0);
        assert!(inner.offline_since.is_none());
        assert!(inner.history.list().unwrap().is_empty());
        for seconds in [90, 92, 94, 164] {
            connection_result_at(&mut inner, false, true, start + Duration::from_secs(seconds));
        }
        assert_eq!(inner.phase, Phase::Running);
        connection_result_at(&mut inner, false, true, start + Duration::from_secs(165));
        assert_eq!(inner.phase, Phase::Idle);
        assert!(inner.task.is_none());
        assert_eq!(inner.history.list().unwrap().len(), 1);
    }

    #[test]
    fn stopping_during_network_grace_never_restarts_or_rearchives_a_task() {
        let mut inner = Inner::new(
            Settings {
                auto_start: true,
                ..Default::default()
            },
            String::new(),
        );
        inner.started(TaskKind::Farming);
        let start = inner.started.unwrap();
        for seconds in [0, 2, 5] {
            connection_result_at(&mut inner, false, true, start + Duration::from_secs(seconds));
        }
        stop_task(&mut inner).unwrap();
        assert!(!network_farming(&inner));
        connection_result(&mut inner, true);
        assert!(inner.task.is_none());
        assert!(inner.started.is_none());
        assert_eq!(inner.history.list().unwrap().len(), 1);
    }

    #[test]
    fn unplugging_clears_device_state_and_stops_uptime() {
        let mut inner = Inner::new(Settings::default(), String::new());
        inner.phase = Phase::Running;
        inner.task_error.clear();
        inner.started = Some(Instant::now());
        inner.panel = "物理 1080×2400".into();
        inner.last_reco = 123;
        mark_device_disconnected(&mut inner);
        let status = status_of(&inner);
        assert_eq!(status.phase, Phase::Idle);
        assert_eq!(status.uptime_ms, 0);
        assert!(status.panel.is_empty());
        assert_eq!(inner.last_reco, 0);
        assert!(status.detail.contains("设备已断开"));
    }

    #[test]
    fn task_failure_keeps_connection_ready_and_preserves_the_army() {
        for name in ["ArmyFailed", "ArmyReadNotReady", "LootSkipLimit"] {
            let mut inner = Inner::new(Settings::default(), String::new());
            inner.phase = Phase::Running;
            inner.started = Some(Instant::now());
            inner.panel = "物理 1440×3200 · 当前 1080×1920".into();
            let plan = inner.settings.army.clone();
            inner.events.push_back(NodeEvent {
                at: 1.0,
                reco_id: 0,
                wall: 0.0,
                kind: "action",
                node: name.into(),
                focus: "请回到村庄后重试；未修改部队".into(),
                hit: true,
                box_rect: None,
                score: 0.0,
                candidates: 0,
                filtered: 0,
                error: false,
            });
            finish_task(&mut inner);
            let status = status_of(&inner);
            assert_eq!(status.phase, Phase::Ready);
            assert_eq!(status.task_error, "请回到村庄后重试；未修改部队");
            assert!(!status.panel.is_empty());
            assert_eq!(
                serde_json::to_value(&inner.settings.army).unwrap(),
                serde_json::to_value(plan).unwrap()
            );
            mark_device_disconnected(&mut inner);
            assert_eq!(status_of(&inner).phase, Phase::Idle);
            assert!(status_of(&inner).task_error.is_empty());
        }
    }

    #[test]
    fn clan_games_switch_is_frozen_only_while_farming() {
        for enabled in [false, true] {
            let mut inner = Inner::new(
                Settings {
                    auto_clan_games: enabled,
                    ..Default::default()
                },
                String::new(),
            );
            let mut next = inner.settings.clone();
            next.record_frames = true;
            inner.started(TaskKind::Farming);
            validate_task_settings(&inner, &next).unwrap();
            next.auto_clan_games = !enabled;
            assert!(validate_task_settings(&inner, &next).unwrap_err().contains("竞赛"));
            inner.ended();
            validate_task_settings(&inner, &next).unwrap();
        }
    }

    #[test]
    fn clan_games_status_is_empty_without_an_automatic_check() {
        let mut inner = Inner::new(Settings::default(), String::new());
        assert_eq!(
            serde_json::to_value(status_of(&inner)).unwrap().get("clanGamesStatus"),
            Some(&serde_json::Value::Null)
        );
        inner.settings.auto_clan_games = true;
        finish_clan_games(&mut inner, Ok(())).unwrap();
        assert!(status_of(&inner).clan_games_status.is_none());
    }

    #[test]
    fn settings_defaults_are_conservative() {
        let settings = Settings::default();
        assert_eq!(settings.entry, "Main");
        assert_eq!(settings.strategy, Strategy::SpellsFirst);
        assert_eq!(settings.theme_mode, "system", "外观默认跟随系统，不预设深浅");
        assert!(!settings.auto_start, "打开界面不应自动开始战斗");
        assert!(!settings.auto_clan_games);
        assert!(!settings.overlay_hits);
        assert!(!settings.record_frames);
    }

    #[test]
    fn settings_round_trip_through_json() {
        let settings = Settings {
            auto_start: true,
            auto_clan_games: true,
            theme_mode: "dark".into(),
            strategy: Strategy::UnitsFirst,
            ..Default::default()
        };
        let text = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert!(back.auto_start);
        assert!(back.auto_clan_games);
        assert_eq!(back.entry, "Main");
        assert_eq!(back.theme_mode, "dark");
        assert_eq!(back.strategy, Strategy::UnitsFirst);
    }

    #[test]
    fn saved_device_label_loads_as_the_adb_address() {
        let settings: Settings = serde_json::from_str(
            r#"{"preferredDevice":"Xiaomi 13 Ultra · 192.0.2.6:5555","entry":"Main","autoStart":false}"#,
        )
        .unwrap();
        assert_eq!(settings.preferred_device.as_deref(), Some("192.0.2.6:5555"));
        let saved = serde_json::to_value(&settings).unwrap();
        assert_eq!(saved["preferredDevice"], "192.0.2.6:5555");
        assert!(!settings.auto_start);
    }

    #[test]
    fn device_addresses_and_no_preference_survive_settings_reload() {
        for address in [None, Some("192.0.2.6:5555"), Some("test-usb-serial")] {
            let settings = Settings {
                preferred_device: address.map(str::to_owned),
                ..Default::default()
            };
            let reloaded: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
            assert_eq!(reloaded.preferred_device.as_deref(), address);
        }
    }

    #[test]
    fn older_settings_files_still_load_with_defaults() {
        let back: Settings = serde_json::from_str(r#"{"entry":"Main"}"#).unwrap();
        assert_eq!(back.theme_mode, "system");
        assert!(!back.auto_clan_games);
        assert!(!back.show_misses);
        assert!(back.saved_plans.is_empty());
        assert_eq!(back.strategy, Strategy::SpellsFirst);
    }

    #[test]
    fn loot_settings_are_backward_compatible_and_persist_thresholds() {
        let old: Settings = serde_json::from_str("{\"entry\":\"Main\"}").unwrap();
        assert!(!old.loot_filter.enabled);
        assert_eq!(old.loot_filter.min_gold_elixir, 1_000_000);
        let configured: Settings = serde_json::from_str(r#"{"lootFilter":{"enabled":true,"minGold":600000,"minElixir":700000,"minDark":9000,"minGoldElixir":0,"matchAny":false,"maxSkips":20}}"#).unwrap();
        let back: Settings = serde_json::from_value(serde_json::to_value(configured).unwrap()).unwrap();
        assert!(back.loot_filter.enabled);
        assert_eq!(back.loot_filter.min_gold, 600000);
        assert_eq!(back.loot_filter.min_elixir, 700000);
        assert_eq!(back.loot_filter.min_dark, 9000);
        assert!(!back.loot_filter.match_any);
        assert_eq!(back.loot_filter.max_skips, 20);
    }

    /// The frontend's `Settings` interface must carry exactly these keys. A
    /// field that only exists on one side is silently dropped by serde, which
    /// is how the theme setting stopped working.
    #[test]
    fn settings_wire_format_is_the_contract() {
        let value = serde_json::to_value(Settings::default()).unwrap();
        let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "army",
                "autoClanGames",
                "autoStart",
                "entry",
                "frameIntervalMs",
                "lootFilter",
                "overlayHits",
                "preferredDevice",
                "recordFrames",
                "savedPlans",
                "showMisses",
                "stopWhenFull",
                "strategy",
                "tactics",
                "themeMode"
            ]
        );
    }
}

#[test]
fn manual_reset_preserves_other_task_errors() {
    for (previous, expected) in [
        ("恢复默认分辨率失败: timeout", ""),
        ("超时。恢复默认分辨率失败: timeout", "超时"),
        (
            "超时。已核实分辨率，控制通道重连失败，请重新连接设备（timeout）",
            "超时",
        ),
        ("读取失败", "读取失败"),
    ] {
        let mut error = previous.to_owned();
        clear_reset_error(&mut error);
        assert_eq!(error, expected);
    }
}
