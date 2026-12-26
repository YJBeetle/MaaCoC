//! Battle presets: deployment order plus optional camera and placement actions.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Strategy {
    #[default]
    SpellsFirst,
    UnitsFirst,
    LeftSpread,
    AirProbe,
}

impl Strategy {
    pub fn parse(name: &str) -> crate::Result<Self> {
        match name {
            "spells-first" => Ok(Self::SpellsFirst),
            "units-first" => Ok(Self::UnitsFirst),
            "left-spread" => Ok(Self::LeftSpread),
            "air-probe" => Ok(Self::AirProbe),
            _ => Err(format!("未知策略 {name}，可选 spells-first、units-first 、left-spread 或 air-probe").into()),
        }
    }

    pub fn pipeline_override(self) -> Value {
        let next = match self {
            Self::SpellsFirst => ["ReturnHome", "FindSpell", "FindUnit", "FindSiege", "FindHero"],
            Self::UnitsFirst | Self::LeftSpread | Self::AirProbe => {
                ["ReturnHome", "FindUnit", "FindSiege", "FindHero", "FindSpell"]
            }
        };
        let mut pipeline = json!({
            "Deploy": {"next": next},
            "FindNext": {"next": "SpreadZoom"},
            "BattleReady": {"next": "SpreadZoom"}
        });
        if matches!(self, Self::LeftSpread | Self::AirProbe) {
            pipeline["FindUnit"] = json!({"next": "SpreadUnit1"});
            pipeline["FindSiege"] = json!({"next": "SpreadSiege"});
            pipeline["FindHero"] = json!({"next": "SpreadHero"});
            pipeline["FindSpell"] = json!({"next": "SpreadSpell1"});
        }
        if self == Self::AirProbe {
            pipeline["SpreadPan"] = json!({"next": "AirOpening"});
        }
        pipeline
    }
}

#[cfg(test)]
mod tests {
    use super::Strategy;

    #[test]
    fn results_check_dialogs_before_direct_return_and_never_surrender() -> crate::Result<()> {
        let nodes = crate::pipeline::load(include_str!("../../assets/pipeline/main.json"))?;
        let order = nodes["WaitingEnd"]["next"].as_array().unwrap();
        assert_eq!(order.last().unwrap(), "TryReturnHome");
        assert_eq!(nodes["WaitingEnd"]["inverse"], true);
        assert_eq!(nodes["BattleResultException"]["next"], "ExceptionConfirmation");
        assert_eq!(nodes["TryReturnHome"]["next"].as_array().unwrap()[..3], order[..3]);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let runner = crate::Runner::connect(&root.join("assets"), crate::DeviceTarget::Headless, None)?;
        // The return button behind the disconnect dialogs still matches at
        // 0.906–0.999. Replay the actual priority order, without sending input.
        for (file, expected) in [
            ("0001-ExceptionConfirmation.png", "BattleResultException"),
            ("0058-ConnectionLostEn.png", "BattleResultException"),
            ("0065-BattleResultConnectionLost.png", "ConnectionLostRetry"),
            ("0005-ReturnHome.png", "ReturnHome"),
            ("0043-VictoryReturnHome.png", "ReturnHome"),
            ("0041-BattleEndButton.png", "TryReturnHome"),
            ("0053-BattleSpeedButton.png", "TryReturnHome"),
            ("0054-BattleSpeedUsed.png", "TryReturnHome"),
        ] {
            let frame = std::fs::read(root.join("tests/fixtures/frames").join(file))?;
            let mut selected = "TryReturnHome";
            for node in &order[..order.len() - 1] {
                let name = node.as_str().unwrap();
                let trial = crate::trial::trial_node(
                    runner.resource(),
                    runner.tasker(),
                    runner.bus(),
                    name,
                    &frame,
                    None,
                    None,
                )?;
                assert!(trial.error.is_none(), "{file} {}", trial.summary());
                if trial.hit {
                    selected = name;
                    break;
                }
            }
            assert_eq!(selected, expected, "{file}");
        }
        Ok(())
    }

