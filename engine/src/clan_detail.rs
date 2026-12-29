//! Guard the challenge detail bubble independently of task, score and button text recognition.
use crate::clan_games::{HEIGHT, WIDTH};

type Pixel = [u8; 3];

fn near(p: Pixel, color: Pixel) -> bool {
    (0..3).all(|i| p[i].abs_diff(color[i]) <= 20)
}

fn yellow([b, g, r]: Pixel) -> bool {
    r > 185 && g > 145 && g.saturating_sub(b) > 55 && r > g
}

fn green([b, g, r]: Pixel) -> bool {
    g > 175 && g.saturating_sub(r) > 20 && g.saturating_sub(b) > 25
}

// Include every long solid run, so a second panel/button makes the envelope too large.
fn envelope(pixels: &[Pixel], color: fn(Pixel) -> bool, min_run: usize) -> Option<[usize; 4]> {
    let (mut left, mut top, mut right, mut bottom) = (WIDTH, HEIGHT, 0, 0);
    for (y, row) in pixels.as_chunks::<WIDTH>().0.iter().enumerate().take(555).skip(90) {
        let mut run = 0;
        for (x, &p) in row.iter().enumerate() {
            if !color(p) {
                run = 0;
                continue;
            }
            run += 1;
            if run >= min_run {
                left = left.min(x + 1 - run);
                right = right.max(x + 1);
                top = top.min(y);
                bottom = y + 1;
            }
        }
    }
    (bottom != 0).then(|| [left, top, right - left, bottom - top])
}

fn panel(frame: &[u8], [tx, ty, tw, th]: [i32; 4]) -> Option<[usize; 4]> {
    if frame.len() != WIDTH * HEIGHT * 3
        || tw != 132
        || th != 174
        || !(475..=955).contains(&tx)
        || !(115..=371).contains(&ty)
    {
        return None;
    }
    let pixels = frame.as_chunks::<3>().0;
    let at = |x: usize, y: usize| pixels[y * WIDTH + x];
    let (tx, ty) = (tx as usize, ty as usize);
    // Undimmed challenge tab, close box and both edges of the specified card.
    if !near(at(498, 73), [224, 232, 232])
        || !near(at(667, 73), [101, 113, 121])
        || !near(at(837, 73), [101, 113, 121])
        || !near(at(1116, 54), [34, 30, 247])
        || ![tx, tx + 131].into_iter().all(|x| {
            [ty + 25, ty + 145]
                .into_iter()
                .all(|y| (x - 2..=x + 2).any(|col| at(col, y).into_iter().all(|v| v < 110)))
        })
        || ![tx + 25, tx + 100].into_iter().all(|x| {
            [ty, ty + 173]
                .into_iter()
                .all(|y| (y - 1..=y + 1).any(|row| at(x, row).into_iter().all(|v| v < 110)))
        })
    {
        return None;
    }
    let rect @ [x, y, w, h] = envelope(pixels, yellow, 350)?;
    if !(387..=391).contains(&w)
        || !(295..=300).contains(&h)
        || x < 170
        || x + w > 1160
        || !(95..=290).contains(&y)
        || !(15..w - 15)
            .step_by(15)
            .all(|dx| yellow(at(x + dx, y + 6)) && yellow(at(x + dx, y + h - 5)))
        || !(62..h - 12)
            .step_by(10)
            .all(|dy| yellow(at(x + 6, y + dy)) && yellow(at(x + w - 6, y + dy)))
    {
        return None;
    }
    // The bubble slides to stay on screen. Its pointer must narrow toward the target
    // card center and terminate in a dark outline, regardless of which side it is on.
    let arrow = |d: usize| if x > tx { x - d } else { x + w + d };
    let edge = if x > tx { tx + 132 } else { tx };
    let cy = ty + 90;
    if arrow(15).abs_diff(edge) > 14
        || !(y + 60..y + h - 16).contains(&cy)
        || !yellow(at(arrow(3), cy - 4))
        || !yellow(at(arrow(3), cy + 4))
        || !yellow(at(arrow(10), cy))
        || yellow(at(arrow(10), cy - 7))
        || yellow(at(arrow(10), cy + 7))
        || !at(arrow(15), cy).into_iter().all(|v| v < 110)
    {
        return None;
    }
    Some(rect)
}

pub(crate) fn bubble(frame: &[u8], tile: [i32; 4]) -> bool {
    panel(frame, tile).is_some()
}

/// A stale selection can open another card. Only tap blank paper, never a
/// button inside the unexpected panel. This path cannot authorize acceptance.
pub(crate) fn dismiss(frame: &[u8]) -> Option<[i32; 2]> {
    if frame.len() != WIDTH * HEIGHT * 3 {
        return None;
    }
    let pixels = frame.as_chunks::<3>().0;
    let at = |x: usize, y: usize| pixels[y * WIDTH + x];
    if !near(at(498, 73), [224, 232, 232])
        || !near(at(667, 73), [101, 113, 121])
        || !near(at(837, 73), [101, 113, 121])
        || !near(at(1116, 54), [34, 30, 247])
        || !near(at(1135, 46), [255; 3])
    {
        return None;
    }
    let [left, _, w, h] = envelope(pixels, yellow, 350)?;
    if !(387..=391).contains(&w) || !(295..=300).contains(&h) {
        return None;
    }
    let x = if left + w < 1090 {
        1114
    } else if left > 460 {
        435
    } else {
        return None;
    };
    (x - 10..=x + 10)
        .all(|dx| (380..=400).all(|dy| near(at(dx, dy), [224, 232, 232])))
        .then_some([x as i32, 390])
}

