//! Read-only preparation-frame analysis. These coordinates must never survive a camera change.
use crate::{
    battle_cards::{Catalog, Match},
    boundary::{self, Boundary},
    buildings::{self, Building},
    direction,
    scouting::{self, Side},
    trial::trial_node,
    DeviceTarget, Result, Runner, MATCH_SIZE,
};
use maa_framework::buffer::MaaImageBuffer;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Serialize)]
pub struct Step {
    pub label: String,
    pub point: [i32; 2],
}

#[derive(Debug, Default, Serialize)]
pub struct Analysis {
    pub preparation: bool,
    pub buildings: Vec<Building>,
    pub boundary: Option<Boundary>,
    pub side: Option<Side>,
    pub steps: Vec<Step>,
    pub summary: String,
}

pub fn from_png(assets: &Path, png: &[u8]) -> Result<Analysis> {
    if crate::frames::png_size(png) != MATCH_SIZE {
        return Err("需要 1280×720 PNG".into());
    }
    let runner = Runner::connect(assets, DeviceTarget::Headless, None)?;
    let trial = trial_node(
        runner.resource(),
        runner.tasker(),
        runner.bus(),
        "FindNext",
        png,
        None,
        None,
    )?;
    if let Some(error) = trial.error {
        return Err(error.into());
    }
    if !trial.hit {
        return Ok(Analysis::default());
    }
    let mut image = MaaImageBuffer::new()?;
    image.set_encoded(png)?;
    Ok(analyze(&image, &Catalog::load(assets).recognize(&image), true))
}

pub(crate) fn inspect(image: &MaaImageBuffer) -> Option<(Vec<Building>, Option<Boundary>, direction::Decision)> {
    if (image.width() as u32, image.height() as u32) != MATCH_SIZE || image.channels() != 3 {
        return None;
    }
    let frame = image.raw_data()?;
    let mut buildings = buildings::detect(frame);
    let centers = scouting::centers_bgr(frame).unwrap_or_default();
    buildings.extend(centers.iter().map(|&center| Building {
        kind: "elixir".into(),
        center,
    }));
    let boundary = boundary::analyze(frame);
    let decision = direction::choose(&buildings, boundary.as_ref());
    Some((buildings, boundary, decision))
}

pub fn analyze(image: &MaaImageBuffer, cards: &[Match], preparation: bool) -> Analysis {
    if !preparation {
        return Analysis::default();
    }
    let Some((buildings, boundary, decision)) = inspect(image) else {
        return Analysis::default();
    };
    let mut result = Analysis {
        preparation: true,
        buildings,
        boundary,
        side: decision.side,
        summary: decision.reason,
        ..Default::default()
    };
    let Some(side) = result.side else {
        result.summary.push_str("，保留原预设");
        return result;
    };
    let targets: Vec<_> = result
        .buildings
        .iter()
        .map(|b| b.center)
        .filter(|&p| direction::on_side(side, p))
        .collect();
    match opening(cards, decision.approaches, &targets) {
        Ok(steps) => {
            result.steps = steps;
            result.summary.push_str("。雷龙开局落点仅供预览");
        }
        Err(reason) => result.summary.push_str(&format!("。{reason}，保留原预设")),
    }
    result
}

fn opening(
    cards: &[Match],
    mut lanes: Vec<[i32; 2]>,
    targets: &[[i32; 2]],
) -> std::result::Result<Vec<Step>, &'static str> {
    let count = |name: &str| cards.iter().find(|c| c.name == name).and_then(|c| c.count).unwrap_or(0);
    let dragons = count("ElectroDragon");
    if !(3..=20).contains(&dragons) {
        return Err("未确认足够的雷龙数量");
    }
    lanes.sort_by_key(|p| p[1]);
    let distance = |[x, y]: [i32; 2], [a, b]: [i32; 2]| (x - a).pow(2) + (y - b).pow(2);
    let Some(&main) = lanes
        .iter()
        .filter(|&&p| lanes.iter().any(|&q| distance(p, q) >= 80 * 80))
        .min_by_key(|&&p| targets.iter().map(|&t| distance(p, t)).sum::<i32>())
    else {
        return Err("未确认进攻侧边界");
    };
    let mut steps = vec![];
    if count("Balloon") > 0 {
        steps.push(Step {
            label: "气球探路 ×1".into(),
            point: main,
        });
    }
    let mut remaining = dragons;
    // Prefer the two outer lanes. If the extreme is too close to the main
    // lane, continue inwards until an independently observed point qualifies.
    for &point in lanes
        .iter()
        .find(|&&p| distance(p, main) >= 80 * 80)
        .into_iter()
        .chain(lanes.iter().rev().find(|&&p| distance(p, main) >= 80 * 80))
    {
        if steps.iter().all(|s| distance(s.point, point) >= 80 * 80) {
            steps.push(Step {
                label: "雷龙清边 ×1".into(),
                point,
            });
            remaining -= 1;
        }
    }
    if remaining == dragons {
        return Err("候选落点间距不足");
    }
    steps.push(Step {
        label: format!("雷龙主攻 ×{remaining}"),
        point: main,
    });
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_requires_preparation_and_uses_only_visible_candidates() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let load = |name: &str| {
            from_png(
                &root.join("assets"),
                &std::fs::read(root.join("tests/fixtures/frames").join(name)).unwrap(),
            )
            .unwrap()
        };
        let r = load("0002-FindUnit.png");
        assert_eq!(r.side, Some(Side::Right));
        assert!(r.steps.len() >= 3, "{r:?}");
        let points = r.boundary.unwrap().candidates;
        assert!(r.steps.iter().all(|s| points.contains(&s.point) && s.point[0] > 690));
        let r = load("0005-ReturnHome.png");
        assert!(!r.preparation && r.steps.is_empty() && r.buildings.is_empty());
        let left = load("0046-PrepFindNext.png");
        assert_eq!(left.side, Some(Side::Left));
        assert!(left.steps.is_empty());
        let balanced = load("0020-EventUnits.png");
        assert!(balanced.preparation && balanced.side.is_none() && balanced.steps.is_empty());
        assert!(balanced.summary.contains("保留原预设"));
    }
}
