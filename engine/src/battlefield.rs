//! Offline preparation-frame analysis. These coordinates must never survive a camera change.
use crate::{
    battle_cards::{Catalog, Match},
    boundary::{self, Boundary},
    buildings::{self, Building},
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

pub fn analyze(image: &MaaImageBuffer, cards: &[Match], preparation: bool) -> Analysis {
    if !preparation || (image.width() as u32, image.height() as u32) != MATCH_SIZE || image.channels() != 3 {
        return Analysis::default();
    }
    let Some(frame) = image.raw_data() else {
        return Analysis::default();
    };
    let mut buildings = buildings::detect(frame);
    let centers = scouting::centers_bgr(frame).unwrap_or_default();
    buildings.extend(centers.iter().map(|&center| Building {
        kind: "elixir".into(),
        center,
    }));
    let advice = scouting::advise(centers);
    let mut result = Analysis {
        preparation: true,
        buildings,
        boundary: boundary::analyze(frame),
        side: advice.as_ref().map(|a| a.side),
        ..Default::default()
    };
    let Some(advice) = advice else {
        result.summary = "圣水库分布没有明显偏向，保留原预设".into();
        return result;
    };
    let points = result
        .boundary
        .as_ref()
        .map(|b| b.candidates.as_slice())
        .unwrap_or_default();
    match opening(cards, points, &advice) {
        Ok(steps) => {
            result.steps = steps;
            result.summary = "按可见圣水库分布建议雷龙开局，落点仅供预览".into();
        }
        Err(reason) => result.summary = format!("{reason}，保留原预设"),
    }
    result
}

fn opening(
    cards: &[Match],
    points: &[[i32; 2]],
    advice: &scouting::ScoutAdvice,
) -> std::result::Result<Vec<Step>, &'static str> {
    let count = |name: &str| cards.iter().find(|c| c.name == name).and_then(|c| c.count).unwrap_or(0);
    let dragons = count("ElectroDragon");
    if !(3..=20).contains(&dragons) {
        return Err("未确认足够的雷龙数量");
    }
    let mut lanes: Vec<_> = points
        .iter()
        .copied()
        .filter(|p| match advice.side {
            Side::Left => p[0] < 590,
            Side::Right => p[0] > 690,
        })
        .collect();
    lanes.sort_by_key(|p| p[1]);
    let distance = |[x, y]: [i32; 2], [a, b]: [i32; 2]| (x - a).pow(2) + (y - b).pow(2);
    let Some(&main) = lanes
        .iter()
        .min_by_key(|&&p| advice.targets.iter().map(|&t| distance(p, t)).sum::<i32>())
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
    for &point in [lanes.first().unwrap(), lanes.last().unwrap()] {
        if distance(point, main) >= 80 * 80 && steps.iter().all(|s| distance(s.point, point) >= 80 * 80) {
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
        assert!(load("0046-PrepFindNext.png").steps.is_empty());
    }
}
