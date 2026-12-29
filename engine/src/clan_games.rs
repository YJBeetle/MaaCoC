//! Read a single Clan Games challenge board. No controller, gestures or changes
//! to the user's army or battle plan are involved in recognition or ranking.
use crate::{clan_board, clan_counters, clan_icons, clan_text};
use base64::Engine as _;
use maa_framework::buffer::MaaImageBuffer;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const WIDTH: usize = crate::MATCH_SIZE.0 as usize;
pub(crate) const HEIGHT: usize = crate::MATCH_SIZE.1 as usize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Task {
    pub name: String,
    pub task_type: String,
    pub progress_type: String,
    pub icon: String,
    pub score: u32,
    pub duration_minutes: u32,
    pub quantity: u32,
    pub quantity2: Option<u32>,
    pub data1: Option<String>,
    pub data2: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Catalog {
    schema_version: u32,
    tasks: Vec<Task>,
}

fn catalog() -> crate::Result<Vec<Task>> {
    let catalog: Catalog = serde_json::from_str(include_str!("clan_tasks.json"))?;
    if catalog.schema_version != 1
        || catalog.tasks.is_empty()
        || catalog
            .tasks
            .iter()
            .any(|task| task.name.is_empty() || task.duration_minutes == 0 || task.score == 0)
    {
        return Err("竞赛任务表不可用".into());
    }
    Ok(catalog.tasks)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Challenge {
    pub slot: usize,
    pub title: String,
    pub description: Option<String>,
    pub points: Option<u32>,
    pub active: bool,
    pub progress: Option<String>,
    pub recommended: bool,
    pub reason: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub read_at: u64,
    pub remaining_minutes: Option<u32>,
    pub personal: Option<u32>,
    pub personal_goal: Option<u32>,
    pub clan: Option<u32>,
    pub clan_goal: Option<u32>,
    pub tasks: Vec<Challenge>,
    pub note: String,
}

// Many variants reuse a picture. Only an observed badge score or a unique
// progress denominator may resolve a variant. Never invent a missing score.
fn resolve<'a>(
    tasks: &'a [Task],
    icon: &str,
    points: Option<u32>,
    active: bool,
    progress: Option<&str>,
) -> Option<&'a Task> {
    let goal = progress.and_then(|s| s.split_once('/')?.1.parse::<u32>().ok());
    let mut matches = tasks.iter().filter(|task| {
        task.icon == icon
            && if active {
                goal == Some(task.quantity)
            } else {
                points == Some(task.score)
            }
    });
    let task = matches.next()?;
    matches.next().is_none().then_some(task)
}

// Ignore the army, preset and trophy level. Eligible tasks only need ordinary
// repeated attacks. Higher score wins, then the more general objective.
fn rank(task: &Task) -> Option<(u32, u8)> {
    if task.progress_type != "Accumulative" || clan_text::farming_fit(task).0 != 3 {
        return None;
    }
    Some((task.score, u8::from(task.task_type != "DestroyBuilding")))
}

fn portrait(frame: &[u8], rect: [i32; 4]) -> Option<String> {
    // Expose only the icon, never the player's name or full screenshot.
    let x = usize::try_from(rect[0]).ok()? + 12;
    let y = usize::try_from(rect[1]).ok()? + 10;
    let mut pixels = Vec::with_capacity(108 * 108 * 3);
    for row in y..y + 108 {
        let start = (row * WIDTH + x) * 3;
        pixels.extend_from_slice(frame.get(start..start + 108 * 3)?);
    }
    let mut image = MaaImageBuffer::new().ok()?;
    image.set(&pixels, 108, 108).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(image.to_vec()?))
}

pub fn read(png: &[u8], include_icons: bool) -> crate::Result<Report> {
    // A raw screenshot of the configured phone or the same frame from Maa.
    let size = crate::frames::png_size(png);
    if size != crate::MATCH_SIZE && size != (1920, 1080) {
        return Err("请在 1080×1920 的设备上横屏打开部落竞赛，识别画面应为 1280×720".into());
    }
    let mut image = MaaImageBuffer::new()?;
    image.set_encoded(png)?;
    if size != crate::MATCH_SIZE {
        image.resize(0, HEIGHT as i32)?;
    }
    if image.width() as usize != WIDTH || image.height() as usize != HEIGHT || image.channels() != 3 {
        return Err("竞赛截图尺寸或颜色格式异常".into());
    }
    let frame = image.raw_data().ok_or("无法读取竞赛截图")?;
    Ok(inspect(frame, include_icons)?.0)
}

