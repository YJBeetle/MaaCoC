//! One read-only pass over the pre-deployment bar. No controller requests or actions.
use maa_framework::buffer::MaaImageBuffer;
use std::path::Path;

#[derive(Debug, serde::Serialize)]
pub struct Match {
    pub id: String,
    pub name: String,
    pub x: usize,
    pub score: f64,
    #[serde(skip)]
    pub icon: Vec<u8>,
    pub count: Option<u32>,
}

struct Template {
    id: String,
    name: String,
    samples: Vec<(usize, [u8; 3])>,
}

#[derive(Default)]
pub struct Catalog(Vec<Template>);

impl Catalog {
    pub fn load(assets: &Path) -> Self {
        let mut cards = Vec::new();
        for group in ["Unit", "Squad", "Spell", "Hero", "Siege"] {
            let dir = assets.join("image/Cards").join(group);
            for item in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = item.path();
                if path.extension().is_none_or(|ext| ext != "png") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let Some(bytes) = std::fs::read(&path).ok() else {
                    continue;
                };
                let Ok(mut image) = MaaImageBuffer::new() else { continue };
                if image.set_encoded(&bytes).is_err()
                    || image.channels() != 3
                    || !(89..=92).contains(&image.width())
                    || !(118..=122).contains(&image.height())
                {
                    continue;
                }
                let Some(bgr) = image.raw_data() else { continue };
                let mut samples = Vec::new();
                for y in (8..112).step_by(5) {
                    for x in (6..86).step_by(5) {
                        let i = (y * image.width() as usize + x) * 3;
                        let color = [bgr[i], bgr[i + 1], bgr[i + 2]];
                        if color != [0, 255, 0] {
                            samples.push(((y * 1280 + x) * 3, color));
                        }
                    }
                }
                if samples.len() < 80 {
                    continue;
                }
                let name = stem.split_once('_').map_or(stem, |(_, name)| name);
                cards.push(Template {
                    id: format!("{group}/{stem}"),
                    name: name.to_owned(),
                    samples,
                });
            }
        }
        Self(cards)
    }

    pub fn recognize(&self, image: &MaaImageBuffer) -> Vec<Match> {
        if (image.width(), image.height(), image.channels()) != (1280, 720, 3) {
            return vec![];
        }
        let Some(frame) = image.raw_data().filter(|data| data.len() == 1280 * 720 * 3) else {
            return vec![];
        };
        let mut hits = Vec::new();
        for card in &self.0 {
            for y in 584..=598 {
                for x in 46..=1146 {
                    let base = (1280 * y + x) * 3;
                    let diff = |(offset, rgb): &(usize, [u8; 3])| {
                        let i = base + offset;
                        frame[i].abs_diff(rgb[0]) as u32
                            + frame[i + 1].abs_diff(rgb[1]) as u32
                            + frame[i + 2].abs_diff(rgb[2]) as u32
                    };
                    // Reject different artwork using a few samples before scoring the full mask.
                    if card.samples.iter().step_by(17).take(12).map(diff).sum::<u32>() > 12 * 3 * 32 {
                        continue;
                    }
                    let error = card.samples.iter().map(diff).sum::<u32>() as f64 / (3 * card.samples.len()) as f64;
                    if error <= 24.0 {
                        hits.push((error, x, y, card));
                    }
                }
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut result: Vec<Match> = Vec::new();
        for (error, x, y, card) in hits {
            if result.iter().any(|m| m.x.abs_diff(x) < 65) {
                continue;
            }
            result.push(Match {
                id: card.id.clone(),
                name: card.name.clone(),
                x,
                score: 1.0 - error / 255.0,
                icon: portrait(frame, x, y).unwrap_or_default(),
                count: if card.id.starts_with("Hero/") || card.id.starts_with("Siege/") {
                    None
                } else {
                    crate::card_count::read_count(frame, x, y)
                },
            });
            if result.len() == 13 {
                break;
            }
        }
        result.sort_by_key(|m| m.x);
        result
    }
}

fn portrait(frame: &[u8], x: usize, y: usize) -> Option<Vec<u8>> {
    let mut pixels = Vec::with_capacity(42 * 42 * 3);
    for row in (y + 24..y + 108).step_by(2) {
        for col in (x + 3..x + 87).step_by(2) {
            let i = (row * 1280 + col) * 3;
            pixels.extend_from_slice(&frame[i..i + 3]);
        }
    }
    let mut image = MaaImageBuffer::new().ok()?;
    image.set(&pixels, 42, 42).ok()?;
    image.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_cards() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let catalog = Catalog::load(&root.join("assets"));
        for (name, expected) in [
            (
                "0002-FindUnit",
                "ElectroDragon Balloon Archer FlameFlinger Warden King Mars Prince SpellSpeed",
            ),
            (
                "0007-FindNext",
                "ElectroDragon Balloon DragonRider StoneSlammer Prince Warden Mars Queen SpellSpeed",
            ),
            (
                "0046-PrepFindNext",
                "Lavaloon RoyaleGhost BattleBlimp Prince Warden Mars Queen SpellSpeed",
            ),
            (
                "0059-FindUnit-BarchSquad",
                "BarchSquad FlameFlinger Prince Warden Mars Queen",
            ),
            ("0063-FindUnit-EventPekka", "M.O.M.M.A"),
            ("0040-VillageAttackStart", ""),
            ("0043-VictoryReturnHome", ""),
        ] {
            let mut image = MaaImageBuffer::new().unwrap();
            image
                .set_encoded(&std::fs::read(root.join(format!("tests/fixtures/frames/{name}.png"))).unwrap())
                .unwrap();
            let hits = catalog.recognize(&image);
            assert_eq!(
                hits.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" "),
                expected,
                "{name}"
            );
            assert!(hits.iter().all(|c| c.icon.starts_with(b"\x89PNG")));
            if name == "0002-FindUnit" {
                assert_eq!(hits.iter().filter_map(|c| c.count).collect::<Vec<_>>(), [11, 4, 2, 11]);
            }
            if name == "0063-FindUnit-EventPekka" {
                assert_eq!(hits[0].count, Some(40));
            }
        }
    }
}
