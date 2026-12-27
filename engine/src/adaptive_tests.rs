//! Drive the native tasker with recorded screens. Only the controller is a
//! fixture: the recognition callbacks, context overrides and actions are real.
use crate::{scouting::Side, DeviceTarget, Result, Runner, Strategy};
use maa_framework::{
    common::MaaStatus, controller::Controller, custom_controller::CustomControllerCallback, tasker::Tasker,
};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const RIGHT: &str = "0002-FindUnit.png";
const LEFT: &str = "0020-EventUnits.png";
const STARTED: &str = "0042-BattleGiveUp.png";
const VILLAGE: &str = "0040-VillageAttackStart.png";

#[derive(Default)]
struct Replay {
    frames: Vec<Vec<u8>>,
    index: usize,
    actions: Vec<String>,
    contacts: Vec<[i32; 2]>,
}

impl Replay {
    fn load(files: &[&str]) -> Result<Self> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/frames");
        Ok(Self {
            frames: files
                .iter()
                .map(|f| std::fs::read(root.join(f)))
                .collect::<std::io::Result<_>>()?,
            ..Self::default()
        })
    }

    fn event(&mut self, msg: &str, details: &str) {
        let Some(event) = crate::events::parse_event(msg, details, 0., 0.) else {
            return;
        };
        // Advance on recognition attempts, independent of extra screencaps
        // during connection or while processing other nodes.
        if event.kind == "recognition" && matches!(event.node.as_str(), "SmartInspect" | "SmartConfirm") {
            self.index += 1;
        }
        if event.kind == "action" && event.hit {
            self.actions.push(event.node);
        }
    }
}

struct Screen(Arc<Mutex<Replay>>);

impl CustomControllerCallback for Screen {
    fn connect(&self) -> bool {
        true
    }
    fn request_uuid(&self) -> Option<String> {
        Some("adaptive-screen-test".into())
    }
    fn screencap(&self) -> Option<Vec<u8>> {
        let replay = self.0.lock().unwrap();
        replay
            .frames
            .get(replay.index)
            .or_else(|| replay.frames.last())
            .cloned()
    }
    fn click(&self, x: i32, y: i32) -> bool {
        self.0.lock().unwrap().contacts.push([x, y]);
        true
    }
    fn swipe(&self, x: i32, y: i32, _: i32, _: i32, _: i32) -> bool {
        self.click(x, y)
    }
    fn touch_down(&self, _: i32, x: i32, y: i32, _: i32) -> bool {
        self.click(x, y)
    }
    fn touch_move(&self, _: i32, _: i32, _: i32, _: i32) -> bool {
        true
    }
    fn touch_up(&self, _: i32) -> bool {
        true
    }
}

fn pipeline() -> Value {
    let mut p = Strategy::SmartSpread.pipeline_override();
    // Start at an already zoomed image and bypass card selection. Execute
    // each kind of target once, preserving the SDK's real action types.
    p["SmartReset"]["next"] = json!("SmartInspect");
    p["Deploy"]["next"] = json!("SpreadUnit1");
    p["SpreadUnit3"]["next"] = json!("SpreadHero");
    p["SpreadHero"]["next"] = json!("SpreadSiege");
    p["SpreadSiege"]["next"] = json!("SpreadSpell1");
    p["SpreadSpell5"]["next"] = json!([]);
    p["AttackLoop"]["next"] = json!([]);
    for node in ["SpreadUnit1", "SpreadUnit2", "SpreadUnit3", "SpreadPan"] {
        p[node]["duration"] = json!(10);
        p[node]["post_delay"] = json!(0);
    }
    for n in 1..=5 {
        let node = format!("SpreadSpell{n}");
        p[&node]["repeat"] = json!(1);
        p[&node]["post_delay"] = json!(0);
    }
    p
}

