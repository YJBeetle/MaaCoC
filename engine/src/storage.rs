//! Compare village resource counters with the capacity tooltip, never a bar estimate.
use maa_framework::{custom::FnRecognition, resource::Resource};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceReading {
    pub current: Option<u64>,
    pub capacity: Option<u64>,
    pub read_at: Option<f64>,
    pub current_failed: bool,
    pub capacity_failed: bool,
}

fn read_time() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

#[derive(Clone, Default)]
pub(crate) struct CapacityCache(Arc<Mutex<[Option<u64>; 3]>>, Arc<Mutex<[Option<ResourceReading>; 3]>>);

impl CapacityCache {
    pub fn readings(&self) -> [Option<ResourceReading>; 3] {
        *self.1.lock().unwrap()
    }

    /// Only a recent, complete village check can relax the loot thresholds.
    /// Historical readings kept for display and failed OCR must not do so.
    pub(crate) fn remaining_room(&self) -> Option<[u64; 3]> {
        let mut room = [0; 3];
        let now = read_time();
        for (slot, reading) in room.iter_mut().zip(self.readings()) {
            let reading = reading?;
            if reading.current_failed || reading.capacity_failed || !(0.0..=120.0).contains(&(now - reading.read_at?)) {
                return None;
            }
            // A reward can overflow a warehouse. Avoid interpreting an ambiguous
            // overflow (or an OCR digit error) as a reason to drop a threshold.
            *slot = reading.capacity?.checked_sub(reading.current?)?;
        }
        // Only the separate fresh tooltip confirmation can stop the task.
        (room != [0; 3]).then_some(room)
    }
    fn observe(&self, index: usize, current: Option<u64>, capacity: Option<u64>, check_capacity: bool) {
        if let Some(max) = capacity {
            self.0.lock().unwrap()[index] = Some(max);
        }
        let max = self.0.lock().unwrap()[index];
        let mut readings = self.1.lock().unwrap();
        let reading = readings[index].get_or_insert(ResourceReading {
            current: None,
            capacity: max,
            read_at: None,
            current_failed: false,
            capacity_failed: false,
        });
        reading.current_failed = current.is_none();
        if let Some(value) = current {
            reading.current = Some(value);
            reading.read_at = Some(read_time());
        }
        reading.capacity = max;
        if check_capacity {
            reading.capacity_failed = capacity.is_none();
        }
    }

    pub fn reset(&self) {
        *self.0.lock().unwrap() = [None; 3];
        *self.1.lock().unwrap() = [None; 3];
    }
}

fn below_capacity(current: Option<u64>, capacity: Option<u64>) -> bool {
    current.zip(capacity).is_some_and(|(current, max)| current < max)
}

pub(crate) fn number(text: &str) -> Option<u64> {
    let grouped: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if grouped.contains(['.', ',', '-']) {
        let groups: Vec<_> = grouped.split(['.', ',', '-']).collect();
        // OCR sometimes drops a grouping separator (31.000000) or reads it as '-'.
        // Require complete three-digit groups; never accept decimal fractions.
        if groups[0].is_empty()
            || groups
                .iter()
                .skip(1)
                .any(|g| g.is_empty() || !g.len().is_multiple_of(3))
        {
            return None;
        }
    }
    let compact: String = grouped
        .chars()
        .filter(|c| *c != ',' && *c != '.' && *c != '-')
        .collect();
    if compact.is_empty() || !compact.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    compact.parse().ok()
}

fn is_capacity_label(text: &str) -> bool {
    let label = text.trim().trim_end_matches([':', '：']).trim_end();
    label == "最大储量" || label.eq_ignore_ascii_case("max")
}

fn capacity(text: &str) -> Option<u64> {
    let (label, amount) = text.split_once([':', '：'])?;
    if !is_capacity_label(label) {
        return None;
    }
    number(amount).filter(|v| (1_000..=1_000_000_000).contains(v))
}

fn ocr_number(item: &Value) -> Option<u64> {
    if item.get("score")?.as_f64()? < 0.9 {
        return None;
    }
    number(item.get("text")?.as_str()?)
}

