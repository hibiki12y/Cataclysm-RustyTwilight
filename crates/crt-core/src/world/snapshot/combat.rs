//! Last-action records are observable after loading, even for a destroyed
//! item. Resolve their stable BN names separately from live equipment.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::super::{
    combat::CombatState, items::snapshot::resolve, ranged::RangedState, ArmorDamage, AttackReport,
    CombatReport, Combatant, World,
};
use crate::{
    gates::{self, COMBAT_LINE_OF_FIRE},
    random::Random,
    ZombieKind, MOVES_PER_TURN,
};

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
        world: &World<'_>,
        initial: &World<'_>,
        now: u64,
        last_id: u64,
    ) -> Result<CombatState> {
        let data = world.map.catalog();
        let profiles = world.weapon_attacks_enabled();
        ensure!(
            self.dodge_turn <= now / u64::from(MOVES_PER_TURN),
            "invalid dodge turn"
        );
        let report = if let Some(log) = &self.report {
            let mut armor_damage = Vec::new();
            for (id, item_id, damage, destroyed) in &log.armor {
                let item = resolve(data, item_id)?;
                let profile = world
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
            // A single paid action may wear a shield on several different hits.
            // Index the final event by physical copy, including a terminal break.
            let mut last_wear = BTreeMap::new();
            if world.equipment_blocks_enabled() {
                for wear in &armor_damage {
                    if let Some(prev) = last_wear.insert(wear.id, wear) {
                        ensure!(
                            !prev.destroyed && prev.item == wear.item && prev.damage <= wear.damage,
                            "inconsistent armor wear sequence"
                        );
                    }
                }
                for wear in last_wear.values() {
                    if let Some(it) = world.instance(wear.id) {
                        // Paid workshop repairs finish after hostile turns.
                        ensure!(
                            !wear.destroyed
                                && it.kind == wear.item
                                && (world.repair_outcomes()
                                    || world.armor_damage(wear.id) == Some(wear.damage)),
                            "armor wear does not match inventory"
                        );
                    }
                }
            }
            for attack in &log.attacks {
                if let Some(path) = &attack.trajectory {
                    validate_path(world, attack, path)?;
                }
                if let Some(id) = &attack.aimed_mount {
                    let target = data
                        .monster_definition(id)
                        .context("unknown mount target")?;
                    ensure!(
                        world.native_companions_enabled()
                            && (target.animal_mount() || target.flags.contains("RIDEABLE_MECH"))
                            && matches!(attack.attacker, Combatant::Monster(_))
                            && matches!(
                                attack.source,
                                crate::AttackSource::Melee | crate::AttackSource::Projectile
                            )
                            && attack.spell.is_none()
                            && match &attack.defender {
                                Combatant::Player =>
                                    !target.flags.contains("MECH_DEFENSIVE")
                                        && (attack.source == crate::AttackSource::Projectile
                                            || attack.result == crate::HitResult::Hit),
                                Combatant::Monster(actual) =>
                                    (actual == id
                                        || attack.trajectory.as_ref().is_some_and(|p| p
                                            .aim
                                            .is_some_and(|aim| aim != p.landing)
                                            && matches!(
                                                attack.result,
                                                crate::HitResult::Hit | crate::HitResult::Critical
                                            )))
                                        && attack.part.is_none()
                                        && attack.block.is_none(),
                                // A resident on the way to the rider.
                                Combatant::Resident(_) =>
                                    world.in_wave(COMBAT_LINE_OF_FIRE)
                                        && attack.source == crate::AttackSource::Projectile
                                        && matches!(
                                            attack.result,
                                            crate::HitResult::Hit | crate::HitResult::Critical
                                        )
                                        && attack.part.is_some()
                                        && attack.block.is_none()
                                        && attack.trajectory.as_ref().is_some_and(|p| p
                                            .aim
                                            .is_some_and(|aim| aim != p.landing)),
                                Combatant::Vehicle(_) => false,
                            },
                        "invalid mounted hit record"
                    );
                }
                if attack.attacker == Combatant::Player
                    && attack.source == crate::AttackSource::Projectile
                    && attack.spell.is_none()
                    && attack.result == crate::HitResult::Critical
                    && match &attack.defender {
                        Combatant::Monster(_) => true,
                        Combatant::Resident(_) => world.grades_shots(),
                        _ => false,
                    }
                {
                    // Below 0.2 of the size; the writer keeps it strictly below.
                    ensure!(
                        world.grades_shots()
                            && attack.part.is_some()
                                == matches!(attack.defender, Combatant::Resident(_))
                            && (1..=1000).contains(&attack.attack_roll)
                            && attack.dodge_roll >= 0
                            && 5 * i64::from(attack.dodge_roll) < i64::from(attack.attack_roll),
                        "invalid graded shot"
                    );
                }
                if let Some(id) = &attack.spell {
                    world.validate_spell_hit(attack, id)?;
                } else {
                    // Fragments and blast pressure have their own Blast source.
                    ensure!(
                        attack.source != crate::AttackSource::Projectile
                            || attack.attacker != Combatant::Player
                            || attack.defender != Combatant::Player,
                        "missing self-hit spell"
                    );
                }
                if let Some(block) = &attack.block {
                    world.validate_equipment_block(
                        attack,
                        block,
                        last_id,
                        last_wear.get(&block.id).copied(),
                        initial.conjuration_ended(
                            block.id,
                            &block.item,
                            now / u64::from(MOVES_PER_TURN),
                        ),
                    )?;
                }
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
                    match actor {
                        Combatant::Player => {}
                        Combatant::Monster(id) => ensure!(
                            data.monster_definition(id).is_some()
                                || ZombieKind::ALL.iter().any(|kind| kind.id() == id),
                            "unknown monster in combat record"
                        ),
                        Combatant::Resident(id) => ensure!(
                            world.in_wave(2) && world.npc(*id).is_some(),
                            "unknown resident in combat record"
                        ),
                        Combatant::Vehicle(id) => ensure!(
                            world.in_wave(2) && world.vehicle(*id).is_some(),
                            "unknown vehicle in combat record"
                        ),
                    }
                }
                ensure!(
                    !attack.unseen_attacker
                        || world.in_wave(2) && attack.attacker != Combatant::Player,
                    "invalid unseen attacker"
                );
                if let Some(strike) = &attack.mutation {
                    validate_natural(world, attack, strike)?;
                }
                ensure!(
                    possible_pair(world, attack),
                    "invalid attack by or on a resident or vehicle"
                );
            }
            let burning = world.in_wave(crate::world::gates::COMBAT_BURNING_AMMO);
            ensure!(
                log.attacks
                    .iter()
                    .flat_map(|a| &a.damage)
                    .all(|d| d.consistent() && (burning || d.flared == crate::world::Flared::None)),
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
            times: Default::default(),
            report,
        })
    }
}

