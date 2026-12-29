//! MaaCoC engine command line.
//!
//! Doubles as the engine's smoke test: every capability reachable from the UI
//! is reachable here without a window, so it can be verified headlessly.

use maa_framework::toolkit::Toolkit;
use maacoc_engine::{
    frames::FrameStore,
    pipeline::{Edit, PipelineDoc},
    trial::trial_node,
    DeviceTarget, Error, NodeEvent, Runner, Strategy,
};
use std::{
    io::Write,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

fn main() {
    if let Err(err) = run() {
        eprintln!("错误: {err}");
        std::process::exit(1);
    }
}

fn usage() {
    println!(
        "用法: maacoc-engine <命令> [参数]

  army-read                      读取手机当前部队、法术和战车为 JSON
  clan-games <帧.png> 或 --device 地址   只读当前屏可见的部落竞赛挑战
  army <配置.json>               替换部队、法术和战车并核对数量
  devices                        列出 ADB 设备
  snap [输出.png]                 截一帧，报告设备与匹配空间尺寸
  shell <命令...>                 通过 MaaFramework 在设备上执行 adb shell 命令
  load [assets]                  加载资源并列出节点
  run [--minutes N] [--entry E] [--strategy spells-first|units-first|left-spread|air-probe|smart-spread] [--keep-farming] [--tactics 配置.json] [--loot 配置.json] [--auto-clan-games]
                                 跑自动战斗循环并打印节点时间轴
  reco <节点> <帧.png> [阈值]     在一张静态帧上试跑该节点的识别
  replay <帧.png或录制目录>      离线逐帧输出战斗识别与策略建议（JSONL）
  regress [语料目录]              对已录制的帧重跑识别，检查资产退化
  patch <节点> <字段> <JSON> [--write]
                                 定点改写 pipeline；默认只打印 diff，加 --write 才落盘"
    );
}

fn run() -> Result<(), Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    Toolkit::init_option("var", "{}")?;
    let assets_arg = args
        .iter()
        .position(|a| a == "--assets")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "assets".to_string());
    let assets = Path::new(&assets_arg);
    let preferred = args
        .iter()
        .position(|a| a == "--device")
        .and_then(|i| args.get(i + 1))
        .cloned();

    let command = args.first().map(String::as_str);
    // Keep stdout valid JSON even when an SDK probe logs a recoverable error.
    if matches!(command, Some("army-read" | "clan-games")) {
        maa_framework::set_stdout_level(maa_framework::sys::MaaLoggingLevelEnum_MaaLoggingLevel_Off as i32)?;
    }
    match command {
        Some("devices") => devices(),
        Some("snap") => snap(assets, args.get(1).map(String::as_str), preferred.as_deref()),
        Some("shell") => shell(assets, &args[1..], preferred.as_deref()),
        Some("load") => load(assets),
        Some("run") => battle(assets, &args, preferred.as_deref()),
        Some("army-read") => read_army(assets, preferred.as_deref()),
        Some("clan-games") => {
            let report = if let Some(file) = args.get(1).filter(|s| !s.starts_with('-')) {
                maacoc_engine::clan_games::read(&std::fs::read(file)?, false)?
            } else {
                let address = preferred.as_deref().ok_or("请提供竞赛页截图或 --device 设备地址")?;
                let mut runner = Runner::connect_address(assets, Some(address))?;
                let outcome = runner.read_clan_games(false);
                finish_device_task(&mut runner, outcome)?
            };
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        Some("army") => configure_army(assets, &args, preferred.as_deref()),
        Some("reco") => reco(assets, &args),
        Some("replay") => replay(assets, args.get(1).ok_or("缺少回放文件或目录")?.as_ref()),
        Some("regress") => regress(assets, args.get(1).cloned()),
        Some("patch") => patch(assets, &args),
        _ => {
            usage();
            Ok(())
        }
    }
}

