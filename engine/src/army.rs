//! Custom army configuration. Inspect every requested card before removing troops.
use maa_framework::{custom::FnRecognition, resource::Resource};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArmyCard {
    pub id: String,
    pub group: String,
    pub name: String,
    pub template: String,
    pub current_template: String,
    pub preview: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmyEntry {
    pub id: String,
    pub count: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArmyPlan {
    pub entries: Vec<ArmyEntry>,
}

impl ArmyPlan {
    pub fn validate(&self, cards: &[ArmyCard]) -> crate::Result<()> {
        let mut seen = BTreeSet::new();
        let mut groups = BTreeMap::new();
        if self.entries.is_empty() {
            return Err("请先添加卡牌".into());
        }
        for entry in &self.entries {
            if !(1..=400).contains(&entry.count) || !seen.insert(&entry.id) {
                return Err("卡牌数量必须是 1～400，且不能重复".into());
            }
            let card = cards.iter().find(|c| c.id == entry.id).ok_or("未知卡牌")?;
            *groups.entry(&card.group).or_insert(0) += 1;
        }
        if groups
            .iter()
            .any(|(group, count)| *count > if *group == "Siege" { 3 } else { 6 })
        {
            return Err("第一版支持最多 6 种兵、6 种法术和 3 种战车".into());
        }
        Ok(())
    }
}

fn counter(group: &str) -> [i32; 4] {
    match group {
        "Unit" => [580, 159, 104, 32],
        "Spell" => [590, 330, 46, 32],
        _ => [1018, 330, 42, 32],
    }
}

fn ratio(text: &str) -> Option<(u32, u32)> {
    let text: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '!' | '！'))
        .collect();
    let (used, max) = text.split_once('/')?;
    let (used, max) = (used.parse().ok()?, max.parse().ok()?);
    (max > 0 && used <= max).then_some((used, max))
}

fn quantity(text: &str) -> Option<u32> {
    let text = text.trim().trim_start_matches(['x', 'X', '×']);
    let text: String = text
        .chars()
        .map(|c| match c {
            'I' | 'l' => '1',
            'O' => '0',
            _ => c,
        })
        .collect();
    text.parse().ok()
}

fn single_text(detail: &Value, minimum: f64) -> Option<&str> {
    let values = detail["filtered"].as_array()?;
    if values.len() != 1 || values[0]["score"].as_f64()? < minimum {
        return None;
    }
    values[0]["text"].as_str()
}

#[derive(Default)]
struct Inspection {
    task: i64,
    capacity: BTreeMap<String, u32>,
    costs: BTreeMap<String, u32>,
    planned: BTreeMap<String, u32>,
}

fn enlarged_crop(
    image: &maa_framework::buffer::MaaImageBuffer,
    roi: [i32; 4],
) -> Option<maa_framework::buffer::MaaImageBuffer> {
    let [x, y, width, height] = roi;
    if image.channels() != 3
        || x < 0
        || y < 0
        || width <= 0
        || height <= 0
        || x + width > image.width()
        || y + height > image.height()
    {
        return None;
    }
    let source = image.raw_data()?;
    let mut pixels = Vec::with_capacity((width * height * 16 * 3) as usize);
    for row in 0..height * 4 {
        for column in 0..width * 4 {
            let offset = (((y + row / 4) * image.width() + x + column / 4) * 3) as usize;
            pixels.extend_from_slice(&source[offset..offset + 3]);
        }
    }
    let mut crop = maa_framework::buffer::MaaImageBuffer::new().ok()?;
    crop.set(&pixels, width * 4, height * 4).ok()?;
    Some(crop)
}

