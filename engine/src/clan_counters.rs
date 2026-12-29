//! Clan Games counters for a 1280×720 BGR frame. Task badges follow their card.
use crate::clan_games::{HEIGHT, WIDTH};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Summary {
    pub remaining_minutes: Option<u32>,
    pub personal: Option<u32>,
    pub personal_goal: Option<u32>,
    pub clan: Option<u32>,
    pub clan_goal: Option<u32>,
}

// White foreground sampled at the centres of 10×12 cells, MSB first.
// Variants capture the different font sizes in badges, timer and progress bars.
// Sources: 2026-12-28 board, active board, pre-scroll and 0002-FindUnit (7).
const GLYPHS: &[(u8, u128)] = &[
    (b'0', 0x3f1fcffbcee3b8fe3f8fe3bfe7f0f8),
    (b'0', 0x7f1fefbfcff3f8fe3f8fe3fff7f800),
    (b'0', 0x7f9fefffcff3fcff3fcff3fcf7f9fe),
    (b'0', 0x7fbfff3fcfe1f87e1f87e1f87ffffe),
    (b'0', 0x060fe7fbc7e1f87e1f87e1fff7f8f8),
    (b'1', 0x07cfcff0fc1f07c1f07c1f07c1f07c),
    (b'1', 0x013ff3fcfc3f0fc3f0fc3f0fc3f0fc),
    (b'1', 0x7ffff7fcff3fcff3fcff1fc7e1f87e),
    (b'1', 0x0ffffffcff3fcff3fcff3fcff0fc3f),
    (b'2', 0x7f9fe43c0f1fcfe7e3e0f03ffff9f8),
    (b'2', 0x3f9ff77c0f07c7f3f3e0f83f0ffdfe),
    (b'2', 0x07bffffc0f03c1ffe3f0f83fffffff),
    (b'3', 0x7e3feff81e0f0f81fc1f0fbfeff9c0),
    (b'3', 0x7e1fe0f81e1f0f83f80f03c3fff9f8),
    (b'4', 0x1f07c3f1fc773dcf7bffffc1e0701c),
    (b'4', 0x1f87e3f8fe779dee7bffffffe0781e),
    (b'5', 0x7fdff781c0fe3ff7fc0f07cff7e1c0),
    (b'5', 0x063ffffbc0f03feff9ff07c1f7f9f0),
    (b'5', 0x7fbfeffbc0f83feffc1f07dfe7e180),
    (b'6', 0x3f3fcf83c0fc3fefff8ee3bdeff8fc),
    (b'6', 0x079fe7f9e0703f0fffc7f1fef7fcfe),
    (b'6', 0x3f9fe781c0f03fcfffc7f1fc77fcfc),
    (b'7', 0x3fbff07c1f0783e1f0783e0f0781e0),
    (b'8', 0x7fbfef7fdeff1fc7fbcfe3f8fffffe),
    (b'9', 0x7fbfeffb8ee3bffffc0f038fe7f1e0),
    (b'9', 0x7f9fefffcff3fffffc0f03cff7f9f0),
    (b'/', 0x03c0f0781c0f0381c0e0381e0f03c0),
];

struct Frame<'a> {
    pixels: &'a [u8],
}

impl<'a> Frame<'a> {
    fn new(pixels: &'a [u8]) -> Option<Self> {
        (pixels.len() == WIDTH * HEIGHT * 3).then_some(Self { pixels })
    }

