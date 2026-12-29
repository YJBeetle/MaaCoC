//! Owning the controller/resource/tasker triple for one session.

use crate::events::{EventBus, NodeEvent};
use crate::Result;
use maa_framework::{
    common::MaaStatus,
    controller::{AdbControllerBuilder, Controller},
    resource::Resource,
    tasker::Tasker,
    toolkit::AdbDevice,
};
use std::{
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

pub enum DeviceTarget {
    /// A real phone/emulator over ADB.
    Adb,
    /// Nothing to talk to: enough for node trials, which take the image directly.
    Headless,
}

pub struct Runner {
    // Fields drop in declaration order. The tasker holds borrowed handles to
    // both resource and controller, so destroy its worker before those handles.
    tasker: Tasker,
    resource: Resource,
    controller: Option<Controller>,
    sink_id: i64,
    history_sink: Option<i64>,
    bus: EventBus,
    pub label: String,
    army_read: crate::army::ReadResult,
    clan: crate::clan_auto::Automation,
    storage_capacity: crate::storage::CapacityCache,
    loot_reading: crate::loot::LootReading,
    placement: crate::adaptive::Latest,
    adb: Option<AdbConnection>,
    task_screen: bool,
    screen_geometry_stale: bool,
}

struct AdbConnection {
    device: AdbDevice,
    agent: PathBuf,
}

/// Owned transport details let the desktop probe the selected device without
/// locking the tasker or creating a second controller.
#[derive(Clone, Debug)]
pub struct DeviceProbe {
    adb_path: PathBuf,
    address: String,
}

impl DeviceProbe {
    // A stopped tasker may reject shell jobs. Only use the original ADB
    // transport, with a single deadline for the reset and its verification.
    // false means another owner chose a different override. Retire the reset
    // request without touching that size, even if a later change returns to 1080.
    fn restore_size(&self) -> Result<bool> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let query = || -> Result<ScreenSize> {
            let out = adb_output(&self.adb_path, &["-s", &self.address, "shell", "wm", "size"], deadline)
                .ok_or("ADB 查询分辨率失败")?;
            ScreenSize::parse(&String::from_utf8_lossy(&out))
        };
        let mut error = String::new();
        for _ in 0..2 {
            match query() {
                Ok(size) if size.override_size.is_none() => return Ok(true),
                Ok(size) if size.current() != crate::DEVICE_MATCH_SIZE => return Ok(false),
                Ok(_) => {
                    let reset = adb_output(
                        &self.adb_path,
                        &["-s", &self.address, "shell", "wm", "size", "reset"],
                        deadline,
                    );
                    match query() {
                        Ok(size) if size.override_size.is_none() => return Ok(true),
                        Ok(size) if size.current() != crate::DEVICE_MATCH_SIZE => return Ok(false),
                        Ok(size) => {
                            error = format!(
                                "ADB 重置{}，读回仍为 {}",
                                if reset.is_some() { "未生效" } else { "失败" },
                                size.current()
                            )
                        }
                        Err(err) => error = format!("ADB 重置后读回失败: {err}"),
                    }
                }
                Err(err) => error = err.to_string(),
            }
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(150));
        }
        Err(error.into())
    }

    pub fn online(&self, timeout: Duration) -> bool {
        adb_online(&self.adb_path, &self.address, timeout)
    }

    pub fn is_network(&self) -> bool {
        self.address
            .parse::<std::net::SocketAddr>()
            .is_ok_and(|endpoint| endpoint.port() != 0)
    }

    /// One bounded attempt, only for this connection's literal IP and port.
    /// Some adb versions exit successfully even if connect prints an error.
    pub fn reconnect(&self, timeout: Duration) -> bool {
        if !self.is_network() {
            return false;
        }
        let deadline = Instant::now() + timeout;
        adb_output(&self.adb_path, &["connect", &self.address], deadline).is_some()
            && self.online(deadline.saturating_duration_since(Instant::now()))
    }
}

fn select_device(mut devices: Vec<AdbDevice>, preferred: Option<&str>, allow_name: bool) -> Result<AdbDevice> {
    if devices.is_empty() {
        return Err(crate::no_device_hint().into());
    }
    let Some(needle) = preferred else {
        if devices.len() != 1 {
            return Err("检测到多个设备，请指定设备地址".into());
        }
        return Ok(devices.remove(0));
    };
    if needle.trim().is_empty() {
        return Err("设备地址不能为空".into());
    }
    if let Some(index) = devices.iter().position(|d| d.address == needle) {
        return Ok(devices.swap_remove(index));
    }
    if allow_name {
        let mut by_name = devices.into_iter().filter(|d| d.name == needle);
        if let Some(device) = by_name.next() {
            if by_name.next().is_some() {
                return Err(format!("多个设备同名 {needle}，请指定设备地址").into());
            }
            return Ok(device);
        }
    }
    Err(format!("未找到设备 {needle}").into())
}

// MaaFramework 5.14 calls command.KillServer before reconnecting a lost
// screenshot stream. The daemon is shared by every ADB client. Probe only
// this transport and leave the SDK's subsequent Connect / Monitor intact.
fn controller_config(discovered: &serde_json::Value) -> Result<String> {
    let mut config = discovered.clone();
    if !(config.is_null() || config.is_object()) {
        return Err("ADB 设备配置必须是对象".into());
    }
    let commands = &mut config["command"];
    if !(commands.is_null() || commands.is_object()) {
        return Err("ADB 命令配置必须是对象".into());
    }
    commands["KillServer"] = serde_json::json!(["{ADB}", "-s", "{ADB_SERIAL}", "get-state"]);
    Ok(serde_json::to_string(&config)?)
}