pub fn register(resource: &Resource) -> crate::Result<()> {
    let inspection = Arc::new(Mutex::new(Inspection::default()));
    resource.register_custom_recognition(
        "ArmyInspect",
        Box::new(FnRecognition::new(move |context, args| {
            let param: Value = serde_json::from_str(args.param).ok()?;
            let mode = param["mode"].as_str()?;
            let card_id = param["card"]["id"].as_str().unwrap_or_default();
            let single_space = matches!(card_id, "Unit/1_Archer" | "Spell/SpellSpeed");
            let captured_siege = matches!(
                card_id,
                "Siege/BattleBlimp" | "Siege/BattleDrill" | "Siege/FlameFlinger"
            );
            let confidence = match mode {
                "quantity" => 0.65,
                "inspect" if card_id.starts_with("Squad/") => 0.75,
                "init" | "used" | "empty" | "totals" => 0.8,
                _ => 0.9,
            };
            let read = |roi, upscale: bool| {
                let enlarged = upscale.then(|| enlarged_crop(args.image, roi)).flatten();
                let roi = if enlarged.is_some() {
                    [0, 0, roi[2] * 4, roi[3] * 4]
                } else {
                    roi
                };
                let image = enlarged.as_ref().unwrap_or(args.image);
                let result = context
                    .run_recognition_direct(
                        "OCR",
                        &json!({"roi":roi,"only_rec":mode == "inspect", "threshold":confidence}).to_string(),
                        image,
                    )
                    .ok()??;
                single_text(&result.detail, confidence).map(str::to_owned)
            };
            let read_counter = |group| {
                let roi = counter(group);
                read(roi, false)
                    .and_then(|text| ratio(&text))
                    .or_else(|| read(roi, true).and_then(|text| ratio(&text)))
            };
            let mut state = inspection.lock().ok()?;
            if mode == "init" {
                *state = Inspection {
                    task: args.task_id,
                    ..Default::default()
                };
                for group in ["Unit", "Spell", "Siege"] {
                    let (_, max) = read_counter(group)?;
                    if max
                        > match group {
                            "Unit" => 500,
                            "Spell" => 30,
                            _ => 5,
                        }
                    {
                        return None;
                    }
                    state.capacity.insert(group.into(), max);
                }
                return Some((*args.roi, "容量已读取".into()));
            }
            if mode == "used" || mode == "empty" {
                let group = param["group"].as_str()?;
                let (used, _) = read_counter(group)?;
                return (if mode == "used" { used > 0 } else { used == 0 }).then(|| (*args.roi, used.to_string()));
            }
            if mode == "totals" {
                if state.task != args.task_id {
                    return None;
                }
                for group in ["Unit", "Spell", "Siege"] {
                    let (used, _) = read_counter(group)?;
                    let expected = *state.planned.get(group).unwrap_or(&0);
                    if used != expected {
                        eprintln!("配卡容量核对失败: {group} 读取 {used}，预期 {expected}");
                        return None;
                    }
                }
                return Some((*args.roi, "总容量核对通过".into()));
            }
            if mode == "ready" {
                if state.task != args.task_id {
                    return None;
                }
                let plan: ArmyPlan = serde_json::from_value(param["plan"].clone()).ok()?;
                let mut totals = BTreeMap::<String, u32>::new();
                for entry in plan.entries {
                    let group = param["groups"][&entry.id].as_str()?.to_owned();
                    let cost = *state.costs.get(&entry.id)?;
                    let total = totals.entry(group).or_default();
                    *total = total.checked_add(cost.checked_mul(entry.count)?)?;
                }
                if !totals
                    .iter()
                    .all(|(group, total)| state.capacity.get(group).is_some_and(|max| total <= max))
                {
                    return None;
                }
                state.planned = totals.clone();
                return Some((*args.roi, json!({"used":totals,"capacity":state.capacity}).to_string()));
            }
            let card: ArmyCard = serde_json::from_value(param["card"].clone()).ok()?;
            let templates = if mode == "inspect" {
                vec![card.template.clone(), card.template.replace(".png", "-gray.png")]
            } else if mode == "quantity" {
                vec![card.current_template.clone()]
            } else {
                vec![card.template.clone()]
            };
            let roi = if mode == "quantity" {
                match card.group.as_str() {
                    "Unit" => [554, 193, 665, 113],
                    "Spell" => [554, 368, 426, 115],
                    _ => [993, 368, 226, 115],
                }
            } else {
                [55, 440, 1175, 265]
            };
            let threshold = match mode {
                "inspect" | "find" if captured_siege => 0.995,
                "inspect" if single_space => 0.99,
                "inspect" => 0.98,
                _ => 0.95,
            };
            let result = context
                .run_recognition_direct(
                    "TemplateMatch",
                    &json!({"template":templates,"roi":roi,"method":10001,"green_mask":true,"threshold":threshold})
                        .to_string(),
                    args.image,
                )
                .ok()??;
            if !result.hit {
                return None;
            }
            let bbox = result.box_rect;
            if mode == "inspect" {
                if state.task != args.task_id {
                    return None;
                }
                let cost_roi = if card.id.starts_with("Squad/") {
                    [bbox.x + 44, bbox.y + 88, 30, 25]
                } else if card.group == "Siege" {
                    [bbox.x + 94, bbox.y + 215, 27, 25]
                } else if card.group == "Spell" {
                    [bbox.x + 47, bbox.y + 86, 23, 27]
                } else {
                    [bbox.x + 37, bbox.y + 86, 46, 27]
                };
                // These cards have a fixed cost of one. The thin digit is often
                // unreadable in the disabled picker, even when the card matches.
                let cost: u32 = if single_space || captured_siege {
                    1
                } else {
                    read(cost_roi, true)?.parse().ok()?
                };
                if cost == 0 || cost > 400 {
                    return None;
                }
                eprintln!("配卡预检: {} 占用 {}", card.id, cost);
                state.costs.insert(card.id.clone(), cost);
            } else if mode == "quantity" {
                let text = read([bbox.x, bbox.y, 43, 25], true)?;
                let count = quantity(&text)?;
                if count != param["count"].as_u64()? as u32 {
                    return None;
                }
            }
            let target = if mode == "find" {
                maa_framework::common::Rect {
                    x: bbox.x + bbox.width / 2 - 2,
                    y: bbox.y + bbox.height / 2 - 2,
                    width: 4,
                    height: 4,
                }
            } else {
                bbox
            };
            Some((target, json!({"card":card.id}).to_string()))
        })),
    )?;
    Ok(())
}

