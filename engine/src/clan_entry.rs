//! Locate Clan Games navigation controls in a single 1280×720 BGR frame.
use crate::clan_games::{HEIGHT, WIDTH};

struct Frame<'a>(&'a [[u8; 3]]);

impl<'a> Frame<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        (bytes.len() == WIDTH * HEIGHT * 3).then_some(Self(bytes.as_chunks::<3>().0))
    }

    fn near(&self, x: usize, y: usize, color: [u8; 3]) -> bool {
        let pixel = self.0[y * WIDTH + x];
        (0..3).all(|i| pixel[i].abs_diff(color[i]) <= 30)
    }

    fn village(&self) -> bool {
        // Attack can show a sword or a chest. Check the bright button corners,
        // the builder's hammer and the chat shield independently of the label.
        self.near(72, 591, [14, 204, 250])
            && self.near(170, 687, [15, 182, 252])
            && self.near(1106, 590, [14, 204, 250])
            && self.near(1112, 690, [15, 181, 253])
            && self.near(1154, 620, [226, 208, 189])
            && self.near(1186, 652, [14, 116, 185])
            && self.near(104, 320, [150, 199, 212])
            && self.near(106, 356, [13, 66, 228])
            && self.near(111, 375, [255, 255, 255])
    }
}

// Samples inside the giant portrait, relative to its centre. Avoid the
// transparent edges where the village and the other shortcuts show through.
const GIANT: [(i32, i32, [u8; 3]); 16] = [
    (-5, -21, [135, 160, 244]),
    (3, -21, [164, 192, 255]),
    (-13, -15, [26, 46, 133]),
    (3, -15, [71, 113, 255]),
    (11, -15, [52, 103, 255]),
    (-13, -7, [74, 92, 158]),
    (-5, -7, [127, 157, 255]),
    (11, -7, [186, 212, 255]),
    (-13, -1, [56, 90, 234]),
    (3, -1, [42, 86, 234]),
    (11, -1, [175, 200, 255]),
    (-5, 9, [149, 180, 255]),
    (3, 9, [192, 223, 255]),
    (11, 9, [79, 128, 255]),
    (-5, 19, [144, 133, 86]),
    (11, 19, [150, 137, 91]),
];

pub(crate) fn village_entry(frame: &[u8]) -> Option<[i32; 2]> {
    let frame = Frame::new(frame)?;
    if !frame.village() {
        return None;
    }
    // Seasonal shortcuts can change order. Average neighbouring hits on the
    // same portrait, and refuse the frame if a second location also matches.
    let (mut sx, mut sy, mut hits) = (0_i32, 0_i32, 0_i32);
    for y in 664..=678 {
        for x in 330..=864 {
            let misses = GIANT
                .iter()
                .filter(|&&(dx, dy, color)| !frame.near((x + dx) as usize, (y + dy) as usize, color))
                .take(3)
                .count();
            if misses > 2 {
                continue;
            }
            if hits > 0 && (x - sx / hits).abs() > 12 {
                return None;
            }
            sx += x;
            sy += y;
            hits += 1;
        }
    }
    (hits > 0).then(|| [(sx + hits / 2) / hits, (sy + hits / 2) / hits])
}

pub(crate) fn board_close(frame: &[u8]) -> Option<[i32; 2]> {
    let frame = Frame::new(frame)?;
    let paper = [224, 232, 232];
    // The tabs, gutters and clan banner remain visible even if no card can
    // be read. Require the white cross, its dark outline and the red button.
    (frame.near(498, 73, paper)
        && frame.near(667, 73, [101, 113, 121])
        && frame.near(837, 73, [101, 113, 121])
        && frame.near(800, 610, [197, 133, 79])
        && [440, 626, 780, 935, 1114]
            .into_iter()
            .all(|x| [135, 310, 515].into_iter().all(|y| frame.near(x, y, paper)))
        && frame.near(1116, 54, [34, 30, 247])
        && frame.near(1154, 54, [34, 30, 247])
        && frame.near(1135, 46, [255; 3])
        && [1128, 1142]
            .into_iter()
            .all(|x| frame.near(x, 39, [255; 3]) && frame.near(x, 46, [24; 3]) && frame.near(x, 53, [255; 3])))
    .then_some([1135, 46])
}

