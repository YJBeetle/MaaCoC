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
    pub side: Option<Side>,
    pub reason: String,
}

/// Only the assessment survives a camera change. Never retain deployment
/// coordinates in the running task or adjust the selected plan here.
pub fn analyze_preparation(image: &MaaImageBuffer) -> Option<ScoutAdvice> {
    let decision = crate::battlefield::inspect(image)?.2;
    Some(ScoutAdvice {
        side: decision.side,
        reason: decision.reason,
    })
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
    fn high_and_low_fill_tanks_require_visible_bases() {
        for (file, expected) in [
            (
                "0046-PrepFindNext.png",
                [[559, 152], [294, 251], [294, 416], [559, 516]],
            ),
            ("0002-FindUnit.png", [[532, 201], [720, 223], [776, 265], [806, 408]]),
        ] {
            let image = load(file);
            let points = centers_bgr(image.raw_data().unwrap()).unwrap();
            assert!(points.len() <= 4, "{points:?}");
            for [a, b] in expected
                .into_iter()
                .filter(|[x, _]| !file.starts_with("0002") || *x > 690)
            {
                assert!(
                    points.iter().any(|[x, y]| x.abs_diff(a) <= 5 && y.abs_diff(b) <= 5),
                    "{file} {a},{b} {points:?}"
                );
            }
        }
    }

    #[test]
    fn live_and_offline_inspection_agree_on_preparation_frames() {
        for (file, expected) in [
            ("0002-FindUnit.png", Some(Side::Right)),
            ("0007-FindNext.png", Some(Side::Right)),
            ("0046-PrepFindNext.png", Some(Side::Left)),
            ("0006-FindUnit-SuperDragon.png", None),
            ("0020-EventUnits.png", None),
            ("0029-BattleOpening.png", None),
            ("0031-BattleOpeningEn.png", None),
        ] {
            let image = load(file);
            let live = analyze_preparation(&image).unwrap();
            assert_eq!(live.side, expected, "{file}");
            assert!(!live.reason.is_empty());
            let offline = crate::battlefield::analyze(&image, &[], true);
            assert_eq!(live.side, offline.side);
            assert!(offline.summary.starts_with(&live.reason));
        }
        assert!(centers_bgr(&[]).is_none());
        assert!(analyze_preparation(&MaaImageBuffer::new().unwrap()).is_none());
    }
}