const ARMY_LAST_SEARCH_PAGE: usize = 11;

/// Reading and editing use the same village and battle-menu controls. Both
/// the sword and the checked chest open the menu, never matchmaking directly.
fn add_navigation(nodes: &mut Value, after_overview: &str, not_ready: &str) {
    nodes["ArmyApply"] = json!({
        "next":["ArmyReload","ArmyOverview","ArmyEditFromBattle","ArmyOpenBattle"],
        "timeout":2000,"on_error":not_ready
    });
    nodes["ArmyOpenBattle"] = json!({
        "recognition":"TemplateMatch","template":["Army/UI/BattleVillage.png","AttackStart/CheckedChest.png"],
        "roi":[20,540,200,180],"threshold":0.95,"action":"LongPress","duration":150,"pressure":255,
        "target":true,"post_delay":800,"next":"ArmyEditFromBattle","timeout":3000,"on_error":"ArmyFailed"
    });
    nodes["ArmyEditFromBattle"] = json!({
        "recognition":"TemplateMatch","template":["Army/UI/EditFromBattle.png","Army/UI/EditFromBattleCurrent.png"],
        "roi":[55,620,260,100],"threshold":0.95,"action":"LongPress","duration":150,"pressure":255,
        "target":true,"post_delay":800,"next":"ArmyOverview","timeout":3000,"on_error":"ArmyFailed"
    });
    nodes["ArmyReload"] = json!({
        "recognition":"OCR","expected":"重新载入游戏","roi":[250,400,380,70],
        "action":"Click","post_delay":4000,"next":"ArmyApply","timeout":1000,"on_error":not_ready
    });
    nodes["ArmyOverview"] = json!({
        "recognition":"TemplateMatch","template":"Army/UI/Overview.png","roi":[380,0,100,140],"threshold":0.95,
        "action":"Click","target":true,"target_offset":[-150,0,20,30],"post_delay":500,
        "next":after_overview,"timeout":2000,"on_error":"ArmyFailed"
    });
}

