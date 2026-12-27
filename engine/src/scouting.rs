//! Read-only advice for a confirmed FindNext frame, before camera movement.
use maa_framework::buffer::MaaImageBuffer;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScoutAdvice {
    pub side: Side,
    /// Visible elixir storage centers on the preferred side of the preparation
    /// frame. They are invalid after zooming and are never used as tap targets.
    pub targets: Vec<[i32; 2]>,
}

/// Caller must first confirm the preparation page with FindNext. No additional OCR or capture.
pub fn analyze_preparation(image: &MaaImageBuffer) -> Option<ScoutAdvice> {
    if (image.width() as u32, image.height() as u32) != crate::MATCH_SIZE || image.channels() != 3 {
        return None;
    }
    analyze_bgr(image.raw_data()?)
}

pub(crate) fn centers_bgr(frame: &[u8]) -> Option<Vec<[i32; 2]>> {
    if frame.len() != 1280 * 720 * 3 {
        return None;
    }
    let pixel = |x: usize, y: usize| {
        let i = 3 * (1280 * y + x);
        (frame[i], frame[i + 1], frame[i + 2])
    };
    let pink = |x, y| {
        let (b, g, r) = pixel(x, y);
        b > 200 && r > 190 && g < 150 && r - g > 55 && b - g > 55
    };
    let mut centers: Vec<[i32; 2]> = Vec::new();
    // Sample only the battlefield, excluding counters, cards and the Next button.
    for y in (90..552).step_by(4) {
        let mut x = 154;
        while x < 1126 {
            if !pink(x, y) {
                x += 4;
                continue;
            }
            let mut left = x;
            while left > 154 && pink(left - 1, y) {
                left -= 1;
            }
            while x < 1126 && pink(x, y) {
                x += 1;
            }
            let cx = (left + x) / 2;
            if !(22..=30).contains(&(x - left))
                || (cx < 260 && y < 205)
                || (cx > 940 && y < 190)
                || (cx > 995 && y > 430)
            {
                continue;
            }
            let mut top = y;
            while top > y - 15 && pink(cx, top - 1) {
                top -= 1;
            }
            let cy = top + 6;
            if centers
                .iter()
                .any(|[a, b]| a.abs_diff(cx as i32) < 32 && b.abs_diff(cy as i32) < 32)
            {
                continue;
            }
            // A wide pink oval, gold stem and blue pedestal distinguish the
            // tank in 0046-PrepFindNext from small collector windows and spells.
            let gold = (cy + 7..=cy + 15)
                .filter(|&row| {
                    let (b, g, r) = pixel(cx, row);
                    r > 155 && g > 100 && r > g && b < 135
                })
                .count();
            let blue = (cy + 18..=cy + 26)
                .filter(|&row| {
                    let (b, g, r) = pixel(cx, row);
                    b > 150 && b > g && b.saturating_sub(r) > 65
                })
                .count();
            if gold >= 4 && blue >= 3 && pink(cx, cy + 2) && pink(cx, cy - 3) && pink(cx - 7, cy) && pink(cx + 7, cy) {
                centers.push([cx as i32, cy as i32]);
                if centers.len() > 4 {
                    return None;
                }
            }
        }
    }
    // A nearly empty, blue-capped tank has a small pink crescent above
    // a gold rim, unlike the wide oval on the full tank. Require the cap,
    // rim and foot together; a pink patch alone is often a collector.
    for y in (100..546).step_by(2) {
        for x in (158..1122).step_by(2) {
            if (x < 260 && y < 205)
                || (x > 940 && y < 190)
                || (x > 995 && y > 430)
                || !pink(x, y)
                || !pink(x - 2, y)
                || !pink(x + 2, y)
                || centers
                    .iter()
                    .any(|[a, b]| a.abs_diff(x as i32) < 32 && b.abs_diff(y as i32) < 32)
            {
                continue;
            }
            let gold = |u, v| {
                let (b, g, r) = pixel(u, v);
                r > 155 && g > 100 && r > g && b < 135
            };
            let blue = |u, v| {
                let (b, g, r) = pixel(u, v);
                b > 125 && b > g && b.saturating_sub(r) > 40
            };
            let band = |row: usize, test: &dyn Fn(usize, usize) -> bool| {
                (row..row + 5)
                    .map(|v| (x - 4..=x + 4).filter(|&u| test(u, v)).count())
                    .sum::<usize>()
            };
            if band(y + 2, &gold) < 12 || band(y - 23, &blue) < 14 || band(y + 8, &blue) < 10 {
                continue;
            }
            let rim = |u: usize| (y - 14..y - 4).any(|v| (u..u + 6).any(|col| gold(col, v)));
            if rim(x - 23) && rim(x + 17) {
                centers.push([x as i32, y as i32 - 12]);
                if centers.len() > 4 {
                    return None;
                }
            }
        }
    }
    Some(centers)
}