// Never compact a list of successful reads: a missing elixir must not become dark elixir.
fn counter_values(detail: &Value) -> [Option<u64>; 3] {
    [38, 87, 136].map(|center| {
        let mut parts = Vec::new();
        for item in detail["filtered"].as_array()? {
            let rect = item["box"].as_array()?;
            let y = rect.get(1)?.as_i64()? + rect.get(3)?.as_i64()? / 2;
            if (y - center).abs() > 10 {
                continue;
            }
            let x = rect.first()?.as_i64()?;
            let right = x + rect.get(2)?.as_i64()?;
            let text = item["text"].as_str()?;
            ocr_number(item)?;
            parts.push((x, right, text));
        }
        parts.sort_by_key(|p| p.0);
        let right = parts.last()?.1;
        if !(1160..=1185).contains(&right) {
            return None;
        }
        let mut digits = String::new();
        for (i, &(x, _, text)) in parts.iter().enumerate() {
            let group: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
            // OCR can split a counter at the boundary between a filled and
            // empty bar. Join only adjacent, complete thousands groups.
            if i > 0 && (!(0..=12).contains(&(x - parts[i - 1].1)) || !group.len().is_multiple_of(3)) {
                return None;
            }
            digits.push_str(&group);
        }
        digits.parse().ok()
    })
}

// Require the maximum-capacity label and a number on its row.
fn capacity_value(detail: &Value) -> Option<u64> {
    let items = detail["filtered"].as_array()?;
    let mut values = Vec::new();
    for label in items {
        if label["score"].as_f64()? < 0.9 {
            continue;
        }
        let text = label["text"].as_str()?;
        if let Some(value) = capacity(text) {
            values.push(value);
            continue;
        }
        if !is_capacity_label(text) {
            continue;
        }
        let rect = label["box"].as_array()?;
        let right = rect[0].as_i64()? + rect[2].as_i64()?;
        let center = rect[1].as_i64()? + rect[3].as_i64()? / 2;
        for amount in items {
            let Some(value) = ocr_number(amount) else {
                continue;
            };
            let r = amount["box"].as_array()?;
            let y = r[1].as_i64()? + r[3].as_i64()? / 2;
            if r[0].as_i64()? >= right - 12 && (y - center).abs() <= 6 && (1_000..=1_000_000_000).contains(&value) {
                values.push(value);
            }
        }
    }
    (values.len() == 1).then(|| values[0])
}

fn read_counters(
    context: &maa_framework::context::Context,
    image: &maa_framework::buffer::MaaImageBuffer,
) -> [Option<u64>; 3] {
    let params = json!({"roi":[1020,15,165,180],"only_rec":false,"threshold":0.9});
    context
        .run_recognition_direct("OCR", &params.to_string(), image)
        .ok()
        .flatten()
        .map(|result| counter_values(&result.detail))
        .unwrap_or([None; 3])
}

fn read_capacity(
    context: &maa_framework::context::Context,
    image: &maa_framework::buffer::MaaImageBuffer,
    index: usize,
) -> Option<u64> {
    // Crop the opaque tooltip to its first row, including the label and value.
    let row_top = [55, 105, 155][index];
    let params = json!({"roi":[832,row_top,400,42],"only_rec":false,"threshold":0.9});
    context
        .run_recognition_direct("OCR", &params.to_string(), image)
        .ok()
        .flatten()
        .and_then(|result| capacity_value(&result.detail))
}

