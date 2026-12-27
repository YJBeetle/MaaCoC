//! Chinese summaries and farming suitability for the indexed Clan Games challenges.
use crate::clan_games::Task;

enum Goal {
    Obstacles,
    Donate(&'static str),
    Buildings,
    Walls,
    Target(&'static str),
    Destruction,
    Stars,
    TimedStars(u32),
    NoDeploy(&'static str),
    HigherHall,
    HallLevel(u32),
    WinStreak,
    TripleStars,
    Loot(&'static str),
    SingleLoot(&'static str),
    Defeat(&'static str),
    Use(&'static str, Option<u32>),
    SuperSpace,
}

// Generic Builder Base goals have their own task type. Named goals reuse the
// Home Village type and distinguish their target with the "BB " data key.
fn builder(task: &Task) -> bool {
    task.task_type.contains("Builder") || task.data1.as_deref().is_some_and(|s| s.starts_with("BB "))
}

fn goal(task: &Task) -> Option<Goal> {
    if task.quantity == 0 || task.quantity2 == Some(0) || task.data2.is_some() {
        return None;
    }
    // The scored catalog uses quantity for both single-battle and total loot.
    // Only a win streak is consecutive. Multi-win loadout tasks can have gaps.
    let kind = task.task_type.as_str();
    let data = task.data1.as_deref();
    match (kind, task.progress_type.as_str(), data, task.quantity2) {
        ("LootResources", "Best", Some(key), None) => return Some(Goal::SingleLoot(resource(key)?)),
        ("WinHomeBattles", "Consecutive", None, None) => return Some(Goal::WinStreak),
        (_, "Accumulative", _, _) => {}
        _ => return None,
    }
    Some(match (kind, data, task.quantity2) {
        ("ClearObstacles", None, None) => Goal::Obstacles,
        ("DonateSpellCapacity", None, None) => Goal::Donate("法术"),
        ("DonateTroopCapacity", None, None) => Goal::Donate("部队"),
        ("DestroyHomeBuildings" | "DestroyBuilderBuildings", None, None) => Goal::Buildings,
        ("DestroyHomeWalls" | "DestroyBuilderWalls", None, None) => Goal::Walls,
        ("DestroyBuilding", Some(key), None) => Goal::Target(building(key)?),
        ("GetHomeBattleDestruction" | "GetBuilderBattleDestruction", None, None) => Goal::Destruction,
        ("GetHomeBattleStars" | "GetBuilderBattleStars", None, None) => Goal::Stars,
        ("GetHomeStarsUnderTimeLimit" | "GetBuilderStarsUnderTimeLimit", None, Some(seconds)) => {
            Goal::TimedStars(seconds)
        }
        ("GetHomeBattleStarsNoHeroes", None, None) => Goal::NoDeploy("英雄"),
        ("GetHomeBattleStarsNoSpells", None, None) => Goal::NoDeploy("法术"),
        ("GetHomeBattleStarsVersusHigherTownHall", None, None) => Goal::HigherHall,
        ("GetHomeBattleStarsVersusTownHall", None, Some(level)) => Goal::HallLevel(level),
        ("WinHomeBattles3Stars", None, None) => Goal::TripleStars,
        ("LootResources", Some(key), None) => Goal::Loot(resource(key)?),
        ("GetHeroLevelKills", None, None) => Goal::Defeat("英雄"),
        ("GetHeroLevelKills", Some(key), None) => Goal::Defeat(hero(key)?),
        ("WinBattlesUsingTroop", Some(key), Some(count)) => Goal::Use(troop(key)?, Some(count)),
        ("WinBattlesUsingSpell", Some(key), Some(count)) => Goal::Use(spell(key)?, Some(count)),
        ("WinBattlesUsingHero", Some(key), None) => Goal::Use(hero(key)?, None),
        ("WinBattlesUsingEquipment", Some("Spiky Ball"), None) => Goal::Use("尖刺足球", None),
        ("DeploySuperTroopHousingSpace", None, None) => Goal::SuperSpace,
        _ => return None,
    })
}

pub fn describe(task: &Task) -> (String, String) {
    let Some(goal) = goal(task) else {
        return ("未知任务".into(), "请在游戏内核对条件".into());
    };
    let n = task.quantity;
    let area = if builder(task) { "夜世界" } else { "家乡" };
    let (title, condition) = match goal {
        Goal::Obstacles => return ("清理障碍".into(), format!("家乡或夜世界累计移除 {n} 个障碍物")),
        Goal::Donate(what) => return (format!("部落 · 捐赠{what}"), format!("累计捐赠 {n} 空间的{what}")),
        Goal::Buildings => ("拆除建筑".into(), format!("累计摧毁 {n} 座建筑")),
        Goal::Walls => ("破墙".into(), format!("累计摧毁 {n} 块城墙")),
        Goal::Target(name) => (format!("摧毁{name}"), format!("累计摧毁 {n} 座{name}")),
        Goal::Destruction => ("摧毁率".into(), format!("累计摧毁率达到 {n}%")),
        Goal::Stars => ("胜利之星".into(), format!("累计取得 {n} 星")),
        Goal::TimedStars(seconds) => ("限时夺星".into(), format!("只计每局前 {seconds} 秒，累计取得 {n} 星")),
        Goal::NoDeploy(what) => (format!("禁用{what}"), format!("不使用{what}的对局中累计取得 {n} 星")),
        Goal::HigherHall => ("越级挑战".into(), format!("对手大本营等级高于自己，累计取得 {n} 星")),
        Goal::HallLevel(level) => (
            format!("挑战 {level} 本"),
            format!("进攻 {level} 级大本营，累计取得 {n} 星"),
        ),
        Goal::WinStreak => ("连胜".into(), format!("连续赢下 {n} 场")),
        Goal::TripleStars => ("三星完胜".into(), format!("累计 {n} 场取得三星")),
        Goal::Loot(name) => (format!("累计掠夺{name}"), format!("累计掠夺 {n} {name}")),
        Goal::SingleLoot(name) => (format!("单局掠夺{name}"), format!("单局掠夺至少 {n} {name}")),
        Goal::Defeat(name) => (format!("击败{name}"), format!("累计击败的敌方{name}等级之和达到 {n}")),
        Goal::Use(name, count) => {
            let uses = match count {
                Some(m) if task.task_type == "WinBattlesUsingSpell" => format!("至少施放 {m} 次{name}"),
                Some(m) => format!("至少部署 {m} 个{name}"),
                None => format!("使用{name}"),
            };
            let condition = if n == 1 {
                format!("单局{uses}并获至少 1 星")
            } else {
                format!("累计 {n} 场，每场{uses}并获至少 1 星")
            };
            (format!("使用{name}"), condition)
        }
        Goal::SuperSpace => ("超级兵种".into(), format!("累计部署 {n} 空间的超级兵种")),
    };
    (format!("{area} · {title}"), condition)
}

pub fn farming_fit(task: &Task) -> (u8, &'static str) {
    if builder(task) {
        return (0, "需要夜世界战斗");
    }
    let Some(goal) = goal(task) else {
        return (0, "尚未核实任务条件");
    };
    match goal {
        Goal::Loot(_) => (3, "沿用当前配兵，多场掠夺可累加"),
        Goal::Destruction => (3, "普通进攻可累计摧毁率"),
        Goal::Stars => (3, "沿用当前配兵，多场获星可累加"),
        Goal::Buildings => (3, "刷资源时可累计摧毁任意建筑"),
        Goal::Target(_)
            if matches!(
                task.data1.as_deref(),
                Some(
                    "Gold Mine"
                        | "Elixir Collector"
                        | "Dark Elixir Drill"
                        | "Gold Storage"
                        | "Elixir Storage"
                        | "Dark Elixir Storage"
                        | "Army Camp"
                        | "Builders Hut"
                )
            ) =>
        {
            (3, "常见建筑，普通刷资源可累计摧毁")
        }
        Goal::SingleLoot(_) => (2, "单局掠夺量需达标"),
        Goal::Target(_) => (2, "需摧毁指定建筑"),
        Goal::Walls => (2, "空军可能绕过城墙"),
        Goal::Defeat(_) => (2, "取决于击败的敌方英雄"),
        Goal::TimedStars(_) => (2, "只计算开局限时内的星数"),
        Goal::HigherHall | Goal::HallLevel(_) => (2, "需要匹配指定等级的对手"),
        Goal::WinStreak => (2, "战败会中断连胜"),
        Goal::TripleStars => (2, "需要三星完胜"),
        Goal::Use(_, _) | Goal::SuperSpace => (1, "需核对配兵和实际投放"),
        Goal::NoDeploy(_) => (1, "需要限制投放"),
        Goal::Obstacles => (1, "需手动清理障碍"),
        Goal::Donate(_) => (1, "需手动增援部落成员"),
    }
}

// Names follow the current APK's logic tables and Simplified Chinese locale.
fn resource(key: &str) -> Option<&'static str> {
    Some(match key {
        "Gold" => "金币",
        "Elixir" => "圣水",
        "DarkElixir" => "暗黑重油",
        _ => return None,
    })
}

fn building(key: &str) -> Option<&'static str> {
    Some(match key {
        "Clan Castle" => "部落城堡",
        "Gold Storage" => "储金罐",
        "Elixir Storage" => "圣水瓶",
        "Dark Elixir Storage" => "暗黑重油罐",
        "Gold Mine" => "金矿",
        "Elixir Collector" => "圣水收集器",
        "Dark Elixir Drill" => "暗黑重油钻井",
        "Army Camp" => "兵营",
        "Laboratory" => "实验室",
        "Spell Factory" => "法术工厂",
        "Dark Spell Factory" => "暗黑法术工厂",
        "Builders Hut" => "建筑工人小屋",
        "Cannon" => "加农炮",
        "Archer Tower" | "BB Archer Tower" => "箭塔",
        "Mortar" => "迫击炮",
        "Air Defense" => "防空火箭",
        "Wizard Tower" => "法师塔",
        "Hidden Tesla" => "特斯拉电磁塔",
        "Air Sweeper" => "空气炮",
        "Bomb Tower" => "炸弹塔",
        "X-Bow" | "BB X-Bow" => "十字连弩",
        "Inferno Tower" => "地狱之塔",
        "Eagle Artillery" => "天鹰火炮",
        "Scattershot" => "投石炮",
        "BB Builder Hall" => "建筑大师大本营",
        "BB Star Laboratory" => "星空实验室",
        "BB OTTOs Outpost" => "奥仔哨站",
        "BB Healing Hut" => "治疗小屋",
        "BB Gem Mine" => "宝石矿井",
        "BB Clock Tower" => "时光钟楼",
        "BB Double Cannon" => "双管加农炮",
        "BB Firecrackers" => "防空火炮",
        "BB Crusher" => "撼地巨石",
        "BB Guard Post" => "守卫岗哨",
        "BB Air Bombs" => "空中炸弹发射器",
        "BB Multi Mortar" => "多管迫击炮",
        "BB Roaster" => "熔岩火炮",
        "BB Giant Cannon" => "巨型加农炮",
        "BB Mega Tesla" => "超级特斯拉电磁塔",
        "BB Lava Launcher" => "熔岩发射器",
        _ => return None,
    })
}

fn hero(key: &str) -> Option<&'static str> {
    Some(match key {
        "Barbarian King" => "野蛮人之王",
        "Archer Queen" => "弓箭女皇",
        "Grand Warden" => "大守护者",
        "BB Battle Machine" => "战争机器",
        "Royal Champion" => "飞盾战神",
        "BB Battle Copter" => "战斗直升机",
        "Minion Prince" => "亡灵王子",
        "Dragon Duke" => "飞龙公爵",
        _ => return None,
    })
}

fn troop(key: &str) -> Option<&'static str> {
    Some(match key {
        "Barbarian" => "野蛮人",
        "Archer" => "弓箭手",
        "Giant" => "巨人",
        "Goblin" => "哥布林",
        "Wall Breaker" => "炸弹人",
        "Balloon" => "气球兵",
        "Wizard" => "法师",
        "Healer" => "天使",
        "Dragon" => "飞龙",
        "PEKKA" => "皮卡超人",
        "Baby Dragon" | "BB Baby Dragon" => "飞龙宝宝",
        "Miner" => "掘地矿工",
        "Electro Dragon" => "雷电飞龙",
        "Yeti" => "大雪怪",
        "Dragon Rider" => "龙骑士",
        "Minion" => "亡灵",
        "Hog Rider" => "野猪骑士",
        "Valkyrie" => "瓦基丽武神",
        "Golem" => "戈仑石人",
        "Witch" => "女巫",
        "Lava Hound" => "熔岩猎犬",
        "Bowler" => "巨石投手",
        "Ice Golem" => "戈仑冰人",
        "Headhunter" => "英雄猎手",
        "Super Barbarian" => "超级野蛮人",
        "Super Archer" => "超级弓箭手",
        "Super Giant" => "超级巨人",
        "Sneaky Goblin" => "隐秘哥布林",
        "Super Wall Breaker" => "超级炸弹人",
        "Rocket Balloon" => "火箭气球兵",
        "Super Wizard" => "超级法师",
        "Super Dragon" => "超级飞龙",
        "Inferno Dragon" => "地狱飞龙",
        "Super Miner" => "超级矿工",
        "Super Yeti" => "超级大雪怪",
        "Super Minion" => "超级亡灵",
        "Super Hog Rider" => "超级野猪骑士",
        "Super Valkyrie" => "超级瓦基丽武神",
        "Super Witch" => "超级女巫",
        "Ice Hound" => "寒冰猎犬",
        "Super Bowler" => "超级巨石投手",
        "Wall Wrecker" => "攻城战车",
        "Battle Blimp" => "攻城飞艇",
        "Stone Slammer" => "攻城气球",
        "Siege Barracks" => "攻城训练营",
        "Log Launcher" => "攻城滚木车",
        "Barbarian Kicker" => "任意球野蛮人",
        "BB Raged Barbarian" => "狂暴野蛮人",
        "BB Sneaky Archer" => "隐秘弓箭手",
        "BB Boxer Giant" => "巨人拳击手",
        "BB Beta Minion" => "异变亡灵",
        "BB Bomber" => "炸弹兵",
        "BB Cannon Cart" => "加农炮战车",
        "BB Night Witch" => "暗夜女巫",
        "BB Drop Ship" => "骷髅气球",
        "BB Power PEKKA" => "雷霆皮卡",
        "BB Hog Glider" => "野猪飞骑",
        "BB Electrofire Wizard" => "电火法师",
        _ => return None,
    })
}

fn spell(key: &str) -> Option<&'static str> {
    Some(match key {
        "Lightning" => "雷电法术",
        "Healing" => "疗伤法术",
        "Rage" => "狂暴法术",
        "Jump" => "弹跳法术",
        "Freeze" => "冰冻法术",
        "Clone" => "镜像法术",
        "Invisibility" => "隐形法术",
        "Poison" => "伤害药水法术",
        "Earthquake" => "地震法术",
        "Haste" => "急速法术",
        "Skeleton Spell" => "骷髅法术",
        "Bat Spell" => "蝙蝠法术",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(kind: &str, name: Option<&str>, amount: u32, extra: Option<u32>) -> Task {
        Task {
            name: String::new(),
            task_type: kind.into(),
            progress_type: "Accumulative".into(),
            icon: String::new(),
            score: 100,
            duration_minutes: 60,
            quantity: amount,
            quantity2: extra,
            data1: name.map(String::from),
            data2: None,
        }
    }

    #[test]
    fn loot_progress_distinguishes_one_raid_from_accumulated_loot() {
        let mut loot = task("LootResources", Some("DarkElixir"), 5000, None);
        assert!(describe(&loot).1.contains("累计掠夺 5000 暗黑重油"));
        assert_eq!(farming_fit(&loot).0, 3);
        loot.progress_type = "Best".into();
        assert!(describe(&loot).1.contains("单局掠夺至少 5000 暗黑重油"));
        assert_eq!(farming_fit(&loot).0, 2);
        loot.progress_type = "Consecutive".into();
        assert_eq!(farming_fit(&loot).0, 0);
    }

    #[test]
    fn only_ordinary_home_targets_are_recommended() {
        for (name, rank) in [
            ("Gold Mine", 3),
            ("Archer Tower", 2),
            ("BB Archer Tower", 0),
            ("Unknown", 0),
        ] {
            let goal = task("DestroyBuilding", Some(name), 2, None);
            assert_eq!(farming_fit(&goal).0, rank, "{name}");
            assert_eq!(describe(&goal).0.starts_with("夜世界"), name.starts_with("BB "));
        }
        let mut changed = task("DestroyHomeBuildings", None, 75, None);
        assert_eq!(farming_fit(&changed).0, 3);
        changed.data2 = Some("NewConstraint".into());
        assert_eq!(farming_fit(&changed).0, 0);
    }

    #[test]
    fn loadout_and_time_requirements_are_per_battle() {
        let troops = task("WinBattlesUsingTroop", Some("Super Archer"), 5, Some(1));
        assert_eq!(
            describe(&troops).1,
            "累计 5 场，每场至少部署 1 个超级弓箭手并获至少 1 星"
        );
        assert_eq!(farming_fit(&troops).0, 1);
        let timed = task("GetBuilderStarsUnderTimeLimit", None, 3, Some(60));
        assert_eq!(describe(&timed).1, "只计每局前 60 秒，累计取得 3 星");
        assert_eq!(farming_fit(&timed).0, 0);
        let missing = task("GetHomeStarsUnderTimeLimit", None, 3, None);
        assert_eq!(farming_fit(&missing).0, 0);
    }
}