    fn white(&self, x: usize, y: usize) -> bool {
        let i = (y * WIDTH + x) * 3;
        let [b, g, r] = [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2]];
        let min = b.min(g).min(r);
        min >= 185 && b.max(g).max(r) - min < 50
    }

    fn glyph(&self, x: usize, y: usize, w: usize, h: usize) -> Option<char> {
        if w * 4 < h || w * 10 > h * 11 {
            return None;
        }
        let mut bits = 0u128;
        for row in 0..12 {
            for col in 0..10 {
                bits = bits << 1 | u128::from(self.white(x + (2 * col + 1) * w / 20, y + (2 * row + 1) * h / 24));
            }
        }
        let error = |&(_, reference): &(u8, u128)| (reference ^ bits).count_ones();
        let &(ch, reference) = GLYPHS.iter().min_by_key(|g| error(g))?;
        let best = (reference ^ bits).count_ones();
        // A narrow 1 can otherwise look like a solid 0 after resampling.
        if best > 18 || (ch == b'1') != (w * 100 < h * 58) || GLYPHS.iter().any(|g| g.0 != ch && error(g) < best + 6) {
            return None;
        }
        Some(char::from(ch))
    }

    // Read the entire run, including the slash. Refuse broken, clipped or
    // ambiguous glyphs instead of concatenating any surviving digits.
    fn run(&self, left: usize, right: usize, top: usize, bottom: usize, height: usize) -> Option<Run> {
        let mut text = String::new();
        let mut first = None;
        let mut end = 0;
        let mut x = left;
        let occupied = |x| (top..bottom).any(|y| self.white(x, y));
        while x < right {
            if !occupied(x) {
                x += 1;
                continue;
            }
            let start = x;
            if first.is_some() && start - end > 5 {
                return None;
            }
            first.get_or_insert(start);
            while x < right && occupied(x) {
                x += 1;
            }
            end = x;
            let ink = |&y: &usize| (start..end).any(|u| self.white(u, y));
            let y = (top..bottom).find(ink)?;
            let h = (top..bottom).rfind(ink)? + 1 - y;
            if h.abs_diff(height) > 2 || y == top || y + h == bottom || start == left || end == right {
                return None;
            }
            text.push(self.glyph(start, y, end - start, h)?);
        }
        Some(Run {
            text,
            first: first?,
            end,
        })
    }

    // Require the Chinese hour and minute suffixes. Day/hour timers must
    // never be interpreted as hours/minutes. Unit masks use a 2-of-4 threshold.
    fn unit(&self, x: usize, expected: [u32; 12]) -> Option<usize> {
        let (score, pos) = (x..=x + 60)
            .map(|u| {
                let mut score = 0;
                for (row, mask) in expected.iter().enumerate() {
                    let y = 570 + 2 * row;
                    let mut bits = 0u32;
                    for col in 0..25 {
                        let v = u + col * 2;
                        let ink = self.white(v, y) as u8
                            + self.white(v + 1, y) as u8
                            + self.white(v, y + 1) as u8
                            + self.white(v + 1, y + 1) as u8;
                        bits = bits << 1 | u32::from(ink >= 2);
                    }
                    score += (bits ^ mask).count_ones();
                }
                (score, u)
            })
            .min()?;
        (score <= 42).then(|| {
            (pos - 1..=pos + 1)
                .find(|&u| (570..594).any(|v| self.white(u, v)))
                .unwrap_or(pos)
        })
    }

    fn time(&self) -> Option<u32> {
        let hour = self.unit(
            160,
            [
                0x80006, 0x80f86, 0x80986, 0x4909ff, 0x488986, 0xc88fa6, 0x88c9b6, 0x1884996, 0x1084996, 0x1080f86,
                0x80006, 0x38001c,
            ],
        )?;
        let minute = self.unit(
            265,
            [
                0x8, 0x230608, 0x6107bf, 0x408c7f, 0x804369, 0x17f0269, 0x118269, 0x1187ff, 0x118209, 0x218208,
                0x418388, 0x870108,
            ],
        )?;
        let hours = self.run(130, hour, 564, 596, 25)?;
        let minutes = self.run(hour + 55, minute, 564, 596, 25)?;
        if (hours.first + minute + 50).abs_diff(500) > 6 || hour - hours.end > 6 || minute - minutes.end > 6 {
            return None;
        }
        let h = number(&hours.text)?;
        let m = number(&minutes.text)?;
        (h < 24 && m < 60).then(|| h * 60 + m)
    }
}

struct Run {
    text: String,
    first: usize,
    end: usize,
}

impl Run {
    fn centered(&self, x: usize) -> bool {
        (self.first + self.end).abs_diff(x * 2) <= 5
    }
}

fn number(s: &str) -> Option<u32> {
    if s.len() > 7 || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    s.parse().ok()
}

fn progress(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once('/')?;
    let (value, goal) = (number(a)?, number(b)?);
    (goal > 0 && value <= goal).then_some((value, goal))
}

/// Parse only the timer ROI. Never round the remaining seconds up to a minute.
pub(crate) fn parse_remaining(text: &str) -> Option<u32> {
    let mut rest = text.trim();
    let units = if rest.is_ascii() {
        ["d", "h", "m", "s"]
    } else {
        ["天", "小时", "分钟", "秒"]
    };
    let mut next = None;
    let mut minutes = 0;
    for _ in 0..2 {
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=2).contains(&n) {
            return None;
        }
        let value: u32 = rest[..n].parse().ok()?;
        rest = rest[n..].trim_start();
        let unit = units.iter().position(|u| rest.starts_with(u))?;
        if next.is_some_and(|expected| unit != expected) || value > [7, 23, 59, 59][unit] {
            return None;
        }
        minutes += value * [1440, 60, 1, 0][unit];
        rest = rest[units[unit].len()..].trim_start();
        if rest.is_empty() {
            // Fail closed on OCR results longer than a week.
            return (minutes <= 7 * 1440).then_some(minutes);
        }
        next = Some(unit + 1);
    }
    None
}

