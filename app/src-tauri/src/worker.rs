//! One owner for the controller. IPC callers await replies without occupying
//! a runtime thread; the WebView only consumes snapshots and bounded events.
use super::{status_of, Inner, NodeEvent, Status};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_millis(250);
const UI_EVENTS: usize = 400;
const CLOSED: &str = "设备服务已退出";

struct Snapshot {
    status: Status,
    events: VecDeque<NodeEvent>,
}

type Job = Box<dyn FnOnce(&mut Inner) + Send>;

pub struct AppState {
    snapshot: Arc<Mutex<Snapshot>>,
    jobs: mpsc::SyncSender<Job>,
    exiting: Arc<AtomicBool>,
    thread: Mutex<Option<thread::JoinHandle<()>>>,
}

fn publish(snapshot: &Mutex<Snapshot>, inner: &mut Inner) {
    // Never hold this lock across device calls or disk I/O.
    let status = status_of(inner);
    let mut view = snapshot.lock().unwrap();
    view.status = status;
    if std::mem::take(&mut inner.clear_ui_events) {
        view.events.clear();
    }
    view.events.append(&mut inner.pending);
    let expired = view.events.len().saturating_sub(UI_EVENTS);
    view.events.drain(..expired);
}

impl AppState {
    pub(super) fn spawn(mut inner: Inner) -> std::io::Result<Self> {
        let (jobs, inbox) = mpsc::sync_channel::<Job>(16);
        let snapshot = Arc::new(Mutex::new(Snapshot {
            status: status_of(&inner),
            events: VecDeque::new(),
        }));
        let exiting = Arc::new(AtomicBool::new(false));
        let stopping = exiting.clone();
        let output = snapshot.clone();
        let thread = thread::Builder::new().name("maacoc-device".into()).spawn(move || {
            let mut next = Instant::now();
            while !stopping.load(Ordering::Acquire) {
                if Instant::now() >= next {
                    super::tick(&mut inner);
                    publish(&output, &mut inner);
                    next = Instant::now() + INTERVAL;
                }
                match inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(job) if !stopping.load(Ordering::Acquire) => job(&mut inner),
                    Ok(_) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
            // Also release MAA when Quit bypasses ExitRequested on macOS.
            super::close_device(&mut inner);
        })?;
        Ok(Self {
            snapshot,
            jobs,
            exiting,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub(super) async fn request<T: Send + 'static>(
        &self,
        run: impl FnOnce(&mut Inner) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        if self.exiting.load(Ordering::Acquire) {
            return Err(CLOSED.into());
        }
        let (reply, mut result) = tauri::async_runtime::channel(1);
        let snapshot = self.snapshot.clone();
        self.jobs
            .try_send(Box::new(move |inner| {
                let response = run(inner);
                publish(&snapshot, inner);
                let _ = reply.try_send(response);
            }))
            .map_err(|err| match err {
                mpsc::TrySendError::Full(_) => "设备忙，请稍后重试",
                mpsc::TrySendError::Disconnected(_) => CLOSED,
            })?;
        result.recv().await.ok_or(CLOSED)?
    }

    pub(super) fn status(&self) -> Status {
        self.snapshot.lock().unwrap().status.clone()
    }

    pub(super) fn events(&self) -> Vec<NodeEvent> {
        self.snapshot.lock().unwrap().events.drain(..).collect()
    }

    pub(super) fn shutdown(&self) {
        self.exiting.store(true, Ordering::Release);
        let _ = self.jobs.try_send(Box::new(|_| {}));
        if let Some(handle) = self.thread.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Phase, Settings};

    #[test]
    fn status_stays_readable_during_slow_device_work() {
        let state = AppState::spawn(Inner::new(Settings::default(), String::new())).unwrap();
        let (waiting, ready) = mpsc::channel();
        let (release, proceed) = mpsc::channel();
        state
            .jobs
            .try_send(Box::new(move |_| {
                waiting.send(()).unwrap();
                proceed.recv_timeout(Duration::from_secs(3)).unwrap();
            }))
            .unwrap();
        ready.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(state.status().phase, Phase::Idle);
        assert!(state.events().is_empty());
        release.send(()).unwrap();
        tauri::async_runtime::block_on(state.request(|inner| {
            inner.detail = "已完成".to_string();
            Ok(())
        }))
        .unwrap();
        assert_eq!(state.status().detail, "已完成");
    }
}