impl AdbConnection {
    fn connect(&self) -> Result<Controller> {
        // Setting and resetting wm size both require a fresh MaaTouch binding.
        // On network phones, avoid transferring several full frames to compare
        // codecs on each binding. USB and local emulators keep the SDK default.
        if let Some(method) = network_capture(&self.device) {
            if let Ok(controller) = self.connect_with(method) {
                return Ok(controller);
            }
        }
        self.connect_with(maa_framework::sys::MaaAdbScreencapMethod_Default as _)
    }

    fn connect_with(&self, screencap: u64) -> Result<Controller> {
        let device = &self.device;
        let config = controller_config(&device.config)?;
        let controller = AdbControllerBuilder::new(device.adb_path.to_str().ok_or("adb 路径无效")?, &device.address)
            .screencap_methods(screencap)
            // LongPress silently degrades to Click with AdbShell.
            .input_methods(maa_framework::sys::MaaAdbInputMethod_Maatouch as _)
            .config(&config)
            .agent_path(self.agent.to_str().ok_or("MaaTouch 路径无效")?)
            .build()?;
        check(controller.wait(controller.post_connection()?), "连接设备")?;
        if !controller.connected() {
            return Err(format!("{} 未能建立连接", device.address).into());
        }
        Ok(controller)
    }
}

fn network_capture(device: &AdbDevice) -> Option<u64> {
    let endpoint = device.address.parse::<std::net::SocketAddr>().ok()?;
    let method = u64::from(maa_framework::sys::MaaAdbScreencapMethod_EncodeToFileAndPull);
    (endpoint.port() != 0 && !endpoint.ip().is_loopback() && device.screencap_methods & method != 0).then_some(method)
}

pub struct ScreenSize {
    pub physical: String,
    pub override_size: Option<String>,
}

impl ScreenSize {
    fn parse(output: &str) -> Result<Self> {
        let read = |key| {
            output.lines().find_map(|line| {
                let value = line.strip_prefix(key)?.trim();
                let (width, height) = value.split_once('x')?;
                (width.parse::<u32>().ok()? > 0 && height.parse::<u32>().ok()? > 0).then(|| value.to_owned())
            })
        };
        let physical = read("Physical size:").ok_or("无法读取设备物理分辨率")?;
        let override_size = read("Override size:");
        if override_size.is_none() && output.lines().any(|line| line.starts_with("Override size:")) {
            return Err("无法读取设备覆盖分辨率".into());
        }
        Ok(Self {
            physical,
            override_size,
        })
    }

    pub fn current(&self) -> &str {
        self.override_size.as_deref().unwrap_or(&self.physical)
    }
}

fn check(status: MaaStatus, what: &str) -> Result<()> {
    if status == MaaStatus::SUCCEEDED {
        Ok(())
    } else {
        Err(format!("{what} 失败: {status:?}").into())
    }
}

fn adb_online(path: &Path, address: &str, timeout: Duration) -> bool {
    adb_output(path, &["-s", address, "get-state"], Instant::now() + timeout)
        .is_some_and(|stdout| String::from_utf8_lossy(&stdout).trim() == "device")
}

fn adb_output(path: &Path, args: &[&str], deadline: Instant) -> Option<Vec<u8>> {
    use std::process::{Command, Stdio};
    if Instant::now() >= deadline {
        return None;
    }
    let mut child = Command::new(path)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Some(child.wait_with_output().ok()?.stdout),
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Resolve both installed resources and a source checkout independently of cwd.
fn agent_dir(assets: &Path) -> Result<std::path::PathBuf> {
    let assets = assets.canonicalize()?;
    let root = assets.parent().ok_or("资源目录没有父目录")?;
    let mut candidates = vec![root.join("MaaAgentBinary"), root.join("vendor/share/MaaAgentBinary")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("MaaAgentBinary"));
        }
    }
    candidates
        .into_iter()
        .find(|dir| dir.join("maatouch/universal/maatouch").is_file())
        .ok_or_else(|| {
            "找不到 MaaAgentBinary/maatouch/universal/maatouch，请重新运行 scripts/fetch-sdk.sh 或检查安装包".into()
        })
}

impl Drop for Runner {
    /// MAA's worker thread calls the context sink we registered while it is
    /// recognising. Freeing the tasker (and with it the boxed callback) mid-call
    /// is a use-after-free — it showed up as a SIGSEGV inside
    /// `EventDispatcher::notify` when a reconnect replaced a running Runner.
    /// So: ask it to stop, wait for the worker to finish, unregister the sink.
    fn drop(&mut self) {
        if self.tasker.running() {
            let _ = self.tasker.post_stop();
        }
        if self.await_idle(Duration::from_secs(15)) {
            if self.task_screen && self.device_online() {
                if let Err(err) = self.reset_task_screen() {
                    eprintln!("恢复默认分辨率失败: {err}");
                }
            }
            if self.sink_id > 0 {
                self.tasker.remove_context_sink(self.sink_id);
            }
            if let Some(sink) = self.history_sink {
                self.tasker.remove_context_sink(sink);
            }
        } else {
            // TaskerInner frees its callback boxes before destroying the native
            // tasker. Detach the context dispatcher even on a timed-out stop.
            self.tasker.clear_context_sinks();
        }
    }
}

