//! Plan from one stable, centred 1280×720 preparation frame. Any camera
//! movement invalidates the whole plan, including the spell positions.
use crate::{
    boundary::{self, Boundary},
    buildings::Building,
    direction,
    scouting::Side,
};

type Point = [i32; 2];

#[derive(Debug, Clone, serde::Serialize)]
pub struct Formation {
    pub side: Side,
    /// The middle lane also carries siege machines and heroes.
    pub units: [Point; 3],
    pub spells: [Point; 5],
    pub reason: String,
}

fn clear([x, y]: Point) -> bool {
    // Keep the whole tap away from the UI, including the speed control
    // that can appear after deployment has begun.
    boundary::clear(x, y)
        && !(x >= 1130 && y >= 285)
        && [-8, 8]
            .into_iter()
            .all(|dx| [-8, 8].into_iter().all(|dy| boundary::clear(x + dx, y + dy)))
}

fn supported([x, y]: Point, polygon: &[Point]) -> bool {
    // Only the four observed edge pairs count. The lines drawn between
    // those pairs in the preview span gaps for which we have no evidence.
    polygon.as_chunks::<2>().0.iter().any(|&[[a, b], [c, d]]| {
        let (dx, dy) = (c - a, d - b);
        let len_sq = dx * dx + dy * dy;
        let projection = dx * (x - a) + dy * (y - b);
        let cross = i64::from(dx * (y - b) - dy * (x - a));
        // Screen-space edges run clockwise. The detector offsets each point
        // 20 px outwards; allow for integer rounding of the endpoints.
        cross < 0
            && (-30..=len_sq + 30).contains(&projection)
            && (18 * 18 * i64::from(len_sq)..=22 * 22 * i64::from(len_sq)).contains(&(cross * cross))
    })
}

fn distance_sq([x, y]: Point, [a, b]: Point) -> i32 {
    (x - a).pow(2) + (y - b).pow(2)
}

fn spell_path([x, y]: Point, [tx, ty]: Point) -> Option<[Point; 5]> {
    // Advance from a quarter of the way in to the visible storage cluster.
    // Alternate the flanks, narrowing the spread near HUD cutouts.
    for width in [32, -32, 16, -16, 0] {
        let points = std::array::from_fn(|i| {
            let progress = 4 + 3 * i as i32;
            let offset = [0, -width, 0, width, 0][i];
            [x + (tx - x) * progress / 16, y + (ty - y) * progress / 16 + offset]
        });
        if points.iter().copied().all(clear) {
            return Some(points);
        }
    }
    None
}