pub(crate) fn register(resource: &Resource) -> crate::Result<CapacityCache> {
    let cache = CapacityCache::default();
    let missing = cache.clone();
    resource.register_custom_recognition(
        "ResourceCapacityMissing",
        Box::new(FnRecognition::new(move |_, args| {
            missing
                .0
                .lock()
                .unwrap()
                .iter()
                .any(Option::is_none)
                .then(|| (*args.roi, "{}".to_owned()))
        })),
    )?;
    let observed = cache.clone();
    resource.register_custom_recognition(
        "ResourceCapacity",
        Box::new(FnRecognition::new(move |context, args| {
            let param: Value = serde_json::from_str(args.param).ok()?;
            let index = param["resource"].as_u64()? as usize;
            if index >= 3 {
                return None;
            }
            let width = args.image.width();
            if args.image.height() != 720 || width != 1280 {
                observed.observe(index, None, None, true);
                return None;
            }
            let current = read_counters(context, args.image)[index];
            let max = read_capacity(context, args.image, index);
            let known = current.zip(max);
            observed.observe(index, current, max, true);
            if let Some((current, max)) = known {
                eprintln!("仓库检查 {}: {current}/{max}", ["金币", "圣水", "黑油"][index]);
            }
            let hit = match param["state"].as_str()? {
                // Populate the status panel even when another resource is not
                // full. A failed read continues; it must never confirm full.
                "read" => true,
                "full" => known.is_some_and(|(current, max)| current >= max),
                "unknown" => known.is_none(),
                _ => false,
            };
            hit.then(|| (*args.roi, json!({"current":current,"capacity":max}).to_string()))
        })),
    )?;
    let cached = cache.clone();
    resource.register_custom_recognition(
        "ResourceBelowCapacity",
        Box::new(FnRecognition::new(move |context, args| {
            if args.image.width() != 1280 || args.image.height() != 720 {
                for index in 0..3 {
                    cached.observe(index, None, None, false);
                }
                return None;
            }
            let limits = *cached.0.lock().unwrap();
            let counters = read_counters(context, args.image);
            let mut not_full = None;
            // Keep all three historical counters available to the status panel.
            // Check dark elixir first: gold and elixir often fill up earlier.
            for index in (0..3).rev() {
                let max = limits[index];
                let best = counters[index];
                cached.observe(index, best, None, false);
                if let Some(current) = best {
                    if not_full.is_none() && below_capacity(Some(current), max) {
                        not_full = Some((index, current, max.unwrap()));
                    }
                }
            }
            // Cached data never confirms full storage. Open fresh tooltips instead.
            not_full.map(|(index, current, max)| {
                eprintln!(
                    "仓库快速检查 {}: {current}/{max}，未满",
                    ["金币", "圣水", "黑油"][index]
                );
                (
                    *args.roi,
                    json!({"resource":index,"current":current,"cached_capacity":max}).to_string(),
                )
            })
        })),
    )?;
    Ok(cache)
}

