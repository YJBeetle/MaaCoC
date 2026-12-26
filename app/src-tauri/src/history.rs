//! Bounded, local-only history. Runs are recorded once when farming ends.
use super::metrics::MetricsSnapshot;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const LIMIT: usize = 60;
const MAX_BYTES: usize = 1024 * 1024;
const FILENAME: &str = "farming-history.json";

#[derive(Default)]
pub struct History {
    path: Option<PathBuf>,
    sessions: Vec<MetricsSnapshot>,
    error: Option<String>,
}

impl History {
    pub fn open(directory: Option<PathBuf>) -> Self {
        let Some(directory) = directory else {
            return Self::default();
        };
        let path = directory.join(FILENAME);
        match read(&path) {
            Ok(sessions) => Self {
                path: Some(path),
                sessions,
                error: None,
            },
            // Never overwrite an archive we failed to understand or read.
            Err(err) => Self {
                error: Some(format!("读取战果历史失败，已保留原文件。{err}")),
                ..Self::default()
            },
        }
    }

    pub fn record(&mut self, session: MetricsSnapshot) {
        if session.active || session.started_at_ms == 0 {
            return;
        }
        self.sessions.retain(|item| item.started_at_ms != session.started_at_ms);
        self.sessions.insert(0, session);
        self.sessions.truncate(LIMIT);
        if let Some(path) = &self.path {
            self.error = write(path, &self.sessions)
                .err()
                .map(|err| format!("保存战果历史失败。{err}"));
        }
    }

    pub fn list(&self) -> Result<Vec<MetricsSnapshot>, String> {
        if let Some(err) = &self.error {
            return Err(err.clone());
        }
        Ok(self.sessions.clone())
    }
}

fn read(path: &Path) -> io::Result<Vec<MetricsSnapshot>> {
    let mut bytes = Vec::new();
    match File::open(path) {
        Ok(file) => file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::other("战果历史文件过大"));
    }
    let mut sessions: Vec<MetricsSnapshot> = serde_json::from_slice(&bytes)?;
    sessions.truncate(LIMIT);
    Ok(sessions)
}

fn write(path: &Path, sessions: &[MetricsSnapshot]) -> io::Result<()> {
    let bytes = serde_json::to_vec(sessions)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::other("战果历史文件过大"));
    }
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = File::create(&temp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::Metrics;
    fn sample(id: u64) -> MetricsSnapshot {
        let mut metrics = Metrics::default();
        metrics.start();
        metrics.finish();
        let mut snapshot = metrics.snapshot();
        snapshot.started_at_ms = id;
        snapshot
    }

    #[test]
    fn completed_runs_survive_reopen_and_are_bounded() {
        let root = std::env::temp_dir().join(format!("maacoc-history-{}", std::process::id()));
        let mut history = History::open(Some(root.clone()));
        for id in 1..=LIMIT as u64 + 2 {
            history.record(sample(id));
        }
        history.record(sample(LIMIT as u64 + 2));
        let sessions = History::open(Some(root.clone())).list().unwrap();
        assert_eq!(sessions.len(), LIMIT);
        assert_eq!(sessions[0].started_at_ms, LIMIT as u64 + 2);
        assert_eq!(sessions.last().unwrap().started_at_ms, 3);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn corrupt_history_is_not_overwritten() {
        let root = std::env::temp_dir().join(format!("maacoc-corrupt-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(FILENAME), b"broken").unwrap();
        let mut history = History::open(Some(root.clone()));
        history.record(sample(10));
        assert!(history.list().is_err());
        assert_eq!(fs::read(root.join(FILENAME)).unwrap(), b"broken");
        fs::remove_dir_all(root).unwrap();
    }
}
