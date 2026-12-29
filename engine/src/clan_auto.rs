//! Optional visit between the storage decision and the ordinary village attack.
//! Reuse the farming controller and never replace a running challenge.
use crate::{
    clan_counters, clan_detail, clan_entry,
    clan_games::{self, Report},
    clan_icons,
};
use maa_framework::{
    common::Rect,
    context::Context,
    custom::{FnRecognition, RecognitionArgs},
    resource::Resource,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub message: String,
    pub updated_at: u64,
    pub report: Option<Report>,
}
type Latest = Arc<Mutex<Option<Status>>>;

pub(crate) struct Automation {
    pub enabled: bool,
    latest: Latest,
}

#[derive(Default)]
struct Visit {
    task: i64,
    opened: Option<Instant>,
    scrolled: bool,
    selected: Option<Candidate>,
    confirmed: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Candidate {
    rect: [i32; 4],
    icon: String,
    points: u32,
    title: String,
}

fn ocr(ctx: &Context, args: &RecognitionArgs, roi: [i32; 4]) -> Option<String> {
    let result = ctx
        .run_recognition_direct("OCR", &json!({"roi":roi,"threshold":0.7}).to_string(), args.image)
        .ok()??;
    let [item] = result.detail["filtered"].as_array()?.as_slice() else {
        return None;
    };
    (item["score"].as_f64()? >= 0.7).then_some(item["text"].as_str()?.split_whitespace().collect())
}

fn board(ctx: &Context, args: &RecognitionArgs, frame: &[u8]) -> Option<(Report, Option<Candidate>, bool)> {
    clan_entry::board_close(frame)?;
    let (mut report, tiles) = clan_games::inspect(frame, false).ok()?;
    if report.remaining_minutes.is_none() {
        report.remaining_minutes = ocr(ctx, args, [126, 562, 248, 39]).and_then(|s| clan_counters::parse_remaining(&s));
    }
    let eligible = report.remaining_minutes.is_some_and(|n| n > 0)
        && report
            .personal
            .zip(report.personal_goal)
            .is_some_and(|(n, goal)| n < goal)
        && !tiles.iter().any(|t| t.active)
        && tiles.iter().any(|t| t.available);
    let candidate = report.tasks.iter().zip(&tiles).find_map(|(task, tile)| {
        if !eligible || !task.recommended || !tile.available {
            return None;
        }
        Some(Candidate {
            rect: tile.rect,
            icon: clan_icons::identify(frame, tile.rect, task.points)?,
            points: task.points?,
            title: task.title.clone(),
        })
    });
    Some((report, candidate, eligible))
}

impl Candidate {
    fn start(&self, ctx: &Context, args: &RecognitionArgs, frame: &[u8]) -> Option<[i32; 2]> {
        let [x, y, w, h] = clan_detail::start_button(frame, self.rect)?;
        if clan_counters::counter(frame, self.rect, false).0 != Some(self.points)
            || clan_icons::identify(frame, self.rect, Some(self.points))? != self.icon
        {
            return None;
        }
        let label = ocr(ctx, args, [x + 34, y + 24, 114, 48])?;
        matches!(label.as_str(), "开始" | "Start").then_some([x + w / 2, y + h / 2])
    }
}

fn publish(latest: &Latest, message: impl Into<String>, report: Option<Report>) {
    if let Ok(mut slot) = latest.lock() {
        let updated_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let report = report.or_else(|| slot.take().and_then(|s| s.report));
        *slot = Some(Status {
            message: message.into(),
            updated_at,
            report,
        });
    }
}

fn route(ctx: &Context, node: &str, next: &str) -> Option<[i32; 2]> {
    ctx.override_next(node, &["ConnectionLostRetry", next])
        .ok()?
        .then_some([0, 0])
}

impl Visit {
    fn visit(&mut self, ctx: &Context, args: &RecognitionArgs, latest: &Latest) -> Option<[i32; 2]> {
        if self.task != args.task_id {
            *self = Self {
                task: args.task_id,
                ..Default::default()
            };
        }
        if (args.image.width(), args.image.height(), args.image.channels()) != (1280, 720, 3) {
            return None;
        }
        let frame = args.image.raw_data()?;
        let node = args.node_name;
        match node {
            "ClanGamesOpen" => {
                if self.opened.is_some_and(|t| t.elapsed() < Duration::from_secs(25)) {
                    return None;
                }
                let Some(point) = clan_entry::village_entry(frame) else {
                    publish(latest, "未确认竞赛入口，继续挂机", None);
                    return None;
                };
                self.opened = Some(Instant::now());
                self.selected = None;
                self.scrolled = false;
                self.confirmed = false;
                publish(latest, "正在检查挑战", None);
                Some(point)
            }
            "ClanGamesCheck" | "ClanGamesVerify" => {
                let verifying = node == "ClanGamesVerify";
                let Some((report, candidate, eligible)) = board(ctx, args, frame) else {
                    clan_entry::board_close(frame)?;
                    publish(latest, "挑战列表未读清，继续挂机", None);
                    return route(ctx, node, "ClanGamesClose");
                };
                let mut next = "ClanGamesClose";
                let message = if let Some(active) = report.tasks.iter().find(|t| t.active) {
                    let accepted = verifying
                        && self
                            .selected
                            .as_ref()
                            .is_some_and(|s| s.title == active.title && Some(s.points) == active.points);
                    format!(
                        "{} · {} · {}",
                        if accepted { "已接取" } else { "进行中" },
                        active.title,
                        active.progress.as_deref().unwrap_or("进度未读清")
                    )
                } else if verifying {
                    "未确认接取结果，本轮不再点击".into()
                } else if let Some(task) = candidate {
                    next = "ClanGamesSelect";
                    let msg = format!("准备接取 · {} · {} 分", task.title, task.points);
                    self.selected = Some(task);
                    msg
                } else if eligible && !self.scrolled {
                    next = "ClanGamesMore";
                    "检查下方挑战".into()
                } else if report.remaining_minutes == Some(0) {
                    "竞赛剩余时间不足一分钟，暂不接取".into()
                } else if report.remaining_minutes.is_none() || report.personal.zip(report.personal_goal).is_none() {
                    "时间或积分未读清，暂不接取".into()
                } else {
                    report.note.clone()
                };
                publish(latest, message, Some(report));
                route(ctx, node, next)
            }
            "ClanGamesMore" if !self.scrolled => {
                let (_, candidate, eligible) = board(ctx, args, frame)?;
                if !eligible || candidate.is_some() {
                    return None;
                }
                self.scrolled = true;
                Some([0, 0])
            }
            "ClanGamesSelect" => {
                let task = self.selected.as_ref()?;
                if board(ctx, args, frame)?.1.as_ref() != Some(task) {
                    return None;
                }
                Some([task.rect[0] + 66, task.rect[1] + 65])
            }
            "ClanGamesInspect" => {
                let task = self.selected.as_ref()?;
                clan_detail::dismiss(frame)?;
                self.confirmed = clan_detail::bubble(frame, task.rect) && task.start(ctx, args, frame).is_some();
                if self.confirmed {
                    route(ctx, node, "ClanGamesAccept")
                } else {
                    publish(latest, "未确认免费开始按钮，跳过本轮", None);
                    route(ctx, node, "ClanGamesDismiss")
                }
            }
            "ClanGamesAccept" if self.confirmed => {
                let point = self.selected.as_ref()?.start(ctx, args, frame)?;
                self.confirmed = false;
                Some(point)
            }
            "ClanGamesDismiss" => clan_detail::dismiss(frame),
            "ClanGamesClose" => clan_entry::board_close(frame),
            "ClanGamesResume" => {
                let point = clan_entry::board_close(frame).or_else(|| clan_detail::dismiss(frame))?;
                publish(latest, "竞赛页面发生变化，返回村庄", None);
                Some(point)
            }
            _ => None,
        }
    }
}

impl Automation {
    pub fn register(resource: &Resource) -> crate::Result<Self> {
        let latest = Latest::default();
        let sink = latest.clone();
        let visit = Mutex::new(Visit::default());
        resource.register_custom_recognition(
            "ClanProgress",
            Box::new(FnRecognition::new(move |ctx, args| {
                let [x, y] = visit.lock().ok()?.visit(ctx, args, &sink)?;
                Some((
                    Rect {
                        x,
                        y,
                        width: 1,
                        height: 1,
                    },
                    "{}".into(),
                ))
            })),
        )?;
        Ok(Self { enabled: false, latest })
    }

