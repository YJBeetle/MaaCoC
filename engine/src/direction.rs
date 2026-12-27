//! Direction for a single 1280×720 frame. Recompute after any camera movement.
//! Count visible storage buildings, never infer the amount inside them.
use crate::{
    boundary::{self, Boundary},
    buildings::Building,
    scouting::Side,
};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Decision {
    pub side: Option<Side>,
    pub reason: String,
    /// Observed candidates on the chosen side, valid only on this exact frame.
    pub approaches: Vec<[i32; 2]>,
}

fn abstain(reason: &str) -> Decision {
    Decision {
        side: None,
        reason: reason.into(),
        approaches: Vec::new(),
    }
}

/// Central buildings are equally plausible targets for either approach.
pub fn on_side(side: Side, [x, _]: [i32; 2]) -> bool {
    match side {
        Side::Left => x < 590,
        Side::Right => x > 690,
    }
}

fn distance_sq([x, y]: [i32; 2], [a, b]: [i32; 2]) -> i32 {
    (x - a).pow(2) + (y - b).pow(2)
}

pub fn choose(buildings: &[Building], boundary: Option<&Boundary>) -> Decision {
    let Some(boundary) = boundary else {
        return abstain("未确认可下兵边界");
    };
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut balance = [0i32; 3];
    for building in buildings {
        let kind = match building.kind.as_str() {
            "gold" => 0,
            "elixir" => 1,
            "dark" => 2,
            _ => continue,
        };
        let [x, y] = building.center;
        if !(0..1280).contains(&x) || !(0..720).contains(&y) {
            return abstain("仓库位置超出画面");
        }
        if on_side(Side::Left, building.center) {
            left.push(building.center);
            balance[kind] += 1;
        } else if on_side(Side::Right, building.center) {
            right.push(building.center);
            balance[kind] -= 1;
        }
    }
    // A split of two or more buildings in opposite directions is strong
    // evidence for both approaches. A single dark tank cannot break that tie.
    if balance.iter().any(|&n| n >= 2) && balance.iter().any(|&n| n <= -2) {
        return abstain("金库和圣水库集中在不同侧");
    }
    if left.len().abs_diff(right.len()) < 2 {
        return abstain("两侧可见仓库数量相差不足两座");
    }
    let (side, targets) = if left.len() > right.len() {
        (Side::Left, &left)
    } else {
        (Side::Right, &right)
    };
    if targets.len() < 3 {
        return abstain("同侧可见仓库不足三座");
    }
    let lanes: Vec<_> = boundary
        .candidates
        .iter()
        .copied()
        .filter(|&p| on_side(side, p))
        .collect();
    if lanes.iter().any(|&[x, y]| !boundary::clear(x, y)) {
        return abstain("候选点靠近界面控件");
    }
    // Require two independent lanes for the opening. Estimate proximity
    // within one quarter of the frame width, without assuming a route.
    let near = |a, b| distance_sq(a, b) <= 320 * 320;
    let approaches: Vec<_> = lanes
        .into_iter()
        .filter(|&p| targets.iter().any(|&t| near(p, t)))
        .collect();
    if !approaches
        .iter()
        .any(|&a| approaches.iter().any(|&b| distance_sq(a, b) >= 80 * 80))
    {
        return abstain("仓库附近缺少两处间距足够的候选点");
    }
    let reachable = targets
        .iter()
        .filter(|&&t| approaches.iter().any(|&p| near(p, t)))
        .count();
    if reachable * 2 <= targets.len() {
        return abstain("靠近候选点的同侧仓库未过半");
    }
    Decision {
        side: Some(side),
        approaches,
        reason: format!(
            "可见仓库左 {} 右 {}，{}侧有 {} 座靠近候选点",
            left.len(),
            right.len(),
            if side == Side::Left { "左" } else { "右" },
            reachable
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{buildings, scouting};
    use maa_framework::buffer::MaaImageBuffer;

    fn scene(file: &str) -> (Vec<Building>, Boundary) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/frames");
        let mut image = MaaImageBuffer::new().unwrap();
        image.set_encoded(&std::fs::read(dir.join(file)).unwrap()).unwrap();
        let frame = image.raw_data().unwrap();
        let mut buildings = buildings::detect(frame);
        buildings.extend(
            scouting::centers_bgr(frame)
                .unwrap_or_default()
                .into_iter()
                .map(|center| Building {
                    kind: "elixir".into(),
                    center,
                }),
        );
        (buildings, boundary::analyze(frame).unwrap())
    }

    #[test]
    fn real_scenes_favor_different_sides_and_reverse_when_mirrored() {
        for (file, expected, reverse) in [
            ("0002-FindUnit.png", Side::Right, Side::Left),
            ("0046-PrepFindNext.png", Side::Left, Side::Right),
            ("0007-FindNext.png", Side::Right, Side::Left),
        ] {
            let (mut buildings, mut boundary) = scene(file);
            let decision = choose(&buildings, Some(&boundary));
            assert_eq!(decision.side, Some(expected), "{file} {decision:?}");
            assert!(decision.approaches.len() >= 2);
            assert!(decision
                .approaches
                .iter()
                .all(|p| on_side(expected, *p) && boundary.candidates.contains(p)));
            for point in buildings
                .iter_mut()
                .map(|b| &mut b.center)
                .chain(&mut boundary.candidates)
                .chain(&mut boundary.polygon)
            {
                point[0] = 1280 - point[0];
            }
            // The map can be mirrored but the HUD never moves with it.
            boundary.candidates.retain(|&[x, y]| boundary::clear(x, y));
            let mirrored = choose(&buildings, Some(&boundary));
            assert_eq!(mirrored.side, Some(reverse), "{file} {mirrored:?}");
        }
    }

    #[test]
    fn sparse_and_balanced_evidence_never_guesses() {
        for file in [
            "0006-FindUnit-SuperDragon.png",
            "0020-EventUnits.png",
            "0029-BattleOpening.png",
            "0031-BattleOpeningEn.png",
        ] {
            let (buildings, boundary) = scene(file);
            assert!(choose(&buildings, Some(&boundary)).side.is_none(), "{file}");
        }
    }

    #[test]
    fn conflicting_storage_types_outweigh_a_numerical_lead() {
        let (mut buildings, boundary) = scene("0046-PrepFindNext.png");
        buildings.push(Building {
            kind: "gold".into(),
            center: [905, 215],
        });
        assert!(choose(&buildings, Some(&boundary)).side.is_none());
    }

    #[test]
    fn dark_tank_counts_but_central_buildings_and_unknown_kinds_do_not() {
        let (mut buildings, boundary) = scene("0007-FindNext.png");
        buildings.retain(|b| b.kind == "gold");
        for (kind, center) in [("elixir", [640, 265]), ("mine", [930, 292])] {
            buildings.push(Building {
                kind: kind.into(),
                center,
            });
        }
        assert!(choose(&buildings, Some(&boundary)).side.is_none());
        buildings.last_mut().unwrap().kind = "dark".into();
        assert_eq!(choose(&buildings, Some(&boundary)).side, Some(Side::Right));
    }

    #[test]
    fn unsafe_narrow_or_unobserved_approaches_never_trigger_a_switch() {
        let (buildings, mut boundary) = scene("0002-FindUnit.png");
        assert!(choose(&buildings, None).side.is_none());
        for points in [
            vec![],
            vec![[965, 210], [964, 230]],
            vec![[1057, 250], [1070, 497]],
            vec![[145, 255], [145, 455]],
            vec![[1150, 220], [1150, 395]],
        ] {
            boundary.candidates = points;
            let decision = choose(&buildings, Some(&boundary));
            assert!(
                decision.side.is_none() && decision.approaches.is_empty(),
                "{boundary:?}"
            );
        }
    }
}
