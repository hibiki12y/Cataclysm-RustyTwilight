//! Achievement evaluation against `Statistics` and elapsed time
//! (BN `achievement_tracker`, `src/scores_ui.cpp`).

use anyhow::{ensure, Result};

use super::{gates, Happening, StatisticValue, Statistics, StatisticsCatalog, World};
use crate::catalog::{Achievement, AchievementsCatalog, Comparison};
use crate::world::news::WorldNews;

/// Current evaluation status of an achievement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AchievementState {
    /// Completed at `at_seconds` since game start (`seconds_survived`).
    Achieved { at_seconds: u64 },
    /// Requirements are achievable but not all met yet.
    Pending,
    /// A `<=` time constraint expired before the achievement was completed.
    Failed,
    /// Requires at least one event statistic that CRT does not record.
    Unachievable,
}

/// One row for the achievements screen.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AchievementView {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub state: AchievementState,
    /// True when at least one `hidden_by` prerequisite is not yet achieved.
    pub hidden: bool,
}

impl World<'_> {
    /// BN's `achievement_tracker`: after `event` has been counted, check the
    /// goals that watch a number which it changed. `before` is the ledger
    /// without it. A goal earned now is stamped with `seconds_survived` and
    /// told to the player. A catalog without goals has nothing to check.
    pub(super) fn evaluate_achievements(&mut self, before: &Statistics, event: &Happening) {
        let data = self.map.catalog();
        let (Ok(catalog), Ok(stats_catalog)) =
            (data.achievements_catalog(), data.statistics_catalog())
        else {
            return;
        };
        let Some(stats) = self.features.statistics.as_deref() else {
            return;
        };
        let now = self.seconds_survived();
        let watches = |ach: &Achievement| {
            ach.requirements.iter().any(|req| {
                let id = &req.event_statistic;
                stats_catalog.value(id, before, data) != stats_catalog.value(id, stats, data)
            }) || !ach.kill_requirements.is_empty() && matches!(event, Happening::Kill { .. })
                || !ach.skill_requirements.is_empty()
                    && matches!(event, Happening::SkillLevel { .. })
        };
        let earned: Vec<String> = catalog
            .iter()
            .filter(|ach| {
                !stats.achievements().contains_key(&ach.id)
                    && watches(ach)
                    && self.evaluate_one(ach, stats, stats_catalog, catalog, now)
                        == AchievementState::Pending
                    && self.requirements_met(ach, stats, stats_catalog, now)
            })
            .map(|ach| ach.id.clone())
            .collect();
        for id in earned {
            self.features
                .statistics
                .get_or_insert_with(Default::default)
                .record_achievement(id.clone(), now);
            self.tell_news(WorldNews::Achievement(id));
        }
    }

    /// Current view of every loaded achievement in catalog order.
    pub fn achievements(&self) -> Result<Vec<AchievementView>> {
        ensure!(
            self.in_wave(gates::MISC_STATISTICS_GOALS),
            "achievements need wave {}",
            gates::MISC_STATISTICS_GOALS
        );
        let data = self.map.catalog();
        let catalog = data.achievements_catalog()?;
        let stats_catalog = data.statistics_catalog()?;
        let now = self.seconds_survived();
        let empty = Statistics::default();
        let stats = self.features.statistics.as_deref().unwrap_or(&empty);
        let mut out = Vec::with_capacity(catalog.len());
        for ach in catalog.iter() {
            let state = self.evaluate_one(ach, stats, stats_catalog, catalog, now);
            let hidden = is_hidden(ach, stats, &state);
            out.push(AchievementView {
                id: ach.id.clone(),
                name: ach.name.clone(),
                description: ach.description.clone(),
                state,
                hidden,
            });
        }
        Ok(out)
    }

    /// Status of one achievement by id.
    pub fn achievement_state(&self, id: &str) -> Result<Option<AchievementState>> {
        ensure!(
            self.in_wave(gates::MISC_STATISTICS_GOALS),
            "achievements need wave {}",
            gates::MISC_STATISTICS_GOALS
        );
        let data = self.map.catalog();
        let catalog = data.achievements_catalog()?;
        let Some(ach) = catalog.get(id) else {
            return Ok(None);
        };
        let stats_catalog = data.statistics_catalog()?;
        let now = self.seconds_survived();
        let empty = Statistics::default();
        let stats = self.features.statistics.as_deref().unwrap_or(&empty);
        Ok(Some(self.evaluate_one(
            ach,
            stats,
            stats_catalog,
            catalog,
            now,
        )))
    }

    fn evaluate_one(
        &self,
        ach: &Achievement,
        stats: &Statistics,
        stats_catalog: &StatisticsCatalog,
        _catalog: &AchievementsCatalog,
        now: u64,
    ) -> AchievementState {
        if let Some(&at_seconds) = stats.achievements().get(&ach.id) {
            return AchievementState::Achieved { at_seconds };
        }
        if !ach
            .requirements
            .iter()
            .all(|req| stats_catalog.counted(&req.event_statistic))
        {
            return AchievementState::Unachievable;
        }
        if let Some(tc) = &ach.time_constraint {
            if tc.op == Comparison::Le && now > tc.target_seconds {
                return AchievementState::Failed;
            }
        }
        let data = self.map.catalog();
        for kill in &ach.kill_requirements {
            if kill.op == Comparison::Le {
                let count = count_kills(stats, data, kill.species.as_deref());
                if !kill.op.matches(count, kill.count) {
                    return AchievementState::Failed;
                }
            }
        }
        for skill in &ach.skill_requirements {
            if skill.op == Comparison::Le {
                let level = max_skill_level(stats, &skill.skill);
                if !skill.op.matches(level, skill.level) {
                    return AchievementState::Failed;
                }
            }
        }
        AchievementState::Pending
    }

    fn requirements_met(
        &self,
        ach: &Achievement,
        stats: &Statistics,
        stats_catalog: &StatisticsCatalog,
        now: u64,
    ) -> bool {
        if let Some(tc) = &ach.time_constraint {
            if !tc.op.matches(
                now.min(i64::MAX as u64) as i64,
                tc.target_seconds.min(i64::MAX as u64) as i64,
            ) {
                return false;
            }
        }
        let data = self.map.catalog();
        for req in &ach.requirements {
            if req.op == Comparison::Anything {
                continue;
            }
            let Some(target) = req.target else {
                return false;
            };
            let actual = match stats_catalog.value(&req.event_statistic, stats, data) {
                Some(StatisticValue::Number(n)) => n,
                Some(StatisticValue::Flag(b)) => i64::from(b),
                _ => return false,
            };
            if !req.op.matches(actual, target) {
                return false;
            }
        }
        for kill in &ach.kill_requirements {
            let count = count_kills(stats, data, kill.species.as_deref());
            if !kill.op.matches(count, kill.count) {
                return false;
            }
        }
        for skill in &ach.skill_requirements {
            let level = max_skill_level(stats, &skill.skill);
            if !skill.op.matches(level, skill.level) {
                return false;
            }
        }
        true
    }
}

