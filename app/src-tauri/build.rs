use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn main() {
    tauri_build::build();
    for path in ["src", "../dist", "../../engine/src", "../../assets", "Cargo.toml"] {
        println!("cargo:rerun-if-changed={path}");
    }
    for name in ["HEAD", "packed-refs"]
        .into_iter()
        .chain(git(&["symbolic-ref", "-q", "HEAD"]).as_deref())
    {
        if let Some(path) = git(&["rev-parse", "--git-path", name]) {
            if std::path::Path::new(&path).exists() {
                println!("cargo:rerun-if-changed={path}");
            }
        }
    }
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let mut revision = git(&["rev-parse", "--short=10", "HEAD"])
        .or_else(|| std::env::var("GITHUB_SHA").ok().map(|s| s.chars().take(10).collect()))
        .unwrap_or_else(|| "unknown".into());
    if git(&["status", "--porcelain", "--untracked-files=no", "--", "../.."]).is_some_and(|s| !s.is_empty()) {
        revision.push_str("-dirty");
    }
    let time = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        });
    println!("cargo:rustc-env=MAACOC_REVISION={revision}");
    println!("cargo:rustc-env=MAACOC_BUILD_UNIX={time}");
}
