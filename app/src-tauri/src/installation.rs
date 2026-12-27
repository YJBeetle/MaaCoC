//! Validate a packaged installation before starting Tauri or reading user data.
//! The only controller target here is Headless. Never invoke the normal asset
//! picker: it deliberately permits working-tree fallbacks in development.
use maacoc_engine::{army::ArmyCard, trial::trial_node, DeviceTarget, Result, Runner};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    env, fs,
    io::Write,
    path::{Component, Path, PathBuf},
    process, thread,
    time::Duration,
};

pub(super) fn run(package: &tauri::utils::PackageInfo) -> ! {
    // Resource loading passes through a native SDK wait with no deadline.
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(60));
        eprintln!("安装校验超时");
        process::exit(124);
    });
    match check(package) {
        Ok(report) => {
            println!("{report}");
            process::exit(0);
        }
        Err(error) => {
            eprintln!("安装校验失败: {error}");
            process::exit(1);
        }
    }
}

fn check(package: &tauri::utils::PackageInfo) -> Result<Value> {
    maacoc_engine::set_log_dir(Path::new(""))?;
    let root = tauri::utils::platform::resource_dir(package, &tauri::utils::Env::default())?;
    // In particular, reject Tauri's /usr/lib fallback if the extracted DEB
    // is incomplete and the CI host happens to have a different installation.
    let exe = env::current_exe()?;
    let bin = exe.parent().ok_or("无法定位安装路径")?;
    #[cfg(target_os = "linux")]
    let expected = bin.join("../lib").join(&package.name);
    #[cfg(target_os = "macos")]
    let expected = bin.join("../Resources");
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let expected = bin;
    if root.canonicalize()? != expected.canonicalize()? {
        return Err(format!("资源目录不属于当前安装包: {}", root.display()).into());
    }
    let report = verify(&root)?;
    if let Some(marker) = env::var_os("MAACOC_VERIFY_MARKER") {
        let path = Path::new(&marker);
        if !path.is_absolute() {
            return Err("校验结果文件必须为绝对路径".into());
        }
        writeln!(fs::File::create_new(path)?, "{report}")?;
    }
    Ok(report)
}

fn require_file(root: &Path, relative: &str) -> Result<PathBuf> {
    let path = Path::new(relative);
    if !path.components().all(|part| matches!(part, Component::Normal(_))) {
        return Err(format!("非法资源路径: {relative}").into());
    }
    let file = root.join(path);
    let meta = file.metadata().map_err(|e| format!("{relative}: {e}"))?;
    if !meta.is_file() || meta.len() == 0 || !file.canonicalize()?.starts_with(root) {
        return Err(format!("安装资源无效: {relative}").into());
    }
    Ok(file)
}

fn verify(dir: &Path) -> Result<Value> {
    let root = dir.canonicalize()?;
    // A developer checkout can also contain ignored logs and settings. Check
    // the installed payload only, before loading its resources.
    for path in ["assets/debug", "assets/.nicegui", "assets/config"] {
        if root.join(path).try_exists()? {
            return Err(format!("安装包包含本地日志或设置目录: {path}").into());
        }
    }
    for name in ["MaaFramework", "MaaToolkit", "MaaAdbControlUnit"] {
        let library = format!("{}{name}{}", env::consts::DLL_PREFIX, env::consts::DLL_SUFFIX);
        require_file(&root, &library)?;
    }
    let helper = require_file(&root, "MaaAgentBinary/maatouch/universal/maatouch")?;
    if !fs::read(helper)?.starts_with(b"PK\x03\x04") {
        return Err("MaaTouch 文件损坏".into());
    }
    let (nodes, cards) = verify_assets(&root.join("assets"))?;
    Ok(json!({
        "verified": true, "nodes": nodes, "cards": cards,
        "version": env!("CARGO_PKG_VERSION"), "revision": env!("MAACOC_REVISION"),
    }))
}

fn verify_assets(assets: &Path) -> Result<(usize, usize)> {
    for file in ["model/ocr/det.onnx", "model/ocr/rec.onnx", "model/ocr/keys.txt"] {
        require_file(assets, file)?;
    }
    let cards: Vec<ArmyCard> = serde_json::from_slice(&fs::read(require_file(assets, "army.json")?)?)?;
    let mut ids = HashSet::new();
    for card in &cards {
        if card.id.is_empty() || !ids.insert(&card.id) {
            return Err(format!("配卡清单存在无效或重复 ID: {}", card.id).into());
        }
        for file in [&card.template, &card.current_template, &card.preview] {
            require_file(assets, &format!("image/{file}"))?;
        }
    }
    for group in ["Unit", "Spell", "Siege"] {
        if !cards.iter().any(|card| card.group == group) {
            return Err(format!("配卡清单缺少 {group}").into());
        }
    }
    // Load the real bundle and ask the SDK about the registered nodes. Never
    // post a task: even Main begins by changing the device resolution.
    let runner = Runner::connect(assets, DeviceTarget::Headless, None)?;
    let nodes = runner.resource().node_list()?;
    for name in [
        "Main",
        "AttackLoop",
        "FindNext",
        "Deploy",
        "ReturnHome",
        "StorageFullStop",
        "LootCheck",
        "SpreadZoom",
        "AirOpening",
    ] {
        if !nodes.iter().any(|node| node == name) {
            return Err(format!("流水线缺少 {name}").into());
        }
    }
    // Exercise lazy OCR providers using text already shipped as a UI template.
    let image = fs::read(require_file(assets, "image/WelcomeBackCn.png")?)?;
    runner.resource().override_pipeline_json(&json!({
        "InstallationOcr": {"recognition":"OCR","expected":["欢迎"],"threshold":0.5}
    }))?;
    let result = trial_node(
        runner.resource(),
        runner.tasker(),
        runner.bus(),
        "InstallationOcr",
        &image,
        None,
        None,
    )?;
    if !result.hit {
        return Err(format!("OCR 自检未命中: {}", result.summary()).into());
    }
    Ok((nodes.len(), cards.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_resource_bundle_loads_without_a_device() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets")
            .canonicalize()
            .unwrap();
        let (nodes, cards) = verify_assets(&assets).unwrap();
        assert!(nodes > 10 && cards > 3);
    }

    #[test]
    fn missing_installation_never_uses_source_assets() {
        let dir = env::temp_dir().join(format!("maacoc-empty-{}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(verify(&dir).is_err());
        assert!(verify_assets(&dir).is_err());
        assert!(require_file(&dir, "../other-file").is_err());
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn installation_rejects_local_logs_and_settings() {
        let dir = env::temp_dir().join(format!("maacoc-private-{}", process::id()));
        for path in [
            "assets/debug/maa.log",
            "assets/.nicegui/storage-general.json",
            "assets/config/maa_option.json",
        ] {
            fs::create_dir(&dir).unwrap();
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, b"private").unwrap();
            let error = verify(&dir).unwrap_err().to_string();
            fs::remove_dir_all(&dir).unwrap();
            assert!(error.contains("本地日志或设置"), "{error}");
        }
    }
}
