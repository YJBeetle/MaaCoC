//! Visible deployment boundary on a confirmed, unzoomed preparation frame.
//! Coordinates are diagnostic only and become stale as soon as the camera moves.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Boundary {
    /// Endpoints of visible edges clockwise, with gaps joined for display only.
    pub polygon: Vec<[i32; 2]>,
    pub candidates: Vec<[i32; 2]>,
}

fn pixel(frame: &[u8], x: i32, y: i32) -> [i32; 3] {
    let i = 3 * (1280 * y + x) as usize;
    [frame[i + 2] as i32, frame[i + 1] as i32, frame[i] as i32]
}

pub(crate) fn clear(x: i32, y: i32) -> bool {
    (115..1165).contains(&x)
        && (65..551).contains(&y)
        && !(x < 270 && y < 225)
        && !(x > 970 && y < 185)
        && !(x > 990 && y > 447)
        && !(x < 435 && y > 485)
        && !((535..745).contains(&x) && y < 110)
}

fn grass([r, g, b]: [i32; 3]) -> bool {
    g >= r + 5 && g > b && g > 70
}

// A thin translucent line on grass. Compare chroma to both flanks so
// a change in scenery or lighting doesn't require a specific shade of red.
fn ridge(frame: &[u8], x: i32, y: i32) -> bool {
    let [r, g, b] = pixel(frame, x, y);
    if r < 90 || r < g - 10 || b > 140 {
        return false;
    }
    [-4, 4].into_iter().all(|dy| {
        let [a, c, d] = pixel(frame, x, y + dy);
        a - c <= 27 && c > d && c > 70 && r - g - (a - c) >= 25
    })
}

fn slope(u: i32) -> i32 {
    (3 * u + 2) / 4
}

fn open_patch(frame: &[u8], x: i32, y: i32) -> bool {
    (-9..=9).step_by(3).all(|dx| {
        (-9..=9)
            .step_by(3)
            .all(|dy| clear(x + dx, y + dy) && grass(pixel(frame, x + dx, y + dy)))
    })
}

/// Only call after FindNext confirms a preparation frame. Require all four
/// sides to be observed, even though not every side needs a clear candidate.
pub fn analyze(frame: &[u8]) -> Option<Boundary> {
    if frame.len() != 1280 * 720 * 3 {
        return None;
    }
    let mut polygon = Vec::new();
    let mut candidates = Vec::new();
    for (sx, sy) in [(-1, -1), (1, -1), (1, 1), (-1, 1)] {
        let point = |u, v| [640 + sx * u, 340 + sy * v];
        // Fold each quadrant onto outward axes. Vote once per column
        // for each plausible offset of the isometric grid (3:4 slope).
        let mut rows = vec![Vec::new(); 450];
        for u in 95..525 {
            let mut next_offset = 0;
            for v in 0..275 {
                let k = v + slope(u);
                let [x, y] = point(u, v);
                if !(260..448).contains(&k) || !clear(x, y) || !ridge(frame, x, y) {
                    continue;
                }
                for i in (k - 1).max(next_offset)..=k + 1 {
                    rows[i as usize].push(u);
                }
                next_offset = k + 2;
            }
        }
        let k = rows.iter().enumerate().max_by_key(|(_, n)| n.len())?.0;
        let cols = &rows[k];
        if cols.len() < 60 {
            return None;
        }
        // Dense local runs tolerate small occlusions, but never project
        // a deployment point across an unsupported gap.
        let on_line = |u| point(u, k as i32 - slope(u));
        let mut spans = Vec::new();
        for &u in cols {
            let n = cols.partition_point(|&a| a <= u + 20) - cols.partition_point(|&a| a < u - 20);
            if n >= 26 {
                spans.push((n, u));
            }
        }
        if spans.last()?.1 - spans.first()?.1 < 32 {
            return None;
        }
        let mut ends = [on_line(spans.first()?.1), on_line(spans.last()?.1)];
        if sx == sy {
            ends.reverse();
        }
        polygon.extend(ends);
        spans.sort_unstable();
        let mut prior = None;
        for (_, u) in spans.into_iter().rev() {
            // 20 px outward along the normal. Reject a second parallel
            // ridge beyond this segment (e.g. a stepped boundary).
            let [x, y] = point(u + 12, k as i32 - slope(u) + 16);
            if prior.is_some_and(|prev: i32| (prev - u).abs() < 90) || !clear(x, y) {
                continue;
            }
            if rows
                .iter()
                .skip(k + 5)
                .any(|row| row.partition_point(|&a| a <= u + 32) - row.partition_point(|&a| a < u - 8) >= 12)
            {
                continue;
            }
            if open_patch(frame, x, y) {
                candidates.push([x, y]);
                if prior.replace(u).is_some() {
                    break;
                }
            }
        }
    }
    (!candidates.is_empty()).then_some(Boundary { polygon, candidates })
}