impl Runner {
    /// Desktop preferences are addresses. A stale address must never match a
    /// different phone's name, even if only one phone is currently online.
    pub fn connect_address(assets: &Path, preferred: Option<&str>) -> Result<Self> {
        Self::connect_target(assets, DeviceTarget::Adb, preferred, false)
    }

    pub fn connect(assets: &Path, target: DeviceTarget, preferred: Option<&str>) -> Result<Self> {
        Self::connect_target(assets, target, preferred, true)
    }

    fn connect_target(assets: &Path, target: DeviceTarget, preferred: Option<&str>, allow_name: bool) -> Result<Self> {
        let (adb, label) = match target {
            DeviceTarget::Headless => (None, "无设备（仅试跑）".into()),
            DeviceTarget::Adb => {
                let device = select_device(crate::discover_adb_devices()?, preferred, allow_name)?;
                let name = crate::device_model(&device).unwrap_or_else(|| device.name.clone());
                let label = format!("{name} · {}", device.address);
                (
                    Some(AdbConnection {
                        device,
                        agent: agent_dir(assets)?,
                    }),
                    label,
                )
            }
        };
        let controller = adb.as_ref().map(AdbConnection::connect).transpose()?;
        let resource = Resource::new()?;
        let storage_capacity = crate::storage::register(&resource)?;
        let loot_reading = crate::loot::register(&resource, storage_capacity.clone())?;
        let placement = crate::adaptive::register(&resource)?;
        crate::army::register(&resource)?;
        check(
            resource.post_bundle(assets.to_str().ok_or("资源路径无效")?)?.wait(),
            "加载资源",
        )?;
        if !resource.loaded() {
            return Err("资源未就绪".into());
        }
        let mut runner = Self::assemble(controller, resource, label, storage_capacity, loot_reading, placement);
        runner.adb = adb;
        Ok(runner)
    }

    fn assemble(
        controller: Option<Controller>,
        resource: Resource,
        label: String,
        storage_capacity: crate::storage::CapacityCache,
        loot_reading: crate::loot::LootReading,
        placement: crate::adaptive::Latest,
    ) -> Self {
        let army_read = crate::army::register_reader(&resource).expect("注册军队读取识别");
        let clan = crate::clan_auto::Automation::register(&resource).expect("注册部落竞赛识别");
        let tasker = Tasker::new().expect("创建 Tasker 失败");
        let _ = tasker.bind_resource(&resource);
        if let Some(ctrl) = &controller {
            let _ = tasker.bind_controller(ctrl);
        }
        let bus = EventBus::new();
        // Context sinks carry the per-node recognition/action notifications.
        let sink_id = tasker.add_context_sink(bus.handle()).unwrap_or(0);
        Self {
            controller,
            resource,
            sink_id,
            history_sink: None,
            tasker,
            bus,
            label,
            army_read,
            clan,
            loot_reading,
            placement,
            storage_capacity,
            adb: None,
            task_screen: false,
            screen_geometry_stale: false,
        }
    }

    pub fn inited(&self) -> bool {
        self.tasker.inited()
    }

    pub fn latest_loot(&self) -> Option<crate::loot::OpponentLoot> {
        self.loot_reading.lock().unwrap().clone()
    }

    pub fn latest_placement(&self) -> Option<crate::adaptive::Placement> {
        self.placement.lock().ok()?.clone()
    }

    pub fn storage_readings(&self) -> [Option<crate::storage::ResourceReading>; 3] {
        self.storage_capacity.readings()
    }

    pub fn resource(&self) -> &Resource {
        &self.resource
    }

    pub fn tasker(&self) -> &Tasker {
        &self.tasker
    }

    /// The image limit only bounds pixels. MaaFramework also retains every
    /// recognition, action and node detail for the lifetime of a resident task.
    pub fn enable_farming_history_pruning(&mut self) -> Result<()> {
        self.retain_farming_history_for(Duration::from_secs(60))
    }

    fn retain_farming_history_for(&mut self, interval: Duration) -> Result<()> {
        if self.history_sink.is_some() {
            return Ok(());
        }
        let tasker = self.tasker.raw() as usize;
        let last_prune = std::sync::Mutex::new(Instant::now());
        let sink = self.tasker.add_context_sink(move |msg, details| {
            if msg != "Node.Action.Succeeded" {
                return;
            }
            let mut last = last_prune.lock().unwrap();
            if last.elapsed() < interval {
                return;
            }
            let Ok(event) = serde_json::from_str::<serde_json::Value>(details) else {
                return;
            };
            // These nodes begin a fresh scan or round. Never clear at arbitrary
            // times: e.g. StorageContinue targets the earlier AttackStart hit.
            if matches!(
                event["name"].as_str(),
                Some("AttackLoop" | "FindNext" | "WaitingEndLoop" | "TryReturnHome")
            ) {
                // The synchronous callback is owned by this tasker and runs on
                // its worker before the next pipeline action begins.
                unsafe { maa_framework::sys::MaaTaskerClearCache(tasker as *mut _) };
                *last = Instant::now();
            }
        })?;
        self.history_sink = Some(sink);
        Ok(())
    }

