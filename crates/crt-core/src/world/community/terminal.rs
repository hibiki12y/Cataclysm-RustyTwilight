//! The lab scanner operates on a physical box on a blue square. A successful
//! login and successful command unlock are independent and persist on return.
use super::{distance, Encounter, QuestStatus, State, World};
use crate::{random::Random, BodyPart, DamageType, Monster, Point, SpawnKind, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const JOB: &str = "MISSION_GET_BLACK_BOX_TRANSCRIPT";
const SECURITY: u8 = 4;
const LOCKOUT: u64 = 45 * 60 * MOVES_PER_TURN as u64;
const ROBOT: &str = "mon_manhack";
pub(in crate::world) const ANALYZER_GUARD: usize = 1 << 29;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AnalyzerResult {
    Printed,
    Shock(u8),
    Manhacks(u8),
    DataError,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Analyzer {
    pub console: Point,
    pub scanner: Point,
    pub unlocked: u8,
    pub blocked_until: Option<u64>,
    pub last: Option<AnalyzerResult>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    at: u64,
    computer: u8,
    intelligence: u8,
    failure: Option<AnalyzerResult>,
    deployed: u8,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Log {
    zone: String,
    attempts: Vec<Attempt>,
}

impl Log {
    fn unlocked(&self) -> u8 {
        self.attempts.iter().filter(|r| r.failure.is_none()).count() as u8
    }

    // BN checks the cooldown on a failed login. Once logged in, repeating
    // the second operation does not require logging in again.
    fn blocked_until(&self) -> Option<u64> {
        let last = self.attempts.last()?;
        (self.unlocked() == 0).then(|| last.at.saturating_add(LOCKOUT))
    }

    fn guards(&self) -> usize {
        self.attempts.iter().map(|r| usize::from(r.deployed)).sum()
    }
}

/// Match BN success_chance::computer_hack and the analyzer's three failure
/// entries. A separate stream keeps a replay independent of ambient AI.
fn failure(seed: u64, index: usize, computer: u8, intelligence: u8) -> Option<AnalyzerResult> {
    let mut rng = Random(seed ^ 0x6c61_625f_6d6b_6976 ^ (index as u64).rotate_left(32));
    if World::computer_access(&mut rng, computer, intelligence, SECURITY) {
        return None;
    }
    Some(match rng.below(3) {
        0 => AnalyzerResult::Shock(1 + rng.below(10) as u8),
        1 => AnalyzerResult::Manhacks(4 + rng.below(5) as u8),
        _ => AnalyzerResult::DataError,
    })
}

impl<'a> World<'a> {
    /// The analyzer and the firebreak terminal use the same computer
    /// skill and intelligence check, with separate persistent random rolls.
    pub(in crate::world) fn computer_access(
        rng: &mut Random,
        computer: u8,
        intelligence: u8,
        security: u8,
    ) -> bool {
        let mut dice = computer;
        if intelligence < 8 && rng.below(2) == 0 {
            dice = dice.saturating_sub(rng.below(u64::from(9 - intelligence)) as u8);
        } else if intelligence > 8 && rng.below(3) == 0 {
            dice = dice.saturating_add(rng.below(u64::from(intelligence - 7)) as u8);
        }
        let mut roll = |n| (0..n).map(|_| 1 + rng.below(6)).sum::<u64>();
        roll(dice) >= roll(security)
    }

    pub fn analyzer(&self) -> Option<Analyzer> {
        let site = self.map.assignment.as_ref()?;
        if site.id != JOB {
            return None;
        }
        let scanner = site.scanner?;
        let log = self.community.as_ref()?.state.analyzer.as_ref();
        Some(Analyzer {
            console: site.at,
            scanner,
            unlocked: log.map_or(0, Log::unlocked),
            blocked_until: log
                .and_then(Log::blocked_until)
                .filter(|&t| t > self.elapsed_moves),
            last: log
                .and_then(|h| h.attempts.last())
                .map(|a| a.failure.unwrap_or(AnalyzerResult::Printed)),
        })
    }

    pub(super) fn run_analyzer(&mut self) -> Result<()> {
        let view = self.analyzer().context("missing analyzer")?;
        ensure!(
            self.npcs().any(|n| n
                .quests()
                .any(|q| q.id == JOB && q.status == QuestStatus::Active)),
            "no active transcript task"
        );
        ensure!(view.blocked_until.is_none(), "analyzer temporarily locked");
        ensure!(
            distance(self.player, view.console) == 1
                && self.distance_to(self.player, view.scanner) <= 2
                && self
                    .map
                    .at(view.console)
                    .is_some_and(|c| c.terrain.id == "t_console")
                && self
                    .map
                    .at(view.scanner)
                    .is_some_and(|c| c.terrain.id == "t_floor_blue"),
            "stand beside the scanner console"
        );
        ensure!(
            matches!(self.items_at(view.scanner),[(item,1)] if self.item_id(*item)=="black_box"),
            "place only the black box on the blue square"
        );
        ensure!(self.can_drop_at(self.player), "no room for a transcript");
        let seed = self.map.section_seed.context("missing lab seed")?;
        let mut log = self
            .community
            .as_mut()
            .expect("enabled")
            .state
            .analyzer
            .take()
            .unwrap_or_else(|| Log {
                zone: self.active_zone().to_owned(),
                attempts: vec![],
            });
        let mut cost = 0;
        let mut effect = None;
        for _ in view.unlocked..2 {
            let computer = self.skill("computer");
            let intelligence =
                self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence));
            let result = failure(seed, log.attempts.len(), computer, intelligence);
            cost += 10 * (5 + 2 * u32::from(SECURITY)) / (1 + u32::from(computer));
            self.practice(
                "computer",
                if result.is_some() {
                    7
                } else {
                    15 + u32::from(SECURITY) * 3
                },
                10,
            );
            log.attempts.push(Attempt {
                at: self.elapsed_moves,
                computer,
                intelligence,
                failure: result,
                deployed: 0,
            });
            if result.is_some() {
                effect = result;
                break;
            }
        }
        if effect.is_none() {
            // activate_function spends 30 moves and action_data_anal spends
            // another 30. The military recorder remains on the scanner.
            cost += 60;
            let transcript = self
                .map
                .catalog()
                .item_kind("black_box_transcript")
                .context("missing lab transcript")?;
            self.insert_items(transcript, 1, Some(self.player))?;
        }
        self.advance_time(self.elapsed_cost(cost))?;
        match effect {
            Some(AnalyzerResult::Shock(damage))
                if self.hp > 0 && !self.hazard_immune(DamageType::Electric) =>
            {
                for part in BodyPart::MAIN {
                    if self.injuries.is_some() {
                        self.receive_units(
                            part,
                            [(DamageType::Electric, u16::from(damage))],
                            false,
                        );
                    } else {
                        self.receive_damage(part, u16::from(damage), crate::InjuryKind::Bash);
                    }
                }
            }
            Some(AnalyzerResult::Manhacks(count))
                if self.hp > 0 && self.map.catalog().spawn_enabled(SpawnKind::Monster, ROBOT) =>
            {
                let first = log.guards();
                for n in 0..count {
                    let Some(at) = self.near_free(self.player, 3) else {
                        break;
                    };
                    self.add_analyzer_guard(first + usize::from(n), seed, at)?;
                    log.attempts.last_mut().expect("failed access").deployed += 1;
                }
            }
            // BN's destroy_data failure only erases a loaded USB drive.
            // A military black box survives the failed attempt.
            _ => {}
        }
        self.community.as_mut().expect("enabled").state.analyzer = Some(log);
        Ok(())
    }

    fn add_analyzer_guard(&mut self, n: usize, seed: u64, at: Point) -> Result<()> {
        let data = self.map.catalog();
        let def = data
            .monster_definition(ROBOT)
            .context("missing lab guard")?;
        ensure!(
            n < ANALYZER_GUARD && data.spawn_enabled(SpawnKind::Monster, ROBOT),
            "invalid lab guard"
        );
        let slot = ANALYZER_GUARD + n;
        let mut actor = Monster::revived(slot, at, def);
        actor.hp = def.hp;
        actor.loot = data.monster_loot(ROBOT, seed ^ slot as u64)?;
        actor.held = data.held_loot(def, seed ^ slot as u64)?;
        let i = self.zombies.partition_point(|m| m.spawn_index < slot);
        ensure!(
            !self.zombies.get(i).is_some_and(|m| m.spawn_index == slot),
            "duplicate lab guard"
        );
        self.zombies.insert(i, actor);
        Ok(())
    }

    /// Recreate the original population before checking live actors and
    /// kills. Reject a forged encounter, a skipped login or altered rolls.
    pub(in crate::world) fn restore_analyzer(
        &self,
        saved: Option<&State>,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<usize> {
        let Some((state, log)) = saved.and_then(|s| Some((s, s.analyzer.as_ref()?))) else {
            return Ok(0);
        };
        let area = zones
            .get_mut(log.zone.as_str())
            .context("unknown analyzer zone")?;
        ensure!(
            self.mission_definition(JOB).and_then(|m| m.encounter()) == Some(Encounter::Analyzer)
                && area
                    .map
                    .assignment
                    .as_ref()
                    .is_some_and(|s| s.scanner.is_some() && s.id == JOB)
                && state.populated.contains(&log.zone)
                && !log.attempts.is_empty()
                && state
                    .npcs
                    .iter()
                    .any(|n| n.completed.contains(JOB)
                        || n.quests().any(|q| q.id == JOB
                            && q.accepted_at.is_some_and(|t| t <= log.attempts[0].at))),
            "invalid analyzer session"
        );
        let seed = area.map.section_seed.context("missing lab seed")?;
        let mut unlocked = 0;
        let mut earliest = self.civilian_arrival(&log.zone);
        let mut count = 0;
        for (i, a) in log.attempts.iter().enumerate() {
            ensure!(
                a.at >= earliest
                    && a.at < self.elapsed_moves
                    && unlocked < 2
                    && (i == 0 || log.attempts[i - 1].failure.is_some() || a.at == earliest)
                    && a.computer <= 10
                    && (1..=20).contains(&a.intelligence)
                    && a.failure == failure(seed, i, a.computer, a.intelligence),
                "invalid scanner attempt"
            );
            let max = match a.failure {
                Some(AnalyzerResult::Manhacks(n)) => n,
                _ => 0,
            };
            ensure!(a.deployed <= max, "invalid defender count");
            earliest = a.at;
            if a.failure.is_none() {
                unlocked += 1;
            } else if unlocked == 0 {
                earliest = earliest.saturating_add(LOCKOUT);
            } else {
                earliest = earliest.saturating_add(1);
            }
            for _ in 0..a.deployed {
                area.add_analyzer_guard(count, seed, area.player)?;
                count += 1;
            }
        }
        ensure!(
            unlocked != 1 || log.attempts.last().is_some_and(|a| a.failure.is_some()),
            "missing command attempt"
        );
        Ok(count)
    }
}