/// Keep coordinates private and tied to the exact frame that yielded the report.
pub(crate) fn inspect(frame: &[u8], include_icons: bool) -> crate::Result<(Report, Vec<clan_board::Tile>)> {
    let tiles = clan_board::detect(frame).ok_or("未找到完整的挑战卡片，请打开「部落竞赛 → 挑战」并关闭遮挡窗口")?;
    let summary = clan_counters::summary(frame);
    let catalog = catalog()?;
    let mut tasks = Vec::with_capacity(tiles.len());
    let mut candidates = Vec::new();
    let mut unknown = 0;
    let active = tiles.iter().any(|t| t.active);
    let selectable = tiles.iter().any(|t| t.available);
    for (index, tile) in tiles.iter().enumerate() {
        let (points, progress) = clan_counters::counter(frame, tile.rect, tile.active);
        let symbol = clan_icons::identify(frame, tile.rect, points);
        let entry = symbol
            .as_deref()
            .and_then(|key| resolve(&catalog, key, points, tile.active, progress.as_deref()));
        let mut item = Challenge {
            slot: index + 1,
            title: "任务未识别".into(),
            description: None,
            active: tile.active,
            points,
            progress,
            recommended: false,
            reason: String::new(),
            icon: if include_icons {
                portrait(frame, tile.rect)
            } else {
                None
            },
        };
        if let Some(task) = entry {
            let (title, description) = clan_text::describe(task);
            item.title = title;
            item.description = Some(description);
            item.points = Some(task.score);
            if tile.active {
                item.reason = "继续当前挑战即可，不会切换任务".into();
            } else if tile.available {
                if let Some(priority) = rank(task) {
                    candidates.push((priority, std::cmp::Reverse(index)));
                    item.reason = clan_text::farming_fit(task).1.to_string();
                }
            }
        } else {
            unknown += 1;
            item.description = Some("图标或数值未能确认，请以游戏内说明为准".into());
        }
        tasks.push(item);
    }

    let mut note = if summary.remaining_minutes == Some(0) {
        "活动即将结束，暂不推荐新任务".to_string()
    } else if active {
        "已有进行中的挑战，暂不推荐其他任务".to_string()
    } else if summary
        .personal
        .zip(summary.personal_goal)
        .is_some_and(|(current, goal)| current >= goal)
    {
        "个人积分已达上限".to_string()
    } else if !selectable {
        "本屏任务暂不可选，请查看列表顶部是否有进行中的挑战".to_string()
    } else if let Some((_, std::cmp::Reverse(best))) = candidates.into_iter().max() {
        tasks[best].recommended = true;
        "优先推荐无需调整配兵和战术、可在家乡多次进攻中累计完成的高分任务".to_string()
    } else {
        "本屏没有确认适合直接刷资源的任务".to_string()
    };
    if unknown > 0 {
        note.push_str(&format!("。有 {unknown} 项未识别，已排除"));
    }
    let report = Report {
        read_at: SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64,
        remaining_minutes: summary.remaining_minutes,
        personal: summary.personal,
        personal_goal: summary.personal_goal,
        clan: summary.clan,
        clan_goal: summary.clan_goal,
        tasks,
        note,
    };
    Ok((report, tiles))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const TOP: &[u8] = include_bytes!("../../tests/fixtures/clan-games/top.png");
    const BOTTOM: &[u8] = include_bytes!("../../tests/fixtures/clan-games/bottom.png");
    const ACTIVE: &[u8] = include_bytes!("../../tests/fixtures/clan-games/active.png");

    #[test]
    fn catalog_has_unique_matches_and_no_loadout_or_special_wins_in_shortlist() {
        let tasks = catalog().unwrap();
        assert_eq!(tasks.len(), 277);
        let mut names = HashSet::new();
        let mut key = HashSet::new();
        for task in &tasks {
            assert!(names.insert(&task.name));
            assert!(key.insert((&task.icon, task.score)));
            let (title, description) = clan_text::describe(task);
            assert!(title != "未知任务" && !description.is_empty(), "{}", task.name);
            if rank(task).is_some() {
                assert_eq!(task.progress_type, "Accumulative");
                assert!(!title.contains("夜世界"));
                assert!(matches!(
                    task.task_type.as_str(),
                    "LootResources"
                        | "GetHomeBattleStars"
                        | "GetHomeBattleDestruction"
                        | "DestroyHomeBuildings"
                        | "DestroyBuilding"
                ));
            }
        }
        let hut = "sc/buildings.sc#worker_building";
        assert!(resolve(&tasks, hut, None, false, None).is_none());
        assert!(resolve(&tasks, hut, None, true, Some("0/14")).is_none());
        assert!(resolve(&tasks, hut, Some(200), false, None).is_none());
        assert_eq!(resolve(&tasks, hut, None, true, Some("0/15")).unwrap().score, 600);
        let gold = tasks.iter().find(|t| t.name == "LootGoldEpic_").unwrap();
        let camp = tasks.iter().find(|t| t.name == "DestroyArmyCampsEpic_").unwrap();
        assert!(rank(camp) > rank(gold));
    }

    #[test]
    fn accepts_only_the_automation_layout() -> crate::Result<()> {
        let mut raw = MaaImageBuffer::new()?;
        assert_eq!(crate::frames::png_size(TOP), (1920, 1080));
        raw.set_encoded(TOP)?;
        raw.resize(WIDTH as i32, HEIGHT as i32)?;
        let scaled = read(&raw.to_vec().unwrap(), false)?;
        assert_eq!(scaled.tasks.len(), 8);
        assert_eq!(scaled.personal, Some(6200));
        assert!(scaled.tasks[7].recommended);
        for (w, h) in [(1600, 720), (1080, 1920), (1024, 576)] {
            raw.resize(w, h)?;
            assert!(read(&raw.to_vec().unwrap(), false)
                .unwrap_err()
                .to_string()
                .contains("1080×1920"));
        }
        Ok(())
    }

    #[test]
    fn both_halves_of_the_real_board_recommend_the_same_ordinary_attack() -> crate::Result<()> {
        let mut goals = HashSet::new();
        for (png, time, scores, best) in [
            (TOP, 650, [200, 200, 150, 300, 200, 300, 300, 600], 7),
            (BOTTOM, 679, [200, 300, 300, 600, 200, 600, 300, 300], 3),
        ] {
            let report = read(png, true)?;
            assert_eq!(report.remaining_minutes, Some(time));
            assert_eq!((report.personal, report.personal_goal), (Some(6200), Some(10000)));
            assert_eq!((report.clan, report.clan_goal), (Some(42600), Some(50000)));
            assert_eq!(report.tasks.len(), 8);
            for (i, task) in report.tasks.iter().enumerate() {
                assert_eq!(task.points, Some(scores[i]));
                assert!(!task.active && task.progress.is_none() && task.title != "任务未识别");
                assert_eq!(task.recommended, i == best);
                let icon = base64::engine::general_purpose::STANDARD.decode(task.icon.as_ref().unwrap())?;
                assert_eq!(crate::frames::png_size(&icon), (108, 108));
                goals.insert(task.title.clone());
            }
            assert!(report.tasks[best].description.as_deref().unwrap().contains("16 座兵营"));
        }
        assert_eq!(goals.len(), 12);
        Ok(())
    }

    #[test]
    fn active_progress_selects_the_variant_but_never_suggests_a_switch() -> crate::Result<()> {
        let report = read(ACTIVE, false)?;
        assert_eq!(report.remaining_minutes, Some(889));
        assert_eq!((report.personal, report.clan), (Some(5600), Some(42000)));
        let active = &report.tasks[0];
        assert!(active.active);
        assert_eq!(active.progress.as_deref(), Some("0/15"));
        assert_eq!(active.points, Some(600));
        assert!(active.title.contains("建筑工人小屋"));
        assert!(report.tasks.iter().all(|task| !task.recommended && task.icon.is_none()));
        assert!(read(
            include_bytes!("../../tests/fixtures/frames/0068-IdleClanGames.png"),
            false
        )
        .is_err());
        assert!(read(
            include_bytes!("../../tests/fixtures/frames/0040-VillageAttackStart.png"),
            false
        )
        .is_err());
        Ok(())
    }
}