/// Preserve the operation error when the display also fails to reset.
fn finish_device_task<T>(runner: &mut Runner, result: Result<T, Error>) -> Result<T, Error> {
    runner.stop(Duration::from_secs(15));
    match (result, runner.restore_task_screen()) {
        (outcome, Ok(_)) => outcome,
        (Ok(_), Err(reset)) => Err(format!("操作已完成，恢复设备显示失败：{reset}").into()),
        (Err(err), Err(reset)) => Err(format!("{err}。恢复设备显示失败：{reset}").into()),
    }
}

fn read_army(assets: &Path, preferred: Option<&str>) -> Result<(), Error> {
    let cards: Vec<maacoc_engine::army::ArmyCard> =
        serde_json::from_str(&std::fs::read_to_string(assets.join("army.json"))?)?;
    let mut runner = Runner::connect(assets, DeviceTarget::Adb, preferred)?;
    runner.start_read_army(&cards)?;
    let deadline = Instant::now() + Duration::from_secs(90);
    let mut complete = false;
    let mut failure = String::new();
    while Instant::now() < deadline {
        // Drain terminal actions even if the task stops between two polls.
        let running = runner.running();
        for event in runner.poll() {
            if !event.node.starts_with("recognition/") {
                eprintln!("读取军队: {} {} hit={}", event.node, event.kind, event.hit);
            }
            if event.hit && !event.error && event.kind == "action" {
                match event.node.as_str() {
                    "ArmyReadComplete" => complete = true,
                    "ArmyReadNotReady" | "ArmyFailed" => failure = event.focus,
                    _ => {}
                }
            }
        }
        if !running {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let result = if complete {
        runner.take_read_army().ok_or_else(|| "缺少读取结果".into())
    } else if !failure.is_empty() {
        Err(failure.into())
    } else {
        Err("读取卡组失败，未修改部队".into())
    };
    let army = finish_device_task(&mut runner, result)?;
    println!("{}", serde_json::to_string_pretty(&army)?);
    Ok(())
}

fn configure_army(assets: &Path, args: &[String], preferred: Option<&str>) -> Result<(), Error> {
    let path = args.get(1).ok_or("用法: army <配置.json>")?;
    let plan = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let cards: Vec<maacoc_engine::army::ArmyCard> =
        serde_json::from_str(&std::fs::read_to_string(assets.join("army.json"))?)?;
    let mut runner = Runner::connect(assets, DeviceTarget::Adb, preferred)?;
    if args.iter().any(|arg| arg == "--verify-only") {
        runner.verify_army(&plan, &cards)?;
    } else {
        runner.start_army(&plan, &cards)?;
    }
    let deadline = Instant::now() + Duration::from_secs(600);
    let mut completed = false;
    while Instant::now() < deadline {
        let running = runner.running();
        for event in runner.poll() {
            completed |= event.node == "ArmyComplete" && event.hit && event.kind == "action";
            print_event(&event);
        }
        if !running {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let result = if completed {
        Ok(())
    } else {
        Err("配卡未完成，请检查最后失败的节点".into())
    };
    finish_device_task(&mut runner, result)
}

fn devices() -> Result<(), Error> {
    let devices = maacoc_engine::discover_adb_devices()?;
    if devices.is_empty() {
        println!("没有找到 ADB 设备");
        return Ok(());
    }
    for device in &devices {
        println!(
            "{} @ {} (adb={})",
            device.name,
            device.address,
            device.adb_path.display()
        );
    }
    Ok(())
}

fn snap(assets: &Path, output: Option<&str>, preferred: Option<&str>) -> Result<(), Error> {
    let runner = Runner::connect(assets, DeviceTarget::Adb, preferred)?;
    let png = runner.screencap_png()?;
    let target = output.unwrap_or("var/snap.png");
    if let Some(parent) = Path::new(target).parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(target, &png)?;
    let (width, height) = maacoc_engine::frames::png_size(&png);
    println!(
        "{} 已保存 {target}（{} 字节，画面 {width}x{height}）",
        runner.label,
        png.len()
    );
    Ok(())
}

fn shell(assets: &Path, cmd: &[String], preferred: Option<&str>) -> Result<(), Error> {
    if cmd.is_empty() {
        return Err("缺少要执行的命令".into());
    }
    let runner = Runner::connect(assets, DeviceTarget::Adb, preferred)?;
    println!("{}", runner.shell(&cmd.join(" "))?.trim_end());
    Ok(())
}

fn load(assets: &Path) -> Result<(), Error> {
    let runner = Runner::connect(assets, DeviceTarget::Headless, None)?;
    println!("资源哈希: {}", runner.resource().hash()?);
    println!("节点数: {}", runner.resource().node_list()?.len());
    println!("Tasker 就绪: {}", runner.inited());
    Ok(())
}

fn print_event(event: &NodeEvent) {
    println!("[{:7.1}s] {}", event.at, event.summary());
}

fn battle(assets: &Path, args: &[String], preferred: Option<&str>) -> Result<(), Error> {
    let minutes: f64 = args
        .iter()
        .position(|a| a == "--minutes")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(5.0);
    let record_dir = args
        .iter()
        .position(|a| a == "--record")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let entry = args
        .iter()
        .position(|a| a == "--entry")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
        .unwrap_or("Main");

    let strategy = match args.iter().position(|a| a == "--strategy") {
        Some(i) => Strategy::parse(args.get(i + 1).ok_or("--strategy 缺少策略名称")?)?,
        None => Strategy::default(),
    };
    let tactics: maacoc_engine::tactics::Tactics = match args.iter().position(|a| a == "--tactics") {
        Some(i) => serde_json::from_str(&std::fs::read_to_string(
            args.get(i + 1).ok_or("--tactics 缺少配置文件")?,
        )?)?,
        None => Default::default(),
    };
    tactics.validate()?;
    let loot: maacoc_engine::loot::LootFilter = match args.iter().position(|a| a == "--loot") {
        Some(i) => serde_json::from_str(&std::fs::read_to_string(args.get(i + 1).ok_or("--loot 缺少配置文件")?)?)?,
        None => Default::default(),
    };
    let mut runner = Runner::connect(assets, DeviceTarget::Adb, preferred)?;
    let recorder = record_dir.as_ref().map(FrameStore::open);
    if recorder.is_some() {
        runner.set_debug_mode(true)?;
    }
    println!("{} 资源就绪，投递任务 {entry}", runner.label);
    runner.set_auto_clan_games(args.iter().any(|a| a == "--auto-clan-games"));
    runner.start_farming_with_tactics(
        entry,
        strategy,
        !args.iter().any(|a| a == "--keep-farming"),
        &loot,
        &tactics,
    )?;

    let deadline = Instant::now() + Duration::from_secs_f64(minutes * 60.0);
    let mut total = 0usize;
    let mut starts = 0usize;
    let mut last_clan_update = 0;
    let mut last: Option<(String, String)> = None;
    let mut repeat = 0usize;

    while Instant::now() < deadline {
        for event in runner.poll() {
            total += 1;
            if event.kind == "action"
                && event.hit
                && !event.error
                && (event.node == "StorageContinue"
                    || (event.node == "AttackStart" && args.iter().any(|a| a == "--keep-farming")))
            {
                starts += 1;
            }
            let key = (event.node.clone(), event.kind.to_string());
            if last.as_ref() == Some(&key) {
                repeat += 1;
                continue;
            }
            if repeat > 0 {
                if let Some((previous, _)) = &last {
                    println!("  {previous} x{}", repeat + 1);
                }
            }
            last = Some(key);
            repeat = 0;
            print_event(&event);
            if event.kind == "action" && event.node.starts_with("ClanGames") {
                if let Some(status) = runner.clan_games_status().filter(|s| s.updated_at != last_clan_update) {
                    last_clan_update = status.updated_at;
                    println!("    部落竞赛 {}", status.message);
                }
            }
            if event.kind == "action"
                && event.hit
                && !event.error
                && matches!(event.node.as_str(), "SmartConfirm" | "SmartFallback")
            {
                if let Some(placement) = runner
                    .latest_placement()
                    .filter(|p| (event.node == "SmartConfirm") == p.side.is_some())
                {
                    println!("    本场投放 {}", serde_json::to_string(&placement)?);
                }
            }
            if let (Some(store), true) = (recorder.as_ref(), event.hit && event.kind == "recognition") {
                if let Some(png) = runner.recognition_png(event.reco_id) {
                    match store.save(&png, &event.node, &event.focus) {
                        Ok(path) => println!("    记录帧 {}", path.file_name().unwrap_or_default().to_string_lossy()),
                        Err(err) => println!("    记录失败: {err}"),
                    }
                }
            }
        }
        if !runner.running() {
            println!("任务已结束");
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    finish_device_task(&mut runner, Ok(()))?;
    println!(
        "完成: 开局 {starts} 次，事件 {total} 条，忽略 {} 条，丢弃 {} 条",
        runner.ignored_events(),
        runner.dropped_events()
    );
    Ok(())
}

fn open_offline_runner(assets: &Path, _frame: &Path) -> Result<Runner, Error> {
    Runner::connect(assets, DeviceTarget::Headless, None)
}

fn reco(assets: &Path, args: &[String]) -> Result<(), Error> {
    let (Some(node), Some(frame)) = (args.get(1), args.get(2)) else {
        return Err("用法: reco <节点> <帧.png> [阈值]".into());
    };
    let threshold: Option<f64> = args.get(3).and_then(|v| v.parse().ok());
    let frame_path = Path::new(frame);
    let png = std::fs::read(frame_path)?;
    let runner = open_offline_runner(assets, frame_path)?;
    let trial = trial_node(
        runner.resource(),
        runner.tasker(),
        runner.bus(),
        node,
        &png,
        threshold,
        None,
    )?;
    println!("{}", trial.summary());
    Ok(())
}

fn regress(assets: &Path, dir: Option<String>) -> Result<(), Error> {
    let root = PathBuf::from(dir.unwrap_or_else(|| "tests/fixtures/frames".to_string()));
    let store = FrameStore::open(&root);
    let frames = store.frames()?;
    if frames.is_empty() {
        return Err(format!("{} 里没有语料帧", root.display()).into());
    }
    let runner = Runner::connect(assets, DeviceTarget::Headless, None)?;

    let mut failed = 0usize;
    for record in &frames {
        let png = store.load_png(record)?;
        let trial = trial_node(
            runner.resource(),
            runner.tasker(),
            runner.bus(),
            &record.node,
            &png,
            None,
            record.roi,
        )?;
        let ok = trial.hit == record.expected_hit && trial.error.is_none();
        if !ok {
            failed += 1;
        }
        println!(
            "{} {} 预期{} {}",
            if ok { "OK  " } else { "失败" },
            record.file,
            if record.expected_hit { "命中" } else { "未中" },
            trial.summary()
        );
    }
    println!("共 {} 帧，失败 {failed}", frames.len());
    if failed > 0 {
        std::io::stdout().flush().ok();
        return Err("识别回归失败".into());
    }
    Ok(())
}

fn patch(assets: &Path, args: &[String]) -> Result<(), Error> {
    let (Some(node), Some(field), Some(value)) = (args.get(1), args.get(2), args.get(3)) else {
        return Err("用法: patch <节点> <字段> <JSON> [--write]".into());
    };
    let parsed: serde_json::Value =
        serde_json::from_str(value).map_err(|e| format!("第三个参数必须是合法 JSON（数组要写成 [\"a\"]）: {e}"))?;
    let file = assets.join("pipeline/main.json");
    let mut doc = PipelineDoc::open(&file)?;
    let edits = [Edit::new(node.clone(), field.clone(), parsed)];
    print!("{}", doc.diff(&edits)?);
    if args.iter().any(|a| a == "--write") {
        doc.write(&edits)?;
        println!("已写入 {}", file.display());
    } else {
        println!("（未写入；加 --write 落盘）");
    }
    Ok(())
}

fn replay(assets: &Path, path: &Path) -> Result<(), Error> {
    use maa_framework::buffer::MaaImageBuffer;
    use maacoc_engine::{
        battle_cards::Catalog,
        direction::on_side,
        frames::{png_size, FrameStore},
    };
    let files = if path.is_dir() {
        let mut seen = std::collections::HashSet::new();
        FrameStore::open(path)
            .frames()?
            .into_iter()
            .map(|r| path.join(r.file))
            .filter(|file| seen.insert(file.clone()))
            .collect::<Vec<_>>()
    } else {
        vec![path.to_owned()]
    };
    if files.is_empty() {
        return Err("未找到录制帧".into());
    }
    Runner::set_reco_cache_limit(4)?;
    let runner = open_offline_runner(assets, path)?;
    let catalog = Catalog::load(assets);
    for file in files {
        let bytes = std::fs::read(&file)?;
        let mut row = serde_json::json!({"file": file});
        if png_size(&bytes) != maacoc_engine::MATCH_SIZE {
            row["stage"] = "unsupported".into();
        } else {
            let trial = trial_node(
                runner.resource(),
                runner.tasker(),
                runner.bus(),
                "FindNext",
                &bytes,
                None,
                None,
            )?;
            if let Some(error) = trial.error {
                return Err(error.into());
            }
            let mut image = MaaImageBuffer::new()?;
            image.set_encoded(&bytes)?;
            let cards = catalog.recognize(&image);
            row["stage"] = if trial.hit {
                "preparation"
            } else if cards.is_empty() {
                "other"
            } else {
                "cards"
            }
            .into();
            let analysis = maacoc_engine::battlefield::analyze(&image, &cards, trial.hit);
            row["cards"] = serde_json::to_value(&cards)?;
            if trial.hit {
                row["placementPreview"] = serde_json::to_value(maacoc_engine::adaptive::preview(&image))?;
                if let Some(plan) = maacoc_engine::strategy::recommend(&cards) {
                    row["recommendation"] = serde_json::to_value(plan)?;
                    let pipeline = plan.strategy.pipeline_override();
                    let mut order = vec![];
                    if pipeline["SpreadPan"]["next"] == "AirOpening" {
                        order.push("AirProbeBalloon");
                    }
                    order.extend(
                        pipeline["Deploy"]["next"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .skip(1)
                            .filter_map(|n| n.as_str()),
                    );
                    // Probe the first matching card only. The image is static;
                    // the result of a subsequent tap cannot be inferred.
                    for node in order {
                        let candidate = trial_node(
                            runner.resource(),
                            runner.tasker(),
                            runner.bus(),
                            node,
                            &bytes,
                            None,
                            None,
                        )?;
                        if let Some(error) = candidate.error {
                            return Err(error.into());
                        }
                        if candidate.hit {
                            row["firstMatch"] =
                                serde_json::json!({"node":node,"box":candidate.box_rect,"score":candidate.score});
                            break;
                        }
                    }
                }
                // The replay script compares only annotated elixir centers. Direction
                // itself comes from all three kinds of storage and the boundary.
                row["direction"] = analysis
                    .side
                    .map(|side| {
                        let targets: Vec<_> = analysis
                            .buildings
                            .iter()
                            .filter(|b| b.kind == "elixir" && on_side(side, b.center))
                            .map(|b| b.center)
                            .collect();
                        serde_json::json!({"side":side,"targets":targets})
                    })
                    .unwrap_or_default();
            }
            row["analysis"] = serde_json::to_value(&analysis)?;
        }
        println!("{row}");
    }
    Ok(())
}
