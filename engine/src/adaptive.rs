//! Opt-in deployment after the camera has settled. Only this task's context
//! gets new targets. Neither the earlier loot screenshot nor the UI can aim.
use crate::{boundary, formation, scouting::Side, storage_vision, MATCH_SIZE};
use maa_framework::{buffer::MaaImageBuffer, context::Context, custom::FnRecognition, resource::Resource};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Serialize)]
pub struct Placement {
    pub side: Option<Side>,
    pub reason: String,
    pub points: Vec<[i32; 2]>,
    pub warehouses: usize,
}

impl Placement {
    fn fallback(reason: &str, warehouses: usize) -> Self {
        Self {
            side: None,
            reason: reason.into(),
            points: vec![],
            warehouses,
        }
    }
}

pub(crate) type Latest = Arc<Mutex<Option<Placement>>>;

pub(crate) fn apply_override(pipeline: &mut Value) {
    for entry in ["FindNext", "BattleReady"] {
        pipeline[entry]["next"] = json!("SmartReset");
    }
    // Centre the field with the two existing pinches. The old horizontal pan
    // only belongs to the fixed left-side fallback.
    let guarded = |node| json!(["ConnectionLostRetry", "BattleResultException", "ReturnHome", node]);
    pipeline["SpreadZoomAgain"] = json!({"next": guarded("SmartInspect"), "timeout": 2500, "rate_limit": 150});
    for (name, next, delay) in [
        ("SmartReset", json!("SpreadZoom"), 0),
        ("SmartInspect", guarded("SmartConfirm"), 180),
        ("SmartConfirm", guarded("SmartFallback"), 0),
        ("SmartFallback", json!("SpreadPan"), 0),
    ] {
        pipeline[name] = json!({
            "focus":format!("{name}!"), "recognition":"Custom", "custom_recognition":"SmartPlacement",
            "next":next, "timeout":2500, "rate_limit":150, "on_error":"AttackLoop",
            "pre_delay":0, "post_delay":delay
        });
    }
}

const TARGETS: [&str; 10] = [
    "SpreadUnit1",
    "SpreadUnit2",
    "SpreadUnit3",
    "SpreadSiege",
    "SpreadHero",
    "SpreadSpell1",
    "SpreadSpell2",
    "SpreadSpell3",
    "SpreadSpell4",
    "SpreadSpell5",
];

fn fixed_targets() -> crate::Result<Value> {
    let nodes: Value = serde_json::from_str(include_str!("../../assets/pipeline/left-spread.json"))?;
    let mut targets = json!({});
    for name in TARGETS {
        targets[name] = json!({"target": nodes[name]["target"]});
    }
    Ok(targets)
}

fn evaluate(frame: &[u8]) -> (Placement, Option<Value>) {
    let buildings = storage_vision::detect(frame);
    if buildings.is_empty() {
        return (Placement::fallback("未可靠识别多类仓库", 0), None);
    }
    let boundary = boundary::analyze(frame);
    let plan = match formation::select(&buildings, boundary.as_ref()) {
        Ok(plan) => plan,
        Err(reason) => return (Placement::fallback(&reason, buildings.len()), None),
    };
    let mut targets = json!({});
    let main = plan.units[1];
    let clicks = plan.units.into_iter().chain([main, main]).chain(plan.spells);
    for (name, point) in TARGETS.into_iter().zip(clicks) {
        targets[name] = json!({"target": point});
    }
    let placement = Placement {
        side: Some(plan.side),
        reason: plan.reason,
        points: plan.units.into(),
        warehouses: buildings.len(),
    };
    (placement, Some(targets))
}

/// For replay on a confirmed preparation image only. This is a single-frame
/// diagnostic, so it neither confirms stability nor issues commands.
pub fn preview(image: &MaaImageBuffer) -> Option<Placement> {
    Some(evaluate(pixels(image)?).0)
}

fn pixels(image: &MaaImageBuffer) -> Option<&[u8]> {
    if (image.width() as u32, image.height() as u32) != MATCH_SIZE || image.channels() != 3 {
        return None;
    }
    image.raw_data().filter(|frame| frame.len() == 1280 * 720 * 3)
}