    pub fn bus(&self) -> &EventBus {
        &self.bus
    }

    pub fn start(&mut self, entry: &str) -> Result<()> {
        self.start_with_strategy(entry, crate::Strategy::default())
    }

    pub fn start_read_army(&mut self, cards: &[crate::army::ArmyCard]) -> Result<()> {
        self.ensure_idle()?;
        self.post_automation("ArmyApply", &crate::army::read_pipeline(cards))
    }

    pub fn take_read_army(&self) -> Option<crate::army::ArmyPlan> {
        self.army_read.lock().ok()?.take()?.ok()
    }

    pub fn start_army(&mut self, plan: &crate::army::ArmyPlan, cards: &[crate::army::ArmyCard]) -> Result<()> {
        self.ensure_idle()?;
        self.post_automation("ArmyApply", &crate::army::pipeline(plan, cards)?)
    }

    pub fn verify_army(&mut self, plan: &crate::army::ArmyPlan, cards: &[crate::army::ArmyCard]) -> Result<()> {
        self.ensure_idle()?;
        self.post_automation("ArmyApply", &crate::army::verification_pipeline(plan, cards)?)
    }

    /// One synchronous capture, with the same screen ownership as a pipeline.
    /// The caller reports restoration separately on both success and failure.
    pub fn read_clan_games(&mut self, include_icons: bool) -> Result<crate::clan_games::Report> {
        self.ensure_idle()?;
        self.prepare_task_screen()?;
        let png = self.screencap_png()?;
        crate::clan_games::read(&png, include_icons)
    }

    /// Applies only to the next farming task, never to the read-only command.
    pub fn set_auto_clan_games(&mut self, enabled: bool) {
        self.clan.enabled = enabled;
    }

    pub fn clan_games_status(&self) -> Option<crate::clan_auto::Status> {
        self.clan.status()
    }

    pub fn start_with_strategy(&mut self, entry: &str, strategy: crate::Strategy) -> Result<()> {
        self.start_farming(entry, strategy, true)
    }

    pub fn start_farming(&mut self, entry: &str, strategy: crate::Strategy, stop_when_full: bool) -> Result<()> {
        self.start_farming_with_loot(entry, strategy, stop_when_full, &crate::loot::LootFilter::default())
    }

    pub fn start_farming_with_loot(
        &mut self,
        entry: &str,
        strategy: crate::Strategy,
        stop_when_full: bool,
        loot: &crate::loot::LootFilter,
    ) -> Result<()> {
        self.start_farming_with_tactics(
            entry,
            strategy,
            stop_when_full,
            loot,
            &crate::tactics::Tactics::default(),
        )
    }

    pub fn start_farming_with_tactics(
        &mut self,
        entry: &str,
        strategy: crate::Strategy,
        stop_when_full: bool,
        loot: &crate::loot::LootFilter,
        tactics: &crate::tactics::Tactics,
    ) -> Result<()> {
        self.ensure_idle()?;
        loot.validate()?;
        let mut pipeline = strategy.farming_pipeline(stop_when_full, loot, tactics)?;
        self.clan.prepare(&self.resource, &mut pipeline, stop_when_full)?;
        self.storage_capacity.reset();
        *self.loot_reading.lock().unwrap() = None;
        *self.placement.lock().unwrap() = None;
        // The Rust runner owns display preparation even for custom entries.
        pipeline["SetScreen"] = serde_json::json!({ "action": "DoNothing" });
        self.post_automation(entry, &pipeline)
    }

    fn ensure_idle(&self) -> Result<()> {
        if !self.inited() {
            return Err("Tasker 未初始化（资源或控制器未绑定）".into());
        }
        if self.running() {
            return Err("请先停止正在运行的流程".into());
        }
        Ok(())
    }

    // Called only after validating the requested operation. Do not change the
    // screen for discovery, idle previews, offline trials or invalid plans.
    fn prepare_task_screen(&mut self) -> Result<()> {
        if self.adb.is_some() {
            self.task_screen = true;
            if let Err(err) = self.set_screen_size(false) {
                return Err(self.task_start_error(err));
            }
        }
        Ok(())
    }

    fn post_automation(&mut self, entry: &str, pipeline: &serde_json::Value) -> Result<()> {
        if entry == "ArmyApply" {
            *self.army_read.lock().map_err(|_| "读取状态不可用")? = None;
        }
        self.prepare_task_screen()?;
        self.bus.restart();
        // Never wait on the returned job: the battle loop is a resident task.
        let posted = self
            .tasker
            .post_task(entry, &pipeline.to_string())
            .map_err(|err| err.into())
            .and_then(|job| {
                if job.id <= 0 {
                    Err(format!("无法启动流水线入口 {entry}").into())
                } else {
                    Ok(())
                }
            });
        if let Err(err) = posted {
            return Err(self.task_start_error(err));
        }
        Ok(())
    }

    fn task_start_error(&mut self, err: crate::Error) -> crate::Error {
        match self.restore_task_screen() {
            Ok(_) => err,
            Err(restore) if !self.task_screen => {
                format!("{err}。已核实分辨率，控制通道重连失败，请重新连接设备（{restore}）").into()
            }
            Err(restore) => format!("{err}。恢复默认分辨率失败: {restore}").into(),
        }
    }