#[cfg(test)]
mod tests {
    use super::*;
    use maa_framework::buffer::MaaImageBuffer;

    fn load(file: &str) -> Vec<u8> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/frames");
        let mut image = MaaImageBuffer::new().unwrap();
        image.set_encoded(&std::fs::read(root.join(file)).unwrap()).unwrap();
        image.raw_data().unwrap().to_vec()
    }

    #[test]
    fn candidates_are_outside_observed_edges() {
        for file in [
            "0002-FindUnit.png",
            "0006-FindUnit-SuperDragon.png",
            "0007-FindNext.png",
            "0020-EventUnits.png",
            "0029-BattleOpening.png",
            "0031-BattleOpeningEn.png",
            "0046-PrepFindNext.png",
        ] {
            let boundary = analyze(&load(file)).unwrap_or_else(|| panic!("{file}"));
            assert_eq!(boundary.polygon.len(), 8);
            assert!((1..=8).contains(&boundary.candidates.len()));
            for [x, y] in boundary.candidates {
                assert!(clear(x, y), "{file}: {x},{y}");
                // The exterior is on the left of a clockwise screen-space edge.
                assert!(
                    boundary.polygon.as_chunks::<2>().0.iter().any(|edge| {
                        let [a, b] = edge[0];
                        let [dx, dy] = [edge[1][0] - a, edge[1][1] - b];
                        let cross = dx * (y - b) - dy * (x - a);
                        let dot = dx * (x - a) + dy * (y - b);
                        cross < 0 && (-30..=dx * dx + dy * dy + 30).contains(&dot)
                    }),
                    "{file}: {x},{y}"
                );
            }
        }
    }

    #[test]
    fn edges_track_visible_red_strokes_on_grass() {
        let boundary = analyze(&load("0046-PrepFindNext.png")).unwrap();
        // Manually sampled strokes in the four quadrants, clockwise.
        for (edge, [x, y]) in
            boundary
                .polygon
                .as_chunks::<2>()
                .0
                .iter()
                .zip([[300, 215], [990, 228], [1000, 449], [275, 451]])
        {
            let [a, b] = edge[0];
            let [dx, dy] = [edge[1][0] - a, edge[1][1] - b];
            assert!((x - a).abs() <= dx.abs());
            assert!((dx * (y - b) - dy * (x - a)).abs() <= 4 * dx.abs(), "{edge:?}");
        }
    }

    #[test]
    fn rejects_missing_edges_and_non_preparation_frames() {
        assert!(analyze(&[]).is_none());
        assert!(analyze(&vec![0; 1280 * 720 * 3]).is_none());
        for file in [
            "0001-ExceptionConfirmation.png",
            "0008-DeployedCards.png",
            "0033-XiaomiNoStorageTooltip.png",
            "0040-VillageAttackStart.png",
            "0043-VictoryReturnHome.png",
            "0044-ModeSelectFindMatch.png",
            "0060-ChestSkip.png",
        ] {
            assert!(analyze(&load(file)).is_none(), "{file}");
        }
        let mut partial = load("0046-PrepFindNext.png");
        for row in partial.as_chunks_mut::<{ 1280 * 3 }>().0.iter_mut().take(340) {
            row[..640 * 3].fill(0);
        }
        assert!(analyze(&partial).is_none());
    }
}