pub fn summary(frame: &[u8]) -> Summary {
    let Some(f) = Frame::new(frame) else {
        return Summary::default();
    };
    let personal = f
        .run(173, 350, 637, 664, 15)
        .filter(|r| r.centered(263))
        .and_then(|r| progress(&r.text));
    let clan = f
        .run(639, 823, 619, 645, 12)
        .filter(|r| r.centered(729))
        .and_then(|r| number(&r.text));
    let clan_goal = f
        .run(983, 1049, 654, 678, 10)
        .filter(|r| r.first.abs_diff(986) <= 2 && r.centered(1012))
        .and_then(|r| number(&r.text))
        .filter(|n| *n > 0);
    Summary {
        remaining_minutes: f.time(),
        personal: personal.map(|p| p.0),
        personal_goal: personal.map(|p| p.1),
        clan,
        clan_goal,
    }
}

pub fn counter(frame: &[u8], rect: [i32; 4], active: bool) -> (Option<u32>, Option<String>) {
    let [x, y, w, h] = rect;
    if !(129..=135).contains(&w)
        || !(171..=177).contains(&h)
        || x < 0
        || y < 0
        || x as usize + w as usize > WIDTH
        || y as usize + h as usize > HEIGHT
    {
        return (None, None);
    }
    let Some(f) = Frame::new(frame) else {
        return (None, None);
    };
    let (x, y) = (x as usize, y as usize);
    if active {
        let text = f
            .run(x + 9, x + 123, y + 134, y + 155, 14)
            .filter(|r| r.centered(x + 65) && progress(&r.text).is_some())
            .map(|r| r.text);
        (None, text)
    } else {
        let score = f
            .run(x + 16, x + 102, y + 133, y + 156, 16)
            .filter(|r| r.end.abs_diff(x + 99) <= 2)
            // If the first digit loses its white fill, a dark outline still
            // occupies the normally empty badge. Do not report 150 as 50.
            .filter(|r| {
                (y + 138..y + 150).all(|v| {
                    (x + 16..r.first - 2).all(|u| {
                        let at = (v * WIDTH + u) * 3;
                        frame[at..at + 3].iter().any(|&c| c >= 100)
                    })
                })
            })
            .and_then(|r| number(&r.text))
            .filter(|n| (10..=5000).contains(n));
        (score, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remaining_time_requires_a_complete_countdown() {
        for (text, expected) in [
            ("2天3小时", 3060),
            ("11小时16分钟", 676),
            ("1分钟59秒", 1),
            ("59秒", 0),
            ("7天", 10080),
            ("3小时", 180),
            ("9分钟", 9),
            (" 2d 3h ", 3060),
            ("14h49m", 889),
            ("1 h 05 m", 65),
            ("3m 40s", 3),
            ("0m 45s", 0),
            ("9s", 0),
        ] {
            assert_eq!(parse_remaining(text), Some(expected), "{text}");
        }
        for text in [
            "",
            "123",
            "剩余时间：1小时",
            "3分",
            "1小时后",
            "1h 2",
            "1天3分钟",
            "3s1m",
            "1小时2m",
            "1d2h3m",
            "2h1h",
            "60s",
            "24h",
            "1h60m",
            "7天1小时",
            "99d",
            "1 2h",
            "1.5h",
            "-3s",
            "O秒",
            "1h!",
        ] {
            assert_eq!(parse_remaining(text), None, "{text}");
        }
    }

    #[test]
    fn missing_or_invalid_counters_stay_unknown() {
        assert_eq!(summary(&[]), Summary::default());
        let frame = vec![0; WIDTH * HEIGHT * 3];
        assert_eq!(summary(&frame), Summary::default());
        for rect in [
            [483, 159, 132, 174],
            [0, -1, 132, 174],
            [1200, 690, 132, 174],
            [i32::MAX; 4],
        ] {
            for active in [true, false] {
                assert_eq!(counter(&frame, rect, active), (None, None));
            }
        }
        assert_eq!(progress("0/15"), Some((0, 15)));
        for bad in ["", "0", "0/0", "002/15", "16/15", "1/2/3", "3/", "/15"] {
            assert_eq!(progress(bad), None);
        }
    }

    #[test]
    fn incomplete_clan_number_is_not_read_as_a_smaller_score() {
        let mut frame = vec![0; WIDTH * HEIGHT * 3];
        let left = 712;
        for (index, ch) in b"200".iter().enumerate() {
            let bits = GLYPHS.iter().rev().find(|(key, _)| key == ch).unwrap().1;
            for i in 0..120 {
                if (bits >> (119 - i)) & 1 == 1 {
                    let p = ((625 + i / 10) * WIDTH + left + index * 12 + i % 10) * 3;
                    frame[p..p + 3].fill(255);
                }
            }
        }
        assert_eq!(summary(&frame).clan, Some(200));
        assert_eq!(summary(&frame[1..]), Summary::default());
        for y in 625..637 {
            let p = (y * WIDTH + left + 12) * 3;
            frame[p..p + 30].fill(0);
        }
        assert_eq!(summary(&frame).clan, None);
    }
}
