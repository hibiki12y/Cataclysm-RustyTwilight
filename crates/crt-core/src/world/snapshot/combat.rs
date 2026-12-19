//! Last-action records are observable after loading, even for a destroyed
//! item. Resolve their stable BN names separately from live equipment.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::super::{
    combat::CombatState, items::snapshot::resolve, ranged::RangedState, ArmorDamage, AttackReport,
    CombatReport, Combatant, World,
};
use crate::{random::Random, Catalog, ZombieKind, MOVES_PER_TURN};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    attacks: Vec<AttackReport>,
    armor: Vec<(u64, String, u32, bool)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Combat {
    rolls: Random,
    armor: Random,
    dodge_turn: u64,
    dodges: u32,
    report: Option<Report>,
}

impl Combat {
    pub(super) fn save(state: &CombatState) -> Self {
        Self {
            rolls: state.rolls,
            armor: state.armor,
            dodge_turn: state.dodge_turn,
            dodges: state.dodges,
            report: state.report.as_ref().map(|r| Report {
                attacks: r.attacks.clone(),
                armor: r
                    .armor_damage
                    .iter()
                    .map(|a| (a.id, a.item_id.clone(), a.damage, a.destroyed))
                    .collect(),
            }),
        }
    }

    pub(super) fn restore(
        &self,
        data: &Catalog,
        now: u64,
        last_id: u64,
        profiles: bool,
    ) -> Result<CombatState> {
        ensure!(
            self.dodge_turn <= now / u64::from(MOVES_PER_TURN),
            "invalid dodge turn"
        );
        let report = if let Some(log) = &self.report {
            for attack in &log.attacks {
                if let Some(used) = &attack.weapon_attack {
                    let item = resolve(data, &used.weapon)?;
                    let stats = data
                        .profiled_weapon_stats(item)
                        .context("missing melee weapon")?;
                    ensure!(
                        profiles
                            && attack.attacker == Combatant::Player
                            && matches!(attack.defender, Combatant::Monster(_))
                            && attack.source == crate::AttackSource::Melee
                            && !attack.retaliation
                            && (1..=u16::from(stats.reach)).contains(&used.range)
                            && data
                                .definition_for_item(item)
                                .and_then(|d| d.melee_attacks.get(&used.id))
                                .is_some_and(|a| a.in_range(used.range)),
                        "invalid reported weapon attack"
                    );
                }
                for actor in [&attack.attacker, &attack.defender] {
                    if let Combatant::Monster(id) = actor {
                        ensure!(
                            data.monster_definition(id).is_some()
                                || ZombieKind::ALL.iter().any(|kind| kind.id() == id),
                            "unknown monster in combat record"
                        );
                    }
                }
            }
            let mut armor_damage = Vec::new();
            for (id, item_id, damage, destroyed) in &log.armor {
                let item = resolve(data, item_id)?;
                let profile = data
                    .armor_profile(item)
                    .context("missing damaged armor definition")?;
                ensure!(
                    *id > 0 && *id <= last_id && *destroyed == (*damage > profile.max_damage),
                    "invalid armor damage record"
                );
                armor_damage.push(ArmorDamage {
                    id: *id,
                    item,
                    item_id: item_id.clone(),
                    damage: *damage,
                    destroyed: *destroyed,
                });
            }
            ensure!(
                log.attacks
                    .iter()
                    .flat_map(|a| &a.damage)
                    .all(|d| u32::from(d.dealt) + u32::from(d.blocked) <= u32::from(d.raw)),
                "invalid damage record"
            );
            Some(CombatReport {
                attacks: log.attacks.clone(),
                armor_damage,
            })
        } else {
            None
        };
        Ok(CombatState {
            rolls: self.rolls,
            armor: self.armor,
            dodge_turn: self.dodge_turn,
            dodges: self.dodges,
            report,
        })
    }
}

pub(super) fn validate_ranged(w: &World<'_>, state: &RangedState, last_id: u64) -> Result<()> {
    let data = w.map.catalog();
    ensure!((0.0..=3000.0).contains(&state.recoil), "invalid recoil");
    if let Some(target) = state.aim {
        ensure!(
            target != w.player && w.map.at(target).is_some() && w.wielded_ranged().is_some(),
            "invalid aim target"
        );
    }
    let mut previous = 0;
    for bomb in &state.explosives {
        let item = resolve(data, &bomb.item_id)?;
        let stats = w
            .explosion_stats(item)
            .context("unknown active explosive")?;
        let latest = w
            .elapsed_moves
            .saturating_add(u64::from(stats.fuse) * u64::from(MOVES_PER_TURN));
        ensure!(
            stats == bomb.stats
                && stats.fuse > 0
                && w.map.at(bomb.position).is_some()
                && bomb.detonate_at >= previous
                && (bomb.detonate_at > w.elapsed_moves || w.hp == 0)
                && bomb.detonate_at <= latest,
            "invalid explosive or fuse deadline"
        );
        previous = bomb.detonate_at;
    }
    if let Some(report) = &state.report {
        resolve(data, &report.projectile)?;
        ensure!(
            w.map.at(report.target).is_some()
                && w.map.at(report.impact).is_some()
                && report.path.iter().all(|&p| w.map.at(p).is_some())
                && report.thrown.map_or(true, |id| id > 0 && id <= last_id),
            "invalid projectile report"
        );
    }
    Ok(())
}