/// Every search has a finite page budget. Failed checks lead to StopTask.
pub fn pipeline(plan: &ArmyPlan, cards: &[ArmyCard]) -> crate::Result<Value> {
    plan.validate(cards)?;
    let groups: BTreeMap<_, _> = cards.iter().map(|card| (&card.id, &card.group)).collect();
    let mut nodes = json!({
        "ArmyCapacity":{"recognition":"Custom","custom_recognition":"ArmyInspect","custom_recognition_param":{"mode":"init"},"timeout":0,"on_error":"ArmyFailed"},
        "ArmyReady":{"recognition":"Custom","custom_recognition":"ArmyInspect","custom_recognition_param":{"mode":"ready","plan":plan,"groups":groups},"timeout":0,"on_error":"ArmyFailed"},
        "ArmyComplete":{"action":"StopTask","focus":"配卡完成"},
        "ArmyFailed":{"action":"StopTask","focus":"配卡失败，已停止"}
    });
    let mut ordered: Vec<String> = vec!["ArmyCapacity".into()];
    for inspect in [true, false] {
        if !inspect {
            ordered.push("ArmyReady".into());
        }
        for group in ["Unit", "Spell", "Siege"] {
            let entries: Vec<_> = plan
                .entries
                .iter()
                .filter(|e| cards.iter().any(|card| card.id == e.id && card.group == group))
                .collect();
            let prefix = format!("Army{}_{}", if inspect { "Inspect" } else { "Add" }, group);
            let point = match group {
                "Unit" => [900, 245],
                "Spell" => [820, 414],
                _ => [1100, 414],
            };
            if !inspect {
                let used = format!("{prefix}Used");
                let clear = format!("{prefix}Clear");
                let confirm = format!("{prefix}Confirm");
                let skip = format!("{prefix}SkipClear");
                nodes[&used] = json!({"recognition":"Custom","custom_recognition":"ArmyInspect","custom_recognition_param":{"mode":"used","group":group},"next":clear,"timeout":0,"on_error":skip});
                let trash = match group {
                    "Unit" => [1207, 177],
                    "Spell" => [963, 346],
                    _ => [1207, 346],
                };
                nodes[&clear] =
                    json!({"action":"Click","target":[trash[0],trash[1],1,1],"next":confirm,"post_delay":300});
                nodes[&confirm] = json!({"recognition":"TemplateMatch","template":"Army/UI/Remove.png","roi":[320,150,640,410],"threshold":0.95,"action":"Click","target":[778,466,1,1],"post_delay":400,"timeout":1000,"on_error":"ArmyFailed"});
                nodes[&skip] = json!({"recognition":"Custom","custom_recognition":"ArmyInspect","custom_recognition_param":{"mode":"empty","group":group},"timeout":0,"on_error":"ArmyFailed"});
                ordered.push(used);
                // Both paths converge on the same next step, wired below.
                ordered.push(confirm);
                nodes[&skip]["next"] = json!(format!("{prefix}Open"));
            }
            if entries.is_empty() {
                continue;
            }
            let open = format!("{prefix}Open");
            nodes[&open] = json!({"action":"Click","target":[point[0],point[1],1,1],"post_delay":400});
            ordered.push(open);
            let reset = format!("{prefix}Reset");
            nodes[&reset] =
                json!({"action":"Swipe","begin":[140,520,1,1],"end":[1160,520,1,1],"duration":300,"post_delay":400});
            ordered.push(reset);
            for (i, entry) in entries.iter().enumerate() {
                let card = cards.iter().find(|c| c.id == entry.id).unwrap();
                let first = format!("{prefix}_{i}_0");
                for page in 0..=ARMY_LAST_SEARCH_PAGE {
                    let find = format!("{prefix}_{i}_{page}");
                    let swipe = format!("{find}Swipe");
                    nodes[&find] = json!({"recognition":"Custom","custom_recognition":"ArmyInspect","custom_recognition_param":{"mode":if inspect {"inspect"} else {"find"},"card":card},"timeout":0,"on_error":if page == ARMY_LAST_SEARCH_PAGE {"ArmyFailed".into()} else {swipe.clone()}});
                    if !inspect {
                        nodes[&find]["action"] = json!("Click");
                        nodes[&find]["post_delay"] = json!(120);
                    }
                    if page < ARMY_LAST_SEARCH_PAGE {
                        nodes[&swipe] = json!({"action":"Swipe","begin":[1120,520,1,1],"end":[570,520,1,1],"duration":450,"post_delay":400,"next":format!("{prefix}_{i}_{}",page+1)});
                    }
                }
                ordered.push(first.clone());
                if !inspect {
                    for n in 1..entry.count {
                        let repeat = format!("{prefix}_{i}Repeat{n}");
                        nodes[&repeat] = json!({"recognition":"Custom","custom_recognition":"ArmyInspect","custom_recognition_param":{"mode":"find","card":card},"action":"Click","post_delay":120,"timeout":0,"on_error":"ArmyFailed"});
                        ordered.push(repeat);
                    }
                }
                // Search again from the first page for the next card.
                let reset = format!("{prefix}_{i}Reset");
                nodes[&reset] = json!({"action":"Swipe","begin":[140,520,1,1],"end":[1160,520,1,1],"duration":300,"post_delay":400});
                ordered.push(reset);
            }
            let close = format!("{prefix}Close");
            nodes[&close] = json!({"action":"Click","target":[335,75,1,1],"post_delay":500});
            ordered.push(close);
            if !inspect {
                for (i, entry) in entries.iter().enumerate() {
                    let card = cards.iter().find(|c| c.id == entry.id).unwrap();
                    let verify = format!("{prefix}Verify{i}");
                    nodes[&verify] = json!({"recognition":"Custom","custom_recognition":"ArmyInspect","custom_recognition_param":{"mode":"quantity","card":card,"count":entry.count},"timeout":1000,"on_error":"ArmyFailed"});
                    ordered.push(verify);
                }
            }
        }
    }
    nodes["ArmyCheckTotals"] =
        json!({"recognition":"Custom","custom_recognition":"ArmyInspect","custom_recognition_param":{"mode":"totals"}});
    ordered.push("ArmyCheckTotals".into());
    nodes["ArmyClose"] = json!({"action":"Click","target":[1208,80,1,1],"post_delay":400});
    ordered.push("ArmyClose".into());
    ordered.push("ArmyComplete".into());
    for pair in ordered.windows(2) {
        // The 'used' branch must keep its clear/confirm chain.
        if !pair[0].ends_with("Used") {
            nodes[&pair[0]]["next"] = json!(pair[1]);
        }
        if pair[0].ends_with("_0") {
            let stem = pair[0].strip_suffix('0').unwrap();
            for page in 1..=ARMY_LAST_SEARCH_PAGE {
                nodes[format!("{stem}{page}")]["next"] = json!(pair[1]);
            }
        }
        if pair[0].ends_with("Confirm") {
            let skip = pair[0].replace("Confirm", "SkipClear");
            nodes[&skip]["next"] = json!(pair[1]);
        }
    }
    for node in nodes.as_object_mut().unwrap().values_mut() {
        if let Some(next) = node.get("next").and_then(Value::as_str).map(str::to_owned) {
            if next.ends_with("Used") {
                node["next"] = json!([next.clone(), next.replace("Used", "SkipClear")]);
            } else if next
                .rsplit_once('_')
                .is_some_and(|(_, suffix)| suffix.parse::<usize>().is_ok())
            {
                let fallback = if next.ends_with(&format!("_{ARMY_LAST_SEARCH_PAGE}")) {
                    "ArmyFailed".into()
                } else {
                    format!("{next}Swipe")
                };
                node["next"] = json!([next, fallback]);
            }
        }
        if node["action"] == "Swipe" && node["begin"][0] == 140 {
            node["repeat"] = json!(6);
            node["duration"] = json!(150);
        }
        node["timeout"] = json!(1000);
        node["on_error"] = json!("ArmyFailed");
        if node.get("recognition").is_none() && matches!(node["action"].as_str(), Some("Click" | "Swipe")) {
            node["recognition"] = json!("ColorMatch");
            node["roi"] = json!([0, 0, 1, 1]);
            node["lower"] = json!([0, 0, 0]);
            node["upper"] = json!([255, 255, 255]);
            node["count"] = json!(1);
        }
    }
    add_navigation(&mut nodes, "ArmyCapacity", "ArmyFailed");
    Ok(nodes)
}