pub fn pipeline_override(enabled: bool) -> Value {
    if enabled {
        // Awards can replace the village after the initial AttackStart match.
        // Wait before the second frame so AttackStart.on_error can handle them.
        json!({"AttackStart":{"action":"DoNothing","post_delay":1000,"next":"StorageQuickGate"}})
    } else {
        json!({})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_fresh_complete_counters_can_adapt_loot() {
        let cache = CapacityCache::default();
        assert_eq!(cache.remaining_room(), None);
        cache.observe(0, Some(31_000_000), Some(31_000_000), true);
        cache.observe(1, Some(31_000_000), Some(31_000_000), true);
        cache.observe(2, Some(499_962), Some(500_000), true);
        assert_eq!(cache.remaining_room(), Some([0, 0, 38]));
        cache.observe(2, None, None, false);
        assert_eq!(cache.remaining_room(), None);
        cache.observe(2, Some(499_962), None, true);
        assert_eq!(cache.remaining_room(), None);
        cache.observe(2, Some(499_962), Some(500_000), true);
        cache.observe(2, Some(490_000), None, false);
        assert_eq!(cache.remaining_room(), Some([0, 0, 10_000]));
        cache.1.lock().unwrap()[2].as_mut().unwrap().read_at = Some(read_time() - 121.);
        assert_eq!(cache.remaining_room(), None);
        cache.observe(2, Some(500_000), None, false);
        assert_eq!(cache.remaining_room(), None);
        cache.observe(2, Some(501_000), None, false);
        cache.observe(1, Some(1_000_000), None, false);
        assert_eq!(cache.remaining_room(), None);
    }

    #[test]
    fn failed_reads_preserve_history_and_recovery_clears_only_the_recovered_field() {
        let cache = CapacityCache::default();
        cache.observe(2, None, None, true);
        let empty = cache.readings()[2].unwrap();
        assert_eq!(empty.current, None);
        assert_eq!(empty.read_at, None);
        assert!(empty.current_failed && empty.capacity_failed);
        cache.observe(2, Some(499_962), Some(500_000), true);
        let good = cache.readings()[2].unwrap();
        cache.observe(2, None, None, true);
        let failed = cache.readings()[2].unwrap();
        assert_eq!(failed.current, good.current);
        assert_eq!(failed.capacity, good.capacity);
        assert_eq!(failed.read_at, good.read_at);
        assert!(failed.current_failed && failed.capacity_failed);
        cache.observe(2, Some(500_000), None, false);
        let partial = cache.readings()[2].unwrap();
        assert_eq!(partial.current, Some(500_000));
        assert!(!partial.current_failed && partial.capacity_failed);
        cache.observe(2, Some(500_000), Some(500_000), true);
        let recovered = cache.readings()[2].unwrap();
        assert!(!recovered.current_failed && !recovered.capacity_failed);
        cache.reset();
        assert!(cache.readings().iter().all(Option::is_none));
    }

    #[test]
    fn tooltip_capacity_is_anchored_to_the_label_row() {
        let detail = json!({"filtered":[
            {"box":[1013,175,99,27],"score":0.99,"text":"最大储量："},
            {"box":[1107,176,99,22],"score":0.99,"text":"500000"},
            {"box":[1108,202,46,20],"score":0.99,"text":"409"}
        ]});
        assert_eq!(capacity_value(&detail), Some(500_000));
        let mut english = detail.clone();
        english["filtered"][0]["text"] = json!("Max:");
        assert_eq!(capacity_value(&english), Some(500_000));
        english["filtered"][0]["text"] = json!("Production per hour:");
        assert_eq!(capacity_value(&english), None);
        english["filtered"][0]["text"] = json!("In treasury:");
        assert_eq!(capacity_value(&english), None);
        let mut missing = detail.clone();
        missing["filtered"][0]["text"] = json!("每小时产量：");
        assert_eq!(capacity_value(&missing), None);
        let mut ambiguous = detail.clone();
        ambiguous["filtered"]
            .as_array_mut()
            .unwrap()
            .push(json!({"box":[1140,176,65,22],"score":0.99,"text":"400000"}));
        assert_eq!(capacity_value(&ambiguous), None);
        let mut low = detail;
        low["filtered"][1]["score"] = json!(0.5);
        assert_eq!(capacity_value(&low), None);
    }

    #[test]
    fn reads_opaque_capacity_tooltips_from_real_720p_frames() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
        let runner = crate::Runner::connect(&assets, crate::DeviceTarget::Headless, None).unwrap();
        let elixir = include_bytes!("../../tests/fixtures/storage/opaque-tooltip-elixir.png");
        let cases = [
            (
                0,
                "StorageCollectReadGold",
                include_bytes!("../../tests/fixtures/storage/opaque-tooltip-gold.png").as_slice(),
                15_801_274,
                31_000_000,
            ),
            (1, "StorageCollectReadElixir", elixir.as_slice(), 11_257_415, 31_000_000),
            (
                2,
                "StorageCollectReadDark",
                include_bytes!("../../tests/fixtures/storage/opaque-tooltip-dark.png").as_slice(),
                243_786,
                500_000,
            ),
            (
                0,
                "StorageCollectReadGold",
                include_bytes!("../../tests/fixtures/storage/opaque-tooltip-en-gold.png").as_slice(),
                3_413_354,
                31_500_000,
            ),
            (
                1,
                "StorageCollectReadElixir",
                include_bytes!("../../tests/fixtures/storage/opaque-tooltip-en-elixir.png").as_slice(),
                5_729_180,
                33_000_000,
            ),
            (
                2,
                "StorageCollectReadDark",
                include_bytes!("../../tests/fixtures/storage/opaque-tooltip-en-dark.png").as_slice(),
                276_522,
                500_000,
            ),
        ];
        for (index, node, frame, current, capacity) in cases {
            let trial = crate::trial::trial_node(
                runner.resource(),
                runner.tasker(),
                runner.bus(),
                node,
                frame,
                None,
                None,
            )
            .unwrap();
            assert!(trial.hit, "{}", trial.summary());
            let reading = runner.storage_readings()[index].unwrap();
            assert_eq!(reading.current, Some(current), "{node}");
            assert!(!reading.current_failed && !reading.capacity_failed, "{node}");
            assert_eq!(reading.capacity, Some(capacity), "{node}");
        }
        // A gold read must not report a fresh capacity from the elixir tooltip.
        crate::trial::trial_node(
            runner.resource(),
            runner.tasker(),
            runner.bus(),
            "StorageCollectReadGold",
            elixir,
            None,
            None,
        )
        .unwrap();
        assert!(runner.storage_readings()[0].unwrap().capacity_failed);
    }

    #[test]
    fn counter_rows_do_not_shift_missing_resources() {
        let detail = json!({"filtered":[
            {"box":[1050,28,120,20],"score":0.99,"text":"31000000"},
            {"box":[1050,77,120,20],"score":0.99,"text":"29827273"},
            {"box":[1050,126,120,20],"score":0.99,"text":"386614"}
        ]});
        assert_eq!(
            counter_values(&detail),
            [Some(31_000_000), Some(29_827_273), Some(386_614)]
        );
        let split = json!({"filtered":[
            {"box":[1097,75,84,23],"score":0.998,"text":"227316"},
            {"box":[1075,79,19,12],"score":0.997,"text":"14"}
        ]});
        assert_eq!(counter_values(&split)[1], Some(14_227_316));
        let mut covered = detail.clone();
        covered["filtered"][0] = json!({"box":[1080,28,55,20],"score":0.99,"text":"2914"});
        assert_eq!(counter_values(&covered), [None, Some(29_827_273), Some(386_614)]);
        let mut missing = detail;
        missing["filtered"][1]["score"] = json!(0.5);
        assert_eq!(counter_values(&missing), [Some(31_000_000), None, Some(386_614)]);
        missing["filtered"][2]["text"] = json!("最大储量:500000");
        assert_eq!(counter_values(&missing), [Some(31_000_000), None, None]);
    }

    #[test]
    fn cached_capacity_can_only_prove_not_full() {
        assert!(below_capacity(Some(409_224), Some(500_000)));
        assert!(!below_capacity(Some(500_000), Some(500_000)));
        assert!(!below_capacity(Some(501_000), Some(500_000)));
        assert!(!below_capacity(None, Some(500_000)));
        assert!(!below_capacity(Some(409_224), None));
        let cache = CapacityCache::default();
        cache.0.lock().unwrap()[2] = Some(500_000);
        cache.reset();
        assert_eq!(*cache.0.lock().unwrap(), [None; 3]);
    }

    #[test]
    fn recheck_village_after_the_settling_delay() {
        let pipeline: Value = serde_json::from_str(include_str!("../../assets/pipeline/storage.json")).unwrap();
        let entry = &pipeline_override(true)["AttackStart"];
        assert_eq!(entry["post_delay"], 1000);
        let gate = &pipeline[entry["next"].as_str().unwrap()];
        assert_eq!(gate["pre_delay"], 0);
        assert_eq!(gate["recognition"], "TemplateMatch");
        assert_eq!(gate["template"], "AttackStart");
        assert!(pipeline_override(false).get("AttackStart").is_none());
    }

    #[test]
    fn late_star_bonus_preempts_storage_and_matchmaking() -> crate::Result<()> {
        let pipeline: Value = serde_json::from_str(include_str!("../../assets/pipeline/storage.json"))?;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let runner = crate::Runner::connect(&root.join("assets"), crate::DeviceTarget::Headless, None)?;
        for (entry, file, expected) in [
            ("StorageQuickGate", "0075-StarBonusClaimEn.png", "StarBonusClaim"),
            ("StorageContinue", "0075-StarBonusClaimEn.png", "StarBonusClaim"),
            ("StorageContinue", "0066-StarBonusClaim.png", "StarBonusClaim"),
            ("StorageContinue", "0071-MultiplayerEn.png", "FindMatch"),
        ] {
            let frame = std::fs::read(root.join("tests/fixtures/frames").join(file))?;
            let mut selected = None;
            for next in pipeline[entry]["next"].as_array().unwrap() {
                let node = next.as_str().unwrap();
                let trial = crate::trial::trial_node(
                    runner.resource(),
                    runner.tasker(),
                    runner.bus(),
                    node,
                    &frame,
                    None,
                    None,
                )?;
                assert!(trial.error.is_none(), "{file} {}", trial.summary());
                if trial.hit {
                    selected = Some(node);
                    break;
                }
            }
            assert_eq!(selected, Some(expected), "{entry} {file}");
        }
        Ok(())
    }

    #[test]
    fn missing_capacities_are_collected_before_the_quick_exit() {
        let pipeline: Value = serde_json::from_str(include_str!("../../assets/pipeline/storage.json")).unwrap();
        assert_eq!(
            pipeline["StorageQuickGate"]["next"],
            json!([
                "ConnectionLostRetry",
                "StarBonusClaim",
                "StorageCapacityMissing",
                "StorageNotFull",
                "StorageOpenGold"
            ])
        );
        assert_eq!(pipeline["StorageCapacityMissing"]["next"], "StorageCollectOpenGold");
        for (index, name) in ["Gold", "Elixir", "Dark"].iter().enumerate() {
            assert_eq!(
                pipeline[format!("StorageCollectOpen{name}")]["next"],
                format!("StorageCollectRead{name}")
            );
            let read = &pipeline[format!("StorageCollectRead{name}")];
            assert_eq!(
                read["custom_recognition_param"],
                json!({"resource":index,"state":"read"})
            );
            assert_eq!(
                read["next"],
                [
                    "StorageCollectOpenElixir",
                    "StorageCollectOpenDark",
                    "StorageAfterCollectGate"
                ][index]
            );
            assert_eq!(read["on_error"], "StorageReadFailed");
            assert_eq!(read["target"], pipeline[format!("StorageCollectOpen{name}")]["target"]);
        }
        // Collection cannot declare full or loop forever on an unread tooltip.
        // Re-enter the existing fresh full-confirmation path after collecting.
        assert_eq!(
            pipeline["StorageAfterCollectGate"]["next"],
            json!(["StorageNotFull", "StorageOpenGold"])
        );
    }
    #[test]
    fn grouped_counts_and_overflow_rewards_are_supported() {
        assert_eq!(number("31 000 000"), Some(31_000_000));
        assert_eq!(number("31,000,000"), Some(31_000_000));
        assert_eq!(number("31.000.000"), Some(31_000_000));
        assert_eq!(number("31 000.000"), Some(31_000_000));
        assert_eq!(number("31000.000"), Some(31_000_000));
        assert_eq!(number("31.5"), None);
        assert_eq!(number("500-000"), Some(500_000));
        assert_eq!(capacity("最大储量：31.000000"), Some(31_000_000));
        assert_eq!(number("-500000"), None);
        assert_eq!(number("500-00"), None);
        assert_eq!(capacity("最大储量：500 000"), Some(500_000));
        assert_eq!(capacity("Max: 31 500 000"), Some(31_500_000));
        assert!(number("32 000 000").unwrap() >= capacity("最大储量:31 000 000").unwrap());
    }
    #[test]
    fn full_branch_closes_each_popup_before_reading_the_next_resource() {
        let pipeline: Value = serde_json::from_str(include_str!("../../assets/pipeline/storage.json")).unwrap();
        assert_eq!(pipeline["StorageFullGold"]["next"], "StorageFullCloseGold");
        assert_eq!(pipeline["StorageFullCloseGold"]["next"], "StorageOpenElixir");
        assert_eq!(pipeline["StorageFullCloseElixir"]["next"], "StorageOpenDark");
        assert_eq!(pipeline["StorageFullDark"]["next"], "StorageFullClose");
        assert_eq!(pipeline["StorageFullClose"]["next"], "StorageFullStop");
        assert_eq!(pipeline["StorageFullStop"]["action"], "StopTask");
        assert_eq!(pipeline_override(false), json!({}));
    }
    #[test]
    fn unknown_capacity_continues_without_tapping_the_village() {
        let pipeline: Value = serde_json::from_str(include_str!("../../assets/pipeline/storage.json")).unwrap();
        for resource in ["Elixir", "Dark"] {
            assert_eq!(
                pipeline[format!("StorageUnknown{resource}")]["next"],
                "StorageReadFailed"
            );
        }
        assert_eq!(pipeline["StorageUnknownGold"]["next"], "StorageRetryGold");
        assert_eq!(pipeline["StorageRetryGold"]["next"], "StorageReopenGoldRetry");
        assert_eq!(pipeline["StorageReopenGoldRetry"]["next"], "StorageRetryGateGold");
        assert_eq!(
            pipeline["StorageRetryGateGold"]["next"],
            json!(["StorageFullGold", "StorageRetryUnknownGold", "StorageCloseGold"])
        );
        assert_eq!(pipeline["StorageRetryUnknownGold"]["next"], "StorageReadFailed");
        assert!(pipeline["StorageReadFailed"].get("action").is_none());
        assert_eq!(pipeline["StorageReadFailed"]["next"], "StorageContinue");
    }

    #[test]
    fn missing_ambiguous_or_untrusted_ocr_is_unknown() {
        assert_eq!(capacity("每小时产量:500 000"), None);
        assert_eq!(capacity("最大储量:0"), None);
        assert_eq!(number("31O00000"), None);
        assert_eq!(ocr_number(&json!({"text":"500000","score":0.89})), None);
    }
}