    pub fn stop(&self, timeout: Duration) {
        if !self.tasker.running() {
            return;
        }
        let _ = self.tasker.post_stop();
        let deadline = Instant::now() + timeout;
        while self.tasker.running() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn running(&self) -> bool {
        self.tasker.running()
    }

    /// Stop the resident task and wait for its worker thread to actually leave.
    /// Returns false if the task is still running after the grace period.
    pub fn await_idle(&self, grace: Duration) -> bool {
        let deadline = Instant::now() + grace;
        while self.tasker.running() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        !self.tasker.running()
    }

    /// The exact frame a recognition ran on. Free in debug mode, and unlike a
    /// second screencap it cannot drift from what was actually matched.
    pub fn recognition_png(&self, reco_id: i64) -> Option<Vec<u8>> {
        let detail = self.tasker.get_recognition_detail(reco_id).ok().flatten()?;
        detail.raw_image
    }

    /// maa-framework 1.25 passes this option as an `i32`; the framework reads a
    /// `bool` and rejects the size mismatch, so set it with the right width.
    /// Upstream issue candidate — remove once the binding is fixed.
    pub fn set_debug_mode(&self, on: bool) -> Result<()> {
        let value: bool = on;
        let ok = unsafe {
            maa_framework::sys::MaaGlobalSetOption(
                maa_framework::sys::MaaGlobalOptionEnum_MaaGlobalOption_DebugMode as i32,
                &value as *const bool as *mut std::ffi::c_void,
                std::mem::size_of::<bool>() as u64,
            )
        };
        if ok == 0 {
            return Err("设置调试模式失败".into());
        }
        Ok(())
    }

    /// Keep only a handful of recognition frames around: the default cache is
    /// 4096 images, which is how the process ends up holding gigabytes.
    pub fn set_reco_cache_limit(limit: usize) -> Result<()> {
        Tasker::set_reco_image_cache_limit(limit).map_err(|e| e.to_string().into())
    }

    /// Query the current ADB transport rather than the controller's cached
    /// connection flag. This does not send input or a shell command to the phone.
    pub fn device_online(&self) -> bool {
        self.adb
            .as_ref()
            .is_some_and(|adb| adb_online(&adb.device.adb_path, &adb.device.address, Duration::from_secs(2)))
    }

    pub fn device_address(&self) -> Option<&str> {
        self.adb.as_ref().map(|adb| adb.device.address.as_str())
    }

    pub fn device_probe(&self) -> Option<DeviceProbe> {
        self.adb.as_ref().map(|adb| DeviceProbe {
            adb_path: adb.device.adb_path.clone(),
            address: adb.device.address.clone(),
        })
    }

    pub fn screen_size(&self) -> Result<ScreenSize> {
        ScreenSize::parse(&self.shell("wm size")?)
    }

    fn check_screen_geometry(&self) -> Result<()> {
        if self.screen_geometry_stale {
            return Err("分辨率已变更，请重新连接手机后重试".into());
        }
        Ok(())
    }

    fn change_screen_size(&mut self, reset: bool) -> Result<()> {
        if self.running() {
            return Err("任务进行中，请先停止再改分辨率".into());
        }
        let size = self.screen_size()?;
        if reset && size.override_size.is_none() || !reset && size.current() == crate::DEVICE_MATCH_SIZE {
            return Ok(());
        }
        let command = if reset {
            "wm size reset".to_owned()
        } else {
            format!("wm size {}", crate::DEVICE_MATCH_SIZE)
        };
        self.screen_geometry_stale = true;
        self.shell(&command)?;
        let size = self.screen_size()?;
        if reset && size.override_size.is_some() || !reset && size.current() != crate::DEVICE_MATCH_SIZE {
            return Err(format!("设备当前分辨率为 {}，未应用分辨率命令", size.current()).into());
        }
        Ok(())
    }

    fn refresh_screen_geometry(&mut self) -> Result<()> {
        if self.screen_geometry_stale {
            // MaaTouch caches geometry on connection. Keep the tasker, loaded
            // resources and readings, and bind a fresh controller while idle.
            let controller = self.adb.as_ref().ok_or("当前设备不是 ADB 设备")?.connect()?;
            self.tasker.bind_controller(&controller)?;
            self.controller = Some(controller);
            self.screen_geometry_stale = false;
        }
        Ok(())
    }

    pub fn set_screen_size(&mut self, reset: bool) -> Result<()> {
        self.change_screen_size(reset)?;
        if reset {
            self.task_screen = false;
        }
        self.refresh_screen_geometry()
    }

    pub fn needs_task_screen_reset(&self) -> bool {
        self.task_screen
    }

    /// Hand a pending reset to a newly connected runner for exactly the same
    /// device. The reset itself rechecks ownership of the 1080×1920 override.
    pub fn resume_task_screen_reset(&mut self, address: &str) -> bool {
        if self.running() || self.device_address() != Some(address) {
            return false;
        }
        self.task_screen = true;
        true
    }

    fn reset_task_screen(&mut self) -> Result<bool> {
        if self.running() {
            return Err("任务仍在进行，暂不能恢复分辨率".into());
        }
        let restored = if let Some(probe) = self.device_probe() {
            self.screen_geometry_stale = true;
            probe.restore_size()?
        } else {
            self.change_screen_size(true)?;
            true
        };
        self.task_screen = false;
        Ok(restored)
    }

    /// Restore stock geometry after a device task has finished, and keep
    /// the connection ready for preview and the next task. Returns false if no
    /// reset was pending or a different override has superseded our own.
    pub fn restore_task_screen(&mut self) -> Result<bool> {
        if !self.task_screen {
            return Ok(false);
        }
        let restored = self.reset_task_screen()?;
        self.refresh_screen_geometry()?;
        Ok(restored)
    }

    pub fn poll(&self) -> Vec<NodeEvent> {
        let mut events = self.bus.drain();
        if let Some(event) = events
            .iter_mut()
            .find(|e| e.hit && e.kind == "action" && e.node == "ArmyFailed")
        {
            if let Some(Err(reason)) = self.army_read.lock().ok().and_then(|mut result| result.take()) {
                event.focus = format!("{reason}，未修改部队");
            }
        }
        if let Some(event) = events.iter().rev().find(|e| {
            e.hit
                && !e.error
                && e.kind == "action"
                && matches!(
                    e.node.as_str(),
                    "ReturnHome" | "AttackStart" | "ConnectionLostRetry" | "SmartConfirm" | "SmartFallback"
                )
        }) {
            if !matches!(event.node.as_str(), "SmartConfirm" | "SmartFallback") {
                *self.placement.lock().unwrap() = None;
            }
        }
        events
    }

    /// Events lost because nobody polled fast enough.
    pub fn dropped_events(&self) -> usize {
        self.bus.dropped()
    }

    /// Notifications that are not per-node events and are not surfaced.
    pub fn ignored_events(&self) -> usize {
        self.bus.ignored()
    }

    /// Idle preview only. A 20:9 phone legitimately
    /// reports 1600x720, so this must not be an equality test against the 16:9
    /// size the assets were cropped on — only portrait means the game is not on
    /// screen at all (launcher, a crashed app) and nothing can match.
    pub fn is_landscape(&self, width: u32, height: u32) -> bool {
        width > height
    }

    pub fn screencap_png(&self) -> Result<Vec<u8>> {
        self.check_screen_geometry()?;
        let controller = self.controller.as_ref().ok_or("当前无设备，无法截图")?;
        let id = controller.post_screencap()?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let status = controller.status(id);
            if status == MaaStatus::SUCCEEDED {
                break;
            }
            if status == MaaStatus::FAILED {
                return Err("截图失败".into());
            }
            if Instant::now() >= deadline {
                return Err("截图超时，请检查设备连接".into());
            }
            thread::sleep(Duration::from_millis(20));
        }
        self.cached_screencap_png()
    }