/// Inspect and check an existing army without deleting or adding cards.
pub fn verification_pipeline(plan: &ArmyPlan, cards: &[ArmyCard]) -> crate::Result<Value> {
    let mut nodes = pipeline(plan, cards)?;
    let mut checks = vec!["ArmyReady".to_owned()];
    for group in ["Unit", "Spell", "Siege"] {
        for i in 0..plan
            .entries
            .iter()
            .filter(|e| cards.iter().any(|card| card.id == e.id && card.group == group))
            .count()
        {
            checks.push(format!("ArmyAdd_{group}Verify{i}"));
        }
    }
    checks.push("ArmyCheckTotals".into());
    for pair in checks.windows(2) {
        nodes[&pair[0]]["next"] = json!(pair[1]);
    }
    Ok(nodes)
}

pub type ReadResult = Arc<Mutex<Option<Result<ArmyPlan, String>>>>;

/// Publish either the whole plan or the reason it was rejected. The UI and
/// CLI both report this on ArmyFailed, without replacing a previous draft.
pub fn register_reader(resource: &Resource) -> crate::Result<ReadResult> {
    let result = Arc::new(Mutex::new(None));
    let output = result.clone();
    resource.register_custom_recognition(
        "ArmyRead",
        Box::new(FnRecognition::new(move |context, args| {
            let outcome = read_current(context, args);
            let detail = outcome.as_ref().ok().and_then(|plan| serde_json::to_string(plan).ok());
            *output.lock().ok()? = Some(outcome);
            Some((*args.roi, detail?))
        })),
    )?;
    Ok(result)
}

