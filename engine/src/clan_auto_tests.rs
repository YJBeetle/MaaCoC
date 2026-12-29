//! Real farming entry point and native tasker, with only the phone replaced.
//! Each tap advances the screen. A second observation before tapping must
//! therefore come from a separate capture of the same screen.
use crate::{DeviceTarget, Result, Runner, Strategy};
use maa_framework::{
    buffer::MaaImageBuffer, common::MaaStatus, controller::Controller, custom_controller::CustomControllerCallback,
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug)]
enum Step {
    Open,
    ChooseCamp,
    Accept,
    WrongDetail,
    NoEntry,
    NoScore,
    NoMatch,
    Scroll,
    Unchanged,
    Close,
    Attack,
}
use Step::*;

impl Step {
    fn frame(self) -> Result<Vec<u8>> {
        let file = match self {
            Open | Attack => "village-entry.png",
            ChooseCamp | NoScore | NoMatch | Scroll | Unchanged => "top.png",
            Accept => "detail-camp.png",
            WrongDetail => "detail-first.png",
            NoEntry => "../frames/0040-VillageAttackStart.png",
            Close => "active.png",
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/clan-games");
        let png = std::fs::read(root.join(file))?;
        if crate::frames::png_size(&png) == crate::MATCH_SIZE {
            return Ok(png);
        }
        // top.png is a 1920×1080 capture. Keep controller geometry constant.
        let mut image = MaaImageBuffer::new()?;
        image.set_encoded(&png)?;
        image.resize(0, crate::MATCH_SIZE.1 as i32)?;
        if matches!(self, NoScore | NoMatch | Scroll) {
            let mut pixels = image.raw_data().unwrap().to_vec();
            let (y, h) = if matches!(self, NoScore) { (637, 27) } else { (119, 415) };
            for (i, row) in pixels.as_chunks_mut::<3840>().0.iter_mut().enumerate().skip(y).take(h) {
                // Keep the borders and green availability strips intact but
                // make every task icon unrecognizable.
                if matches!(self, NoScore) {
                    row[173 * 3..350 * 3].fill(0)
                } else if (148..240).contains(&i) || (348..435).contains(&i) {
                    for x in [495, 650, 804, 959] {
                        row[x * 3..(x + 108) * 3].fill(0);
                    }
                }
            }
            image.set(&pixels, 1280, 720)?;
        }
        Ok(image.to_vec().ok_or("无法缩放竞赛截图")?)
    }

    fn contains(self, [x, y]: [i32; 2]) -> bool {
        // Use the visible hit areas, independent of the selected node name.
        let [left, top, width, height] = match self {
            Open => [564, 644, 53, 53],
            ChooseCamp => [946, 327, 132, 174],
            WrongDetail => [430, 385, 690, 11],
            Accept => [713, 421, 182, 96],
            Scroll => [905, 473, 11, 11],
            Close | NoScore | NoMatch | Unchanged => [1105, 17, 61, 59],
            Attack | NoEntry => [70, 587, 100, 90],
        };
        (left..left + width).contains(&x) && (top..top + height).contains(&y)
    }
}

#[derive(Default, Debug)]
struct Trace {
    captures: usize,
    taps: Vec<([i32; 2], usize)>,
    swipes: Vec<usize>,
}

struct Screen {
    frames: Vec<Vec<u8>>,
    trace: Arc<Mutex<Trace>>,
}

impl CustomControllerCallback for Screen {
    fn connect(&self) -> bool {
        true
    }

    fn request_uuid(&self) -> Option<String> {
        Some("clan-games-replay".into())
    }

    fn screencap(&self) -> Option<Vec<u8>> {
        let mut trace = self.trace.lock().ok()?;
        let frame = self.frames.get(trace.taps.len())?;
        trace.captures += 1;
        Some(frame.clone())
    }

    fn click(&self, x: i32, y: i32) -> bool {
        let mut trace = self.trace.lock().unwrap();
        let captures = std::mem::take(&mut trace.captures);
        trace.taps.push(([x, y], captures));
        true
    }