/// One natural attack of the last action. The survivor need not have the
/// mutation any more: the same action can end with a changed body.
fn validate_natural(
    world: &World<'_>,
    attack: &AttackReport,
    strike: &crate::MutationStrike,
) -> Result<()> {
    use crate::HitResult;
    let rolled = AttackReport::new(
        attack.attacker.clone(),
        attack.defender.clone(),
        attack.attack_roll,
        attack.dodge_roll,
    );
    let kinds: std::collections::BTreeSet<_> = attack.damage.iter().map(|d| d.kind).collect();
    ensure!(
        world.natural_body()
            && match attack.defender {
                // People always hit and roll nothing before residents defend.
                Combatant::Resident(_) if !world.residents_defend() => {
                    attack.attack_roll == 0 && attack.dodge_roll == 0
                }
                Combatant::Resident(_) => {
                    attack.dodge_roll >= 0
                        && attack.part.is_some() == (attack.result == HitResult::Hit)
                }
                _ => true,
            }
            && attack.result == rolled.result
            && (attack.result == HitResult::Hit || attack.damage.is_empty())
            && kinds.len() == attack.damage.len()
            && world
                .map
                .catalog()
                .mutation(&strike.id)
                .is_some_and(|m| usize::from(strike.attack) < m.traits.attacks.len()),
        "invalid mutation strike"
    );
    Ok(())
}