#[cfg(test)]
mod tests {
    use super::*;
    use maa_framework::buffer::MaaImageBuffer;

    const VILLAGE: &[u8] = include_bytes!("../../tests/fixtures/clan-games/village-entry.png");
    const BOARD: &[u8] = include_bytes!("../../tests/fixtures/clan-games/bottom.png");

    fn decode(png: &[u8]) -> Vec<u8> {
        let mut image = MaaImageBuffer::new().unwrap();
        image.set_encoded(png).unwrap();
        if image.height() as usize != HEIGHT {
            image.resize(0, HEIGHT as i32).unwrap();
        }
        let data = image.raw_data().unwrap();
        assert_eq!(data.len(), WIDTH * HEIGHT * 3);
        data.to_vec()
    }

    #[test]
    fn only_one_portrait_on_the_bottom_bar_is_actionable() {
        let mut frame = decode(VILLAGE);
        assert_eq!(village_entry(&frame), Some([590, 671]));
        assert_eq!(board_close(&frame), None);
        let pixels = frame.as_chunks_mut::<3>().0;
        for y in 644..697 {
            let start = y * WIDTH + 564;
            pixels.copy_within(start..start + 53, start - 80);
        }
        assert_eq!(village_entry(&frame), None);
        let pixels = frame.as_chunks_mut::<3>().0;
        for y in 644..697 {
            let start = y * WIDTH + 564;
            pixels[start..start + 53].fill([0; 3]);
        }
        assert_eq!(village_entry(&frame), Some([510, 671]));
        for c in &mut frame {
            *c /= 2;
        }
        assert_eq!(village_entry(&frame), None);
    }

    #[test]
    fn a_portrait_alone_or_outside_the_menu_cannot_open_the_board() {
        let mut frame = decode(VILLAGE);
        let mut portrait_only = frame.clone();
        portrait_only[..WIDTH * 640 * 3].fill(0);
        assert_eq!(village_entry(&portrait_only), None);
        let pixels = frame.as_chunks_mut::<3>().0;
        for y in 644..697 {
            let start = y * WIDTH + 564;
            pixels.copy_within(start..start + 53, start - 90 * WIDTH);
            pixels[start..start + 53].fill([0; 3]);
        }
        assert_eq!(village_entry(&frame), None);
    }

    #[test]
    fn close_needs_both_the_board_and_its_cross_but_no_readable_cards() {
        for png in [
            BOARD,
            include_bytes!("../../tests/fixtures/clan-games/top.png").as_slice(),
            include_bytes!("../../tests/fixtures/clan-games/active.png").as_slice(),
        ] {
            let frame = decode(png);
            assert_eq!(board_close(&frame), Some([1135, 46]));
            assert_eq!(village_entry(&frame), None);
        }
        let mut frame = decode(BOARD);
        for row in frame.as_chunks_mut::<{ WIDTH * 3 }>().0.iter_mut().take(545).skip(115) {
            for x in [483, 638, 792, 947] {
                row[x * 3..(x + 132) * 3].fill(0);
            }
        }
        assert_eq!(board_close(&frame), Some([1135, 46]));
        let mut overlay = frame.clone();
        overlay[240 * WIDTH * 3..410 * WIDTH * 3].fill(0);
        assert_eq!(board_close(&overlay), None);
        for row in frame.as_chunks_mut::<{ WIDTH * 3 }>().0.iter_mut().take(58).skip(34) {
            row[1122 * 3..1148 * 3].fill(0);
        }
        assert_eq!(board_close(&frame), None);
    }

    #[test]
    fn unrelated_screens_and_invalid_frames_have_no_controls() {
        let village = decode(include_bytes!(
            "../../tests/fixtures/frames/0040-VillageAttackStart.png"
        ));
        let idle = decode(include_bytes!("../../tests/fixtures/frames/0068-IdleClanGames.png"));
        for frame in [&village[..], &idle[..], &village[1..], &[]] {
            assert_eq!(village_entry(frame), None);
            assert_eq!(board_close(frame), None);
        }
    }
}
