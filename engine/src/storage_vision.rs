//! Resource storage detection for a confirmed battle frame after the camera settles.
//! All landmarks and scale votes are local to this frame. They indicate visible
//! buildings only, not resource amounts, building levels or safe tap positions.

use crate::buildings::Building;

const W: usize = 1280;
const H: usize = 720;
const CELL: usize = 3;
const GRID: usize = W.div_ceil(CELL);
const KINDS: [&str; 3] = ["elixir", "gold", "dark"];
const DARK: usize = 2;
const ACCEPT: f32 = 0.43;

// scripts/battle-replay/export_storage_features.py: 4-byte header (kind,
// level, anchor dx/dy), seed offsets and two equal-size sets of extrema.
// Only relative positions are stored, with no colour or intensity samples.
const SEEDS: usize = 24;
const PAIRS: usize = 64;
const POINTS: usize = SEEDS + 2 * PAIRS;
const RECORD: usize = 4 + POINTS * 2;
const DATA: &[u8] = include_bytes!("storage_features.bin");

#[derive(Clone, Copy)]
struct Hit {
    kind: usize,
    center: [i32; 2],
    score: f32,
}

struct Field {
    detail: Vec<i16>,
    peaks: Vec<usize>,
    votes: Vec<u8>,
}

impl Field {
    fn new(frame: &[u8]) -> Self {
        // A separable 5x5 box blur removes broad lighting and terrain variation.
        // The two-pixel wrap at row ends is outside the searchable region.
        let gray: Vec<i16> = frame
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| (p[0] as i16 + 5 * p[1] as i16 + 2 * p[2] as i16) / 8)
            .collect();
        let mut detail = vec![0i16; W * H];
        let mut sums = vec![0i16; W * H];
        for i in 2..gray.len() - 2 {
            sums[i] = gray[i - 2] + gray[i - 1] + gray[i] + gray[i + 1] + gray[i + 2];
        }
        for i in W * 2..gray.len() - W * 2 {
            detail[i] = gray[i] - (sums[i - 2 * W] + sums[i - W] + sums[i] + sums[i + W] + sums[i + 2 * W]) / 25;
        }
        let mut peaks = Vec::new();
        // Seed from the battlefield, excluding the card tray. Allow partial
        // buildings near the tray to receive votes from their visible tops.
        for y in 50..585 {
            for x in 135..1145 {
                let i = y * W + x;
                if detail[i] > 55
                    && (i - 2 * W..=i + 2 * W)
                        .step_by(W)
                        .all(|k| detail[k - 2..=k + 2].iter().all(|&v| v <= detail[i]))
                {
                    peaks.push(i);
                }
            }
        }
        Self {
            detail,
            peaks,
            votes: vec![0; GRID * H.div_ceil(CELL)],
        }
    }

    fn scan(&mut self, row: &[u8], scale: i32, min_votes: u8, hits: &mut Vec<Hit>) {
        let offset = |v: u8| (v as i8 as i32 * scale + 50).div_euclid(100);
        let mut offsets = [0i32; POINTS];
        for (p, xy) in offsets.iter_mut().zip(row[4..].as_chunks::<2>().0) {
            *p = offset(xy[1]) * W as i32 + offset(xy[0]);
        }
        // Each bright peak votes for possible centers. Only examine a cell
        // once when it reaches quorum (at most 9 pixels × 24 seeds per cell).
        self.votes.fill(0);
        for &i in &self.peaks {
            for &off in &offsets[..SEEDS] {
                let k = (i as i32 - off) as usize;
                if !(80 * W..591 * W).contains(&k) {
                    continue;
                }
                let idx = k / (W * CELL) * GRID + (k % W) / CELL;
                let v = &mut self.votes[idx];
                *v += 1;
                if *v != min_votes {
                    continue;
                }
                let x = (idx % GRID) * CELL;
                let y = (idx / GRID) * CELL;
                if !(156..1124).contains(&x) {
                    continue;
                }
                let mut hit = Hit {
                    kind: row[0] as usize,
                    center: [0, 0],
                    score: ACCEPT,
                };
                for cy in y..y + CELL {
                    for cx in x..x + CELL {
                        let score = contrast(&self.detail, (cy * W + cx) as i32, &offsets);
                        if score > hit.score {
                            hit.center = [cx as i32 + offset(row[2]), cy as i32 + offset(row[3])];
                            hit.score = score;
                        }
                    }
                }
                if hit.score > ACCEPT {
                    hits.push(hit);
                }
            }
        }
    }

    fn estimate_scale(&mut self) -> Option<i32> {
        // Prefer a consensus among common high-tier vaults. Try the remaining
        // signatures if these give insufficient evidence, never reuse old zoom.
        let mut hits = Vec::new();
        for common in [true, false] {
            let mut best = (0., 0);
            for scale in (34..=50).step_by(2) {
                hits.clear();
                for row in DATA
                    .as_chunks::<RECORD>()
                    .0
                    .iter()
                    .filter(|row| (row[0] as usize != DARK && row[1] >= 18) == common)
                {
                    self.scan(row, scale, 8, &mut hits);
                }
                let distinct = separate(&mut hits);
                if distinct.len() < 2 {
                    continue;
                }
                let score = distinct.iter().map(|h| h.score - ACCEPT).sum::<f32>();
                if score > best.0 {
                    best = (score, scale);
                }
            }
            if best.0 >= 0.18 {
                return Some(best.1);
            }
        }
        None
    }
}