/// Geometric candidate only. The caller still verifies the task, score and exact action text.
pub(crate) fn start_button(frame: &[u8], tile: [i32; 4]) -> Option<[i32; 4]> {
    let [left, top, _, _] = panel(frame, tile)?;
    let pixels = frame.as_chunks::<3>().0;
    let [x, y, w, h] = envelope(pixels, green, 140)?;
    let at = |x: usize, y: usize| pixels[y * WIDTH + x];
    // The selected card must still have a green points strip. Require the blue
    // medal and timer to the left of the action, and both green shades inside it.
    if !near(at(tile[0] as usize + 20, tile[1] as usize + 145), [82, 224, 83])
        || x.abs_diff(left + 188) > 2
        || y.abs_diff(top + 178) > 2
        || !(172..=176).contains(&w)
        || !(86..=89).contains(&h)
        || !near(at(x - 148, y + 5), [255, 178, 105])
        || !near(at(x - 148, y + 62), [201, 209, 222])
        || !near(at(x + 35, y + 9), [142, 234, 191])
        || !near(at(x + 35, y + 67), [58, 212, 139])
    {
        return None;
    }
    // The free button has a single centered label. Outside it every row is flat green;
    // within it only black/white ink blended over the same green is allowed.
    let mut white = 0;
    let mut dark = 0;
    for dy in 5..h - 8 {
        let backing = at(x + 35, y + dy);
        if !green(backing) {
            return None;
        }
        for dx in 10..w - 10 {
            let p = at(x + dx, y + dy);
            if (53..121).contains(&dx) && (30..63).contains(&dy) {
                let [b, g, r] = p.map(i32::from);
                if (2 * r - b - g).abs() > 22 {
                    return None;
                }
                white += usize::from(b.min(g).min(r) > 205);
                dark += usize::from(b.max(g).max(r) < 75);
            } else if !near(p, backing) {
                return None;
            }
        }
    }
    (white >= 35 && dark >= 70).then_some([x as i32 - 4, y as i32 - 3, 182, 96])
}

#[cfg(test)]
mod tests {
    use super::*;
    use maa_framework::buffer::MaaImageBuffer;

    const CAMP: &[u8] = include_bytes!("../../tests/fixtures/clan-games/detail-camp.png");
    const FIRST: &[u8] = include_bytes!("../../tests/fixtures/clan-games/detail-first.png");
    const TILE: [i32; 4] = [946, 328, 132, 174];

    fn decode(png: &[u8]) -> Vec<u8> {
        let mut image = MaaImageBuffer::new().unwrap();
        image.set_encoded(png).unwrap();
        image.raw_data().unwrap().to_vec()
    }

    fn paint(frame: &mut [u8], [x, y, w, h]: [usize; 4], color: Pixel) {
        for row in frame
            .as_chunks_mut::<3>()
            .0
            .as_chunks_mut::<WIDTH>()
            .0
            .iter_mut()
            .skip(y)
            .take(h)
        {
            row[x..x + w].fill(color);
        }
    }

    #[test]
    fn arrows_on_either_side_require_the_exact_tile() {
        let mut frame = decode(CAMP);
        assert_eq!(start_button(&frame, TILE), Some([713, 421, 182, 96]));
        for wrong in [
            [946, 131, 132, 174],
            [792, 328, 132, 174],
            [938, 328, 132, 174],
            [946, 320, 132, 174],
            [946, 328, 100, 174],
        ] {
            assert!(!bubble(&frame, wrong));
        }
        paint(&mut frame, [920, 403, 22, 35], [224, 232, 232]);
        assert!(!bubble(&frame, TILE));
        let first = decode(FIRST);
        assert_eq!(start_button(&first, [483, 131, 132, 174]), Some([819, 295, 182, 96]));
        assert!(!bubble(&first, TILE));
    }

    #[test]
    fn extra_actions_costs_or_missing_label_keep_the_bubble_but_block_start() {
        for (rect, color) in [
            ([300, 330, 170, 90], [58, 212, 139]),
            ([850, 458, 21, 23], [45, 230, 180]),
            ([730, 458, 20, 23], [240, 240, 240]),
            ([790, 461, 16, 15], [28, 243, 176]),
            ([775, 454, 60, 34], [58, 212, 139]),
        ] {
            let mut frame = decode(CAMP);
            paint(&mut frame, rect, color);
            assert!(bubble(&frame, TILE));
            assert_eq!(start_button(&frame, TILE), None);
        }
    }

    #[test]
    fn plain_board_and_unrelated_dialogs_are_not_actionable() {
        for png in [
            include_bytes!("../../tests/fixtures/clan-games/top.png").as_slice(),
            include_bytes!("../../tests/fixtures/frames/0061-ChestSkipConfirm.png"),
            include_bytes!("../../tests/fixtures/frames/0066-StarBonusClaim.png"),
            include_bytes!("../../tests/fixtures/frames/0068-IdleClanGames.png"),
        ] {
            let frame = decode(png);
            assert!(!bubble(&frame, TILE));
            assert_eq!(start_button(&frame, TILE), None);
        }
        assert_eq!(start_button(&[], TILE), None);
    }
}