/// Whether a rule makes such an attack by or on a resident or a vehicle. A
/// new kind of attack on them adds its form here. `validate_path` checks the
/// details of a shot.
fn possible_pair(world: &World<'_>, attack: &AttackReport) -> bool {
    use crate::{AttackSource, HitResult};
    use Combatant::{Monster, Player, Resident, Vehicle};
    if attack.retaliation && attack.attacker == Player && matches!(attack.defender, Resident(_)) {
        return world.has_bionic("bio_shock")
            && attack.part == Some(crate::BodyPart::Torso)
            && attack.damage.len() == 1
            && attack.damage[0].kind == crate::DamageType::Electric
            && attack.damage[0].flared == crate::world::Flared::None
            && (5..=10).contains(&attack.damage[0].raw)
            && attack.result == HitResult::Hit
            && attack.source == AttackSource::Melee
            && attack.attack_roll == 0
            && attack.dodge_roll == 0
            && attack.trajectory.is_none()
            && attack.aimed_mount.is_none()
            && attack.mutation.is_none()
            && attack.spell.is_none()
            && attack.block.is_none()
            && attack.technique.is_none()
            && attack.weapon_attack.is_none()
            && attack.effects.is_empty();
    }
    let unadorned = attack.spell.is_none()
        && attack.block.is_none()
        && attack.technique.is_none()
        && attack.weapon_attack.is_none()
        && !attack.retaliation;
    let plain = unadorned && attack.aimed_mount.is_none();
    if attack.mutation.is_some() {
        let part = match &attack.defender {
            Resident(_) if world.residents_defend() => {
                attack.part.is_some() == (attack.result == HitResult::Hit)
            }
            _ => attack.part.is_none(),
        };
        return matches!(
            (&attack.attacker, &attack.defender),
            (Player, Monster(_) | Resident(_))
        ) && plain
            && attack.source == AttackSource::Melee
            && attack.trajectory.is_none()
            && part;
    }
    let struck = matches!(attack.result, HitResult::Hit | HitResult::Critical);
    // Shots meet residents on their way.
    let lined = world.in_wave(COMBAT_LINE_OF_FIRE);
    // A shot or throw of the survivor keeps no path.
    let survivor = lined
        && plain
        && attack.source == AttackSource::Projectile
        && attack.trajectory.is_none()
        && attack.part.is_some() == struck
        && (struck || attack.damage.is_empty())
        // A person has size 0.5: below 500 is a hit, from 500 on a dodge.
        && attack.attack_roll == 500
        && match attack.result {
            HitResult::Hit | HitResult::Critical => (0..500).contains(&attack.dodge_roll),
            HitResult::Dodge => attack.dodge_roll >= 500,
            HitResult::Miss => attack.dodge_roll >= 0,
        };
    let shot = plain && attack.source == AttackSource::Projectile && attack.trajectory.is_some();
    // The simple rules between people always hit, see AttackReport::landed.
    let blow = plain
        && attack.source == AttackSource::Melee
        && attack.trajectory.is_none()
        && attack.result == HitResult::Hit;
    // Where residents defend, a melee attack on them rolls like any other.
    let defends = world.residents_defend();
    let melee = defends
        && plain
        && attack.source == AttackSource::Melee
        && attack.trajectory.is_none()
        && attack.dodge_roll >= 0
        && attack.part.is_some() == struck
        && (struck || attack.damage.is_empty())
        && struck == (attack.attack_roll >= attack.dodge_roll)
        && match attack.result {
            HitResult::Hit => true,
            HitResult::Critical => attack.attacker == Player,
            HitResult::Dodge => attack.attack_roll >= 0,
            HitResult::Miss => attack.attack_roll < 0,
        };
    // A blast reaches residents from the rule that names it.
    let blast = plain
        && attack.source == AttackSource::Blast
        && attack.trajectory.is_none()
        && attack.result == HitResult::Hit
        && attack.part.is_none()
        && world.blast_damage_enabled();
    // Residents roll their blows from the rules of their combat on.
    let rolled = world.in_wave(crate::gates::NPC_COMBAT_THREAT)
        && attack.spell.is_none()
        && attack.technique.is_none()
        && attack.weapon_attack.is_none()
        && !attack.retaliation
        && attack.aimed_mount.is_none()
        && attack.source == AttackSource::Melee
        && attack.trajectory.is_none()
        && attack.damage.is_empty() == matches!(attack.result, HitResult::Miss | HitResult::Dodge)
        && match attack.result {
            HitResult::Miss => attack.attack_roll < attack.dodge_roll.min(0),
            HitResult::Dodge => (0..attack.dodge_roll).contains(&attack.attack_roll),
            HitResult::Hit | HitResult::Critical => attack.attack_roll >= attack.dodge_roll,
        };
    // `World::hurl` leaves a melee record with a path for a resident that a
    // tendril, a brute or any blast throws.
    let thrown = world.in_wave(gates::COMBAT_UNCANNY_ATTACKS)
        && plain
        && attack.source == AttackSource::Melee
        && attack
            .trajectory
            .as_ref()
            .is_some_and(|t| t.gun.is_none() && t.aim.is_none())
        && attack.part.is_none()
        && attack.result == HitResult::Hit;
    let shooting = world.in_wave(crate::gates::NPC_COMBAT_SHOOTING);
    match (&attack.attacker, &attack.defender) {
        (Player | Monster(_), Player | Monster(_)) => true,
        (Resident(_), Player) if shooting && shot => attack.part.is_some() == struck,
        (Resident(_), Monster(_)) if shooting && shot => {
            attack.part.is_none() && attack.block.is_none() && !attack.unseen_attacker
        }
        (Resident(a), Resident(b)) if shooting && shot => {
            a != b
                && attack.part.is_some() == struck
                && attack
                    .trajectory
                    .as_ref()
                    .is_some_and(|t| t.aim.is_some_and(|aim| aim != t.landing))
        }
        (Resident(_), Player) if rolled => attack.part.is_some() == struck,
        (Resident(_), Monster(_)) if rolled => {
            attack.part.is_none() && attack.block.is_none() && !attack.unseen_attacker
        }
        (Player | Monster(_), Resident(_)) if blast => true,
        (Resident(_), Player) => blow && attack.part.is_some(),
        // Only a fight that the survivor saw is on record.
        (Resident(_), Monster(_)) => blow && attack.part.is_none() && !attack.unseen_attacker,
        (Player, Resident(_)) => {
            melee || thrown || !defends && blow && attack.part.is_none() || survivor
        }
        (Monster(_), Resident(_)) => {
            melee
                || shot
                || thrown
                || !defends && blow && attack.part.is_none()
                // A shot at a rider, see the check of the mount.
                || lined
                    && unadorned
                    && attack.source == AttackSource::Projectile
                    && attack.trajectory.is_some()
        }
        (Monster(_), Vehicle(_)) => {
            attack.part.is_none() && (shot || blow && world.in_wave(gates::COMBAT_MONSTER_VEHICLES))
        }
        (Resident(_), Resident(_) | Vehicle(_)) | (Player, Vehicle(_)) | (Vehicle(_), _) => false,
    }
}