    #[test]
    fn presets_keep_end_detection_first_and_deploy_each_category() {
        for strategy in [
            Strategy::SpellsFirst,
            Strategy::UnitsFirst,
            Strategy::LeftSpread,
            Strategy::AirProbe,
        ] {
            let data = strategy.pipeline_override();
            let next = data["Deploy"]["next"].as_array().unwrap();
            assert_eq!(next[0], "ReturnHome");
            for name in ["FindSpell", "FindUnit", "FindSiege", "FindHero"] {
                assert_eq!(next.iter().filter(|v| **v == name).count(), 1);
            }
        }
        assert_eq!(
            Strategy::UnitsFirst.pipeline_override()["Deploy"]["next"][1],
            "FindUnit"
        );
        assert_eq!(Strategy::default(), Strategy::SpellsFirst);
        assert!(Strategy::parse("unknown").is_err());
    }

    #[test]
    fn air_probe_is_an_optional_opening_not_a_deployment_loop() {
        let data = Strategy::AirProbe.pipeline_override();
        assert_eq!(data["SpreadPan"]["next"], "AirOpening");
        assert!(!data["Deploy"]["next"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("AirOpening")));
        let nodes: serde_json::Value =
            serde_json::from_str(include_str!("../../assets/pipeline/air-probe.json")).unwrap();
        assert_eq!(
            nodes["AirOpening"]["next"],
            serde_json::json!(["ReturnHome", "AirProbeBalloon", "Deploy"])
        );
        assert_eq!(nodes["AirProbe3"]["next"], "Deploy");
        assert_eq!(Strategy::parse("air-probe").unwrap(), Strategy::AirProbe);
    }

    #[test]
    fn spread_prepares_camera_once_before_the_deployment_loop() {
        let data = Strategy::LeftSpread.pipeline_override();
        assert_eq!(data["FindNext"]["next"], "SpreadZoom");
        assert_eq!(data["BattleReady"]["next"], "SpreadZoom");
        assert_eq!(data["FindUnit"]["next"], "SpreadUnit1");
        assert_eq!(data["FindSpell"]["next"], "SpreadSpell1");
        for preset in [
            Strategy::SpellsFirst,
            Strategy::UnitsFirst,
            Strategy::LeftSpread,
            Strategy::AirProbe,
        ] {
            let nodes = preset.pipeline_override();
            assert_eq!(nodes["FindNext"]["next"], "SpreadZoom");
            assert_eq!(nodes["BattleReady"]["next"], "SpreadZoom");
            // Camera preparation belongs only to the opening, never Deploy's loop.
            assert!(!nodes["Deploy"]["next"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("SpreadZoom")));
        }
        let nodes: serde_json::Value =
            serde_json::from_str(include_str!("../../assets/pipeline/left-spread.json")).unwrap();
        assert_eq!(nodes["SpreadUnit3"]["next"], "Deploy");
        assert_eq!(nodes["SpreadPan"]["next"], "Deploy");
        assert_eq!(nodes["SpreadSpell5"]["next"], "Deploy");
        assert_eq!(nodes["SpreadSpell1"]["repeat"], 3);
        assert_eq!(nodes["SpreadHero"]["next"], "SpreadHeroWait");
        assert_eq!(nodes["SpreadHeroWait"]["next"], "SpreadHeroSkillReady");
        assert_eq!(nodes["SpreadHeroSkillReady"]["next"], "SkillHero");
        assert_eq!(nodes["SpreadHeroSkillReady"]["on_error"], "AttackLoop");
        assert_eq!(nodes["SpreadHeroSkillReady"]["recognition"], "TemplateMatch");
        for name in [
            "SpreadZoom",
            "SpreadZoomAgain",
            "SpreadPan",
            "SpreadUnit1",
            "SpreadUnit2",
            "SpreadUnit3",
        ] {
            assert_eq!(nodes[name]["on_error"], "AttackLoop");
        }
    }
}