fn analyze_bgr(frame: &[u8]) -> Option<ScoutAdvice> {
    advise(centers_bgr(frame)?)
}

pub(crate) fn advise(mut centers: Vec<[i32; 2]>) -> Option<ScoutAdvice> {
    let left = centers.iter().filter(|p| p[0] < 590).count();
    let right = centers.iter().filter(|p| p[0] > 690).count();
    let side = if left >= right + 2 {
        Side::Left
    } else if right >= left + 2 {
        Side::Right
    } else {
        return None;
    };
    centers.retain(|p| if side == Side::Left { p[0] < 590 } else { p[0] > 690 });
    Some(ScoutAdvice { side, targets: centers })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(file: &str) -> MaaImageBuffer {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/frames");
        let mut image = MaaImageBuffer::new().unwrap();
        image.set_encoded(&std::fs::read(root.join(file)).unwrap()).unwrap();
        image
    }

    #[test]
    fn left_elixir_storages_from_real_preparation_frame() {
        let image = load("0046-PrepFindNext.png");
        let advice = analyze_preparation(&image).unwrap();
        assert_eq!(advice.side, Side::Left);
        let expected = [[559, 152], [294, 251], [294, 416], [559, 516]];
        assert_eq!(advice.targets.len(), 4, "{advice:?}");
        for ([x, y], [a, b]) in advice.targets.into_iter().zip(expected) {
            assert!(x.abs_diff(a) <= 3 && y.abs_diff(b) <= 3, "{x},{y}");
        }
    }

    #[test]
    fn low_fill_tanks_on_right_require_visible_bases() {
        let advice = analyze_preparation(&load("0002-FindUnit.png")).unwrap();
        assert_eq!(advice.side, Side::Right);
        assert_eq!(advice.targets.len(), 3);
        for ([x, y], [a, b]) in advice.targets.into_iter().zip([[720, 223], [776, 265], [806, 408]]) {
            assert!(x.abs_diff(a) <= 5 && y.abs_diff(b) <= 5);
        }
        for frame in [
            "0006-FindUnit-SuperDragon.png",
            "0020-EventUnits.png",
            "0029-BattleOpening.png",
            "0031-BattleOpeningEn.png",
        ] {
            assert_eq!(analyze_preparation(&load(frame)), None, "{frame}");
        }
    }

    #[test]
    fn unsupported_frames_give_no_advice() {
        assert!(analyze_bgr(&[]).is_none());
        assert!(analyze_preparation(&load("0007-FindNext.png")).is_none());
        assert!(analyze_preparation(&load("0043-VictoryReturnHome.png")).is_none());
    }

    #[test]
    fn mirrored_and_balanced_layouts_follow_the_visible_targets() {
        let image = load("0046-PrepFindNext.png");
        let original = image.raw_data().unwrap();
        let mut mirrored = original.to_vec();
        for row in mirrored.as_chunks_mut::<3>().0.as_chunks_mut::<1280>().0 {
            row.reverse();
        }
        let advice = analyze_bgr(&mirrored).unwrap();
        assert_eq!(advice.side, Side::Right);
        assert_eq!(advice.targets.len(), 4);
        let first = 200 * 1280 * 3;
        mirrored[..first].copy_from_slice(&original[..first]);
        let partial = analyze_bgr(&mirrored).unwrap();
        assert_eq!(partial.targets.len(), 3);
        assert!(partial.targets.iter().all(|point| point[0] > 690));
        let top = 360 * 1280 * 3;
        mirrored[..top].copy_from_slice(&original[..top]);
        assert!(analyze_bgr(&mirrored).is_none());
    }
}