/// A blocked shot or collision includes the obstacle as its final
/// attempted square. The defender cannot land behind it or jump a tile.
fn validate_path(
    world: &World<'_>,
    attack: &AttackReport,
    trail: &crate::AttackPath,
) -> Result<()> {
    use crate::{AttackSource, HitResult};
    if attack.attacker == Combatant::Player {
        return world.validate_thrown_body(attack, trail);
    }
    if matches!(attack.attacker, Combatant::Resident(_)) {
        ensure!(
            world.in_wave(crate::gates::NPC_COMBAT_SHOOTING)
                && attack.source == AttackSource::Projectile
                && attack.spell.is_none()
                && !attack.retaliation
                && attack.weapon_attack.is_none()
                && attack.technique.is_none()
                && world.map.at(trail.origin).is_some(),
            "invalid resident shot trajectory"
        );
        let gun = trail
            .gun
            .as_ref()
            .context("missing resident gunshot record")?;
        let aim = trail.aim.context("missing resident shot aim")?;
        let data = world.map.catalog();
        let weapon = resolve(data, &gun.weapon)?;
        let ammo = resolve(data, &gun.ammo)?;
        ensure!(
            data.gun_stats(weapon).is_some()
                && data.loaded_ammo(ammo).is_some()
                && !gun.attack.is_empty()
                && gun.attack.len() <= 64,
            "invalid resident firearm projectile"
        );
        let mut previous = trail.origin;
        let mut before = previous;
        for &p in &trail.path {
            ensure!(
                world.map.at(p).is_some()
                    && previous.x.abs_diff(p.x).max(previous.y.abs_diff(p.y)) == 1,
                "invalid attack path step"
            );
            before = previous;
            previous = p;
        }
        ensure!(
            trail.landing == previous || trail.landing == before,
            "invalid landing position"
        );
        let origin = trail.origin;
        let range = 60_u16;
        let edge = origin.x == 0
            || origin.y == 0
            || origin.x + 1 == world.map.width()
            || origin.y + 1 == world.map.height();
        ensure!(
            world.map.at(aim).is_some()
                && aim != origin
                && world.distance_to(origin, aim) <= range
                && (1..=1000).contains(&attack.attack_roll)
                && attack.dodge_roll >= 0
                && (!trail.path.is_empty() || edge && attack.result == HitResult::Miss)
                && trail.path.iter().enumerate().all(|(i, &p)| usize::from(
                    origin.x.abs_diff(p.x).max(origin.y.abs_diff(p.y))
                ) == i + 1
                    && world.distance_to(origin, p) <= range)
                && match attack.result {
                    HitResult::Hit | HitResult::Critical => previous == trail.landing,
                    HitResult::Miss => attack.damage.is_empty(),
                    HitResult::Dodge => attack.damage.is_empty() && trail.path.contains(&aim),
                },
            "invalid projectile path"
        );
        return Ok(());
    }
    let Combatant::Monster(id) = &attack.attacker else {
        anyhow::bail!("missing trajectory source")
    };
    let def = world
        .map
        .catalog()
        .monster_definition(id)
        .context("unknown trajectory source")?;
    // A brute's blow, a tendril or the blast of a monster throws a body with
    // `World::hurl`, like the survivor does. The blow of a mech rolls to hit
    // and knocks a monster straight back, which has its own check below.
    let hydraulic = def.rideable_mech()
        && matches!(attack.defender, Combatant::Monster(_))
        && (attack.attack_roll, attack.dodge_roll) != (0, 0);
    if world.in_wave(gates::COMBAT_UNCANNY_ATTACKS)
        && !hydraulic
        && trail.gun.is_none()
        && trail.aim.is_none()
    {
        return world.validate_thrown_body(attack, trail);
    }
    ensure!(
        (if trail.gun.is_some() {
            world.monster_guns_enabled() && trail.aim.is_some()
        } else {
            world.native_companion_actions_enabled()
                || world.traces_on_foot()
                    && [crate::SpecialAttack::Acid, crate::SpecialAttack::Boomer]
                        .into_iter()
                        .any(|kind| def.tactics.timing(kind, true, true).is_some())
        }) && attack.spell.is_none()
            && !attack.retaliation
            && attack.weapon_attack.is_none()
            && attack.technique.is_none()
            && world.map.at(trail.origin).is_some(),
        "invalid attack trajectory"
    );
    let mut previous = trail.origin;
    let mut before = previous;
    for &p in &trail.path {
        ensure!(
            world.map.at(p).is_some()
                && previous.x.abs_diff(p.x).max(previous.y.abs_diff(p.y)) == 1,
            "invalid attack path step"
        );
        before = previous;
        previous = p;
    }
    ensure!(
        trail.landing == previous || trail.landing == before,
        "invalid landing position"
    );
    if let Some(aim) = trail.aim {
        use crate::SpecialAttack::{Acid, AcidAccurate, Boomer, SpitSap};
        let origin = trail.origin;
        let range = if let Some(shot) = &trail.gun {
            let catalog = world.map.catalog();
            let guns = if world.in_wave(crate::world::gates::COMBAT_GUN_PAYLOADS) {
                catalog.monster_gun_payloads()?
            } else {
                catalog.monster_guns()?
            };
            let gun = guns
                .for_kind(id)
                .iter()
                .find(|gun| gun.id == shot.attack && gun.weapon == shot.weapon)
                .context("unknown projectile weapon")?;
            let round = gun
                .rounds
                .iter()
                .find(|r| r.id == shot.ammo)
                .context("unknown projectile ammunition")?;
            let hit = matches!(attack.result, HitResult::Hit | HitResult::Critical);
            let target_ok = match &attack.defender {
                Combatant::Player => attack.part.is_some() == hit,
                Combatant::Monster(_) | Combatant::Vehicle(_) => {
                    attack.part.is_none() && attack.block.is_none()
                }
                Combatant::Resident(_) => attack.part.is_some() == hit && attack.block.is_none(),
            };
            // From the cover rules on a shot at a vehicle is one blow at one
            // part of the mount, stab or heat.
            let at_part = world.in_wave(crate::world::gates::COMBAT_COVER_DAMAGE)
                && matches!(attack.defender, Combatant::Vehicle(_))
                && matches!(attack.damage.as_slice(), [row]
                    if matches!(row.kind, crate::DamageType::Stab | crate::DamageType::Heat));
            if at_part {
                // What arrives is at most the whole round, cut to a whole
                // number, and it is heat only from a burning round.
                let energy = crate::catalog::Energy::of_shot(&round.shot);
                let kind = if energy.tags.incendiary || energy.heat() {
                    crate::DamageType::Heat
                } else {
                    crate::DamageType::Stab
                };
                ensure!(
                    matches!(attack.damage.as_slice(), [row]
                        if hit && row.kind == kind
                            && row.raw <= energy.total() as u16
                            && u32::from(row.dealt) + u32::from(row.blocked)
                                == u32::from(row.raw)),
                    "invalid firearm projectile at a vehicle"
                );
            }
            ensure!(
                gun.shots_at(world.distance_to(origin, aim)).is_some()
                    && target_ok
                    && (!hit || at_part || attack.damage.len() == round.shot.damage.len())
                    && (attack.result != HitResult::Critical || !gun.no_crits)
                    && (at_part
                        || attack
                            .damage
                            .iter()
                            .zip(&round.shot.damage)
                            .all(|(row, u)| {
                                // severity() peaks at 1.5, and noncritical weapons cap at 1.1.
                                let cap = if gun.no_crits { 1.1 } else { 1.5 };
                                row.kind == u.kind
                                    && row.raw
                                        <= (f64::from(u.amount)
                                            * cap
                                            * world.bone_bound(attack, u.kind))
                                        .round() as u16
                            })),
                "invalid firearm projectile"
            );
            round.shot.range
        } else {
            // A glob that strikes a resident wounds a part with its one
            // unit of acid. Bile never strikes a bystander.
            if matches!(attack.defender, Combatant::Resident(_)) {
                let hit = matches!(attack.result, HitResult::Hit | HitResult::Critical);
                ensure!(
                    attack.part.is_some() == hit
                        && (!hit
                            || matches!(attack.damage[..], [ref row]
                                if row.kind == crate::DamageType::Acid)),
                    "invalid special projectile at a resident"
                );
            }
            [(SpitSap, 12), (Acid, 10), (AcidAccurate, 10), (Boomer, 3)]
                .into_iter()
                .find_map(|(kind, range)| def.tactics.timing(kind, true, true).map(|_| range))
                .context("attacker has no projectile")?
        };
        let edge = origin.x == 0
            || origin.y == 0
            || origin.x + 1 == world.map.width()
            || origin.y + 1 == world.map.height();
        ensure!(
            attack.source == AttackSource::Projectile
                && world.map.at(aim).is_some()
                && aim != origin
                && world.distance_to(origin, aim) <= range
                && (1..=1000).contains(&attack.attack_roll)
                && attack.dodge_roll >= 0
                && (!trail.path.is_empty() || edge && attack.result == HitResult::Miss)
                && trail.path.iter().enumerate().all(|(i, &p)| usize::from(
                    origin.x.abs_diff(p.x).max(origin.y.abs_diff(p.y))
                ) == i + 1
                    && world.distance_to(origin, p) <= range)
                && match attack.result {
                    HitResult::Hit | HitResult::Critical =>
                        (attack.result != HitResult::Critical || trail.gun.is_some())
                            && previous == trail.landing
                            && (attack.defender != Combatant::Player || trail.landing == aim),
                    HitResult::Miss => attack.damage.is_empty(),
                    HitResult::Dodge => attack.damage.is_empty() && trail.path.contains(&aim),
                },
            "invalid projectile path"
        );
    } else {
        let range = usize::from(def.melee_dice) * usize::from(def.melee_dice_sides) * 3 / 10;
        let hydraulic_ok = def.rideable_mech()
            && def
                .tactics
                .timing(crate::SpecialAttack::Smash, true, true)
                .is_some()
            && matches!(attack.defender, Combatant::Monster(_))
            && trail.path.len() <= range
            && crate::Direction::ALL.into_iter().any(|dir| {
                std::iter::once(&trail.origin)
                    .chain(&trail.path)
                    .zip(&trail.path)
                    .all(|(&p, &q)| p.neighbor(dir) == Some(q))
            });
        ensure!(
            attack.source == AttackSource::Melee
                && attack.result == HitResult::Hit
                && attack.aimed_mount.is_none()
                && hydraulic_ok,
            "invalid hydraulic path"
        );
    }
    Ok(())
}