    pub fn status(&self) -> Option<Status> {
        self.latest.lock().ok()?.clone()
    }

    pub fn prepare(&self, resource: &Resource, pipeline: &mut Value, stop_when_full: bool) -> crate::Result<()> {
        *self.latest.lock().unwrap() = None;
        if !self.enabled {
            return Ok(());
        }
        let raw = resource.get_node_data("AttackLoop")?.ok_or("缺少挂机入口")?;
        let mut entry: Value = serde_json::from_str(&raw)?;
        let next = entry["next"].as_array_mut().ok_or("缺少挂机分支")?;
        next.insert(0, json!("ClanGamesResume"));
        pipeline["AttackLoop"]["next"] = entry["next"].take();
        let gate = if stop_when_full {
            "StorageContinue"
        } else {
            "AttackStart"
        };
        // Preserve the whole storage branch (including its full-stop exit).
        // The old AttackStart match is stale by the time the board closes.
        pipeline[gate] = json!({
            "action":"DoNothing",
            "next":["ConnectionLostRetry","StarBonusClaim","ClanGamesOpen","ClanGamesBattle"],
            "pre_delay":0,"post_delay":150,"timeout":3500,"on_error":"AttackLoop"
        });
        for (node, action, next, delay) in [
            ("ClanGamesOpen", "Click", "ClanGamesCheck", 850),
            ("ClanGamesCheck", "DoNothing", "ClanGamesClose", 180),
            ("ClanGamesMore", "Swipe", "ClanGamesCheck", 750),
            ("ClanGamesSelect", "Click", "ClanGamesInspect", 600),
            ("ClanGamesInspect", "DoNothing", "ClanGamesDismiss", 160),
            ("ClanGamesAccept", "Click", "ClanGamesVerify", 1200),
            ("ClanGamesVerify", "DoNothing", "ClanGamesClose", 150),
            ("ClanGamesDismiss", "Click", "ClanGamesClose", 420),
            ("ClanGamesClose", "Click", "ClanGamesBattle", 700),
            ("ClanGamesResume", "Click", "AttackLoop", 700),
        ] {
            pipeline[node] = json!({"recognition":"Custom","custom_recognition":"ClanProgress","action":action,
                "next":["ConnectionLostRetry",next],"post_delay":delay,"pre_delay":0,"timeout":3500,"rate_limit":200,"on_error":"AttackLoop"});
        }
        pipeline["ClanGamesMore"]["begin"] = json!([910, 478, 1, 1]);
        pipeline["ClanGamesMore"]["end"] = json!([910, 195, 1, 1]);
        pipeline["ClanGamesMore"]["duration"] = json!(480);
        pipeline["ClanGamesResume"]["next"] = json!("AttackLoop");
        pipeline["ClanGamesBattle"] = json!({"recognition":"TemplateMatch","template":"AttackStart","green_mask":true,
            "roi":[33,543,178,176],"threshold":0.90,"action":"Click","next":["ConnectionLostRetry","StarBonusClaim","FindMatch"],"timeout":3000,"on_error":"AttackLoop"});
        Ok(())
    }
}