fn run(tasker: &Tasker, replay: &Mutex<Replay>, files: &[&str]) -> Result<()> {
    *replay.lock().unwrap() = Replay::load(files)?;
    let mut nodes = pipeline();
    if files.last() == Some(&VILLAGE) {
        // Stop at the same recovery node as production without entering a
        // new attack loop or waiting for the entire recognition timeout.
        nodes["SmartReset"]["timeout"] = json!(0);
        nodes["SmartReset"]["on_error"] = json!("AttackLoop");
        nodes["SmartInspect"]["timeout"] = json!(0);
    }
    if files.last() == Some(&STARTED) {
        // Keep a single task context across two opponents. End only once
        // the second opponent has switched to the Surrender screen.
        nodes["SpreadSpell5"]["next"] = json!(["StopIfBattle", "SmartReset"]);
        nodes["StopIfBattle"] = json!({
            "recognition":"TemplateMatch","template":"Surrender/Cn.png","roi":[20,483,218,107],"threshold":0.95,
            "pre_delay":0,"post_delay":0
        });
    }
    nodes["TestEntry"] = json!({"next":"SmartReset","pre_delay":0,"post_delay":0});
    let job = tasker.post_task_json("TestEntry", &nodes)?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !job.done() {
        if Instant::now() >= deadline {
            tasker.post_stop()?;
            panic!("timed out for {files:?}, actions {:?}", replay.lock().unwrap().actions);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(job.wait(), MaaStatus::SUCCEEDED, "{files:?}");
    Ok(())
}

fn assert_fixed(contacts: &[[i32; 2]]) {
    // A stale override on any of the ten nodes must fail this check.
    assert_eq!(
        contacts,
        [
            [430, 300], // initial pan
            [220, 230],
            [150, 310],
            [220, 390], // units
            [150, 310],
            [150, 310], // hero and siege
            [300, 250],
            [340, 280],
            [380, 310],
            [340, 340],
            [300, 370], // spells
        ]
    );
}

#[test]
fn native_pipeline_uses_only_the_last_stable_frame_and_resets_targets() -> Result<()> {
    let replay = Arc::new(Mutex::new(Replay::load(&[RIGHT])?));
    let controller = Controller::new_custom(Screen(replay.clone()))?;
    assert_eq!(controller.wait(controller.post_connection()?), MaaStatus::SUCCEEDED);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
    let runner = Runner::connect(&assets, DeviceTarget::Headless, None)?;
    let tasker = runner.tasker();
    tasker.bind_controller(&controller)?;
    let events = replay.clone();
    let sink = tasker.add_context_sink(move |msg, details| events.lock().unwrap().event(msg, details))?;

    // The same controller and tasker serve consecutive rounds.
    for (files, side) in [(&[RIGHT, RIGHT][..], Side::Right), (&[RIGHT, LEFT, LEFT], Side::Left)] {
        run(tasker, &replay, files)?;
        let r = replay.lock().unwrap();
        let plan = runner.latest_placement().expect("missing placement");
        assert_eq!(plan.side, Some(side), "{} {:?}", plan.reason, r.actions);
        assert!(plan.warehouses >= 3);
        assert!(r.index >= files.len());
        assert_eq!(plan.points.len(), 3);
        assert_eq!(r.contacts.len(), 10, "{:?} {:?}", r.actions, r.contacts);
        assert_eq!(r.contacts[..3], plan.points);
        assert_eq!(r.contacts[3..5], [plan.points[1]; 2]);
        assert!(r.contacts.iter().all(|&p| crate::direction::on_side(side, p)));
        assert!(!r.actions.iter().any(|a| a == "SpreadPan"));
    }

    run(tasker, &replay, &[LEFT, RIGHT, LEFT, RIGHT])?;
    {
        let r = replay.lock().unwrap();
        let plan = runner.latest_placement().expect("missing fallback");
        assert!(plan.side.is_none() && plan.points.is_empty(), "{}", plan.reason);
        assert!(r.actions.iter().any(|a| a == "SmartFallback"));
        assert_fixed(&r.contacts);
    }
    run(tasker, &replay, &[RIGHT, RIGHT, RIGHT, STARTED])?;
    {
        let r = replay.lock().unwrap();
        assert_eq!(
            r.actions.iter().filter(|a| *a == "SmartReset").count(),
            2,
            "{:?}",
            r.actions
        );
        assert_eq!(r.contacts.len(), 21, "{:?} {:?}", r.actions, r.contacts);
        assert!(r.contacts[..10]
            .iter()
            .all(|&p| crate::direction::on_side(Side::Right, p)));
        assert_fixed(&r.contacts[10..]);
    }
    for files in [&[VILLAGE][..], &[RIGHT, VILLAGE]] {
        run(tasker, &replay, files)?;
        let r = replay.lock().unwrap();
        assert!(r.index >= files.len(), "{files:?} {:?}", r.actions);
        assert!(
            r.actions.iter().any(|a| a == "AttackLoop"),
            "{files:?} {:?} {:?}",
            r.actions,
            runner.latest_placement()
        );
        assert!(r.contacts.is_empty(), "unexpected taps on village: {:?}", r.contacts);
        assert!(runner.latest_placement().is_none());
    }
    tasker.remove_context_sink(sink);
    Ok(())
}