pub(super) fn validate_ranged(
    w: &World<'_>,
    initial: &World<'_>,
    state: &RangedState,
    last_id: u64,
) -> Result<()> {
    let data = w.map.catalog();
    ensure!((0.0..=3000.0).contains(&state.recoil), "invalid recoil");
    if let Some(target) = state.aim {
        ensure!(
            target != w.player && w.map.at(target).is_some() && w.wielded_ranged().is_some(),
            "invalid aim target"
        );
    }
    if let Some(toll) = &state.toll {
        ensure!(
            w.blast_damage_enabled() && toll.destroyed > 0 && resolve(data, &toll.first).is_ok(),
            "invalid blast toll"
        );
    }
    let mut previous = 0;
    for bomb in &state.explosives {
        let item = resolve(data, &bomb.item_id)?;
        if w.valid_lit_explosive(initial, item, bomb, previous) {
            previous = bomb.detonate_at;
            continue;
        }
        let stats = w
            .explosion_stats(item)
            .context("unknown active explosive")?;
        let latest = w
            .elapsed_moves
            .saturating_add(u64::from(stats.fuse) * u64::from(MOVES_PER_TURN));
        ensure!(
            stats == bomb.stats
                && bomb.item.is_none()
                && stats.fuse > 0
                && w.map.at(bomb.position).is_some()
                && bomb.detonate_at >= previous
                && (bomb.detonate_at > w.elapsed_moves || w.hp == 0)
                && bomb.detonate_at <= latest,
            "invalid explosive or fuse deadline"
        );
        previous = bomb.detonate_at;
    }
    if let Some(event) = state.gun_event {
        use crate::GunFailure::*;
        let current = w
            .gun_condition(event.weapon)
            .context("missing gun condition")?;
        let gun = w
            .fitted_gun_stats(event.weapon)
            .context("missing weapon for failure")?;
        let rules = gun.reliability;
        let failure_ok = match event.failure {
            Some(SpentChamber) => current.spent && event.fired > 0,
            Some(Fouled) => !rules.never_jams && current.dirt > 0,
            Some(Underwater) => !rules.waterproof,
            Some(Mechanical) => !rules.never_jams,
            Some(Recycled) => {
                rules.effects.recycled
                    || w.wielded_ranged()
                        .and_then(|g| g.ammo)
                        .and_then(|a| data.ammo_stats(a))
                        .is_some_and(|a| a.effects.recycled)
            }
            None => {
                event.fired > 0 && (event.cycled || event.damage > 0 || event.attachment.is_some())
            }
        };
        let report_ok = match &state.report {
            None => event.fired == 0,
            Some(report) if report.path.is_empty() && report.explosion_radius > 0 => true,
            Some(report)
                if report.path.is_empty()
                    && report.explosion_radius == 0
                    && report.pellets > 0
                    && resolve(data, &report.projectile)
                        .is_ok_and(|item| data.thrown_tool(item).is_some()) =>
            {
                true
            }
            Some(report) => {
                report.thrown.is_none()
                    && report.burst.as_ref().map_or(
                        event.fired == 1 && event.failure.is_none(),
                        |b| {
                            b.fired == event.fired
                                && (event.failure.is_none() || b.fired < b.requested)
                        },
                    )
            }
        };
        ensure!(
            w.weapon_instance() == Some(event.weapon)
                && event.attachment.map_or(true, |p| event.fired > 0
                    && w.valid_mod_damage(event.weapon, p))
                && failure_ok
                && report_ok
                && (!event.cycled || rules.chamber_spent || w.gun_upkeep())
                && u16::from(event.damage) <= event.fired.saturating_mul(2)
                && u32::from(event.damage)
                    <= w.weapon_condition(event.weapon).map_or(0, |d| d.damage)
                        + u32::from(event.accuracy_lost)
                && (!event.accuracy_lost
                    || w.gun_upkeep() && event.damage > 0 && !w.garment_reinforced(event.weapon)),
            "invalid firearm event"
        );
    }
    if let Some(report) = &state.report {
        let ammo = resolve(data, &report.projectile)?;
        ensure!(
            report.turrets.is_empty()
                || w.turrets_enabled()
                    && report.burst.is_none()
                    && report.thrown.is_none()
                    && report.turrets.iter().all(|t| t.fired <= t.requested
                        && t.hits <= t.fired
                        && w.vehicle(t.vehicle).is_some_and(|v| t.part < v.parts.len())),
            "invalid turret report"
        );
        if let Some(burst) = &report.burst {
            let gun = w.firing_gun(burst.weapon).context("missing burst weapon")?;
            let load = w.wielded_ranged().context("invalid burst load")?;
            let shot = if burst.weapon == 0 && w.mech_weapon().is_some() {
                ensure!(
                    load.weapon == ammo && w.mech_weapon() == Some(report.projectile.as_str()),
                    "invalid laser projectile"
                );
                gun.powered_shot()
            } else if w.fires_power(burst.weapon, &gun) {
                ensure!(load.weapon == ammo, "invalid laser projectile");
                gun.powered_shot()
            } else {
                data.configured_shot(&gun, ammo, 8)
                    .context("invalid burst ammo")?
            };
            // A dry magazine, lethal blast or firing fault can end a burst.
            // The mode can change for free after firing, so check the mode
            // stored in this report independently of the current selection.
            // A UPS can end a burst before the rounds do.
            let dry = w.ups_drain(burst.weapon) > 0 && w.gun_power_short();
            let spent = if gun.reload_and_shoot {
                burst.fired == 1
            } else if w.fires_power(burst.weapon, &gun) {
                burst.fired == burst.requested || dry || w.hp == 0
            } else {
                load.ammo.map_or(true, |round| round == ammo)
                    && burst.fired <= load.capacity.saturating_sub(load.rounds) / gun.ammo_to_fire
                    && (burst.fired == burst.requested
                        || load.rounds < gun.ammo_to_fire
                        || dry
                        || state.gun_event.is_some_and(|event| event.failure.is_some())
                        || w.hp == 0)
            };
            ensure!(
                w.burst_fire_enabled()
                    && w.firing_weapon_id() == Some(burst.weapon)
                    && report.thrown.is_none()
                    && report.pellets == shot.pellets
                    && burst.penalty <= shot.recoil.saturating_mul(3)
                    && spent
                    && burst.requested > 1
                    && gun.modes.get(&burst.mode) == Some(&burst.requested)
                    && burst.fired > 0
                    && burst.fired <= burst.requested
                    && burst.hits <= burst.fired,
                "invalid burst report"
            );
        }
        if report.grazed {
            // Every hit of the player's shot must be a graze: at least 0.8.
            let hits: Vec<_> = w
                .combat_report()
                .into_iter()
                .flat_map(|log| &log.attacks)
                .filter(|a| {
                    a.attacker == Combatant::Player
                        && a.source == crate::AttackSource::Projectile
                        && a.spell.is_none()
                        && matches!(a.result, crate::HitResult::Hit | crate::HitResult::Critical)
                })
                .collect();
            ensure!(
                w.grades_shots()
                    && !hits.is_empty()
                    && hits.iter().all(|a| {
                        a.result == crate::HitResult::Hit
                            && 10 * i64::from(a.dodge_roll) >= 8 * i64::from(a.attack_roll)
                    }),
                "invalid grazing shot"
            );
        }
        ensure!(
            w.map.at(report.target).is_some()
                && w.map.at(report.impact).is_some()
                && report.path.iter().all(|&p| w.map.at(p).is_some())
                && report.thrown.map_or(true, |id| id > 0 && id <= last_id),
            "invalid projectile report"
        );
        if let Some(hit) = &report.cover {
            use crate::CoverKind;
            ensure!(
                w.in_wave(crate::world::gates::COMBAT_COVER_DAMAGE)
                    && report.path.contains(&hit.at)
                    && match hit.kind {
                        CoverKind::Terrain => data.terrain(&hit.id).is_some(),
                        CoverKind::Furniture => data.furniture(&hit.id).is_some(),
                        CoverKind::Vehicle => w.vehicle_part_item(&hit.id).is_some(),
                    },
                "invalid cover report"
            );
        }
    }
    Ok(())
}
