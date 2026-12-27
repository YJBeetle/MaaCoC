//! Visible deployment boundary on a confirmed, stable preparation frame.
//! Coordinates become stale as soon as the camera moves.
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
    (115..1165).contains(&x) && visible(x, y)
}

// Zoom can put the red line near the display edge. Accept that evidence,
// but keep the wider side margins in clear() for all candidate points.
fn visible(x: i32, y: i32) -> bool {
    (67..1213).contains(&x)
        && (65..551).contains(&y)
        && !(x < 270 && y < 225)
        && !(x > 970 && y < 185)
        && !(x > 990 && y > 447)
        && !(x < 650 && y > 485)
        && !((535..745).contains(&x) && y < 110)
}

fn grass([r, g, b]: [i32; 3]) -> bool {
    // Some battlefields use ochre grass. In that case require strong
    // separation from blue, and check the whole patch below.
    g > 70 && g > b && (g >= r + 5 || (g + 24 >= r && g > b + 40))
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
        a - c <= 27 && c > d + 12 && c > 70 && r - g - (a - c) >= 25
    })
}

fn slope(u: i32) -> i32 {
    (3 * u + 2) / 4
}

fn open_patch(frame: &[u8], x: i32, y: i32) -> bool {
    let mut tint = 0;
    for dx in (-9..=9).step_by(3) {
        for dy in (-9..=9).step_by(3) {
            let p = pixel(frame, x + dx, y + dy);
            if !clear(x + dx, y + dy) || !grass(p) {
                return false;
            }
            tint += p[0] - p[1];
        }
    }
    tint <= 6 * 49
}

/// Only call after FindNext confirms a preparation frame. Require all four
/// sides to be observed, even though not every side needs a clear candidate.
pub fn analyze(frame: &[u8]) -> Option<Boundary> {
    if frame.len() != 1280 * 720 * 3 {
        return None;
    }
    const MIN_COLUMNS: usize = 60;
    const OUTER: usize = 260;
    const MAX_OFFSET: usize = 570;
    let mut polygon = Vec::new();
    let mut candidates = Vec::new();
    let mut recessed = false;
    let mut min_outer = usize::MAX;
    for (sx, sy) in [(-1, -1), (1, -1), (1, 1), (-1, 1)] {
        let point = |u, v| [640 + sx * u, 340 + sy * v];
        // Fold each quadrant onto outward axes. Vote once per column
        // for each plausible offset of the isometric grid (3:4 slope).
        let mut rows = vec![Vec::new(); MAX_OFFSET + 1];
        for u in 95..573 {
            let mut next_offset = 0;
            for v in -110..=275 {
                let k = v + slope(u);
                let [x, y] = point(u, v);
                if !(150..MAX_OFFSET as i32).contains(&k)
                    || (k >= OUTER as i32 - 1 && v < 0)
                    || !visible(x, y)
                    || !ridge(frame, x, y)
                {
                    continue;
                }
                for i in (k - 1).max(next_offset)..=k + 1 {
                    rows[i as usize].push(u);
                }
                next_offset = k + 2;
            }
        }
        // Prefer an outer edge. A split layout may have one corner
        // recessed across the midline (the other part is under the HUD).
        let k = rows
            .iter()
            .enumerate()
            .max_by_key(|(k, n)| (*k >= OUTER && n.len() >= MIN_COLUMNS, n.len()))?
            .0;
        let cols = &rows[k];
        if cols.len() < MIN_COLUMNS {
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
        if k < OUTER {
            // This visible stroke supports the outline only. The outward
            // normal may lead into another building group, so never use it.
            let crosses_middle = (ends[0][1] - 340) * (ends[1][1] - 340) < 0;
            if recessed || !crosses_middle || cols.len() < MIN_COLUMNS * 2 || spans.len() < 90 {
                return None;
            }
            recessed = true;
            continue;
        }
        min_outer = min_outer.min(cols.len());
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
    if recessed && min_outer < MIN_COLUMNS * 2 {
        return None;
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
            "0025-BattleBlimp.png",
            "0026-DepletedBlimp.png",
            "0041-BattleEndButton.png",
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

    #[test]
    fn reacquires_visible_strokes_after_zoom_pan_and_mirror() {
        let source = load("0046-PrepFindNext.png");
        // Simulate a camera crop. No old coordinates are passed to analyze.
        let crop = |percent: i32, shift: i32| {
            let mut frame = vec![0; source.len()];
            for (i, p) in frame.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let x = 640 + (i as i32 % 1280 - 640 - shift) * 100 / percent;
                let y = 340 + (i as i32 / 1280 - 340) * 100 / percent;
                if (0..1280).contains(&x) && (0..720).contains(&y) {
                    let j = ((y * 1280 + x) * 3) as usize;
                    p.copy_from_slice(&source[j..j + 3]);
                }
            }
            frame
        };
        let mut frame = crop(114, 30);
        let original = analyze(&frame).unwrap();
        for row in frame.as_chunks_mut::<{ 1280 * 3 }>().0 {
            row.as_chunks_mut::<3>().0.reverse();
        }
        let mirrored = analyze(&frame).unwrap();
        // Opposite sides have different HUD exclusions. Compare a supported
        // pair away from those controls, not the exact number of points.
        assert!(original.candidates.iter().any(|&[x, y]| x < 400
            && mirrored
                .candidates
                .iter()
                .any(|&[a, b]| (1279 - x - a).abs() <= 3 && (y - b).abs() <= 3)));
        assert!(analyze(&crop(132, -110)).is_none());
    }

    #[test]
    fn recessed_edge_confirms_shape_but_cannot_offer_a_lane() {
        // A split-layout corner on ochre grass. Hide the fourth edge,
        // then add its visible section across the centerline.
        let mut frame = vec![0; 1280 * 720 * 3];
        for p in frame.as_chunks_mut::<3>().0 {
            *p = [38, 131, 133];
        }
        let stroke = |frame: &mut [u8], sx: i32, sy: i32, k: i32| {
            for u in 125..465 {
                let x = 640 + sx * u;
                let y = 340 + sy * (k - slope(u));
                let i = 3 * (1280 * y + x) as usize;
                frame[i..i + 3].copy_from_slice(&[30, 99, 170]);
            }
        };
        stroke(&mut frame, -1, -1, 385);
        stroke(&mut frame, 1, -1, 352);
        stroke(&mut frame, 1, 1, 339);
        assert!(analyze(&frame).is_none());
        stroke(&mut frame, -1, 1, 198);
        let boundary = analyze(&frame).unwrap();
        assert!(boundary
            .candidates
            .iter()
            .all(|&[x, y]| x > 640 || (340 - y + slope(640 - x) - 410).abs() <= 1));
        assert!(boundary.candidates.iter().any(|&[x, _]| x < 640));
    }

    #[test]
    fn yellow_grass_is_distinct_from_gold_trim_and_boost_controls() {
        let mut frame = vec![0; 1280 * 720 * 3];
        for p in frame.as_chunks_mut::<3>().0 {
            *p = [38, 131, 133];
        }
        assert!(open_patch(&frame, 380, 420));
        assert!(!open_patch(&frame, 500, 523));
        assert!(!open_patch(&frame, 1080, 480));
        assert!(analyze(&frame).is_none());
        for p in frame.as_chunks_mut::<3>().0 {
            *p = [40, 130, 150];
        }
        assert!(!open_patch(&frame, 380, 420));
    }
}