fn contrast(d: &[i16], base: i32, offsets: &[i32; POINTS]) -> f32 {
    let pair = |n: usize| {
        let a = d[(base + offsets[SEEDS + n]) as usize] as i32;
        let b = d[(base + offsets[SEEDS + PAIRS + n]) as usize] as i32;
        (a, b)
    };
    // Test the strongest landmarks first, then compute cosine similarity
    // to a balanced +/- sign vector. A noise floor of 8 rejects flat areas.
    let mut coarse = 0;
    for n in 0..16 {
        let (a, b) = pair(n);
        coarse += a - b;
    }
    if coarse < 400 {
        return 0.;
    }
    let mut sum = 0;
    let mut energy = 0;
    for n in 0..PAIRS {
        let (a, b) = pair(n);
        sum += a - b;
        energy += a * a + b * b;
    }
    let len = (2 * PAIRS) as f32;
    sum as f32 / ((energy as f32 + len * 64.) * len).sqrt()
}

fn separate(hits: &mut [Hit]) -> Vec<Hit> {
    hits.sort_unstable_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept = Vec::<Hit>::new();
    for &h in hits.iter() {
        if kept
            .iter()
            .all(|p| (p.center[0] - h.center[0]).pow(2) + (p.center[1] - h.center[1]).pow(2) > 18 * 18)
        {
            kept.push(h);
            if kept.len() > 9 {
                break;
            }
        }
    }
    kept
}

pub fn detect(frame: &[u8]) -> Vec<Building> {
    if frame.len() != W * H * 3 {
        return Vec::new();
    }
    let mut field = Field::new(frame);
    if field.peaks.len() < 10 || field.peaks.len() > 12000 {
        return Vec::new();
    }
    let Some(scale) = field.estimate_scale() else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for row in DATA.as_chunks::<RECORD>().0 {
        field.scan(row, scale, 5, &mut hits);
    }
    // Dark tanks have small highlights that can round to neighboring pixels.
    // Only try adjacent scale steps when the shared scale missed the tank.
    if !hits.iter().any(|h| h.kind == DARK) {
        for row in DATA.as_chunks::<RECORD>().0.iter().filter(|r| r[0] as usize == DARK) {
            for adjacent in [scale - 2, scale + 2] {
                field.scan(row, adjacent, 6, &mut hits);
            }
        }
    }
    let hits = separate(&mut hits);
    let mut counts = [0usize; 3];
    for h in &hits {
        counts[h.kind] += 1;
    }
    if hits.len() < 3
        || counts.iter().filter(|&&n| n > 0).count() < 2
        || counts[0] > 4
        || counts[1] > 4
        || counts[DARK] > 1
    {
        return Vec::new();
    }
    hits.into_iter()
        .map(|h| Building {
            kind: KINDS[h.kind].into(),
            center: h.center,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(name: &str) -> Vec<u8> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/frames");
        let mut image = maa_framework::buffer::MaaImageBuffer::new().unwrap();
        image.set_encoded(&std::fs::read(dir.join(name)).unwrap()).unwrap();
        image.raw_data().unwrap().to_vec()
    }

    #[test]
    fn checked_in_storage_annotations_match_once_per_center() {
        #[derive(serde::Deserialize)]
        struct Sample {
            file: String,
            targets: Vec<[i32; 2]>,
            gold_storage: Vec<[i32; 2]>,
            darkelixir_storage: Vec<[i32; 2]>,
        }
        let labels = include_str!("../../scripts/battle-replay/samples.json");
        let samples: Vec<Sample> = serde_json::from_str(labels).unwrap();
        for sample in samples {
            let mut actual = detect(&load(&sample.file));
            let groups = [sample.targets, sample.gold_storage, sample.darkelixir_storage];
            for (kind, points) in KINDS.into_iter().zip(groups) {
                for [x, y] in points {
                    let index = actual.iter().position(|hit| {
                        hit.kind == kind && (hit.center[0] - x).pow(2) + (hit.center[1] - y).pow(2) <= 8 * 8
                    });
                    let Some(index) = index else {
                        panic!("{} missing {kind} near {x},{y}: {actual:?}", sample.file)
                    };
                    actual.swap_remove(index);
                }
            }
            assert!(actual.is_empty(), "{} unexpected {actual:?}", sample.file);
        }
    }

    #[test]
    fn incomplete_or_unrelated_frames_have_no_targets() {
        assert!(detect(&[]).is_empty());
        assert!(detect(&vec![128; W * H * 3]).is_empty());
        for file in ["0043-VictoryReturnHome.png", "0044-ModeSelectFindMatch.png"] {
            assert!(detect(&load(file)).is_empty(), "{file}");
        }
    }
}