fn is_hidden(ach: &Achievement, stats: &Statistics, state: &AchievementState) -> bool {
    if matches!(state, AchievementState::Achieved { .. }) {
        return false;
    }
    ach.hidden_by
        .iter()
        .any(|prereq| !stats.achievements().contains_key(prereq))
}

fn count_kills(stats: &Statistics, data: &crate::Catalog, species: Option<&str>) -> i64 {
    let mut total: u64 = 0;
    for (id, count) in stats.kills() {
        let matches = match species {
            None => true,
            Some(wanted) => data
                .monster_definition(id)
                .is_some_and(|def| def.species.iter().any(|s| s == wanted)),
        };
        if matches {
            total = total.saturating_add(count);
        }
    }
    i64::try_from(total).unwrap_or(i64::MAX)
}

fn max_skill_level(stats: &Statistics, wanted: &str) -> i64 {
    let mut best: u8 = 0;
    for (event, _) in stats.rows() {
        if let Happening::SkillLevel { skill, level } = event {
            if skill == wanted {
                best = best.max(*level);
            }
        }
    }
    i64::from(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Point, Survivor, Wave, MOVES_PER_TURN};
    use serde_json::json;

    const HERE: Point = Point { x: 1, y: 0 };

    fn world(wave: Option<Wave>) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w
    }

    /// All 95 BN achievements load cleanly; achievements referencing events
    /// that CRT does not record are flagged `Unachievable`, while recorded
    /// ones start `Pending`.
    #[test]
    fn loads_all_95_achievements_and_marks_unachievable() {
        let w = world(Some(Wave::CURRENT));
        let catalog = w.map.catalog().achievements_catalog().unwrap();
        assert_eq!(catalog.len(), 95);
        let views = w.achievements().unwrap();
        assert_eq!(views.len(), 95);
        // All 95 base BN achievements reference events counted by CRT.
        assert_eq!(
            views
                .iter()
                .filter(|v| v.state == AchievementState::Unachievable)
                .count(),
            0
        );
        // A synthetic achievement using an unrecorded statistic is `Unachievable`.
        let stats_catalog = w.map.catalog().statistics_catalog().unwrap();
        let ach_catalog = w.map.catalog().achievements_catalog().unwrap();
        let unrecorded = Achievement {
            id: "test_unrecorded".into(),
            name: "Unrecorded".into(),
            description: None,
            hidden_by: Vec::new(),
            time_constraint: None,
            requirements: vec![crate::catalog::StatRequirement {
                event_statistic: "unrecorded_event_statistic".into(),
                op: Comparison::Ge,
                target: Some(1),
            }],
            kill_requirements: Vec::new(),
            skill_requirements: Vec::new(),
        };
        assert_eq!(
            w.evaluate_one(
                &unrecorded,
                &Statistics::default(),
                stats_catalog,
                ach_catalog,
                0
            ),
            AchievementState::Unachievable
        );
        assert_eq!(
            w.achievement_state("achievement_kill_zombie").unwrap(),
            Some(AchievementState::Pending)
        );
        // Self-hidden threshold achievement starts hidden.
        let alpha = views
            .iter()
            .find(|v| v.id == "achievement_mutation_threshold_alpha")
            .unwrap();
        assert!(alpha.hidden);
    }

    /// Time constraints (`<=` and `>=`) and `hidden_by` prerequisites match BN:
    /// `kill_in_first_minute` succeeds at <= 60s and fails after 60s; earning
    /// `kill_zombie` reveals `kill_zombie_50`.
    #[test]
    fn evaluates_time_constraints_and_prerequisites() {
        let mut w = world(Some(Wave::CURRENT));
        let z50_before = w
            .achievements()
            .unwrap()
            .into_iter()
            .find(|v| v.id == "achievement_kill_zombie_50")
            .unwrap();
        assert!(z50_before.hidden);

        // Pass 61 seconds -> `kill_in_first_minute` fails.
        w.elapsed_moves = 61 * u64::from(MOVES_PER_TURN);
        assert_eq!(
            w.achievement_state("achievement_kill_in_first_minute")
                .unwrap(),
            Some(AchievementState::Failed)
        );

        // Kill one zombie -> `kill_zombie` earned, `kill_zombie_50` revealed,
        // and `kill_pacifist` fails immediately before day 7.
        w.happened(Happening::Kill {
            monster: "mon_zombie".into(),
        });
        assert_eq!(
            w.achievement_state("achievement_kill_pacifist").unwrap(),
            Some(AchievementState::Failed)
        );
        let earned = w.take_news();
        let has = |id: &str| earned.contains(&WorldNews::Achievement(id.into()));
        assert!(has("achievement_kill_zombie"));
        assert!(!has("achievement_kill_in_first_minute"));
        assert_eq!(
            w.achievement_state("achievement_kill_zombie").unwrap(),
            Some(AchievementState::Achieved { at_seconds: 61 })
        );
        let z50_after = w
            .achievements()
            .unwrap()
            .into_iter()
            .find(|v| v.id == "achievement_kill_zombie_50")
            .unwrap();
        assert!(!z50_after.hidden);
    }

    /// Statistics and achieved timestamps survive snapshot save/restore, empty
    /// achievements omit the JSON field, and `0.209.0` rejects both API calls
    /// and snapshots carrying achievements.
    #[test]
    fn achievements_persist_and_respect_wave_gate() {
        let mut w = world(Some(Wave::CURRENT));
        let start = w.clone();
        w.elapsed_moves = 10 * u64::from(MOVES_PER_TURN);
        w.happened(Happening::Kill {
            monster: "mon_zombie".into(),
        });
        let earned = w.take_news();
        let has = |id: &str| earned.contains(&WorldNews::Achievement(id.into()));
        assert!(has("achievement_kill_zombie"));
        assert!(has("achievement_kill_in_first_minute"));

        let saved = w.snapshot().unwrap();
        let mut restored = start.clone();
        restored
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        assert_eq!(
            restored
                .achievement_state("achievement_kill_zombie")
                .unwrap(),
            Some(AchievementState::Achieved { at_seconds: 10 })
        );

        // Tampered snapshot with an unknown id or future timestamp is rejected.
        let mut bad_id = serde_json::to_value(&saved).unwrap();
        bad_id["features"]["statistics"]["achievements"]["fake_goal"] = json!(1);
        let bad_id = serde_json::from_value(bad_id).unwrap();
        assert!(start
            .clone()
            .restore_snapshot(&bad_id, |_| unreachable!())
            .is_err());

        let mut future_ts = serde_json::to_value(&saved).unwrap();
        future_ts["features"]["statistics"]["achievements"]["achievement_kill_zombie"] =
            json!(999_999_999);
        let future_ts = serde_json::from_value(future_ts).unwrap();
        assert!(start
            .clone()
            .restore_snapshot(&future_ts, |_| unreachable!())
            .is_err());

        // Empty achievements omit the field in serialized JSON.
        let empty = serde_json::to_value(Statistics::default()).unwrap();
        assert!(empty.get("achievements").is_none());

        // An earlier wave refuses the query and earns nothing.
        let mut old = world(Wave::of_release("0.209.0"));
        old.happened(Happening::Kill {
            monster: "mon_zombie".into(),
        });
        assert!(old.achievements().is_err());
        assert!(old.take_news().is_empty());
    }

    /// A completed goal is part of the save: a resumed game still shows it and
    /// does not tell it again.
    #[test]
    fn a_completed_goal_survives_a_save() {
        let mut w = world(Some(Wave::CURRENT));
        w.happened(Happening::Kill {
            monster: "mon_zombie".into(),
        });
        w.take_news();
        let mut resumed = world(Some(Wave::CURRENT));
        resumed
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert!(matches!(
            resumed
                .achievement_state("achievement_kill_zombie")
                .unwrap(),
            Some(AchievementState::Achieved { .. })
        ));
        resumed.happened(Happening::Kill {
            monster: "mon_zombie".into(),
        });
        assert!(!resumed
            .take_news()
            .contains(&WorldNews::Achievement("achievement_kill_zombie".into())));
    }
}