    pub fn cached_battle_cards(&self, catalog: &crate::battle_cards::Catalog) -> Vec<crate::battle_cards::Match> {
        self.controller
            .as_ref()
            .and_then(|c| c.cached_image().ok())
            .map(|image| catalog.recognize(&image))
            .unwrap_or_default()
    }

    /// Read the controller's latest scaled frame without queueing a capture.
    pub fn cached_screencap_png(&self) -> Result<Vec<u8>> {
        self.check_screen_geometry()?;
        let controller = self.controller.as_ref().ok_or("当前无设备，无法截图")?;
        let image = controller.cached_image()?;
        image.to_vec().ok_or_else(|| "截图缓冲区为空".into())
    }

    /// Run a shell command through the framework's own adb channel and return
    /// whatever it printed. Going through MAA rather than spawning a second adb
    /// client keeps one connection and one set of sockets on the device.
    pub fn shell(&self, cmd: &str) -> Result<String> {
        let controller = self.controller.as_ref().ok_or("当前无设备，无法执行命令")?;
        check(controller.wait(controller.post_shell(cmd, 10_000)?), "执行命令")?;
        Ok(controller.shell_output()?)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::adb_online;
    use super::{agent_dir, select_device, AdbDevice, Controller, DeviceTarget, MaaStatus, Runner, ScreenSize};
    use maa_framework::custom_controller::CustomControllerCallback;
    #[cfg(unix)]
    use std::time::Instant;
    use std::{path::Path, time::Duration};

    struct TestPreview;

    fn device(address: &str, name: &str) -> AdbDevice {
        AdbDevice {
            name: name.into(),
            adb_path: "mock-adb".into(),
            address: address.into(),
            screencap_methods: 0,
            input_methods: 0,
            config: serde_json::json!({}),
        }
    }

    #[test]
    fn only_supported_network_phones_skip_the_capture_benchmark() {
        let method = u64::from(maa_framework::sys::MaaAdbScreencapMethod_EncodeToFileAndPull);
        let mut phone = device("192.0.2.1:5555", "phone");
        assert_eq!(super::network_capture(&phone), None);
        phone.screencap_methods = method | 2;
        assert_eq!(super::network_capture(&phone), Some(method));
        for address in ["serial", "127.0.0.1:5555", "[::1]:5555", "192.0.2.1:0"] {
            phone.address = address.into();
            assert_eq!(super::network_capture(&phone), None);
        }
    }

    #[test]
    fn capture_recovery_probes_only_the_selected_transport() {
        use serde_json::{json, Value};
        for discovered in [
            Value::Null,
            json!({}),
            json!({"command": null}),
            json!({"display": 2, "command": {"KillServer": ["{ADB}", "kill-server"], "Connect": ["custom"]}}),
        ] {
            let config: Value = serde_json::from_str(&super::controller_config(&discovered).unwrap()).unwrap();
            assert_eq!(
                config["command"]["KillServer"],
                json!(["{ADB}", "-s", "{ADB_SERIAL}", "get-state"])
            );
            assert_eq!(config["command"]["Connect"], discovered["command"]["Connect"]);
            assert_eq!(config["display"], discovered["display"]);
        }
        for invalid in [json!("bad"), json!({"command": []})] {
            assert!(super::controller_config(&invalid).is_err());
        }
    }

    #[test]
    fn desktop_never_substitutes_another_address() {
        let other = device("192.0.2.100:5555", "192.0.2.10:5555");
        let expected = device("192.0.2.10:5555", "phone");
        for invalid in ["192.0.2.10", "192.0.2.10:5555", "", " "] {
            assert!(select_device(vec![other.clone()], Some(invalid), false).is_err());
        }
        assert!(select_device(vec![other.clone(), expected.clone()], None, false).is_err());
        assert_eq!(
            select_device(vec![expected.clone()], None, false).unwrap().address,
            expected.address
        );
        assert_eq!(
            select_device(vec![other, expected.clone()], Some(&expected.address), false)
                .unwrap()
                .address,
            expected.address
        );
    }

    #[test]
    fn cli_accepts_unique_exact_names_but_prefers_serials() {
        let devices = vec![device("abc2", "abc"), device("abc", "phone")];
        assert_eq!(
            select_device(devices.clone(), Some("abc"), true).unwrap().address,
            "abc"
        );
        assert_eq!(
            select_device(devices.clone(), Some("phone"), true).unwrap().address,
            "abc"
        );
        assert!(select_device(devices.clone(), Some("phon"), true).is_err());
        assert!(select_device(devices, None, true).is_err());
        assert!(select_device(vec![device("a", "phone"), device("b", "phone")], Some("phone"), true).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn reset_uses_original_serial_and_verifies_override_disappears() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("maacoc-reset-{}", std::process::id()));
        let probe = super::DeviceProbe {
            adb_path: path.clone(),
            address: "test".into(),
        };
        for (mode, expected) in [("retry", true), ("stuck", false), ("offline", false)] {
            std::fs::write(&path, format!(r#"#!/bin/sh
[ "{mode}" = offline ] && exit 1
case "$*" in
"-s test shell wm size reset") echo reset >> "$0.calls";;
"-s test shell wm size")
echo "Physical size: 1440x3200"
if [ "{mode}" = stuck ] || [ ! -f "$0.calls" ] || [ "$(wc -l < "$0.calls")" -lt 2 ]; then echo "Override size: 1080x1920"; fi;;
*) exit 1;;
esac
"#)).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(probe.restore_size().is_ok(), expected);
            if mode != "offline" {
                assert_eq!(
                    std::fs::read_to_string(path.with_extension("calls")).unwrap(),
                    "reset\nreset\n"
                );
                std::fs::remove_file(path.with_extension("calls")).unwrap();
            }
        }
        std::fs::remove_file(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn pending_reset_is_address_bound_and_relinquishes_a_user_override() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("maacoc-override-{}", std::process::id()));
        let trace = path.with_extension("trace");
        std::fs::write(
            &path,
            r#"#!/bin/sh
echo "$*" >> "$0.trace"
echo 'Physical size: 1440x3200'
echo 'Override size: 1080x2400'
"#,
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
        let mut runner = Runner::connect(&assets, DeviceTarget::Headless, None).unwrap();
        let mut target = device("192.0.2.1:5555", "phone");
        target.adb_path = path.clone();
        runner.adb = Some(super::AdbConnection {
            device: target,
            agent: Default::default(),
        });
        assert!(!runner.resume_task_screen_reset("192.0.2.2:5555"));
        assert!(!runner.needs_task_screen_reset());
        assert!(runner.resume_task_screen_reset("192.0.2.1:5555"));
        assert!(runner.needs_task_screen_reset());
        assert!(!runner.reset_task_screen().unwrap());
        assert!(!runner.needs_task_screen_reset());
        assert_eq!(
            std::fs::read_to_string(&trace).unwrap(),
            "-s 192.0.2.1:5555 shell wm size\n"
        );
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(trace).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn reconnect_only_retries_original_network_endpoint_and_checks_state() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("maacoc-adb-reconnect-{}", std::process::id()));
        let trace = path.with_extension("trace");
        let timeout = Duration::from_secs(1);
        let mut probe = super::DeviceProbe {
            adb_path: path.clone(),
            address: "192.0.2.1:5555".into(),
        };
        for (state, expected) in [("offline", false), ("device", true)] {
            std::fs::write(
                &path,
                format!(
                    r#"#!/bin/sh
echo "$*" >> "$0.trace"
if [ "$1" = "-s" ]; then echo "{state}"; fi
"#
                ),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(probe.reconnect(timeout), expected);
            assert_eq!(
                std::fs::read_to_string(&trace).unwrap(),
                "connect 192.0.2.1:5555\n-s 192.0.2.1:5555 get-state\n"
            );
            std::fs::remove_file(&trace).unwrap();
        }
        assert!(!probe.reconnect(Duration::ZERO));
        for invalid in ["serial", "192.0.2.1", "192.0.2.1:0", "other:5555"] {
            probe.address = invalid.into();
            assert!(!probe.reconnect(timeout));
        }
        assert!(!trace.exists());
        std::fs::remove_file(path).unwrap();
    }

    impl CustomControllerCallback for TestPreview {
        fn connect(&self) -> bool {
            true
        }

        fn request_uuid(&self) -> Option<String> {
            Some("cache-pruning-test".into())
        }

        fn screencap(&self) -> Option<Vec<u8>> {
            Some(include_bytes!("../../tests/fixtures/frames/0043-VictoryReturnHome.png").to_vec())
        }

        fn click(&self, x: i32, y: i32) -> bool {
            (556..616).contains(&x) && (582..660).contains(&y)
        }
    }

    #[test]
    fn pruning_preserves_following_named_targets_and_cached_preview() -> crate::Result<()> {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
        let mut runner = Runner::connect(&assets, DeviceTarget::Headless, None)?;
        let controller = Controller::new_custom(TestPreview)?;
        assert_eq!(controller.wait(controller.post_connection()?), MaaStatus::SUCCEEDED);
        runner.tasker.bind_controller(&controller)?;
        runner.controller = Some(controller);
        // Run the real native callback without waiting for the production interval.
        runner.retain_farming_history_for(Duration::ZERO)?;
        let pipeline = serde_json::json!({
            "HistorySentinel": {"next": "AttackLoop", "pre_delay": 0, "post_delay": 0},
            "AttackLoop": {"next": "PreviewTestMatch", "pre_delay": 0, "post_delay": 0},
            "PreviewTestMatch": {
                "recognition": "TemplateMatch", "template": "ReturnHome", "roi": [550, 580, 75, 90],
                "threshold": 0.8, "next": "PreviewTestClick", "pre_delay": 0, "post_delay": 0,
            },
            "PreviewTestClick": {"action": "Click", "target": "PreviewTestMatch", "pre_delay": 0, "post_delay": 0},
        });
        runner.tasker.post_task_json("HistorySentinel", &pipeline)?;
        assert!(runner.await_idle(Duration::from_secs(10)));
        assert!(runner.tasker.get_latest_node("HistorySentinel")?.is_none());
        assert!(runner
            .poll()
            .iter()
            .any(|e| e.kind == "action" && e.node == "PreviewTestClick" && e.hit));
        assert_eq!(
            crate::frames::png_size(&runner.cached_screencap_png()?),
            crate::MATCH_SIZE
        );
        Ok(())
    }

    #[test]
    fn distinguishes_stock_resolution_from_an_override() {
        let native = ScreenSize::parse("Physical size: 1440x3200\r\n").unwrap();
        assert_eq!(native.current(), "1440x3200");
        assert!(native.override_size.is_none());
        let overridden = ScreenSize::parse("Physical size: 1440x3200\nOverride size: 1080x1920\n").unwrap();
        assert_eq!(overridden.current(), "1080x1920");
        assert!(overridden.override_size.is_some());
        assert!(ScreenSize::parse("Physical size: 1440x3200\nOverride size: 0x0").is_err());
        assert!(ScreenSize::parse("Error: device offline").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn adb_probe_rejects_missing_and_stalled_transport() {
        assert!(!adb_online(
            Path::new("/nonexistent/adb"),
            "test",
            Duration::from_millis(50)
        ));
        // /bin/sleep rejects ADB arguments; it must never be treated as connected.
        assert!(!adb_online(Path::new("/bin/sleep"), "test", Duration::from_millis(50)));
        let start = Instant::now();
        // A blocked process must be killed and reaped rather than blocking UI polling.
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("maacoc-adb-stall-{}", std::process::id()));
        std::fs::write(&path, "#!/bin/sh\nexec /bin/sleep 2\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!adb_online(&path, "test", Duration::from_millis(50)));
        assert!(start.elapsed() < Duration::from_secs(1));
        std::fs::remove_file(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn adb_probe_accepts_only_an_online_device() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("maacoc-adb-probe-{}", std::process::id()));
        // Simulate adb's actual responses without contacting a phone.
        for (response, exit, expected) in [
            ("device", 0, true),
            ("offline", 0, false),
            ("unauthorized", 0, false),
            ("device", 1, false),
        ] {
            std::fs::write(&path, format!("#!/bin/sh\nprintf '%s\\n' '{response}'\nexit {exit}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(adb_online(&path, "test", Duration::from_secs(1)), expected);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn resolves_checkout_and_installed_helpers_from_assets() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("maacoc-agents-{}-{id}", std::process::id()));
        let assets = root.join("assets");
        let checkout = root.join("vendor/share/MaaAgentBinary");
        let installed = root.join("MaaAgentBinary");
        std::fs::create_dir_all(&assets).unwrap();
        for dir in [&checkout, &installed] {
            std::fs::create_dir_all(dir.join("maatouch/universal")).unwrap();
            std::fs::write(dir.join("maatouch/universal/maatouch"), b"test helper").unwrap();
        }
        assert_eq!(agent_dir(&assets).unwrap(), installed.canonicalize().unwrap());
        std::fs::remove_dir_all(&installed).unwrap();
        assert_eq!(agent_dir(&assets).unwrap(), checkout.canonicalize().unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
#[path = "clan_auto_tests.rs"]
mod clan_auto_tests;
