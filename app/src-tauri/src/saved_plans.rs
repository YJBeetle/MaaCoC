//! Local snapshots only. Device controls and storage settings never enter the library.
use maacoc_engine::{
    army::{ArmyCard, ArmyPlan},
    tactics::Tactics,
    Strategy,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPlan {
    name: String,
    strategy: Strategy,
    tactics: Tactics,
    #[serde(skip_serializing_if = "Option::is_none")]
    army: Option<ArmyPlan>,
}

pub fn validate(plans: &[SavedPlan], cards: &[ArmyCard]) -> Result<(), String> {
    if plans.len() > 32 {
        return Err("最多保存 32 份方案".into());
    }
    let mut names = HashSet::new();
    for plan in plans {
        let name = plan.name.trim();
        if name != plan.name || name.is_empty() || name.chars().count() > 32 || name.chars().any(char::is_control) {
            return Err("方案名称需为 1～32 个字符，不能包含控制字符或首尾空格".into());
        }
        if !names.insert(name) {
            return Err(format!("已有同名方案「{name}」"));
        }
        plan.tactics.validate().map_err(|e| format!("「{name}」{e}"))?;
        if let Some(army) = &plan.army {
            army.validate(cards).map_err(|e| format!("「{name}」{e}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn example() -> SavedPlan {
        serde_json::from_value(json!({"name":"气球探路","strategy":"air-probe","tactics":{}})).unwrap()
    }

    #[test]
    fn optional_army_is_preserved_without_erasing_the_draft() {
        let mut settings = crate::Settings::default();
        settings.saved_plans.push(example());
        let mut full = example();
        full.name = "雷龙".into();
        full.army =
            Some(serde_json::from_value(json!({"entries":[{"id":"Unit/13_ElectroDragon","count":11}]})).unwrap());
        settings.saved_plans.push(full);
        let cards: Vec<ArmyCard> = serde_json::from_str(include_str!("../../../assets/army.json")).unwrap();
        validate(&settings.saved_plans, &cards).unwrap();
        let wire = serde_json::to_value(&settings).unwrap();
        assert!(wire["savedPlans"][0].get("army").is_none());
        let reloaded: crate::Settings = serde_json::from_value(wire).unwrap();
        assert_eq!(reloaded.saved_plans, settings.saved_plans);
        assert!(reloaded.army.entries.is_empty());
    }

    #[test]
    fn reject_duplicate_names_and_invalid_snapshots() {
        assert!(validate(&[example(), example()], &[]).is_err());
        assert!(validate(&vec![example(); 33], &[]).is_err());
        for bad in ["", "  ", " x", "a\nb", &"界".repeat(33)] {
            assert!(validate(
                &[SavedPlan {
                    name: bad.into(),
                    ..example()
                }],
                &[]
            )
            .is_err());
        }
        let mut bad = example();
        bad.army = Some(ArmyPlan::default());
        assert!(validate(&[bad], &[]).is_err());
        let mut bad = example();
        bad.tactics.enabled = true;
        assert!(validate(&[bad], &[]).is_err());
    }
}