    fn swipe(&self, x: i32, y: i32, end_x: i32, end_y: i32, _: i32) -> bool {
        let mut trace = self.trace.lock().unwrap();
        let index = trace.taps.len();
        trace.swipes.push(index);
        let captures = std::mem::take(&mut trace.captures);
        let point = if end_x == 910 && end_y == 195 { [x, y] } else { [-1, -1] };
        trace.taps.push((point, captures));
        true
    }
}

fn replay(enabled: bool, steps: &[Step]) -> Result<()> {
    run_from(enabled, "AttackLoop", steps)
}

fn run_from(enabled: bool, entry: &str, steps: &[Step]) -> Result<()> {
    let trace = Arc::new(Mutex::new(Trace::default()));
    let controller = Controller::new_custom(Screen {
        frames: steps.iter().copied().map(Step::frame).collect::<Result<_>>()?,
        trace: trace.clone(),
    })?;
    assert_eq!(controller.wait(controller.post_connection()?), MaaStatus::SUCCEEDED);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
    let mut runner = Runner::connect(&assets, DeviceTarget::Headless, None)?;
    runner.tasker().bind_controller(&controller)?;
    if enabled {
        runner.set_auto_clan_games(true);
    }
    runner.start_farming_with_tactics(
        entry,
        Strategy::default(),
        entry == "StorageContinue",
        &Default::default(),
        &Default::default(),
    )?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        {
            let state = trace.lock().unwrap();
            if state.taps.len() >= steps.len() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    runner.stop(Duration::from_secs(3));
    assert!(runner.await_idle(Duration::from_secs(2)));
    let state = trace.lock().unwrap();
    let expected_swipes: Vec<_> = steps
        .iter()
        .enumerate()
        .filter_map(|(i, s)| matches!(s, Scroll).then_some(i))
        .collect();
    assert_eq!(state.swipes, expected_swipes, "{steps:?}: {state:?}");
    let status = runner.clan_games_status();
    assert_eq!(status.is_some(), enabled);
    if matches!(steps, [.., WrongDetail, Close, Attack]) {
        assert!(status.unwrap().message.contains("未确认免费开始"));
    } else if matches!(steps, [.., Unchanged, Attack]) {
        assert!(status.unwrap().message.contains("未确认接取"));
    } else if matches!(steps, [.., Close, Attack]) {
        let status = status.unwrap();
        assert!(
            status.message.contains("0/15") && !status.message.contains("已接取"),
            "{status:?}"
        );
        let report = status.report.unwrap();
        assert!(report.tasks.iter().any(|task| task.active));
        assert!(report.tasks.iter().all(|task| task.icon.is_none()));
    }
    assert_eq!(state.taps.len(), steps.len(), "{steps:?}: {state:?}");
    for (step, &(point, captures)) in steps.iter().zip(&state.taps) {
        if matches!(step, WrongDetail) {
            assert!(matches!(point[0], 435 | 1114));
        }
        assert!(step.contains(point), "{step:?}: {state:?}");
        let minimum = if matches!(step, ChooseCamp | Accept) { 2 } else { 1 };
        assert!(captures >= minimum, "{step:?}: {state:?}");
    }
    Ok(())
}

#[test]
fn checks_board_and_detail_before_accepting_then_resumes_farming() -> Result<()> {
    // active.png shows a different challenge. It authorizes closing the
    // board, never a second acceptance or cancellation.
    replay(true, &[Open, ChooseCamp, Accept, Close, Attack])
}

#[test]
fn keeps_an_existing_challenge_without_opening_a_card() -> Result<()> {
    replay(true, &[Open, Close, Attack])
}

#[test]
fn default_farming_goes_straight_to_attack() -> Result<()> {
    replay(false, &[Attack])
}

#[test]
fn changed_detail_is_dismissed_without_starting_it() -> Result<()> {
    replay(true, &[Open, ChooseCamp, WrongDetail, Close, Attack])
}

#[test]
fn missing_event_does_not_block_normal_attack() -> Result<()> {
    replay(true, &[NoEntry])
}

#[test]
fn visits_after_storage_has_permitted_an_attack() -> Result<()> {
    run_from(true, "StorageContinue", &[Open, Close, Attack])
}

#[test]
fn recovers_from_an_already_open_board_and_rechecks_village() -> Result<()> {
    replay(true, &[Close, Open, Close, Attack])
}

#[test]
fn unreadable_personal_score_never_authorizes_selection() -> Result<()> {
    replay(true, &[Open, NoScore, Attack])
}

#[test]
fn empty_shortlist_scrolls_once_then_farms() -> Result<()> {
    replay(true, &[Open, Scroll, NoMatch, Attack])
}

#[test]
fn unchanged_list_does_not_repeat_acceptance() -> Result<()> {
    replay(true, &[Open, ChooseCamp, Accept, Unchanged, Attack])
}

#[test]
fn full_storage_keeps_its_stop_path() -> Result<()> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
    let mut runner = Runner::connect(&assets, DeviceTarget::Headless, None)?;
    let mut pipeline = Strategy::default().farming_pipeline(true, &Default::default(), &Default::default())?;
    let base = pipeline.clone();
    runner.clan.prepare(runner.resource(), &mut pipeline, true)?;
    assert_eq!(base, pipeline);
    runner.set_auto_clan_games(true);
    runner.clan.prepare(runner.resource(), &mut pipeline, true)?;
    assert_eq!(pipeline["AttackStart"], base["AttackStart"]);
    assert_eq!(pipeline["StorageFullStop"], base["StorageFullStop"]);
    assert_eq!(pipeline["StorageContinue"]["next"][2], "ClanGamesOpen");
    Ok(())
}