fn read_current(
    context: &maa_framework::context::Context,
    args: &maa_framework::custom::RecognitionArgs<'_>,
) -> Result<ArmyPlan, String> {
    let cards: Vec<ArmyCard> = serde_json::from_str(args.param).map_err(|_| "卡牌清单无法解析")?;
    let ocr = |roi: [i32; 4], enlarged: bool, threshold: f64| {
        let crop = enlarged.then(|| enlarged_crop(args.image, roi)).flatten();
        let region = if crop.is_some() {
            [0, 0, roi[2] * 4, roi[3] * 4]
        } else {
            roi
        };
        let result = context
            .run_recognition_direct(
                "OCR",
                &json!({"roi":region,"threshold":threshold}).to_string(),
                crop.as_ref().unwrap_or(args.image),
            )
            .ok()??;
        single_text(&result.detail, threshold).map(str::to_owned)
    };
    let mut entries = Vec::new();
    for (group, label) in [("Unit", "兵种"), ("Spell", "法术"), ("Siege", "战车")] {
        let (used, _) = ocr(counter(group), false, 0.8)
            .and_then(|text| ratio(&text))
            .or_else(|| ocr(counter(group), true, 0.65).and_then(|text| ratio(&text)))
            .ok_or_else(|| format!("未读到{label}容量"))?;
        if used == 0 {
            continue;
        }
        let (x, y, stride, slots, width, region) = match group {
            "Unit" => (562, 201, 98, 6, 92, [554, 193, 665, 113]),
            "Spell" => (562, 373, 98, 4, 92, [554, 368, 426, 115]),
            // The overlapping 64 px templates start at x ≈ 995, 1058 and 1121.
            _ => (995, 371, 63, 3, 64, [993, 368, 226, 115]),
        };
        let mut matches: BTreeMap<i32, Vec<(f64, &ArmyCard, maa_framework::common::Rect)>> = BTreeMap::new();
        for card in cards.iter().filter(|c| c.group == group) {
            let hit = context.run_recognition_direct(
                "TemplateMatch",
                &json!({"template":card.current_template,"roi":region,"method":10001,"green_mask":true,"threshold":0.95}).to_string(),
                args.image
            ).ok().flatten().ok_or_else(|| format!("{label}模板匹配失败"))?;
            if !hit.hit {
                continue;
            }
            let bbox = hit.box_rect;
            let slot = ((bbox.x - x) as f64 / stride as f64).round() as i32;
            if slot < 0 || slot >= slots || (bbox.x - x - slot * stride).abs() > 5 || bbox.width != width {
                return Err(format!("{label}卡位不匹配，请等画面稳定后重试"));
            }
            matches
                .entry(slot)
                .or_default()
                .push((crate::events::best_score(&hit.detail), card, bbox));
        }
        let before = entries.len();
        for slot in 0..slots {
            let position = slot + 1;
            let Some(mut candidates) = matches.remove(&slot) else {
                // A quantity with no corresponding card must never be silently omitted.
                if ocr([x + slot * stride, y, 43, 25], true, 0.65)
                    .and_then(|t| quantity(&t))
                    .is_some_and(|q| q > 0)
                {
                    return Err(format!("{label}第 {position} 格有数量，无法确认卡牌"));
                }
                continue;
            };
            candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
            if candidates
                .get(1)
                .is_some_and(|second| candidates[0].0 - second.0 < 0.01)
            {
                return Err(format!("{label}第 {position} 格匹配到多张相似卡牌"));
            }
            let (_, card, bbox) = candidates.remove(0);
            // Overlapping siege slots can leave a low-confidence ×1.
            let count = ocr(
                [bbox.x, bbox.y, 43, 25],
                true,
                if group == "Siege" { 0.60 } else { 0.65 },
            )
            .and_then(|t| quantity(&t))
            .filter(|n| (1..=400).contains(n))
            .ok_or_else(|| format!("未读到{label}第 {position} 格的数量"))?;
            entries.push(ArmyEntry {
                id: card.id.clone(),
                count,
            });
        }
        if entries.len() == before {
            return Err(format!("未能识别{label}栏中的卡牌"));
        }
        if group == "Siege" && entries[before..].iter().map(|entry| entry.count).sum::<u32>() != used {
            return Err("战车数量与总览不符".into());
        }
    }
    let plan = ArmyPlan { entries };
    if !plan.entries.is_empty() {
        plan.validate(&cards).map_err(|err| err.to_string())?;
    }
    Ok(plan)
}

