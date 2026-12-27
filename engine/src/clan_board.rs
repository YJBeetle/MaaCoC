//! Read the visible, unobstructed Clan Games challenge list in a 720-high BGR frame.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    /// Outer card, including the points or progress bar, in screen coordinates.
    pub rect: [i32; 4],
    pub active: bool,
    pub available: bool,
}

const CARD_WIDTH: usize = 132;
const CARD_HEIGHT: usize = 174;
const LIST_TOP: usize = 115;
const LIST_END: usize = 545;
const PAPER: [u8; 3] = [224, 232, 232];

struct Board<'a> {
    pixels: &'a [[u8; 3]],
    width: usize,
}

impl Board<'_> {
    fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        self.pixels[y * self.width + x]
    }

    fn near(&self, x: usize, y: usize, color: [u8; 3]) -> bool {
        let p = self.pixel(x, y);
        (0..3).all(|c| p[c].abs_diff(color[c]) <= 18)
    }

    fn unobstructed(&self) -> bool {
        let mid = self.width / 2;
        // Read the tab backgrounds below the text, independent of game language.
        // The close button and the blue clan banner below the grid must be bright.
        if !self.near(mid - 142, 73, PAPER)
            || !self.near(mid + 27, 73, [101, 113, 121])
            || !self.near(mid + 197, 73, [101, 113, 121])
            || !self.near(mid + 476, 54, [34, 30, 247])
            || !self.near(mid + 160, 610, [197, 133, 79])
        {
            return false;
        }
        // A detail panel may cover only part of the list without dimming the tabs.
        // Check the uninterrupted paper in the margins and between every column.
        [mid - 200, mid - 14, mid + 140, mid + 295, mid + 474]
            .into_iter()
            .all(|x| {
                (LIST_TOP..LIST_END)
                    .step_by(5)
                    .filter(|&y| !self.near(x, y, PAPER))
                    .count()
                    <= 3
            })
    }

    fn whole_card(&self, x: usize, y: usize) -> bool {
        // Rows scroll freely. Both horizontal outlines must be inside the clip,
        // with a clear gap above the top edge. A points bar alone is insufficient.
        let outlines = (20..113)
            .step_by(10)
            .filter(|&dx| {
                let col = x + dx;
                self.near(col, y - 2, PAPER)
                    && self.pixel(col, y).into_iter().all(|c| c < 160)
                    && self.pixel(col, y + CARD_HEIGHT - 1).into_iter().all(|c| c < 90)
            })
            .count();
        outlines >= 8
            && (20..160).step_by(10).all(|dy| {
                [x, x + CARD_WIDTH - 3]
                    .into_iter()
                    .all(|edge| (edge..edge + 3).any(|col| self.pixel(col, y + dy).into_iter().all(|c| c < 140)))
            })
    }

    fn tile(&self, x: usize, y: usize) -> Tile {
        // The active card uses a gold frame and a progress counter. Other cards
        // can be greyed out. Sample both rails away from the artwork and timer.
        let active = [x + 6, x + CARD_WIDTH - 7].into_iter().all(|col| {
            (20..120)
                .step_by(5)
                .filter(|&dy| {
                    let [b, g, r] = self.pixel(col, y + dy);
                    r >= 190 && g >= 150 && b < 150 && g > b + 40
                })
                .count()
                >= 14
        });
        // Left of the points text and medal, the selectable strip is solid green.
        let available = !active
            && (138..156)
                .filter(|&dy| {
                    let [b, g, r] = self.pixel(x + 20, y + dy);
                    g >= 170 && b < 145 && r < 145
                })
                .count()
                >= 14;
        Tile {
            rect: [x as i32, y as i32, CARD_WIDTH as i32, CARD_HEIGHT as i32],
            active,
            available,
        }
    }
}

