//! Conservative storage landmarks in the standard pre-zoom preparation view.
//! The caller confirms the battle page. These coordinates expire on camera movement.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Building {
    pub kind: String,
    pub center: [i32; 2],
}

#[derive(Clone, Copy)]
struct Pixel {
    b: u8,
    g: u8,
    r: u8,
}
impl Pixel {
    fn gold(self) -> bool {
        self.r > 165 && self.g > 100 && self.r > self.g && self.b < 130 && self.r.saturating_sub(self.b) > 55
    }
    fn blue(self) -> bool {
        self.b > 130 && self.b.saturating_sub(self.r) > 40 && self.b > self.g
    }
    fn purple(self) -> bool {
        self.b > 35 && self.b < 140 && self.b.saturating_sub(self.g) > 10 && self.r > self.g && self.b > self.r
    }
    fn wood(self) -> bool {
        self.r > 135 && self.r.saturating_sub(self.g) > 15 && self.g.saturating_sub(self.b) > 10 && self.b > 85
    }
    fn black(self) -> bool {
        self.r.max(self.g).max(self.b) < 55
    }
}

pub fn detect(frame: &[u8]) -> Vec<Building> {
    if frame.len() != 1280 * 720 * 3 {
        return vec![];
    }
    let mut found: Vec<Building> = vec![];
    for y in 90..552 {
        for x in 154..1126 {
            // Mask counters and the Next button.
            if (x < 260 && y < 205) || (x > 940 && y < 190) || (x > 995 && y > 430) {
                continue;
            }
            let pixel = |dx: i32, dy: i32| {
                let i = 3 * ((y + dy) * 1280 + x + dx) as usize;
                Pixel {
                    b: frame[i],
                    g: frame[i + 1],
                    r: frame[i + 2],
                }
            };
            // Count pixels in a small neighborhood to tolerate subpixel alignment.
            let count = |cx: i32, cy: i32, r: i32, color: fn(Pixel) -> bool| {
                (cy - r..=cy + r)
                    .map(|v| (cx - r..=cx + r).filter(|&u| color(pixel(u, v))).count())
                    .sum::<usize>()
            };
            let anchor = pixel(0, 0);
            // The dark metal vault has a blue clasp, a shaded opening, and
            // a pair of matching gold/blue corner posts (0002-FindUnit).
            let metal_vault = anchor.blue()
                && pixel(0, -12).black()
                && pixel(0, 9).black()
                && count(0, -12, 4, Pixel::black) >= 60
                && count(0, 2, 3, Pixel::gold) >= 4
                && [-1, 1].into_iter().all(|s| {
                    count(s * 18, -14, 4, Pixel::gold) >= 7
                        && count(s * 18, -16, 4, Pixel::blue) >= 5
                        && count(s * 7, -3, 2, Pixel::gold) >= 2
                });
            // The wood-rimmed vault in 0046 has a broader front panel and
            // three visible blue feet. Ignore obscured or filled openings.
            let wood_vault = anchor.wood()
                && pixel(0, -13).black()
                && count(0, -12, 4, Pixel::black) >= 45
                && count(0, 21, 4, Pixel::blue) >= 20
                && count(0, 11, 3, Pixel::wood) >= 10
                && [-1, 1]
                    .into_iter()
                    .all(|s| count(s * 15, -10, 3, Pixel::wood) >= 10 && count(s * 19, 10, 4, Pixel::blue) >= 6);
            // A dark tank shares the gold trim and pedestal of an elixir
            // tank. Require dark purple panels on both sides of the seam.
            let dark_tank = anchor.gold()
                && pixel(0, -21).gold()
                && pixel(0, 17).gold()
                && count(0, 22, 3, Pixel::blue) >= 10
                && count(0, 0, 3, Pixel::gold) >= 20
                && [-1, 1].into_iter().all(|s| {
                    count(s * 14, -11, 3, Pixel::gold) >= 11
                        && count(s * 18, 4, 4, Pixel::gold) >= 7
                        && count(s * 20, 11, 4, Pixel::blue) >= 9
                        && count(s * 7, 8, 4, Pixel::purple) >= 15
                });
            let kind = if metal_vault || wood_vault {
                "gold"
            } else if dark_tank {
                "dark"
            } else {
                continue;
            };
            if !found
                .iter()
                .any(|b| b.center[0].abs_diff(x) < 25 && b.center[1].abs_diff(y) < 25)
            {
                found.push(Building {
                    kind: kind.into(),
                    center: [x, y],
                });
            }
        }
    }
    // Impossible counts indicate ambiguous shapes. Discard that class.
    for (kind, limit) in [("gold", 4), ("dark", 1)] {
        if found.iter().filter(|b| b.kind == kind).count() > limit {
            found.retain(|b| b.kind != kind);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use maa_framework::buffer::MaaImageBuffer;

    fn load(file: &str) -> Vec<u8> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/frames");
        let mut img = MaaImageBuffer::new().unwrap();
        img.set_encoded(&std::fs::read(dir.join(file)).unwrap()).unwrap();
        img.raw_data().unwrap().to_vec()
    }

    fn check(frame: &[u8], expected: &[(&str, [i32; 2])]) {
        let hits = detect(frame);
        assert_eq!(hits.len(), expected.len(), "{hits:?}");
        for &(kind, [x, y]) in expected {
            assert!(
                hits.iter()
                    .any(|b| b.kind == kind && b.center[0].abs_diff(x) <= 6 && b.center[1].abs_diff(y) <= 6),
                "{kind} at {x},{y}: {hits:?}"
            );
        }
    }

    #[test]
    fn metal_vaults_and_dark_tank() {
        check(
            &load("0002-FindUnit.png"),
            &[
                ("gold", [587, 155]),
                ("gold", [455, 271]),
                ("gold", [885, 379]),
                ("gold", [731, 477]),
                ("dark", [653, 248]),
            ],
        );
    }

    #[test]
    fn wooden_vaults_ignore_obstructed_corner_and_pink_tanks() {
        check(
            &load("0046-PrepFindNext.png"),
            &[
                ("gold", [603, 118]),
                ("gold", [946, 440]),
                ("gold", [603, 548]),
                ("dark", [405, 327]),
            ],
        );
    }

    #[test]
    fn unrelated_frames_and_incomplete_data_are_rejected() {
        check(&load("0043-VictoryReturnHome.png"), &[]);
        check(&load("0044-ModeSelectFindMatch.png"), &[]);
        check(&[], &[]);
    }
}