/// Sample the central play field only. Discard the full screenshot immediately.
/// Animations in a few towers are normal, movement across the whole field is not.
fn sample(frame: &[u8]) -> Vec<u8> {
    let mut values = Vec::with_capacity(90 * 40);
    for y in (144..464).step_by(8) {
        for x in (280..1000).step_by(8) {
            let i = (1280 * y + x) * 3;
            values.push(((frame[i] as u16 + 2 * frame[i + 1] as u16 + frame[i + 2] as u16) / 4) as u8);
        }
    }
    values
}

fn settled(before: &[u8], now: &[u8]) -> bool {
    let mut changed = 0;
    let mut total = 0;
    for (a, b) in before.iter().zip(now) {
        let diff = a.abs_diff(*b);
        changed += usize::from(diff > 25);
        total += usize::from(diff);
    }
    changed * 10 < now.len() && total < 7 * now.len()
}

#[derive(Default)]
struct Camera {
    task: i64,
    previous: Option<Vec<u8>>,
    movements: u8,
    fallback: Option<Placement>,
}

impl Camera {
    fn inspect(&mut self, task: i64, frame: &[u8]) {
        *self = Self {
            task,
            previous: Some(sample(frame)),
            ..Self::default()
        };
    }

    fn confirm(&mut self, frame: &[u8], preparation: bool) -> Option<(Placement, Option<Value>)> {
        if !preparation {
            return Some((Placement::fallback("战斗已开始，无法复核准备页红线", 0), None));
        }
        let now = sample(frame);
        let previous = self.previous.replace(now)?;
        if settled(&previous, self.previous.as_deref()?) {
            return Some(evaluate(frame));
        }
        self.movements += 1;
        (self.movements >= 3).then(|| (Placement::fallback("缩放后画面仍在移动", 0), None))
    }
}

fn battle_ready(context: &Context, image: &MaaImageBuffer) -> bool {
    context
        .run_recognition_direct(
            "TemplateMatch",
            r#"{"template":["Surrender/Cn.png","Surrender/En.png"],"roi":[20,483,218,107],"threshold":0.95}"#,
            image,
        )
        .ok()
        .flatten()
        .is_some_and(|result| result.hit)
}

pub(crate) fn register(resource: &Resource) -> crate::Result<Latest> {
    let camera = Mutex::new(Camera::default());
    let fixed = fixed_targets()?.to_string();
    let placement = Latest::default();
    let latest = placement.clone();
    resource.register_custom_recognition(
        "SmartPlacement",
        Box::new(FnRecognition::new(move |context, args| {
            let frame = pixels(args.image)?;
            let mut state = camera.lock().ok()?;
            if args.node_name == "SmartReset" {
                *state = Camera::default();
                *latest.lock().ok()? = None;
                // A resident task can fight multiple opponents. Undo *every*
                // previous target before the camera is moved for another one.
                context.override_pipeline(&fixed).ok()?;
                return Some((*args.roi, "{}".to_string()));
            }
            let preparation = crate::loot::preparation(context, args.image);
            if !preparation && !battle_ready(context, args.image) {
                // Clouds, a dialog or a village cannot authorize a tap. Also
                // force a fresh comparison after the obstruction disappears.
                state.previous = None;
                return None;
            }
            match args.node_name {
                "SmartInspect" => state.inspect(args.task_id, frame),
                "SmartConfirm" if state.task == args.task_id => {
                    let (report, targets) = state.confirm(frame, preparation)?;
                    if let Some(targets) = targets {
                        context.override_pipeline(&targets.to_string()).ok()?;
                        if !context.override_next(args.node_name, &["Deploy"]).ok()? {
                            return None;
                        }
                        *latest.lock().ok()? = Some(report);
                    } else {
                        if !context
                            .override_next(
                                args.node_name,
                                &[
                                    "ConnectionLostRetry",
                                    "BattleResultException",
                                    "ReturnHome",
                                    "SmartFallback",
                                ],
                            )
                            .ok()?
                        {
                            return None;
                        }
                        state.fallback = Some(report);
                    }
                    state.previous = None;
                }
                "SmartFallback" if state.task == args.task_id => {
                    let report = state.fallback.take()?;
                    *latest.lock().ok()? = Some(report);
                }
                _ => return None,
            }
            Some((*args.roi, "{}".into()))
        })),
    )?;
    Ok(placement)
}

#[cfg(test)]
#[path = "adaptive_tests.rs"]
mod tests;