/// Return complete cards in reading order. Refuse other tabs, overlays and
/// unsupported buffers before any card is classified.
pub fn detect(frame: &[u8], width: usize, height: usize) -> Option<Vec<Tile>> {
    if height != 720 || !(1280..=1600).contains(&width) || frame.len() != width * height * 3 {
        return None;
    }
    let board = Board {
        pixels: frame.as_chunks::<3>().0,
        width,
    };
    if !board.unobstructed() {
        return None;
    }
    let mut tiles = Vec::with_capacity(8);
    let first = width / 2 - 157;
    let mut y = LIST_TOP;
    while y + CARD_HEIGHT <= LIST_END {
        let before = tiles.len();
        for dx in [0, 155, 309, 464] {
            let x = first + dx;
            if board.whole_card(x, y) {
                tiles.push(board.tile(x, y));
            }
        }
        y += if tiles.len() == before { 1 } else { CARD_HEIGHT };
    }
    (!tiles.is_empty()).then_some(tiles)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint(frame: &mut [u8], width: usize, [x, y, w, h]: [usize; 4], color: [u8; 3]) {
        for row in y..y + h {
            let offset = row * width + x;
            frame.as_chunks_mut::<3>().0[offset..offset + w].fill(color);
        }
    }

    fn page(width: usize) -> Vec<u8> {
        let mid = width / 2;
        let mut frame = vec![0; width * 720 * 3];
        paint(&mut frame, width, [mid - 225, 24, 500, 64], [101, 113, 121]);
        paint(&mut frame, width, [mid - 222, 24, 160, 64], PAPER);
        paint(&mut frame, width, [mid + 470, 35, 16, 30], [34, 30, 247]);
        paint(&mut frame, width, [mid - 240, 88, 754, 464], PAPER);
        paint(&mut frame, width, [mid - 220, 570, 725, 110], [197, 133, 79]);
        frame
    }

    fn card(frame: &mut [u8], width: usize, x: usize, y: usize, rail: [u8; 3], strip: [u8; 3]) {
        paint(frame, width, [x, y, 132, 174], [18; 3]);
        paint(frame, width, [x + 2, y + 2, 128, 170], rail);
        paint(frame, width, [x + 12, y + 11, 108, 110], [244, 212, 212]);
        paint(frame, width, [x + 8, y + 133, 116, 30], strip);
    }

    #[test]
    fn reads_card_states_at_scrolled_offsets_and_excludes_clipped_rows() {
        for width in [1280, 1600] {
            let x = width / 2 - 157;
            let mut frame = page(width);
            card(&mut frame, width, x, 85, [110; 3], [165; 3]);
            card(&mut frame, width, x, 281, [64, 200, 234], [90; 3]);
            card(&mut frame, width, x + 155, 281, [130, 91, 13], [82, 224, 83]);
            card(&mut frame, width, x + 309, 281, [110; 3], [165; 3]);
            card(&mut frame, width, x, 477, [110; 3], [165; 3]);
            let cards = detect(&frame, width, 720).unwrap();
            assert_eq!(cards.len(), 3);
            assert_eq!(cards[0].rect, [x as i32, 281, 132, 174]);
            assert!(cards[0].active && !cards[0].available);
            assert!(!cards[1].active && cards[1].available);
            assert!(!cards[2].active && !cards[2].available);
        }
    }

    #[test]
    fn refuses_obstructions_other_tabs_and_invalid_buffers() {
        let mut frame = page(1280);
        card(&mut frame, 1280, 483, 131, [130, 91, 13], [82, 224, 83]);
        assert!(detect(&frame, 1280, 720).is_some());
        let mut dialog = frame.clone();
        paint(&mut dialog, 1280, [620, 180, 320, 240], [56, 57, 61]);
        assert!(detect(&dialog, 1280, 720).is_none());
        let dimmed: Vec<u8> = frame.iter().map(|v| v / 2).collect();
        assert!(detect(&dimmed, 1280, 720).is_none());
        paint(&mut frame, 1280, [418, 24, 160, 62], [101, 113, 121]);
        assert!(detect(&frame, 1280, 720).is_none());
        assert!(detect(&frame[..20], 1280, 720).is_none());
        assert!(detect(&[], usize::MAX, 720).is_none());
        assert!(detect(&frame, 1280, 721).is_none());
    }

    #[test]
    fn clipped_top_edge_cannot_be_replaced_by_the_card_shadow() {
        let mut frame = page(1280);
        card(&mut frame, 1280, 483, 114, [130, 91, 13], [82, 224, 83]);
        paint(&mut frame, 1280, [483, 114, 132, 1], PAPER);
        paint(&mut frame, 1280, [483, 288, 132, 2], [110; 3]);
        assert!(detect(&frame, 1280, 720).is_none());
    }
}