pub fn read_pipeline(cards: &[ArmyCard]) -> Value {
    let mut nodes = json!({
        "ArmyReadNotReady":{"action":"StopTask","focus":"未找到村庄或配兵界面，请回到村庄或打开配兵界面后重试；未修改部队"},
        "ArmyReadCurrent":{"recognition":"Custom","custom_recognition":"ArmyRead","custom_recognition_param":cards,"next":"ArmyClose","timeout":0,"on_error":"ArmyFailed"},
        "ArmyClose":{"recognition":"ColorMatch","roi":[0,0,1,1],"lower":[0,0,0],"upper":[255,255,255],"count":1,"action":"Click","target":[1208,80,1,1],"next":"ArmyReadComplete"},
        "ArmyReadComplete":{"action":"StopTask","focus":"已读取手机卡组"},
        "ArmyFailed":{"action":"StopTask","focus":"读取卡组失败，未修改部队"}
    });
    add_navigation(&mut nodes, "ArmyReadCurrent", "ArmyReadNotReady");
    nodes
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn squad_uses_troop_capacity_and_slots() {
        let cards = serde_json::from_str::<Vec<ArmyCard>>(include_str!("../../assets/army.json")).unwrap();
        let id = "Squad/BarchSquad";
        let plan = ArmyPlan {
            entries: vec![ArmyEntry {
                id: id.into(),
                count: 1,
            }],
        };
        let nodes = pipeline(&plan, &cards).unwrap();
        assert_eq!(nodes["ArmyReady"]["custom_recognition_param"]["groups"][id], "Unit");
        assert_eq!(nodes["ArmyAdd_Unit_0_0"]["custom_recognition_param"]["card"]["id"], id);
        let verification = verification_pipeline(&plan, &cards).unwrap();
        assert_eq!(verification["ArmyReady"]["next"], "ArmyAdd_UnitVerify0");
    }

    #[test]
    fn capacities_require_a_complete_ratio() {
        assert_eq!(ratio("348 / 352"), Some((348, 352)));
        assert_eq!(ratio("352"), None);
        assert_eq!(ratio("353/352"), None);
        assert_eq!(ratio("0/0"), None);
    }
    #[test]
    fn phone_reading_never_adds_or_removes_troops() {
        let nodes = read_pipeline(&[]);
        for node in nodes.as_object().unwrap().values() {
            assert!(node.get("repeat").is_none());
            assert_ne!(node["custom_recognition_param"]["mode"], "find");
            if node["action"] == "Click" {
                assert!(
                    node["expected"] == "重新载入游戏"
                        || node["template"] == "Army/UI/Overview.png"
                        || node["target"] == json!([1208, 80, 1, 1])
                );
            }
        }
        assert_eq!(nodes["ArmyReadCurrent"]["on_error"], "ArmyFailed");
        assert_eq!(
            nodes["ArmyApply"]["next"],
            json!(["ArmyReload", "ArmyOverview", "ArmyEditFromBattle", "ArmyOpenBattle"])
        );
        assert_eq!(nodes["ArmyApply"]["on_error"], "ArmyReadNotReady");
    }

    #[test]
    fn updated_army_navigation_matches_real_720p_frames() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
        let runner = crate::Runner::connect(&assets, crate::DeviceTarget::Headless, None).unwrap();
        runner.resource().override_pipeline_json(&read_pipeline(&[])).unwrap();
        for (node, image, expected) in [
            (
                "ArmyOpenBattle",
                include_bytes!("../../tests/fixtures/army/village-compact.png").as_slice(),
                true,
            ),
            (
                "ArmyOpenBattle",
                include_bytes!("../../tests/fixtures/frames/0069-VillageCheckedChest.png").as_slice(),
                true,
            ),
            (
                "ArmyOpenBattle",
                include_bytes!("../../tests/fixtures/army/battle-menu.png").as_slice(),
                false,
            ),
            (
                "ArmyEditFromBattle",
                include_bytes!("../../tests/fixtures/army/battle-menu.png").as_slice(),
                true,
            ),
            (
                "ArmyOverview",
                include_bytes!("../../tests/fixtures/army/edit-overview.png").as_slice(),
                true,
            ),
            (
                "ArmyEditFromBattle",
                include_bytes!("../../tests/fixtures/army/village-compact.png").as_slice(),
                false,
            ),
        ] {
            let trial = crate::trial::trial_node(
                runner.resource(),
                runner.tasker(),
                runner.bus(),
                node,
                image,
                None,
                None,
            )
            .unwrap();
            assert_eq!(trial.hit, expected, "{}", trial.summary());
            eprintln!("{}", trial.summary());
        }
    }

    fn read_overview(image: &[u8]) -> ArmyPlan {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
        let cards: Vec<ArmyCard> = serde_json::from_str(include_str!("../../assets/army.json")).unwrap();
        let runner = crate::Runner::connect(&assets, crate::DeviceTarget::Headless, None).unwrap();
        runner
            .resource()
            .override_pipeline_json(&read_pipeline(&cards))
            .unwrap();
        let trial = crate::trial::trial_node(
            runner.resource(),
            runner.tasker(),
            runner.bus(),
            "ArmyReadCurrent",
            image,
            None,
            None,
        )
        .unwrap();
        assert!(trial.hit, "{}", trial.summary());
        runner.take_read_army().unwrap()
    }

    #[test]
    fn updated_army_overview_reads_every_category_without_changing_troops() {
        let plan = read_overview(include_bytes!("../../tests/fixtures/army/edit-overview.png"));
        for (group, expected) in [("Unit/", 17), ("Spell/", 11), ("Siege/", 3)] {
            assert_eq!(
                plan.entries
                    .iter()
                    .filter(|e| e.id.starts_with(group))
                    .map(|e| e.count)
                    .sum::<u32>(),
                expected,
                "{plan:?}"
            );
        }
        eprintln!("读取结果: {plan:?}");
    }

    #[test]
    fn reads_overlapping_siege_slots_with_barracks_in_third_slot() {
        let plan = read_overview(include_bytes!("../../tests/fixtures/army/overview-siege-barracks.png"));
        let siege: Vec<_> = plan
            .entries
            .iter()
            .filter(|e| e.id.starts_with("Siege/"))
            .map(|e| (e.id.as_str(), e.count))
            .collect();
        assert_eq!(
            siege,
            [
                ("Siege/BattleDrill", 1),
                ("Siege/FlameFlinger", 1),
                ("Siege/SiegeBarracks", 1)
            ]
        );
    }

    #[test]
    fn unmatched_occupied_slot_reports_its_position_without_publishing_a_partial_draft() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets");
        let mut cards: Vec<ArmyCard> = serde_json::from_str(include_str!("../../assets/army.json")).unwrap();
        cards.retain(|card| card.id != "Siege/SiegeBarracks");
        let runner = crate::Runner::connect(&assets, crate::DeviceTarget::Headless, None).unwrap();
        runner
            .resource()
            .override_pipeline_json(&read_pipeline(&cards))
            .unwrap();
        let trial = crate::trial::trial_node(
            runner.resource(),
            runner.tasker(),
            runner.bus(),
            "ArmyReadCurrent",
            include_bytes!("../../tests/fixtures/army/overview-siege-barracks.png"),
            None,
            None,
        )
        .unwrap();
        assert!(!trial.hit);
        let failure = || {
            runner.bus().handle()(
                "Node.Action.Succeeded",
                r#"{"name":"ArmyFailed","focus":"读取卡组失败"}"#,
            );
            runner.poll().pop().unwrap().focus
        };
        assert_eq!(failure(), "战车第 3 格有数量，无法确认卡牌，未修改部队");
        assert!(runner.take_read_army().is_none());
        assert_eq!(failure(), "读取卡组失败");
    }

    #[test]
    fn quantities_normalize_ocr_strokes_without_accepting_arbitrary_text() {
        assert_eq!(quantity("XI"), Some(1));
        assert_eq!(quantity("×10"), Some(10));
        assert_eq!(quantity("XlO"), Some(10));
        assert_eq!(quantity("X?"), None);
    }

    #[test]
    fn verification_has_no_reachable_deletion_or_addition() {
        let cards: Vec<ArmyCard> = serde_json::from_str(include_str!("../../assets/army.json")).unwrap();
        let plan = ArmyPlan {
            entries: vec![ArmyEntry {
                id: cards[0].id.clone(),
                count: 1,
            }],
        };
        for (nodes, readonly) in [
            (pipeline(&plan, &cards).unwrap(), false),
            (verification_pipeline(&plan, &cards).unwrap(), true),
        ] {
            assert_eq!(nodes["ArmyOpenBattle"], read_pipeline(&[])["ArmyOpenBattle"]);
            assert_eq!(nodes["ArmyOverview"]["next"], "ArmyCapacity");
            let mut pending = vec!["ArmyApply".to_owned()];
            let mut visited = BTreeSet::new();
            while let Some(name) = pending.pop() {
                if !visited.insert(name.clone()) {
                    continue;
                }
                let node = nodes.get(&name).unwrap_or_else(|| panic!("missing node {name}"));
                if readonly {
                    assert!(
                        !name.ends_with("Clear") && !name.ends_with("Confirm") && !name.contains("Repeat"),
                        "{name}"
                    );
                    assert_ne!(node["custom_recognition_param"]["mode"], "find");
                }
                for edge in ["next", "on_error"] {
                    if let Some(value) = node.get(edge) {
                        if let Some(value) = value.as_str() {
                            pending.push(value.into());
                        }
                        if let Some(values) = value.as_array() {
                            pending.extend(values.iter().map(|v| v.as_str().unwrap().to_owned()));
                        }
                    }
                }
            }
            assert!(visited.contains("ArmyCheckTotals"));
            assert!(visited.contains("ArmyComplete"));
        }
    }

    #[test]
    fn reject_unknown_duplicate_and_unbounded_counts() {
        let cards: Vec<ArmyCard> = serde_json::from_str(include_str!("../../assets/army.json")).unwrap();
        for entries in [
            vec![],
            vec![ArmyEntry {
                id: "unknown".into(),
                count: 1,
            }],
            vec![ArmyEntry {
                id: cards[0].id.clone(),
                count: 401,
            }],
            vec![
                ArmyEntry {
                    id: cards[0].id.clone(),
                    count: 1
                };
                2
            ],
        ] {
            assert!(ArmyPlan { entries }.validate(&cards).is_err());
        }
    }
}
