//! Filter opponents before deployment, using their advertised available loot.
use maa_framework::{custom::FnRecognition, resource::Resource};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub(crate) fn preparation(
    context: &maa_framework::context::Context,
    image: &maa_framework::buffer::MaaImageBuffer,
) -> bool {
    context
        .run_recognition_direct(
            "TemplateMatch",
            r#"{"template":"Next","green_mask":true,"roi":[1005,440,253,146],"threshold":0.9}"#,
            image,
        )
        .ok()
        .flatten()
        .is_some_and(|result| result.hit)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LootFilter {
    pub enabled: bool,
    pub adapt_to_storage: bool,
    pub min_gold: u64,
    pub min_elixir: u64,
    pub min_dark: u64,
    pub min_gold_elixir: u64,
    pub match_any: bool,
    pub max_skips: u32,
}
impl Default for LootFilter {
    fn default() -> Self {
        Self {
            enabled: false,
            adapt_to_storage: false,
            min_gold: 0,
            min_elixir: 0,
            min_dark: 0,
            min_gold_elixir: 1_000_000,
            match_any: true,
            max_skips: 30,
        }
    }
}
impl LootFilter {
    pub fn validate(&self) -> crate::Result<()> {
        if self.max_skips == 0
            || self.max_skips > 1000
            || [self.min_gold, self.min_elixir, self.min_dark, self.min_gold_elixir]
                .iter()
                .any(|v| *v > 1_000_000_000)
        {
            return Err("收益门槛需为 0～10 亿的整数，连续跳过上限需为 1～1000".into());
        }
        Ok(())
    }
    fn accepts(&self, loot: [u64; 3], room: Option<[u64; 3]>) -> bool {
        let mut thresholds = [self.min_gold, self.min_elixir, self.min_dark, self.min_gold_elixir];
        // An already full resource contributes neither a condition nor a
        // windfall to the combined threshold. Preserve raw loot for the UI.
        let mut loot = loot;
        if let Some(room) = room.filter(|_| self.adapt_to_storage) {
            // In "any" mode filling the last few units should not win over
            // a configured resource that still has room for a full haul.
            let space = [room[0], room[1], room[2], room[0].saturating_add(room[1])];
            if self.match_any && thresholds.iter().zip(space).any(|(&min, free)| min > 0 && free >= min) {
                for (min, free) in thresholds.iter_mut().zip(space) {
                    if free < *min {
                        *min = 0;
                    }
                }
            }
            for i in 0..3 {
                thresholds[i] = thresholds[i].min(room[i]);
                loot[i] = loot[i].min(room[i]);
            }
            thresholds[3] = thresholds[3].min(room[0].saturating_add(room[1]));
        }
        let values = [loot[0], loot[1], loot[2], loot[0].saturating_add(loot[1])];
        let enabled: Vec<_> = values
            .iter()
            .zip(thresholds)
            .filter(|(_, min)| *min > 0)
            .map(|(v, min)| *v >= min)
            .collect();
        enabled.is_empty()
            || if self.match_any {
                enabled.iter().any(|v| *v)
            } else {
                enabled.iter().all(|v| *v)
            }
    }
}

pub fn apply_override(pipeline: &mut Value, filter: &LootFilter) {
    if !filter.enabled {
        return;
    }
    let accept_next = pipeline["FindNext"]["next"].as_str().unwrap_or("SlideLeft").to_owned();
    // Clouds can reveal End Battle before Next. A new search must wait for
    // Next. AttackLoop still handles resuming a battle after a timeout.
    pipeline["AttackStartAgain"]["next"] = json!(["ConnectionLostRetry", "FindNext"]);
    pipeline["FindNext"] = json!({"next":"LootCheck"});
    pipeline["LootCheck"] = json!({"custom_recognition_param":{"filter":filter,"accept_next":accept_next}});
}

// 战利品三行的 Y 随对手名/徽章行数变化，固定 ROI 会错位读到空行。
// 一次 OCR 整个面板，按行聚类（同一行可能拆成多框）再按 Y 取金/水/黑。
fn panel_loot(detail: &Value) -> Option<[u64; 3]> {
    let mut boxes: Vec<(i64, i64, String)> = Vec::new();
    for item in detail["filtered"].as_array()? {
        if item["score"].as_f64()? < 0.6 {
            continue;
        }
        let Some(rect) = item["box"].as_array().filter(|r| r.len() == 4) else {
            continue;
        };
        let (Some(x), Some(y), Some(h)) = (rect[0].as_i64(), rect[1].as_i64(), rect[3].as_i64()) else {
            continue;
        };
        let Some(text) = item["text"].as_str() else { continue };
        boxes.push((y + h / 2, x, text.to_owned()));
    }
    boxes.sort_by_key(|(y, _, _)| *y);
    let mut lines: Vec<(i64, Vec<(i64, String)>)> = Vec::new();
    for (y, x, text) in boxes {
        match lines.last_mut() {
            Some((ly, acc)) if (y - *ly).abs() <= 10 => {
                acc.push((x, text));
            }
            _ => lines.push((y, vec![(x, text)])),
        }
    }
    let values: Vec<u64> = lines
        .into_iter()
        .filter_map(|(_, mut parts)| {
            parts.sort_by_key(|(x, _)| *x);
            let text = parts.into_iter().map(|(_, text)| text).collect::<String>();
            crate::storage::number(&text)
        })
        .filter(|v| *v <= 1_000_000_000)
        .collect();
    (values.len() == 3).then(|| [values[0], values[1], values[2]])
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LootDecision {
    Attack,
    Retry,
    Skip,
    Unreadable,
    SkipLimit,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpponentLoot {
    pub amounts: Option<[u64; 3]>,
    pub decision: LootDecision,
    pub skips: u32,
    pub max_skips: u32,
    pub room: Option<[u64; 3]>,
    pub advice: Option<crate::scouting::ScoutAdvice>,
    // Per-task counters travel with the latest reading so polling it twice
    // cannot double count, and several reads within one poll are all included.
    #[serde(skip)]
    pub attempts: usize,
    #[serde(skip)]
    pub reads: usize,
}

pub type LootReading = Arc<Mutex<Option<OpponentLoot>>>;

#[derive(Default)]
struct Search {
    task_id: i64,
    skips: u32,
    misses: u32,
    attempts: usize,
    reads: usize,
}

impl Search {
    fn decide(
        &mut self,
        task_id: i64,
        filter: &LootFilter,
        loot: Option<[u64; 3]>,
        room: Option<[u64; 3]>,
    ) -> LootDecision {
        if self.task_id != task_id {
            *self = Self {
                task_id,
                ..Self::default()
            };
        }
        self.attempts += 1;
        self.reads += usize::from(loot.is_some());
        if loot.is_none() {
            self.misses += 1;
            if self.misses < 3 {
                return LootDecision::Retry;
            }
        }
        self.misses = 0;
        if loot.is_some_and(|values| filter.accepts(values, room)) {
            self.skips = 0;
            return LootDecision::Attack;
        }
        if self.skips >= filter.max_skips {
            return LootDecision::SkipLimit;
        }
        self.skips += 1;
        if loot.is_some() {
            LootDecision::Skip
        } else {
            LootDecision::Unreadable
        }
    }
}

pub(crate) fn register(resource: &Resource, storage: crate::storage::CapacityCache) -> crate::Result<LootReading> {
    let reading = LootReading::default();
    let latest = reading.clone();
    let search = Mutex::new(Search::default());
    resource.register_custom_recognition(
        "AvailableLoot",
        Box::new(FnRecognition::new(move |context, args| {
            let param: Value = serde_json::from_str(args.param).ok()?;
            let filter: LootFilter = serde_json::from_value(param["filter"].clone()).ok()?;
            filter.validate().ok()?;
            let accept = param["accept_next"].as_str()?;
            if args.image.width() != 1280 || args.image.height() != 720 {
                return None;
            }
            // 换人过渡、断线弹窗和已开战都可能没有“下一个”，交给主循环重新判定。
            if !preparation(context, args.image) {
                if !context.override_next(args.node_name, &["AttackLoop"]).ok()? {
                    return None;
                }
                search.lock().ok()?.misses = 0;
                return Some((*args.roi, json!({"loot":null,"next":"AttackLoop"}).to_string()));
            }
            let panel = context
                .run_recognition_direct(
                    "OCR",
                    &json!({"roi":[90,70,180,160],"only_rec":false,"threshold":0.6}).to_string(),
                    args.image,
                )
                .ok()
                .flatten();
            let loot = panel.as_ref().and_then(|result| panel_loot(&result.detail));
            let room = if filter.adapt_to_storage {
                storage.remaining_room()
            } else {
                None
            };
            let mut state = search.lock().ok()?;
            let decision = state.decide(args.task_id, &filter, loot, room);
            let next = match decision {
                LootDecision::Attack => accept,
                LootDecision::Retry => "LootRetry",
                LootDecision::Skip => "LootSkip",
                LootDecision::Unreadable => "LootReadFailed",
                LootDecision::SkipLimit => "LootSkipLimit",
            };
            if !context.override_next(args.node_name, &[next]).ok()? {
                return None;
            }
            *latest.lock().ok()? = Some(OpponentLoot {
                amounts: loot,
                room,
                advice: if matches!(decision, LootDecision::Attack) && accept != "SmartReset" {
                    crate::scouting::analyze_preparation(args.image)
                } else {
                    None
                },
                decision,
                skips: state.skips,
                max_skips: filter.max_skips,
                attempts: state.attempts,
                reads: state.reads,
            });
            Some((
                *args.roi,
                json!({"loot":loot,"skips":state.skips,"next":next}).to_string(),
            ))
        })),
    )?;
    Ok(reading)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_every_panel_attempt_including_terminal_skip_limit() {
        let mut search = Search::default();
        let filter = LootFilter {
            max_skips: 1,
            ..Default::default()
        };
        search.decide(1, &filter, Some([1; 3]), None);
        for _ in 0..2 {
            assert!(matches!(search.decide(1, &filter, None, None), LootDecision::Retry));
        }
        assert!(matches!(search.decide(1, &filter, None, None), LootDecision::SkipLimit));
        assert_eq!((search.attempts, search.reads), (4, 1));
        search.decide(2, &filter, Some([1; 3]), None);
        assert!(matches!(
            search.decide(2, &filter, Some([1; 3]), None),
            LootDecision::SkipLimit
        ));
        assert_eq!((search.attempts, search.reads), (2, 2));
    }

    #[test]
    fn adapting_is_opt_in_and_never_uses_unknown_storage() {
        let mut filter: LootFilter = serde_json::from_value(json!({
            "enabled": true, "matchAny": false, "minGold": 500000,
            "minElixir": 500000, "minDark": 5000, "minGoldElixir": 1000000
        }))
        .unwrap();
        let room = Some([0, 125_000, 38]);
        assert!(!filter.adapt_to_storage);
        assert!(!filter.accepts([0, 125_000, 38], room));
        filter.adapt_to_storage = true;
        assert!(!filter.accepts([0, 125_000, 38], None));
        assert!(!filter.accepts([0, 125_000, 37], room));
        assert!(filter.accepts([0, 125_000, 38], room));
        assert!(!filter.accepts([0, 125_000, 38], Some([999_999; 3])));
        assert!(filter.accepts([0, 0, 38], Some([0, 0, 38])));
    }

    #[test]
    fn full_gold_cannot_satisfy_any_or_combined_conditions() {
        let filter = LootFilter {
            adapt_to_storage: true,
            min_gold: 500_000,
            min_dark: 5_000,
            ..Default::default()
        };
        let room = Some([0, 1_500_000, 10_000]);
        assert!(!filter.accepts([2_000_000, 999_999, 4_999], room));
        assert!(filter.accepts([0, 1_000_000, 4_999], room));
        assert!(filter.accepts([0, 1, 5_000], room));
        // A partial warehouse contributes only its remaining room to the sum.
        assert!(!filter.accepts([900_000, 100_000, 0], Some([0, 900_000, 20_000])));
        let combined = LootFilter { min_gold: 0, ..filter };
        assert!(!combined.accepts([900_000, 100_000, 0], Some([1, 900_000, 20_000])));
    }

    #[test]
    fn a_tiny_remainder_does_not_win_over_a_full_haul() {
        let filter = LootFilter {
            adapt_to_storage: true,
            min_gold: 500_000,
            min_dark: 5_000,
            min_gold_elixir: 0,
            ..Default::default()
        };
        assert!(!filter.accepts([900_000, 0, 38], Some([1, 0, 9000])));
        assert!(filter.accepts([0, 0, 5000], Some([1, 0, 9000])));
        assert!(filter.accepts([1, 0, 0], Some([1, 0, 38])));
        assert!(filter.accepts([900_000, 0, 38], None));
        let all = LootFilter {
            match_any: false,
            ..filter
        };
        assert!(!all.accepts([0, 0, 5000], Some([1, 0, 9000])));
        assert!(all.accepts([1, 0, 5000], Some([1, 0, 9000])));
    }

    #[test]
    fn empty_reads_retry_then_share_the_skip_budget_and_recover() {
        use LootDecision::*;
        let mut search = Search::default();
        let filter = LootFilter {
            max_skips: 2,
            ..Default::default()
        };
        assert!(matches!(search.decide(1, &filter, None, None), Retry));
        assert!(matches!(search.decide(1, &filter, None, None), Retry));
        assert_eq!(search.skips, 0);
        assert!(matches!(search.decide(1, &filter, None, None), Unreadable));
        assert!(matches!(search.decide(1, &filter, Some([1; 3]), None), Skip));
        assert!(matches!(search.decide(1, &filter, Some([1; 3]), None), SkipLimit));
        assert_eq!(search.skips, 2);
        assert!(matches!(search.decide(1, &filter, Some([500_000; 3]), None), Attack));
        assert_eq!(search.skips, 0);
        assert!(matches!(search.decide(1, &filter, None, None), Retry));
        assert!(matches!(search.decide(2, &filter, None, None), Retry));
        assert_eq!(search.misses, 1);
    }

    #[test]
    fn thresholds_support_any_all_zero_and_exact_boundary() {
        let mut f = LootFilter {
            min_dark: 8000,
            ..Default::default()
        };
        assert!(f.accepts([500_000, 500_000, 0], None));
        assert!(f.accepts([0, 0, 8000], None));
        assert!(!f.accepts([499_999, 500_000, 7999], None));
        f.match_any = false;
        assert!(!f.accepts([500_000, 500_000, 7999], None));
        assert!(f.accepts([500_000, 500_000, 8000], None));
        f.min_gold_elixir = 0;
        f.min_dark = 0;
        assert!(f.accepts([0, 0, 0], None));
    }
    #[test]
    fn filtered_search_waits_for_next_instead_of_resuming_a_battle() -> crate::Result<()> {
        let main = crate::pipeline::load(include_str!("../../assets/pipeline/main.json"))?;
        let loot = crate::pipeline::load(include_str!("../../assets/pipeline/loot.json"))?;
        let mut pipeline = crate::Strategy::default().pipeline_override();
        apply_override(
            &mut pipeline,
            &LootFilter {
                enabled: true,
                ..Default::default()
            },
        );
        for (entry, base) in [("AttackStartAgain", &main), ("LootSkip", &loot)] {
            let next = pipeline[entry].get("next").unwrap_or(&base[entry]["next"]);
            assert_eq!(next, &json!(["ConnectionLostRetry", "FindNext"]), "{entry}");
            assert_eq!(base[entry]["on_error"], "AttackLoop");
        }
        assert!(main["AttackLoop"]["next"]
            .as_array()
            .unwrap()
            .contains(&json!("BattleReady")));
        Ok(())
    }

    #[test]
    fn village_is_not_recorded_as_an_opponent() -> crate::Result<()> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let runner = crate::Runner::connect(&root.join("assets"), crate::DeviceTarget::Headless, None)?;
        let trial = crate::trial::trial_node(
            runner.resource(),
            runner.tasker(),
            runner.bus(),
            "LootCheck",
            include_bytes!("../../tests/fixtures/frames/0040-VillageAttackStart.png"),
            None,
            None,
        )?;
        // LootCheck redirects to AttackLoop even if the SDK returns Some(hit=false).
        assert!(trial.hit, "{}", trial.summary());
        assert!(runner.latest_loot().is_none());
        Ok(())
    }

    #[test]
    fn english_opponent_loot_is_read_after_the_clouds_clear() -> crate::Result<()> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let runner = crate::Runner::connect(&root.join("assets"), crate::DeviceTarget::Headless, None)?;
        let trial = crate::trial::trial_node(
            runner.resource(),
            runner.tasker(),
            runner.bus(),
            "LootCheck",
            include_bytes!("../../tests/fixtures/frames/0073-OpponentEn.png"),
            None,
            None,
        )?;
        assert!(trial.hit, "{}", trial.summary());
        assert_eq!(
            runner.latest_loot().unwrap().amounts,
            Some([729_599, 1_238_526, 15_189])
        );
        Ok(())
    }
    #[test]
    fn filtering_preserves_the_camera_preset_and_resume_path() {
        for strategy in [
            crate::Strategy::SpellsFirst,
            crate::Strategy::LeftSpread,
            crate::Strategy::AirProbe,
        ] {
            let mut data = strategy.pipeline_override();
            let before = data["BattleReady"].clone();
            apply_override(
                &mut data,
                &LootFilter {
                    enabled: true,
                    ..Default::default()
                },
            );
            assert_eq!(data["BattleReady"], before);
            assert_eq!(data["FindNext"]["next"], "LootCheck");
            assert_eq!(
                data["LootCheck"]["custom_recognition_param"]["accept_next"],
                "SpreadZoom"
            );
        }
        assert!(LootFilter {
            max_skips: 0,
            ..Default::default()
        }
        .validate()
        .is_err());
    }
    #[test]
    fn panel_loot_tolerates_shifted_rows_split_boxes_and_the_label() {
        let item = |x, y, w, h, score, text: &str| json!({"box":[x,y,w,h],"score":score,"text":text});
        let detail = |ys: [i64; 3]| {
            json!({"filtered":[
                item(101, ys[0] - 24, 117, 17, 0.99, "可获得的战利品"),
                item(98, ys[0], 109, 21, 0.99, "1820646"),
                item(96, ys[1], 120, 26, 0.99, "1900646"),
                item(100, ys[2], 76, 24, 0.99, "11728"),
            ]})
        };
        for ys in [[92, 127, 168], [103, 142, 180], [80, 118, 156]] {
            assert_eq!(panel_loot(&detail(ys)), Some([1_820_646, 1_900_646, 11_728]));
        }
        // 同一行被拆成两框时按 X 拼接。
        let split = json!({"filtered":[
            item(98, 92, 50, 21, 0.99, "1820"),
            item(150, 90, 59, 21, 0.99, "646"),
            item(96, 127, 120, 26, 0.99, "1900646"),
            item(100, 168, 76, 24, 0.99, "11728"),
        ]});
        assert_eq!(panel_loot(&split), Some([1_820_646, 1_900_646, 11_728]));
        // 缺行 / 低置信度 / 多出一行数字都判读取失败，而不是猜一个值。
        let missing = json!({"filtered":[
            item(98, 92, 109, 21, 0.99, "1820646"),
            item(96, 127, 120, 26, 0.99, "1900646"),
        ]});
        assert_eq!(panel_loot(&missing), None);
        let low = json!({"filtered":[
            item(98, 92, 109, 21, 0.99, "1820646"),
            item(96, 127, 120, 26, 0.99, "1900646"),
            item(100, 168, 76, 24, 0.5, "11728"),
        ]});
        assert_eq!(panel_loot(&low), None);
        let extra = json!({"filtered":[
            item(98, 92, 109, 21, 0.99, "1820646"),
            item(96, 127, 120, 26, 0.99, "1900646"),
            item(100, 168, 76, 24, 0.99, "11728"),
            item(100, 205, 76, 24, 0.99, "999"),
        ]});
        assert_eq!(panel_loot(&extra), None);
    }
}
