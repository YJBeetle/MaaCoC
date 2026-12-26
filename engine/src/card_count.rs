//! Read a white ×N badge from an already identified troop, squad or spell.
//! Counts are advisory only. Never guess a partial or depleted badge.
const WIDTH: usize = 78;
const HEIGHT: usize = 27;

// 10x12 row-major masks, high bit first. From fixtures 0002, 0006, 0007,
// 0063 and a local FindNext capture (7). The 8 is from 0029's loot counter,
// pending a real ×8 card. Keep the acceptance margin even for close glyphs.
const DIGITS: [u128; 10] = [
    0x7f1fefbbcfe3f8fe3f8fe3fcf7f9fe, // 0
    0x3ffff3fcff3fcff3fcff3fcff3fcfc, // 1
    0x7f9fe03c0f07c3f7e3e0f83e0ffffe, // 2
    0xff3fe0781e070780781f07c1fffbf8, // 3
    0x0f07e3f8ee339cef7bffffc1e0380c, // 4
    0x7fbfef03c0f03f07fc1f07c1eff3e0, // 5
    0x071fc7c1c0f03fcfff8ee1bce7f8fc, // 6
    0x7ffff07c1e0783c0e0781c0f0781e0, // 7
    0x060fe7398e730fc3f9cfe3f8f7f8fc, // 8
    0x3f9fe71dc7f1fffffc0701c0f3f0f0, // 9
];
const PREFIX: u128 = 0xe1f8e771fc3e0f83e0f87f1dce3b87;

struct Glyph {
    left: usize,
    right: usize,
    bottom: usize,
    height: usize,
    bits: u128,
}

impl Glyph {
    fn digit(&self) -> Option<u32> {
        if !(13..=18).contains(&self.height) {
            return None;
        }
        let errors = DIGITS.map(|reference| (reference ^ self.bits).count_ones());
        let (n, &error) = errors.iter().enumerate().min_by_key(|(_, e)| **e)?;
        let width = self.right - self.left + 1;
        if error > 20 || (n == 1) != (width <= 7) || errors.iter().enumerate().any(|(i, &e)| i != n && e < error + 7) {
            return None;
        }
        Some(n as u32)
    }
}

pub fn read_count(frame: &[u8], x: usize, y: usize) -> Option<u32> {
    if frame.len() != 1280 * 720 * 3 || x > 1280 - 90 || y > 720 - HEIGHT {
        return None;
    }
    // A light card background or selected border can overlap text columns.
    // Isolate connected components before sampling their individual bounds.
    let mut mask = [false; WIDTH * HEIGHT];
    for (i, white) in mask.iter_mut().enumerate() {
        let at = ((y + i / WIDTH) * 1280 + x + 12 + i % WIDTH) * 3;
        let [b, g, r] = [frame[at], frame[at + 1], frame[at + 2]];
        let low = b.min(g).min(r);
        *white = low > 210 && b.max(g).max(r) - low < 45;
    }
    let mut glyphs = Vec::new();
    let mut pending = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] {
            continue;
        }
        let (mut left, mut right, mut bottom) = (WIDTH, 0, 0);
        let top = start / WIDTH;
        pending.push(start);
        mask[start] = false;
        let mut rows = [0u128; HEIGHT];
        while let Some(i) = pending.pop() {
            let (col, row) = (i % WIDTH, i / WIDTH);
            left = left.min(col);
            right = right.max(col);
            bottom = bottom.max(row);
            rows[row] |= 1 << col;
            for v in row.saturating_sub(1)..=(row + 1).min(HEIGHT - 1) {
                for u in col.saturating_sub(1)..=(col + 1).min(WIDTH - 1) {
                    let j = v * WIDTH + u;
                    if std::mem::take(&mut mask[j]) {
                        pending.push(j);
                    }
                }
            }
        }
        let width = right - left + 1;
        let height = bottom - top + 1;
        if !(4..=16).contains(&width) || !(11..=18).contains(&height) || !(15..=24).contains(&bottom) {
            continue;
        }
        let mut bits = 0;
        for v in 0..12 {
            let row = rows[top + (2 * v + 1) * height / 24];
            for u in 0..10 {
                let col = left + (2 * u + 1) * width / 20;
                bits = (bits << 1) | ((row >> col) & 1);
            }
        }
        glyphs.push(Glyph {
            left,
            right,
            bottom,
            height,
            bits,
        });
    }
    glyphs.sort_by_key(|g| g.left);
    let (prefix, digits) = glyphs.split_first()?;
    if !(1..=3).contains(&digits.len())
        || (prefix.bits ^ PREFIX).count_ones() > 28
        || !(65..=74).contains(&digits.last()?.right)
    {
        return None;
    }
    let mut right = prefix.right;
    let mut value = 0;
    for glyph in digits {
        if !(1..=5).contains(&glyph.left.checked_sub(right)?) || glyph.bottom.abs_diff(prefix.bottom) > 2 {
            return None;
        }
        value = value * 10 + glyph.digit()?;
        if value == 0 {
            return None;
        }
        right = glyph.right;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use maa_framework::buffer::MaaImageBuffer;

    fn frame(name: &str) -> Vec<u8> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/frames");
        let mut image = MaaImageBuffer::new().unwrap();
        image
            .set_encoded(&std::fs::read(dir.join(format!("{name}.png"))).unwrap())
            .unwrap();
        image.raw_data().unwrap().to_vec()
    }

    #[test]
    fn reads_badges_on_real_cards() {
        for (name, positions) in [
            ("0002-FindUnit", &[(91, 11), (188, 4), (285, 2), (900, 11)][..]),
            (
                "0006-FindUnit-SuperDragon",
                &[(97, 6), (194, 1), (291, 3), (798, 5), (894, 1)],
            ),
            ("0007-FindNext", &[(91, 6), (188, 9), (285, 5), (900, 11)]),
            ("0020-EventUnits", &[(91, 5), (188, 6), (285, 2)]),
            ("0046-PrepFindNext", &[(91, 16), (188, 2), (803, 11)]),
            ("0059-FindUnit-BarchSquad", &[(188, 1)]),
            ("0063-FindUnit-EventPekka", &[(201, 40)]),
        ] {
            let pixels = frame(name);
            for &(x, expected) in positions {
                assert_eq!(read_count(&pixels, x, 594), Some(expected), "{name} x={x}");
            }
        }
        assert_eq!(read_count(&frame("0003-FindUnit"), 91, 588), Some(11));
    }

    #[test]
    fn rejects_spent_cards_missing_prefix_and_invalid_bounds() {
        for (name, x) in [
            ("0008-DeployedCards", 91),
            ("0010-DepletedSpell", 900),
            ("0059-FindUnit-BarchSquad", 900),
            ("0040-VillageAttackStart", 91),
        ] {
            assert_eq!(read_count(&frame(name), x, 594), None);
        }
        let mut pixels = frame("0002-FindUnit");
        for row in pixels.as_chunks_mut::<{ 1280 * 3 }>().0.iter_mut().skip(594).take(27) {
            row[145 * 3..159 * 3].fill(0);
        }
        assert_eq!(read_count(&pixels, 91, 594), None);
        assert_eq!(read_count(&pixels, usize::MAX, 594), None);
        assert_eq!(read_count(&pixels, 91, usize::MAX), None);
        assert_eq!(read_count(&[], 91, 594), None);
    }
}
