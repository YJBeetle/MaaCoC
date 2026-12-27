//! Session totals are independent of the bounded UI timeline. The latest
//! session survives stopping and viewing the army until the next farm starts.
use maacoc_engine::{storage::ResourceReading, NodeEvent, Strategy};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const HOUR_MS: u64 = 3_600_000;
const HOURS: usize = 48;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HourlyGain {
    hour_ms: u64,
    net: [Option<i64>; 3],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceGain {
    net: Option<i64>,
    #[serde(default)]
    observed_ms: Option<u64>,
    per_hour: Option<i64>,
    eta_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsSnapshot {
    pub(super) active: bool,
    pub(super) started_at_ms: u64,
    // Old archives lack a preset. Don't attribute them to the current setting.
    #[serde(default)]
    strategy: Option<Strategy>,
    #[serde(default)]
    custom_tactics: bool,
    hourly: Vec<HourlyGain>,
    elapsed_ms: u64,
    pub battles: usize,
    average_search_ms: Option<u64>,
    average_battle_ms: Option<u64>,
    skips: usize,
    unreadable_skips: usize,
    retries: usize,
    loot_attempts: usize,
    loot_reads: usize,
    failures: usize,
    recoveries: usize,
    reconnects: usize,
    hits: usize,
    misses: usize,
    top_misses: Vec<(String, usize)>,
    resources: [ResourceGain; 3],
}

#[derive(Default)]
struct Samples {
    first: Option<(f64, u64)>,
    last: Option<f64>,
}

impl Samples {
    fn record(&mut self, reading: ResourceReading) -> Option<ResourceGain> {
        let time = reading.read_at?;
        let amount = reading.current?;
        if reading.current_failed
            || !time.is_finite()
            || self.last.is_some_and(|last| time <= last)
            || amount > 1_000_000_000
            || reading.capacity.is_some_and(|limit| amount > limit)
        {
            return None;
        }
        self.last = Some(time);
        let (start, initial) = *self.first.get_or_insert((time, amount));
        let seconds = time - start;
        let change = amount as i64 - initial as i64;
        // Consecutive toolbar and tooltip reads seconds apart cannot give
        // meaningful hourly projections. Negative net changes are real costs.
        let per_hour = (seconds >= 60.0).then(|| (change as f64 * 3600.0 / seconds).round() as i64);
        let eta_ms = match reading.capacity {
            Some(limit) if !reading.capacity_failed && amount == limit && limit > 0 => Some(0),
            Some(limit) if !reading.capacity_failed && seconds >= 60.0 && change > 0 => {
                Some(((limit - amount) as f64 * seconds * 1000.0 / change as f64).ceil() as u64)
            }
            _ => None,
        };
        Some(ResourceGain {
            net: (seconds > 0.0).then_some(change),
            observed_ms: (seconds > 0.0).then(|| (seconds * 1000.0).round() as u64),
            per_hour,
            eta_ms,
        })
    }
}

#[derive(Default)]
struct Segment {
    since: Option<f64>,
    seconds: f64,
    count: usize,
}

impl Segment {
    fn close(&mut self, at: f64) {
        if let Some(start) = self.since.take().filter(|start| at >= *start) {
            self.seconds += at - start;
            self.count += 1;
        }
    }

    fn average_ms(&self) -> Option<u64> {
        (self.count > 0).then(|| (1000.0 * self.seconds / self.count as f64).round() as u64)
    }
}

#[derive(Default)]
pub struct Metrics {
    started: Option<Instant>,
    session: MetricsSnapshot,
    search: Segment,
    battle: Segment,
    unreadable: bool,
    samples: [Samples; 3],
    misses: BTreeMap<String, usize>,
}

impl Metrics {
    pub fn start_with_strategy(&mut self, strategy: Strategy, custom_tactics: bool) {
        self.start();
        self.session.strategy = Some(strategy);
        self.session.custom_tactics = custom_tactics;
    }

    pub fn start(&mut self) {
        *self = Self::default();
        self.started = Some(Instant::now());
        self.session.started_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
    }

    pub fn finish(&mut self) {
        if let Some(start) = self.started.take() {
            self.session.elapsed_ms = start.elapsed().as_millis() as u64;
        }
    }

    pub fn recovery(&mut self) {
        if self.started.is_some() {
            self.session.recoveries += 1;
        }
    }

    fn clear_pending(&mut self) {
        self.search.since = None;
        self.battle.since = None;
        self.unreadable = false;
    }

    /// Surface the assessment once per accepted opponent, even when the worker
    /// polls the same recognition many times during a long battle.
    pub fn loot(
        &mut self,
        reading: Option<maacoc_engine::loot::OpponentLoot>,
    ) -> Option<maacoc_engine::scouting::ScoutAdvice> {
        let reading = reading.filter(|r| self.started.is_some() && r.attempts > self.session.loot_attempts)?;
        self.session.loot_attempts = reading.attempts;
        self.session.loot_reads = reading.reads;
        reading.advice
    }

    pub fn resources(&mut self, readings: [Option<ResourceReading>; 3]) {
        if self.started.is_none() {
            return;
        }
        for (index, reading) in readings.into_iter().enumerate() {
            if let Some(gain) = reading.and_then(|r| self.samples[index].record(r)) {
                // Attribute a measured change to the hour of its later sample.
                // A long gap is never interpolated into invented hourly data.
                if let Some(net) = gain.net {
                    let delta = net - self.session.resources[index].net.unwrap_or_default();
                    let time = self.samples[index].last.unwrap();
                    let hour_ms = (time * 1000.0) as u64 / HOUR_MS * HOUR_MS;
                    let hours = &mut self.session.hourly;
                    let slot = hours
                        .binary_search_by_key(&hour_ms, |h| h.hour_ms)
                        .unwrap_or_else(|at| {
                            hours.insert(
                                at,
                                HourlyGain {
                                    hour_ms,
                                    net: [None; 3],
                                },
                            );
                            at
                        });
                    *hours[slot].net[index].get_or_insert(0) += delta;
                    if hours.len() > HOURS {
                        hours.remove(0);
                    }
                }
                self.session.resources[index] = gain;
            }
        }
    }

    pub fn observe(&mut self, event: &NodeEvent) {
        if self.started.is_none() {
            return;
        }
        if event.kind == "recognition" {
            if event.hit {
                self.session.hits += 1;
            } else {
                self.session.misses += 1;
                // Direct OCR calls may generate a unique ID per recognition.
                // Keep those in the totals only and bound the ranking by name.
                if let Some(count) = self.misses.get_mut(&event.node) {
                    *count += 1;
                } else if !event.node.contains('/') && self.misses.len() < 256 {
                    self.misses.insert(event.node.clone(), 1);
                }
            }
            return;
        }
        if event.error {
            self.session.failures += 1;
            return;
        }
        if !event.hit || event.kind != "action" {
            return;
        }
        match event.node.as_str() {
            "AttackStartAgain" => {
                self.clear_pending();
                self.search.since = Some(event.at);
            }
            "LootCheck" => self.unreadable = false,
            "LootRetry" => self.session.retries += 1,
            "LootReadFailed" => self.unreadable = true,
            "LootSkip" => {
                self.session.skips += 1;
                self.session.unreadable_skips += usize::from(self.unreadable);
                self.unreadable = false;
            }
            // Camera preparation or the first custom step marks acceptance.
            // A repeated BattleReady must not restart an in-flight timer.
            "BattleReady" | "SpreadZoom" | "SlideLeft" | "Tactic0Gate" | "Deploy" => {
                self.search.close(event.at);
                self.battle.since.get_or_insert(event.at);
            }
            // TryReturnHome can lead straight to the reward screen. Closing
            // the segment consumes its start, so a chain of rewards counts once.
            "ReturnHome" | "StarBonusClaim" | "RewardOkay" | "OpenBoxContinue" | "OpenBoxSkipConfirm"
                if self.battle.since.is_some() =>
            {
                self.battle.close(event.at);
                self.session.battles += 1;
            }
            "ConnectionLostRetry" | "ExceptionConfirmation" => self.session.reconnects += 1,
            "AttackStart" => self.clear_pending(),
            _ => {}
        }
    }

    pub fn snapshot(&self) -> MetricsSnapshot {
        let mut result = self.session.clone();
        if let Some(start) = self.started {
            result.active = true;
            result.elapsed_ms = start.elapsed().as_millis() as u64;
        }
        result.average_search_ms = self.search.average_ms();
        result.average_battle_ms = self.battle.average_ms();
        let mut ranked: Vec<_> = self.misses.iter().collect();
        ranked.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
        result.top_misses = ranked.into_iter().take(8).map(|(key, n)| (key.clone(), *n)).collect();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maacoc_engine::events::parse_event;

    fn event(node: &str, at: f64) -> NodeEvent {
        parse_event("Node.Action.Succeeded", &format!(r#"{{"name":"{node}"}}"#), at, at).unwrap()
    }

    #[test]
    fn archives_strategy_and_per_resource_observation_times_but_accepts_old_history() {
        let mut m = Metrics::default();
        m.start_with_strategy(Strategy::AirProbe, true);
        let sample = |time| {
            Some(ResourceReading {
                current: Some(500),
                capacity: Some(1000),
                read_at: Some(time),
                current_failed: false,
                capacity_failed: false,
            })
        };
        m.resources([sample(10.0), None, None]);
        m.resources([sample(120.0), sample(120.0), sample(120.0)]);
        m.resources([None, sample(180.5), None]);
        m.finish();
        let mut wire = serde_json::to_value(m.snapshot()).unwrap();
        assert_eq!(wire["strategy"], "air-probe");
        assert_eq!(wire["customTactics"], true);
        assert_eq!(wire["resources"][0]["observedMs"], 110000);
        assert_eq!(wire["resources"][1]["observedMs"], 60500);
        assert_eq!(wire["resources"][1]["net"], 0);
        assert!(wire["resources"][2]["observedMs"].is_null());

        wire.as_object_mut().unwrap().remove("strategy");
        wire.as_object_mut().unwrap().remove("customTactics");
        for resource in wire["resources"].as_array_mut().unwrap() {
            resource.as_object_mut().unwrap().remove("observedMs");
        }
        let legacy: MetricsSnapshot = serde_json::from_value(wire).unwrap();
        assert_eq!(legacy.strategy, None);
        assert!(!legacy.custom_tactics);
        assert_eq!(legacy.resources[0].observed_ms, None);
        assert_eq!(legacy.resources[0].net, Some(0));
    }

    #[test]
    fn counts_completed_battles_and_actual_skips_only() {
        let mut m = Metrics::default();
        m.start();
        for (node, at) in [
            ("ReturnHome", 0.0),
            ("AttackStartAgain", 1.0),
            ("LootRetry", 2.0),
            ("LootReadFailed", 3.0),
            ("LootSkip", 4.0),
            ("LootSkip", 5.0),
            ("SpreadZoom", 7.0),
            ("Deploy", 9.0),
            ("BattleReady", 10.0),
            ("ReturnHome", 107.0),
            ("ReturnHome", 108.0),
            ("AttackStartAgain", 109.0),
            ("LootReadFailed", 112.0),
        ] {
            m.observe(&event(node, at));
        }
        let s = m.snapshot();
        assert_eq!((s.battles, s.skips, s.unreadable_skips, s.retries), (1, 2, 1, 1));
        assert_eq!((s.average_search_ms, s.average_battle_ms), (Some(6000), Some(100000)));
        m.recovery();
        m.observe(&event("Tactic0Gate", 120.0));
        assert_eq!(m.snapshot().average_search_ms, Some(8500));
        assert_eq!(m.snapshot().recoveries, 1);
    }

    #[test]
    fn reward_without_return_button_closes_only_an_active_battle() {
        for return_path in [
            vec!["OpenBoxContinue"],
            vec!["ReturnHome", "OpenBoxContinue"],
            vec!["StarBonusClaim", "OpenBoxSkipConfirm", "OpenBoxContinue"],
        ] {
            let mut m = Metrics::default();
            m.start();
            m.observe(&event("OpenBoxContinue", 0.0));
            m.observe(&event("SpreadZoom", 1.0));
            for name in return_path {
                m.observe(&event(name, 101.0));
            }
            m.observe(&event("AttackStart", 105.0));
            m.observe(&event("AttackStartAgain", 110.0));
            assert_eq!(m.snapshot().battles, 1);
            assert_eq!(m.snapshot().average_battle_ms, Some(100000));
        }
    }

    #[test]
    fn polling_loot_does_not_duplicate_attempts() {
        use maacoc_engine::loot::{LootDecision, OpponentLoot};
        let mut m = Metrics::default();
        m.start();
        let reading = OpponentLoot {
            amounts: None,
            room: None,
            advice: Some(maacoc_engine::scouting::ScoutAdvice {
                side: None,
                reason: "未确认边界".into(),
            }),
            decision: LootDecision::Attack,
            skips: 1,
            max_skips: 1,
            attempts: 4,
            reads: 1,
        };
        assert_eq!(m.loot(Some(reading.clone())).unwrap().reason, "未确认边界");
        assert!(m.loot(Some(reading)).is_none());
        m.finish();
        let result = m.snapshot();
        assert_eq!((result.loot_attempts, result.loot_reads), (4, 1));
    }

    #[test]
    fn history_survives_timeline_eviction_and_resets_only_for_new_runs() {
        let mut m = Metrics::default();
        m.start();
        let mut miss = event("FindUnit", 0.0);
        miss.kind = "recognition";
        miss.hit = false;
        for _ in 0..2400 {
            m.observe(&miss);
        }
        m.finish();
        m.observe(&miss);
        let result = m.snapshot();
        assert_eq!(result.misses, 2400);
        assert_eq!(result.top_misses, [("FindUnit".to_string(), 2400)]);
        assert!(!result.active);
        m.start();
        assert_eq!(m.snapshot().misses, 0);
    }

    #[test]
    fn hourly_net_uses_later_read_and_retains_session_totals_after_eviction() {
        let mut m = Metrics::default();
        m.start();
        let mut r = ResourceReading {
            current: Some(10),
            capacity: None,
            read_at: Some(3599.0),
            current_failed: false,
            capacity_failed: false,
        };
        m.resources([Some(r), None, None]);
        for (time, value) in [(3600.0, 20), (3605.0, 16), (7200.0, 9)] {
            r.read_at = Some(time);
            r.current = Some(value);
            m.resources([Some(r), None, None]);
            m.resources([Some(r), None, None]);
        }
        let data = m.snapshot();
        assert_eq!(data.hourly.len(), 2);
        assert_eq!(data.hourly[0].hour_ms, HOUR_MS);
        assert_eq!(data.hourly[0].net, [Some(6), None, None]);
        assert_eq!(data.hourly[1].net[0], Some(-7));
        for hour in 3..=50 {
            r.read_at = Some(hour as f64 * 3600.0);
            r.current = Some(hour * 10);
            m.resources([Some(r), None, None]);
        }
        let data = m.snapshot();
        assert_eq!(data.hourly.len(), HOURS);
        assert_eq!(data.hourly[0].hour_ms, 3 * HOUR_MS);
        assert_eq!(data.resources[0].net, Some(490));
    }

    #[test]
    fn net_uses_distinct_good_samples_and_preserves_spending() {
        let mut m = Metrics::default();
        m.start();
        let mut r = ResourceReading {
            current: Some(100),
            capacity: Some(300),
            read_at: Some(1.0),
            current_failed: false,
            capacity_failed: false,
        };
        m.resources([Some(r), None, None]);
        r.current = Some(200);
        m.resources([Some(r), None, None]);
        assert_eq!(m.snapshot().resources[0].net, None);
        r.read_at = Some(61.0);
        m.resources([Some(r), None, None]);
        let gold = &m.snapshot().resources[0];
        assert_eq!(
            (gold.net, gold.per_hour, gold.eta_ms),
            (Some(100), Some(6000), Some(60000))
        );
        r.current_failed = true;
        r.read_at = Some(121.0);
        r.current = Some(50);
        m.resources([Some(r), None, None]);
        assert_eq!(m.snapshot().resources[0].net, Some(100));
        r.current_failed = false;
        m.resources([Some(r), None, None]);
        let gold = &m.snapshot().resources[0];
        assert_eq!((gold.net, gold.per_hour, gold.eta_ms), (Some(-50), Some(-1500), None));
        assert_eq!(m.snapshot().resources[1].net, None);
    }
}