pub fn select(buildings: &[Building], boundary: Option<&Boundary>) -> Result<Formation, String> {
    let boundary = boundary.ok_or("未确认可下兵边界")?;
    if boundary.polygon.len() != 8
        || boundary
            .polygon
            .as_chunks::<2>()
            .0
            .iter()
            .any(|edge| edge[0] == edge[1])
        || boundary
            .polygon
            .iter()
            .any(|&[x, y]| !(0..1280).contains(&x) || !(0..720).contains(&y))
    {
        return Err("红线边段不完整".into());
    }
    // Unsupported points must not count towards the coverage test in choose().
    let mut safe = boundary.clone();
    safe.candidates.retain(|&p| clear(p) && supported(p, &boundary.polygon));
    if safe.candidates.len() < 2 {
        return Err("红线外安全落点不足两处".into());
    }
    let decision = direction::choose(buildings, Some(&safe));
    let Some(side) = decision.side else {
        return Err(decision.reason);
    };
    let mut lanes = decision.approaches;
    lanes.sort_by_key(|&[x, y]| (y, x.abs_diff(640)));

    let mut center = [0, 0];
    let mut count = 0;
    for b in buildings {
        if matches!(b.kind.as_str(), "gold" | "elixir" | "dark") && direction::on_side(side, b.center) {
            center[0] += b.center[0];
            center[1] += b.center[1];
            count += 1;
        }
    }
    if count < 3 {
        return Err("可见仓库不足以确定主路".into());
    }
    let target = center.map(|v| v / count);
    // Prefer three distinct lanes, then the main lane nearest the cluster.
    // With two observations, reuse the main lane rather than invent a third.
    let mut options = Vec::new();
    for (i, &main) in lanes.iter().enumerate() {
        let inward = match side {
            Side::Left => target[0] - main[0],
            Side::Right => main[0] - target[0],
        };
        if inward < 80 {
            continue;
        }
        let independent = |&p: &Point| distance_sq(p, main) >= 80 * 80;
        let upper = lanes[..i].iter().copied().find(independent).unwrap_or(main);
        let lower = lanes[i + 1..].iter().rev().copied().find(independent).unwrap_or(main);
        if distance_sq(upper, lower) < 80 * 80 {
            continue;
        }
        if let Some(spells) = spell_path(main, target) {
            let units = [upper, main, lower];
            let reused = main == upper || main == lower;
            options.push(((reused, distance_sq(main, target)), units, spells));
        }
    }
    let Some((_, units, spells)) = options.into_iter().min_by_key(|o| o.0) else {
        return Err("主路间距不足或法术路径被界面遮挡".into());
    };
    Ok(Formation {
        side,
        units,
        spells,
        reason: decision.reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Edge pairs and storage centres from 0002-FindUnit, isolated from the
    // recognition stage so these tests also cover missing observations.
    fn scene() -> (Vec<Building>, Boundary) {
        let buildings = [
            ("gold", [882, 378]),
            ("elixir", [718, 226]),
            ("elixir", [772, 268]),
            ("elixir", [806, 408]),
        ]
        .map(|(kind, center)| Building {
            kind: kind.into(),
            center,
        })
        .to_vec();
        let boundary = Boundary {
            polygon: vec![
                [203, 293],
                [483, 83],
                [784, 70],
                [1065, 281],
                [1076, 380],
                [984, 449],
                [321, 483],
                [167, 367],
            ],
            candidates: vec![[1057, 250], [961, 178], [1070, 409]],
        };
        (buildings, boundary)
    }

    #[test]
    fn main_lane_and_spells_follow_the_observed_side() {
        let (mut buildings, mut boundary) = scene();
        for expected in [Side::Right, Side::Left] {
            let plan = select(&buildings, Some(&boundary)).unwrap();
            assert_eq!(plan.side, expected);
            assert_eq!(plan.units[1][1], 250);
            assert!(plan.units.windows(2).all(|p| p[0][1] < p[1][1]));
            assert!(plan.units.iter().all(|p| boundary.candidates.contains(p)));
            assert!(plan.spells.iter().copied().all(clear));
            assert!(plan
                .spells
                .windows(2)
                .all(|p| p[1][0].abs_diff(640) < p[0][0].abs_diff(640)));
            for p in buildings
                .iter_mut()
                .map(|b| &mut b.center)
                .chain(&mut boundary.candidates)
                .chain(&mut boundary.polygon)
            {
                p[0] = 1280 - p[0];
            }
            boundary.polygon.reverse();
        }
    }

    #[test]
    fn two_lanes_reuse_only_a_confirmed_point() {
        let (buildings, mut boundary) = scene();
        boundary.candidates.remove(0);
        let plan = select(&buildings, Some(&boundary)).unwrap();
        assert!(plan.units.iter().all(|p| boundary.candidates.contains(p)));
        assert_ne!(plan.units[0], plan.units[2]);
    }

    #[test]
    fn missing_evidence_and_gaps_do_not_create_taps() {
        let (buildings, mut boundary) = scene();
        assert!(select(&buildings, None).is_err());
        assert!(select(&buildings[..2], Some(&boundary)).is_err());
        boundary.candidates = vec![[961, 178], [1090, 330]];
        assert!(direction::choose(&buildings, Some(&boundary)).side.is_some());
        assert!(select(&buildings, Some(&boundary)).is_err());
        boundary.candidates[1] = [1060, 500];
        assert!(select(&buildings, Some(&boundary)).is_err());
        assert!(spell_path([1110, 420], [980, 530]).is_none());
    }
}
