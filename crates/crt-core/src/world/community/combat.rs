//! How a resident judges danger, runs away or fights, and which weapon they
//! hold (npc::assess_danger, npc::move, npc::method_of_attack).

mod shooting;
mod threat;
mod weapons;

use super::super::{combat::Weapon, gates, AttackReport, Combatant, DamageReport, HitResult};
use super::features::{Actor, Case, Feature, Turn};
use super::{AllyRule, Duty, Engagement, World};
use crate::{
    catalog::{MonsterCombat, WeaponStats},
    random::Random,
    world::combat::{critical_chance, hit_roll, Target},
    BodyPart, DamageType, DamageUnit, FieldKind, Item, MonsterAttitude, Point, Side, SpecialAttack,
    Survivor, MOVES_PER_TURN,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const BRAVERY_SALT: u64 = 0x6e70_635f_6272_6176;
const TURN: u64 = MOVES_PER_TURN as u64;
/// BN's `npc_run_away` lasts 5 to 10 turns, `npc_fire_bad` 5.
const LONGEST_RUN: u64 = 10;
const SHY_TURNS: u64 = 5;
const LOWEST_DANGER: i32 = -15_000;
const HIGHEST_THREAT: i32 = 1_000_000_000;
const MAX_DEBT: u32 = 100_000;
/// default_daylight_level: monsters farther away are not judged.
const AWARENESS: u16 = 100;
/// The neighbours of a square, the target first, then by turns one further
/// clockwise and counter-clockwise (map::get_dir_circle).
const CIRCLE: [usize; 8] = [0, 1, 7, 2, 6, 3, 5, 4];

/// What a resident remembers of a fight. Every field is left out of the save
/// while it has its default.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Combat {
    /// BN danger_assessment in thousandths. Stored rounded also in play, so a
    /// loaded game goes on as an uninterrupted one.
    #[serde(skip_serializing_if = "super::is_zero")]
    danger: i32,
    /// The threat map in thousandths.
    #[serde(skip_serializing_if = "super::is_zero")]
    threat: [i32; 8],
    /// On the world clock: the resident runs before this moment.
    #[serde(skip_serializing_if = "Option::is_none")]
    run_until: Option<u64>,
    /// Shying from a fire before this moment.
    #[serde(skip_serializing_if = "Option::is_none")]
    shy_until: Option<u64>,
    /// Moves spent beyond those at hand.
    #[serde(skip_serializing_if = "super::is_zero")]
    debt: u32,
    /// The distance to the foe at the last choice of a weapon.
    #[serde(skip_serializing_if = "Option::is_none")]
    weighed: Option<u16>,
    /// Set by the first change of weapon.
    #[serde(skip_serializing_if = "Option::is_none")]
    grip: Option<Grip>,
    /// Aiming and magazine/ammo delta for `npc-combat-shooting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gunner: Option<shooting::Gunner>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Grip {
    Fists,
    Item(u64),
}

impl Grip {
    fn held(self) -> Option<u64> {
        match self {
            Self::Fists => None,
            Self::Item(id) => Some(id),
        }
    }
}

/// What a resident is busy with, for the client.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResidentMood {
    /// Running away for so many more seconds.
    Fleeing(u64),
    AvoidingFire,
    Fighting,
}

pub(super) const COMBAT: Feature = Feature {
    name: "combat",
    wave: gates::NPC_COMBAT_THREAT,
    check: Some(check),
    gear: |npc, gear| {
        if let Some(combat) = npc.features.combat.as_ref() {
            if let Some(gunner) = combat.gunner.as_ref() {
                shooting::restock(gear, gunner);
            }
            if let Some(grip) = combat.grip {
                weapons::regrip(gear, grip.held());
            }
        }
    },
    busy: |w, npc| w.resident_on_alert(npc),
    act: |w, actor| w.combat_turn(actor),
    ..Feature::NONE
};

fn check(case: &Case<'_, '_>) -> Result<()> {
    let Some(state) = &case.npc.features.combat else {
        return Ok(());
    };
    let now = case.world.elapsed_moves;
    let within =
        |until: Option<u64>, turns| until.map_or(true, |at| at <= now.saturating_add(turns * TURN));
    let held = case.npc.gear.as_ref().and_then(|g| g.weapon);
    ensure!(
        case.npc.alive()
            && *state != Combat::default()
            && within(state.run_until, LONGEST_RUN)
            && within(state.shy_until, SHY_TURNS)
            && (LOWEST_DANGER..=HIGHEST_THREAT).contains(&state.danger)
            && state
                .threat
                .iter()
                .all(|v| (0..=HIGHEST_THREAT).contains(v))
            && state.debt <= MAX_DEBT
            && state.grip.map_or(true, |grip| grip.held() == held),
        "invalid resident combat"
    );
    if let Some(gunner) = &state.gunner {
        shooting::check_gunner(case, gunner)?;
    }
    Ok(())
}

fn thousandths(value: f32) -> i32 {
    (f64::from(value) * 1000.0)
        .round()
        .clamp(f64::from(LOWEST_DANGER), f64::from(HIGHEST_THREAT)) as i32
}

/// What a resident or the survivor fights with.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fighter {
    body: Survivor,
    perception: u8,
    bravery: i32,
    /// Unarmed, bashing, cutting and stabbing.
    skills: [u8; 4],
    torso: u32,
    hands: u32,
    restricted: bool,
}

/// Precondition key guarding a speculatively computed resident `Fighter` + `Own`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CombatSpecKey {
    topology: (u64, u64),
    sight_epoch: u64,
    player: Point,
    hp: u16,
    elapsed_moves: u64,
    position: Point,
    npc_hp: u16,
    strength: u16,
    bonus_strength: u16,
    dexterity: i32,
    bravery: i32,
    weapon_id: Option<u64>,
    weapon_damage: Option<u32>,
    weapon_rounds: Option<u16>,
    body_hash: u64,
    worn_hash: u64,
    carried_hash: u64,
}

/// Speculatively computed resident combat inputs (`[SAFE-PARALLEL-6]`).
#[derive(Clone, Debug)]
pub(super) struct CombatSpec {
    key: CombatSpecKey,
    fighter: Fighter,
    own_and_melee: (threat::Own, f64),
}

fn hash_u64_iter(values: impl Iterator<Item = u64>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for v in values {
        hash ^= v;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// An item and its wear, or bare hands.
type Held = Option<(Item, u8)>;

/// What came of one action.
enum Step {
    Acted,
    Idle,
    Murder,
}

impl World<'_> {
    fn resident_combat(&self) -> bool {
        self.in_wave(gates::NPC_COMBAT_THREAT) && self.combat_enabled()
    }

    /// Whether residents judge foes and roll their blows. The plain blow and
    /// the walk of earlier releases must stay off then.
    pub fn resident_judges(&self) -> bool {
        self.resident_combat()
    }

    /// Carry the imported BN effects `npc_run_away` and `npc_fire_bad` into
    /// the resident's combat state.
    pub(super) fn import_resident_combat(&mut self, id: u32, flee_seconds: u8, fire_seconds: u8) {
        if !self.in_wave(gates::NPC_COMBAT_THREAT)
            || (flee_seconds == 0 && fire_seconds == 0)
            || !self.npc(id).is_some_and(super::Npc::alive)
        {
            return;
        }
        let now = self.elapsed_moves;
        let state = self
            .npc_mut(id)
            .features
            .combat
            .get_or_insert_with(Default::default);
        if flee_seconds > 0 {
            state.run_until = Some(now + u64::from(flee_seconds) * TURN);
        }
        if fire_seconds > 0 {
            state.shy_until = Some(now + u64::from(fire_seconds) * TURN);
        }
    }

    /// What the resident is doing, if they have judged a foe.
    pub fn resident_mood(&self, id: u32) -> Option<ResidentMood> {
        let state = self.npc(id)?.features.combat.as_ref()?;
        let now = self.elapsed_moves;
        if let Some(until) = state.run_until.filter(|&at| at > now) {
            return Some(ResidentMood::Fleeing((until - now).div_ceil(TURN)));
        }
        if state.shy_until.is_some_and(|at| at > now) {
            return Some(ResidentMood::AvoidingFire);
        }
        state
            .threat
            .iter()
            .any(|&v| v > 0)
            .then_some(ResidentMood::Fighting)
    }

    /// Pay the moves of an action; what is missing is paid later.
    pub(super) fn spend_moves(&mut self, id: u32, cost: u32) {
        let npc = self.npc_mut(id);
        if cost <= npc.moves {
            npc.moves -= cost;
            return;
        }
        let missing = cost - npc.moves;
        npc.moves = 0;
        let state = npc.features.combat.get_or_insert_with(Default::default);
        state.debt = state.debt.saturating_add(missing).min(MAX_DEBT);
    }

    /// Take what is left of earlier actions out of this second's moves.
    pub(super) fn pay_move_debt(&mut self, id: u32, pace: u32) -> u32 {
        let npc = self.npc_mut(id);
        let Some(state) = &mut npc.features.combat else {
            return pace;
        };
        let paid = state.debt.min(pace);
        state.debt -= paid;
        if *state == Combat::default() {
            npc.features.combat = None;
        }
        pace - paid
    }

    pub(super) fn forget_move_debt(&mut self, id: u32) {
        let npc = self.npc_mut(id);
        if let Some(state) = &mut npc.features.combat {
            state.debt = 0;
            if *state == Combat::default() {
                npc.features.combat = None;
            }
        }
    }

    /// Whether the turn loop must run for this resident without a monster.
    fn resident_on_alert(&self, npc: &super::Npc) -> bool {
        if !self.resident_combat() {
            return false;
        }
        let now = self.elapsed_moves;
        let remembered = npc.features.combat.as_ref().is_some_and(|c| {
            c.debt > 0
                || c.danger != 0
                || c.run_until.is_some_and(|at| at > now)
                || c.shy_until.is_some_and(|at| at > now)
        });
        remembered
            || self.hazard(npc.position)
            || !self.fires_around(npc.position, 2).is_empty()
            || (npc.hostile && self.resident_sees(npc.id, self.player))
            || self.resident_gun_busy(npc)
    }

    /// A square with a field that BN calls dangerous.
    fn hazard(&self, p: Point) -> bool {
        self.fields_at(p).any(|(kind, n)| {
            let field = self.map.catalog().climate.fields.get(&kind);
            field.and_then(|f| f.dangerous.get(usize::from(n.saturating_sub(1)))) == Some(&true)
        })
    }

    /// Fires that are not held in a container, with their distance.
    fn fires_around(&self, at: Point, radius: u16) -> Vec<(Point, u16)> {
        (at.y.saturating_sub(radius)..=at.y.saturating_add(radius))
            .flat_map(|y| {
                (at.x.saturating_sub(radius)..=at.x.saturating_add(radius))
                    .map(move |x| Point { x, y })
            })
            .filter(|&p| {
                p != at
                    && self.fields_at(p).any(|(kind, _)| kind == FieldKind::Fire)
                    && !self.map.at(p).is_some_and(|c| {
                        c.terrain.flags.contains("FIRE_CONTAINER")
                            || c.furniture
                                .is_some_and(|f| f.flags.contains("FIRE_CONTAINER"))
                    })
            })
            .map(|p| (p, self.distance_to(at, p)))
            .collect()
    }

    /// clear_shot_reach: nothing stands between, no turned-vehicle wall crosses
    /// any step (including the final step to `to`), and for a reach attack also
    /// nobody.
    fn clear_reach(&self, from: Point, to: Point, nobody: bool) -> bool {
        let mut last = from;
        for p in from.line_to(to) {
            if p == from {
                continue;
            }
            if self.vehicle_wall(last, p) {
                return false;
            }
            if p != to {
                let blocked = (nobody && self.target_at(p).is_some())
                    || (self.map.standing_cost(p).is_none()
                        && !self.map.at(p).is_some_and(|c| {
                            c.terrain.flags.contains("MOUNTABLE")
                                || c.furniture.is_some_and(|f| f.flags.contains("MOUNTABLE"))
                        }));
                if blocked {
                    return false;
                }
            }
            last = p;
        }
        true
    }

    /// Whether the resident can step onto this square, actors aside.
    fn can_enter(&self, p: Point) -> bool {
        self.map.can_walk_or_open(p)
            && !self.hazard(p)
            && !self.dangerous_trap(p)
            && self.vehicle_at(p).is_none()
            && !self
                .map
                .at(p)
                .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"))
    }

    fn square_beside(&self, at: Point, ring: usize) -> Option<Point> {
        let (dx, dy) = threat::RING[ring];
        Some(Point {
            x: u16::try_from(i32::from(at.x) + dx).ok()?,
            y: u16::try_from(i32::from(at.y) + dy).ok()?,
        })
        .filter(|&p| self.map.at(p).is_some())
    }

    fn bravery_of(&self, id: u32) -> i32 {
        let (Some(c), Some(npc)) = (self.community.as_ref(), self.npc(id)) else {
            return 0;
        };
        let Some(class_id) = c.data.templates().get(&npc.template).map(|t| &t.class) else {
            return 0;
        };
        if let Some(saved) = c.data.classes().get(class_id).and_then(|k| k.bravery) {
            return i32::from(saved);
        }
        let seed = c.teacher_seed.unwrap_or(0);
        let mut rolls = Random(seed ^ BRAVERY_SALT ^ u64::from(id));
        let bravery = rolls.below(14) as i32 - 3;
        let mut rng = |low: i32, high: i32| low + rolls.below((high - low + 1) as u64) as i32;
        bravery
            + match class_id.as_str() {
                "NC_SOLDIER" | "NC_BOUNTY_HUNTER" | "NC_THUG" => rng(0, 5),
                "NC_HACKER" => -rng(1, 3),
                "NC_NINJA" => rng(0, 3),
                "NC_COWBOY" => rng(1, 5),
                "NC_SCIENTIST" => -rng(2, 8),
                "NC_SCAVENGER" => rng(1, 4),
                _ => 0,
            }
    }

    fn fighter(&self, id: u32) -> Fighter {
        let npc = self.npc(id).expect("registered NPC");
        let c = self.community.as_ref().expect("enabled");
        let seed = c.teacher_seed.unwrap_or(0);
        let levels: BTreeMap<&str, u8> = c
            .skill_levels(npc, seed)
            .into_iter()
            .flatten()
            .map(|(skill, _, level)| (skill, level))
            .collect();
        let level = |skill| levels.get(skill).copied().unwrap_or(0);
        let class = c
            .data
            .templates()
            .get(&npc.template)
            .and_then(|t| c.data.classes().get(&t.class));
        let strength = npc.strength.saturating_add(self.companion_bonuses(id).1);
        let worn: Vec<_> = npc
            .gear
            .iter()
            .flat_map(|g| &g.worn)
            .filter_map(|&item| self.armor_stats(self.cargo_item(item)?.kind))
            .collect();
        let (clumsy, dull) = if npc.dazed(self.elapsed_moves) {
            (2, 5)
        } else {
            (0, 0)
        };
        Fighter {
            body: Survivor {
                strength: strength.min(255) as u8,
                dexterity: (self.resident_dexterity(id) - clumsy).clamp(0, 255) as u8,
                melee: level("melee"),
                stamina: self.map.catalog().stamina_rules().maximum,
            },
            perception: class
                .map_or(8, |k| k.instructor.stats(seed, id).1)
                .saturating_sub(dull),
            bravery: self.bravery_of(id),
            skills: [
                level("unarmed"),
                level("bashing"),
                level("cutting"),
                level("stabbing"),
            ],
            torso: worn.iter().map(|a| a.encumbrance_on(BodyPart::Torso)).sum(),
            hands: worn
                .iter()
                .map(|a| a.encumbrance_hand(Side::Left) + a.encumbrance_hand(Side::Right))
                .sum(),
            restricted: worn.iter().any(|a| a.restricts_hands()),
        }
    }

    fn player_fighter(&self) -> Option<Fighter> {
        Some(Fighter {
            body: self.survivor?,
            perception: self.perception(),
            bravery: 0,
            skills: ["unarmed", "bashing", "cutting", "stabbing"].map(|s| self.skill(s)),
            torso: self.clothing_encumbrance(BodyPart::Torso),
            hands: 0,
            restricted: false,
        })
    }

    /// What a resident holds, with its wear.
    fn held_by_resident(&self, item: Option<u64>) -> Held {
        let id = item?;
        let kind = self.cargo_item(id)?.kind;
        let level = self.weapon_durability(kind).map_or(0, |d| {
            crate::catalog::damage_level(self.cargo_damage(id).unwrap_or(0), d.max_damage)
        });
        Some((kind, level))
    }

    fn held_by_survivor(&self) -> Held {
        let kind = self.weapon()?;
        let condition = self
            .preferred_gear_id(kind)
            .and_then(|id| self.weapon_condition(id));
        Some((kind, condition.map_or(0, |c| c.level)))
    }

    fn reach_of(&self, held: Held) -> u8 {
        held.and_then(|(kind, _)| self.grip_stats(kind))
            .map_or(1, |w| w.reach.max(1))
    }

    fn swing_of(&self, fighter: &Fighter, held: Held) -> Weapon<'_> {
        let def = held.and_then(|(kind, _)| self.item_definition(kind));
        Weapon::of_resident(def, held.map_or(0, |h| h.1), fighter.skills)
    }

    /// Character::get_hit_weapon with the dexterity and the burden on the
    /// torso. With empty hands every weapon is judged by the unarmed skill.
    fn accuracy(&self, fighter: &Fighter, held: Held, empty_handed: bool) -> f32 {
        let weapon = self.swing_of(fighter, held);
        let unarmed_weapon = held
            .and_then(|(kind, _)| self.item_definition(kind))
            .is_some_and(|d| d.flags.contains("UNARMED_WEAPON"));
        let skill = if empty_handed || unarmed_weapon {
            fighter.skills[0]
        } else {
            weapon.attack_skill
        };
        (f32::from(fighter.body.dexterity) / 4.0
            + f32::from(skill) / 3.0
            + f32::from(fighter.body.melee) / 2.0
            + weapon.to_hit as f32)
            * (1.0 - fighter.torso as f32 / 100.0).max(0.25)
    }

    fn attack_moves(&self, fighter: &Fighter, held: Held) -> u32 {
        let stats: Option<WeaponStats> = held.and_then(|(kind, _)| self.grip_stats(kind));
        fighter.body.swing_cost(
            stats,
            fighter.body.stamina,
            fighter.torso + fighter.hands / 2,
            fighter.restricted,
        )
    }

    fn critical(&self, fighter: &Fighter, weapon: Weapon<'_>, clean: bool) -> f64 {
        critical_chance(fighter.body, fighter.perception, weapon, clean)
    }

    /// npc_ai::melee_value of this item in these hands.
    fn weapon_value(&self, fighter: &Fighter, held: Held, empty_handed: bool) -> f64 {
        let weapon = self.swing_of(fighter, held);
        let def = held.and_then(|(kind, _)| self.item_definition(kind));
        let damage = weapons::BODIES.map(|(dodge, armored)| {
            let [cut, stab] = if armored { weapons::ARMOR } else { [0; 2] };
            let body = MonsterCombat::armored(
                dodge as u16,
                &[
                    (DamageType::Bash, cut),
                    (DamageType::Cut, cut),
                    (DamageType::Bullet, cut),
                    (DamageType::Stab, stab),
                ],
            );
            [1.0, 0.66].map(|scale| {
                let mut swung = weapon;
                swung.condition_multiplier = scale;
                let total = |crit| {
                    swung
                        .roll(
                            fighter.body,
                            crit,
                            None,
                            Some(&body),
                            None,
                            &Default::default(),
                        )
                        .iter()
                        .map(|row| f64::from(row.dealt))
                        .sum::<f64>()
                };
                (total(false), total(true))
            })
        });
        weapons::value(&weapons::Blow {
            accuracy: f64::from(self.accuracy(fighter, held, empty_handed)),
            cost: self.attack_moves(fighter, held),
            reach: self.reach_of(held),
            polearm: def.is_some_and(|d| d.flags.contains("POLEARM")),
            rapid: def.is_some_and(|d| d.techniques.contains("RAPID")),
            critical: [false, true].map(|clean| self.critical(fighter, weapon, clean)),
            damage,
        })
    }

    /// Health by part as Character::hp_percentage weighs it, and the maximum
    /// of the torso.
    fn health_of(&self, id: u32) -> (i32, u16) {
        let npc = self.npc(id).expect("registered NPC");
        let Some(parts) = npc.profile().and_then(|p| p.parts.as_ref()) else {
            let percent = 100 * u32::from(npc.hp) / u32::from(npc.max_hp().max(1));
            return (percent as i32, npc.max_hp());
        };
        let (mut now, mut most) = (0, 0);
        for (part, pool) in parts.iter() {
            let weight = match part {
                BodyPart::Head => 4,
                BodyPart::Torso => 3,
                _ => 1,
            };
            now += weight * u32::from(pool.hp);
            most += weight * u32::from(pool.max);
        }
        (
            (100 * now / most.max(1)) as i32,
            npc.part_max(BodyPart::Torso),
        )
    }

    fn combined_weapon_value_and_melee(
        &self,
        id: u32,
        fighter: &Fighter,
        held: Held,
    ) -> (f64, f64) {
        let melee = self.weapon_value(fighter, held, held.is_none());
        if !self.resident_guns() {
            return (melee, melee);
        }
        let Some(wid) = self.npc(id).and_then(|n| n.gear.as_ref()?.weapon) else {
            return (melee, melee);
        };
        let Some(gun) = shooting::threat_gun_value(self, id, wid) else {
            return (melee, melee);
        };
        let (more, less) = if gun >= melee {
            (gun, melee)
        } else {
            (melee, gun)
        };
        (more + less / 2.0, melee)
    }

    fn combined_weapon_value(&self, id: u32, fighter: &Fighter, held: Held) -> f64 {
        self.combined_weapon_value_and_melee(id, fighter, held).0
    }

    fn own_numbers_and_melee(&self, id: u32, fighter: &Fighter) -> (threat::Own, f64) {
        let npc = self.npc(id).expect("registered NPC");
        let held = self.held_by_resident(npc.gear.as_ref().and_then(|g| g.weapon));
        let (percent, torso) = self.health_of(id);
        let (weapon, melee) = self.combined_weapon_value_and_melee(id, fighter, held);
        (
            threat::Own {
                weapon,
                percent,
                torso,
            },
            melee,
        )
    }

    /// How a resident looks to `character_danger` as somebody who is judged.
    fn resident_as_foe(&self, id: u32) -> threat::Foe {
        let fighter = self.fighter(id);
        let npc = self.npc(id).expect("registered NPC");
        let held = self.held_by_resident(npc.gear.as_ref().and_then(|g| g.weapon));
        threat::Foe {
            weapon: self.combined_weapon_value(id, &fighter, held),
            dodge: self.resident_dodge(id),
            speed: self.resident_pace(id),
        }
    }

    fn survivor_as_foe(&self) -> Option<threat::Foe> {
        let fighter = self.player_fighter()?;
        let held = self.held_by_survivor();
        Some(threat::Foe {
            weapon: self.weapon_value(&fighter, held, held.is_none()),
            dodge: f32::from(fighter.body.dexterity) / 4.0 + f32::from(self.skill("dodge")),
            speed: self.speed(),
        })
    }

    pub(super) fn resident_in_danger(&self, id: u32, now: u64) -> bool {
        self.npc(id)
            .and_then(|n| n.features.combat.as_ref())
            .is_some_and(|c| c.danger > 0 || c.run_until.is_some_and(|until| until > now))
    }

    pub(super) fn resident_weapon_value_of(&self, id: u32, kind: Item, damage: u32) -> f64 {
        let fighter = self.fighter(id);
        let level = self
            .weapon_durability(kind)
            .map_or(0, |d| crate::catalog::damage_level(damage, d.max_damage));
        let held = Some((kind, level));
        self.weapon_value(&fighter, held, false)
    }

    pub(super) fn resident_unarmed_value(&self, id: u32) -> f64 {
        let fighter = self.fighter(id);
        self.weapon_value(&fighter, None, true)
    }

    pub(super) fn set_resident_grip(
        &mut self,
        id: u32,
        item: Option<u64>,
        clear_weighed: bool,
        debt: u32,
    ) {
        let state = self
            .npc_mut(id)
            .features
            .combat
            .get_or_insert_with(Default::default);
        state.grip = Some(item.map_or(Grip::Fists, Grip::Item));
        if clear_weighed {
            state.weighed = None;
        }
        if debt > 0 {
            state.debt = state.debt.saturating_add(debt).min(MAX_DEBT);
        }
    }

    pub(super) fn regrip_gear(npc: &super::Npc, gear: &mut super::NpcGear) {
        if let Some(grip) = npc.features.combat.as_ref().and_then(|c| c.grip) {
            weapons::regrip(gear, grip.held());
        }
    }

    fn is_resident_ally(npc: &super::Npc) -> bool {
        !npc.hostile && npc.duty != Duty::Guard
    }

    fn is_resident_ally_of(&self, npc: &super::Npc) -> bool {
        if self.orders_enabled() {
            !npc.hostile && (npc.duty != Duty::Guard || self.obeys(npc))
        } else {
            Self::is_resident_ally(npc)
        }
    }

    /// Residents of this floor whose faction watches this one's back.
    fn friends_of(&self, id: u32) -> Vec<(u32, Point)> {
        let c = self.community.as_ref().expect("enabled");
        fn side<'a>(w: &World<'_>, n: &'a super::Npc) -> &'a str {
            if w.is_resident_ally_of(n) {
                "your_followers"
            } else {
                n.faction.as_str()
            }
        }
        let mine = side(self, self.npc(id).expect("registered NPC"));
        let guards = c.data.factions().get(mine).map(|f| &f.guards);
        let zone = self.active_zone();
        self.npcs()
            .filter(|n| {
                let theirs = side(self, n);
                n.id != id
                    && n.alive()
                    && n.zone == zone
                    && (guards.is_some_and(|g| g.contains(theirs))
                        || mine == "your_followers" && theirs == mine)
            })
            .map(|n| (n.id, n.position))
            .collect()
    }

    fn follow_distance(&self, id: u32, follows: bool) -> u16 {
        let npc = self.npc(id).expect("registered NPC");
        if self.orders_enabled() {
            return self.follow_distance_of(npc);
        }
        let stairs = self.map.at(self.player).is_some_and(|c| {
            c.terrain.flags.contains("GOES_UP") || c.terrain.flags.contains("GOES_DOWN")
        });
        if follows && stairs {
            1
        } else if npc.rules().allows(AllyRule::FollowDistance2)
            || !self.resident_sees(id, self.player)
        {
            2
        } else {
            4
        }
    }

    /// npc::assess_danger: judge the floor, remember the threats, maybe lose
    /// heart. Returns the foe and its danger.
    fn combat_spec_key(&self, id: u32) -> Option<CombatSpecKey> {
        #[cfg(feature = "lua")]
        if self.lua_session.is_some() {
            return None;
        }
        let npc = self.npc(id)?;
        let gear = npc.gear.as_ref();
        let wid = gear.and_then(|g| g.weapon);
        let carried = gear.map_or(&[][..], |g| g.carried.as_slice());
        let weapon_damage = wid.and_then(|w| self.cargo_damage(w));
        let weapon_rounds = wid
            .filter(|_| self.resident_guns())
            .map(|w| self.cargo_gun_rounds(w, carried, true));
        let body_hash =
            match npc.profile().and_then(|p| p.parts.as_ref()) {
                None => u64::from(npc.hp),
                Some(parts) => hash_u64_iter(parts.iter().flat_map(|(part, pool)| {
                    [part as u64, u64::from(pool.hp), u64::from(pool.max)]
                })),
            };
        let worn_hash = hash_u64_iter(gear.into_iter().flat_map(|g| g.worn.iter().copied()));
        let carried_hash = hash_u64_iter(carried.iter().copied());
        Some(CombatSpecKey {
            topology: self.topology_epoch_pair(),
            sight_epoch: self.sight_epoch(),
            player: self.player,
            hp: self.hp,
            elapsed_moves: self.elapsed_moves,
            position: npc.position,
            npc_hp: npc.hp,
            strength: npc.strength,
            bonus_strength: self.companion_bonuses(id).1,
            dexterity: self.resident_dexterity(id),
            bravery: self.bravery_of(id),
            weapon_id: wid,
            weapon_damage,
            weapon_rounds,
            body_hash,
            worn_hash,
            carried_hash,
        })
    }

    /// Precompute pure `&World` `Fighter`, melee `weapon_value`, and `gun_value`
    /// inputs when resident `id` sees a threat (`[SAFE-PARALLEL-6]`).
    pub(super) fn speculate_combat(&self, id: u32) -> Option<CombatSpec> {
        if !self.resident_combat() {
            return None;
        }
        let npc = self.npc(id)?;
        let at = npc.position;
        let hostile = npc.hostile;
        let foe_seen = hostile && self.hp > 0 && self.resident_sees(id, self.player);
        let sees_monster = self.zombies.iter().any(|z| {
            !z.is_hallucination()
                && z.attitude(at) == MonsterAttitude::Attack
                && self.distance_to(at, z.position) <= AWARENESS
                && self.resident_sees(id, z.position)
        });
        if !foe_seen && !sees_monster {
            return None;
        }
        let key = self.combat_spec_key(id)?;
        let fighter = self.fighter(id);
        let own_and_melee = self.own_numbers_and_melee(id, &fighter);
        Some(CombatSpec {
            key,
            fighter,
            own_and_melee,
        })
    }

    #[cfg(test)]
    fn assess_resident(&mut self, id: u32) -> Option<(Target, f32)> {
        self.assess_resident_with(id, None)
    }

    fn assess_resident_with(
        &mut self,
        id: u32,
        spec: Option<&CombatSpec>,
    ) -> Option<(Target, f32)> {
        let now = self.elapsed_moves;
        let npc = self.npc(id).expect("registered NPC");
        let at = npc.position;
        let hostile = npc.hostile;
        let follows = npc.duty == Duty::Follow;
        let ally = self.is_resident_ally_of(npc);
        let mut state = npc.features.combat.clone().unwrap_or_default();
        state.run_until = state.run_until.filter(|&until| until > now);
        state.shy_until = state.shy_until.filter(|&until| until > now);

        let fires = self.fires_around(at, 6);
        if state.shy_until.is_none() && fires.iter().any(|&(_, d)| d < 3) {
            state.shy_until = Some(now + SHY_TURNS * TURN);
        }

        let watched = !hostile && ally && self.resident_sees(id, self.player);
        let foe_seen = hostile && self.hp > 0 && self.resident_sees(id, self.player);
        let monsters: Vec<usize> = (0..self.zombies.len())
            .filter(|&i| {
                let z = &self.zombies[i];
                !z.is_hallucination()
                    && z.attitude(at) == MonsterAttitude::Attack
                    && self.distance_to(at, z.position) <= AWARENESS
                    && self.resident_sees(id, z.position)
            })
            .collect();

        let mut verdict = threat::Verdict {
            raw: 0.0,
            assessment: 0.0,
            target: None,
            map: None,
        };
        let mut own = None;
        let matched = (!monsters.is_empty() || foe_seen)
            .then(|| spec.filter(|s| self.combat_spec_key(id).as_ref() == Some(&s.key)))
            .flatten();
        let fighter = if !monsters.is_empty() || foe_seen {
            Some(match matched {
                Some(s) => {
                    #[cfg(test)]
                    debug_assert_eq!(s.fighter, self.fighter(id));
                    s.fighter
                }
                None => self.fighter(id),
            })
        } else {
            None
        };
        if let Some(fighter) = &fighter {
            let (numbers, value) = match matched {
                Some(s) => {
                    #[cfg(test)]
                    debug_assert_eq!(s.own_and_melee, self.own_numbers_and_melee(id, fighter));
                    s.own_and_melee
                }
                None => self.own_numbers_and_melee(id, fighter),
            };
            own = Some(numbers);
            let friends = self.friends_of(id);
            let rules = self.npc(id).expect("registered NPC").rules().into_owned();
            let engagement = if ally {
                rules.engagement
            } else {
                Engagement::All
            };
            let rule = |r| ally && rules.allows(r);
            let old = f64::from(state.danger) / 1000.0;
            let emergency = threat::emergency(old as f32, fighter.bravery, numbers.percent);
            let defend = matches!(engagement, Engagement::NoMove | Engagement::None) || emergency;
            let passive = rule(AllyRule::ForbidEngage);
            let follow_close = rule(AllyRule::FollowClose);
            let gap = self.follow_distance(id, follows);
            let retreat =
                follows && (emergency || follow_close) && self.distance_to(at, self.player) > gap;
            let held_id = self.npc(id).and_then(|n| n.gear.as_ref()?.weapon);
            let gun_range = if self.resident_guns() {
                let factor = shooting::confidence(rules.aim, ally, emergency);
                held_id.and_then(|wid| shooting::gun_max_range(self, id, wid, factor))
            } else {
                None
            };
            let range = gun_range
                .unwrap_or_else(|| u16::from(self.reach_of(self.held_by_resident(held_id))));
            let mut near = if follow_close { gap } else { 6 };
            if engagement == Engagement::FreeFire {
                near = 6.max(range);
            } else if defend {
                near = range;
            } else if passive {
                near = 1;
            }
            let player = self.player;
            let friendly: Vec<Point> = friends
                .iter()
                .map(|f| f.1)
                .chain(watched.then_some(player))
                .collect();
            let near_friend = |p: Point| friendly.iter().any(|&f| self.distance_to(p, f) <= near);
            let sighted: Vec<_> = monsters
                .iter()
                .map(|&i| {
                    let z = &self.zombies[i];
                    let distance = self.distance_to(at, z.position);
                    let leaps = z.definition.is_some_and(|d| {
                        d.tactics.attacks.contains_key(&SpecialAttack::Leap)
                            || d.tactics.advanced.contains_key(&SpecialAttack::Leap)
                    });
                    let speed = z.active_speed(self.map.catalog(), now);
                    let rating = f32::from(speed) / 100.0 + if leaps { 0.5 } else { 0.0 };
                    let rating = rating.max(0.01);
                    let allowed = match engagement {
                        _ if passive => false,
                        Engagement::None => false,
                        Engagement::Close => {
                            let scaled = threat::scaled(distance, rating) as i32;
                            distance <= range && f64::from(scaled) <= f64::from(near) * 0.5
                                || self.distance_to(z.position, player) <= near
                        }
                        Engagement::Weak => f64::from(z.hp) <= value,
                        Engagement::Hit => self.orders_enabled() && z.timers.struck_until > now,
                        Engagement::NoMove | Engagement::FreeFire => distance <= range,
                        Engagement::All => true,
                    };
                    let difficulty = z
                        .definition
                        .or_else(|| self.monster_definition(z.kind))
                        .map_or(0, |d| d.difficulty);
                    threat::Sighted {
                        at: z.position,
                        distance,
                        difficulty,
                        hp: z.hp,
                        max_hp: z.max_hp(),
                        rating,
                        line: self.clear_reach(at, z.position, false),
                        near_friend: near_friend(z.position),
                        allowed,
                        target: Target::Monster(z.spawn_index),
                    }
                })
                .collect();
            let mut helpers: Vec<f32> = friends
                .iter()
                .map(|&(friend, _)| threat::person(&numbers, &self.resident_as_foe(friend)))
                .collect();
            let player_foe = (watched || foe_seen)
                .then(|| self.survivor_as_foe())
                .flatten();
            if watched {
                helpers.extend(player_foe.map(|foe| threat::person(&numbers, &foe)));
            }
            let enemy = foe_seen
                .then_some(player_foe)
                .flatten()
                .map(|foe| threat::Enemy {
                    at: player,
                    distance: self.distance_to(at, player),
                    strength: threat::person(&numbers, &foe),
                    speed: foe.speed,
                    line: self.clear_reach(at, player, false),
                    near_friend: friends
                        .iter()
                        .any(|f| self.distance_to(player, f.1) <= near),
                    target: Target::Player,
                });
            verdict = threat::assess(&threat::Scene {
                at,
                old: state.threat.map(|v| (f64::from(v) / 1000.0) as f32),
                fires: &fires,
                near,
                defend,
                passive,
                retreat,
                ally,
                monsters: &sighted,
                enemy,
                helpers: &helpers,
            });
        }

        state.danger = thousandths(verdict.assessment);
        if let Some(map) = verdict.map {
            state.threat = map.map(|v| thousandths(v).max(0));
            if state.run_until.is_none() && state.shy_until.is_none() {
                if let (Some(fighter), Some(own)) = (&fighter, own) {
                    let mine = threat::person(
                        &own,
                        &threat::Foe {
                            weapon: own.weapon,
                            dodge: self.resident_dodge(id),
                            speed: self.resident_pace(id),
                        },
                    );
                    let mut rolls = self.combat_state().rolls;
                    let turns = threat::runs(mine, fighter.bravery, verdict.raw, &mut rolls);
                    self.combat_state().rolls = rolls;
                    state.run_until = turns.map(|t| now + t * TURN);
                }
            }
        } else if state.run_until.is_none() && state.shy_until.is_none() {
            state.threat = [0; 8];
            state.weighed = None;
        }
        self.npc_mut(id).features.combat = (state != Combat::default()).then_some(state);
        verdict.target
    }

    /// One turn of a resident: judge before every action, as BN does, while
    /// moves are left.
    fn combat_turn(&mut self, actor: &Actor) -> Option<Turn> {
        self.combat_turn_with(actor, None)
    }

    pub(super) fn combat_turn_with(
        &mut self,
        &Actor { id, .. }: &Actor,
        spec: Option<&CombatSpec>,
    ) -> Option<Turn> {
        if !self.resident_combat() {
            return None;
        }
        let mut acted = false;
        let guns = self.resident_guns();
        let mut rounds = 0_usize;
        loop {
            let npc = self.npc(id)?;
            let before = npc.moves;
            let limit = if guns { 10 } else { usize::MAX };
            let follow_up = guns && acted && before > 0 && self.resident_holds_gun(id);
            if !npc.alive()
                || npc.zone != self.active_zone()
                || rounds >= limit
                || (before < MOVES_PER_TURN && !self.gun_ready(id) && !follow_up)
            {
                break;
            }
            let round_spec = if rounds == 0 { spec } else { None };
            match self.combat_action_with(id, round_spec) {
                Step::Murder => return Some(Turn::Murder),
                Step::Acted => acted = true,
                Step::Idle => {
                    if acted && before >= MOVES_PER_TURN {
                        self.npc_mut(id).moves = 0;
                    }
                    break;
                }
            }
            rounds += 1;
            if self.npc(id)?.moves >= before {
                break;
            }
        }
        acted.then_some(Turn::Done)
    }

    fn combat_action_with(&mut self, id: u32, spec: Option<&CombatSpec>) -> Step {
        let target = self.assess_resident_with(id, spec);
        let now = self.elapsed_moves;
        let npc = self.npc(id).expect("registered NPC");
        let at = npc.position;
        let low_moves = npc.moves < MOVES_PER_TURN;
        let state = npc.features.combat.clone().unwrap_or_default();
        let shy = state.shy_until.is_some_and(|until| until > now);
        let burning = self.hazard(at);
        if !low_moves && (burning || shy) {
            if let Some(to) = self.escape_square(id, burning) {
                return self.combat_step(id, at, to);
            }
        }
        if !low_moves && state.run_until.is_some_and(|until| until > now) {
            return match self.escape_square(id, false) {
                Some(to) => self.combat_step(id, at, to),
                None => {
                    self.npc_mut(id).moves = 0;
                    Step::Acted
                }
            };
        }
        let Some((target, danger)) = target else {
            return Step::Idle;
        };
        let Some(to) = self.target_square(target).filter(|_| danger > 0.0) else {
            return Step::Idle;
        };
        let distance = self.distance_to(at, to);
        if self.choose_weapon(id, distance, danger) {
            return Step::Acted;
        }
        let npc = self.npc(id).expect("registered NPC");
        let held = self.held_by_resident(npc.gear.as_ref().and_then(|g| g.weapon));
        let engagement = if self.is_resident_ally_of(npc) {
            npc.rules().engagement
        } else {
            Engagement::All
        };
        let reach = u16::from(self.reach_of(held));
        let reach_ready = reach > 1 && reach >= distance && self.clear_reach(at, to, true);
        if self.resident_guns() {
            if let Some(step) = self.gun_round(id, target, danger, reach_ready) {
                return step;
            }
        }
        if low_moves {
            return Step::Idle;
        }
        if reach_ready || (distance <= 1 && !self.vehicle_wall(at, to)) {
            return self.resident_blow(id, target);
        }
        if matches!(
            engagement,
            Engagement::NoMove | Engagement::FreeFire | Engagement::Hit
        ) {
            return Step::Idle;
        }
        let doors = self.in_wave(gates::VEH_ACCESS_DOORS);
        let decks = self.vehicle_decks(crate::world::vehicles::Walker::Npc);
        let route = self.map.route_with(
            at,
            to,
            self.distance,
            MOVES_PER_TURN,
            self.occupied_mounts().filter(|_| !doors),
            self.in_wave(gates::W_LOCKS),
            |cost, _, _| cost,
            (&decks, &|a, b| self.vehicle_wall(a, b)),
        );
        let step = route
            .and_then(|r| r.steps.first().copied())
            .and_then(|d| at.neighbor(d));
        match step {
            Some(step) => self.combat_step(id, at, step),
            None => {
                self.npc_mut(id).moves = 0;
                Step::Acted
            }
        }
    }

    /// npc::good_escape_direction. `None`: stay.
    fn escape_square(&mut self, id: u32, include_own: bool) -> Option<Point> {
        let npc = self.npc(id).expect("registered NPC");
        let at = npc.position;
        let map = npc.features.combat.as_ref().map_or([0; 8], |c| c.threat);
        let rate = |p: Point, threat: i32| {
            self.can_enter(p)
                .then(|| (f64::from(threat) / 1000.0) as f32)
        };
        let rates =
            std::array::from_fn(|i| self.square_beside(at, i).and_then(|p| rate(p, map[i])));
        let own = include_own.then(|| rate(at, 0));
        let mut rolls = self.combat_state().rolls;
        let choice = threat::escape(rates, own, &mut rolls);
        self.combat_state().rolls = rolls;
        choice.and_then(|i| self.square_beside(at, i))
    }

    /// npc::move_to: go around a dangerous field, strike a foe in the way.
    fn combat_step(&mut self, id: u32, from: Point, to: Point) -> Step {
        let mut to = to;
        if self.hazard(to) && self.npc(id).is_some_and(|n| n.webbed == 0) {
            let first = (0..8).find(|&i| self.square_beside(from, i) == Some(to));
            let around = first.and_then(|first| {
                CIRCLE
                    .iter()
                    .filter_map(|&turn| self.square_beside(from, (first + turn) % 8))
                    .find(|&p| {
                        self.map.standing_cost(p).is_some()
                            && (!self.hazard(p)
                                || self.fields_at(p).all(|(k, n)| {
                                    self.fields_at(from).any(|(h, m)| h == k && m >= n)
                                }))
                    })
            });
            to = around.unwrap_or(to);
        }
        if self.npc(id).is_some_and(|n| n.webbed == 0) {
            let hostile = self.npc(id).is_some_and(|n| n.hostile);
            match self.target_at(to) {
                Some(Target::Player) if hostile => return self.resident_blow(id, Target::Player),
                Some(target @ Target::Monster(slot))
                    if self.monster_index(slot).is_some_and(|i| {
                        self.zombies[i].attitude(from) == MonsterAttitude::Attack
                    }) =>
                {
                    return self.resident_blow(id, target)
                }
                _ => {}
            }
        }
        self.step_npc(id, from, to);
        Step::Acted
    }

    /// npc::wield_better_weapon. Returns whether the action went into it.
    fn choose_weapon(&mut self, id: u32, distance: u16, danger: f32) -> bool {
        let npc = self.npc(id).expect("registered NPC");
        let weighed = npc.features.combat.as_ref().and_then(|c| c.weighed);
        if weighed == Some(distance) {
            return false;
        }
        let gear = npc.gear.clone().unwrap_or_default();
        let held = self.held_by_resident(gear.weapon);
        let flagged = |kind: Item, flag: &str| {
            self.item_definition(kind)
                .is_some_and(|d| d.flags.contains(flag))
        };
        if held.is_some_and(|(kind, _)| flagged(kind, "NO_UNWIELD")) {
            return false;
        }
        let guns = self.resident_guns();
        let ally = self.is_resident_ally_of(npc);
        let rules = npc.rules().into_owned();
        let fighter = self.fighter(id);
        let old_danger = npc
            .features
            .combat
            .as_ref()
            .map_or(0.0, |c| (f64::from(c.danger) / 1000.0) as f32);
        let emergency = threat::emergency(old_danger, fighter.bravery, self.health_of(id).0);
        let can_use_gun =
            guns && (!ally || rules.allows(AllyRule::UseGuns)) && (danger >= 3.0 || emergency);
        let use_silent = ally && rules.allows(AllyRule::UseSilent);
        let factor = shooting::confidence(rules.aim, ally, emergency);
        // What is held, bare hands, then what is carried.
        let mut items = vec![gear.weapon, None];
        items.extend(
            gear.carried
                .iter()
                .filter(|&&item| self.is_swing_of(item))
                .map(|&item| Some(item)),
        );
        let candidates: Vec<_> = items
            .iter()
            .map(|&item| {
                if can_use_gun {
                    if let Some(wid) = item {
                        if let Some((held_gun, gun)) = self.cargo_gun(wid) {
                            let ammo_stats = held_gun
                                .ammo
                                .or_else(|| self.default_ammo_for(&gun))
                                .and_then(|a| self.map.catalog().ammo_stats(a));
                            if !use_silent || gun.volume(ammo_stats) < 50 {
                                if let Some((range, value)) = shooting::gun_mode_score(
                                    self,
                                    id,
                                    wid,
                                    distance,
                                    item == gear.weapon,
                                    factor,
                                ) {
                                    return (range.min(u16::from(u8::MAX)) as u8, value);
                                }
                            }
                        }
                    }
                }
                let candidate = self.held_by_resident(item);
                let value = self.weapon_value(&fighter, candidate, held.is_none());
                (self.reach_of(candidate), value)
            })
            .collect();
        let choice = weapons::best(distance, &candidates)
            .map(|i| items[i])
            .filter(|&item| item != gear.weapon);
        let npc = self.npc_mut(id);
        let state = npc.features.combat.get_or_insert_with(Default::default);
        state.weighed = Some(distance);
        let Some(item) = choice else {
            return false;
        };
        state.grip = Some(item.map_or(Grip::Fists, Grip::Item));
        if let Some(own) = &mut npc.gear {
            weapons::regrip(own, item);
        }
        self.put_away_resident_drinks(id);
        self.spoil_aim(id);
        // Fifteen moves to put away the old one and fifteen to take the new.
        let cost = [gear.weapon, item].iter().flatten().count() as u32 * 15;
        self.spend_moves(id, cost);
        true
    }

    /// item::is_melee, a damage above 5 after wear, or a gun.
    fn is_swing_of(&self, item: u64) -> bool {
        let Some((kind, level)) = self.held_by_resident(Some(item)) else {
            return false;
        };
        let melee = self
            .item_definition(kind)
            .is_some_and(|d| d.bashing_at_level(level) > 5 || d.cutting_at_level(level) > 5);
        melee || self.map.catalog().gun_stats(kind).is_some()
    }

    /// Character::melee_attack of a resident.
    fn resident_blow(&mut self, id: u32, target: Target) -> Step {
        let fighter = self.fighter(id);
        let npc = self.npc(id).expect("registered NPC");
        let at = npc.position;
        let item = npc.gear.as_ref().and_then(|g| g.weapon);
        let held = self.held_by_resident(item);
        let accuracy = self.accuracy(&fighter, held, held.is_none())
            - if npc.zapped(self.elapsed_moves) {
                100.
            } else {
                0.
            };
        let mut cost = self.attack_moves(&fighter, held);
        let stumble = item.and_then(|item| self.cargo_dimensions(item)).map_or(
            0,
            |(weight_mg, volume_ml)| {
                let grams = weight_mg / 1000;
                let heft = grams / (u64::from(fighter.body.strength) * 10 + 13);
                (volume_ml / 125 + heft).min(60) as u32
            },
        );
        let missed = match target {
            Target::Monster(slot) => {
                let Some(index) = self.monster_index(slot) else {
                    return Step::Idle;
                };
                self.resident_strikes_monster(id, &fighter, held, index, accuracy)
            }
            Target::Player => self.resident_strikes_survivor(id, &fighter, held, at, accuracy),
            Target::Resident(_) | Target::Vehicle { .. } => return Step::Idle,
        };
        if missed {
            cost += stumble;
        }
        // The kill may have taken the resident along.
        if self.npc(id).is_some_and(|n| n.alive()) {
            self.spend_moves(id, cost);
        }
        if self.hp == 0 && target == Target::Player {
            Step::Murder
        } else {
            Step::Acted
        }
    }

    /// Returns whether the blow missed or was dodged.
    fn resident_strikes_monster(
        &mut self,
        id: u32,
        fighter: &Fighter,
        held: Held,
        index: usize,
        accuracy: f32,
    ) -> bool {
        let now = self.elapsed_moves;
        let at = self.npc(id).expect("registered NPC").position;
        let mut rolls = self.combat_state().rolls;
        let target = &self.zombies[index];
        let def = self.monster_definition(target.kind);
        let profile = self.monster_defenses(target);
        let stats = profile.as_deref();
        let penalty = stats.map_or(0, |s| i32::from(s.size_penalty));
        let stationary = def.is_some_and(|d| d.flags.contains("IMMOBILE"));
        let plastic = def.is_some_and(|d| d.flags.contains("PLASTIC"));
        let attack = (hit_roll(&mut rolls, accuracy) as i32)
            .saturating_sub(penalty)
            .saturating_add(if stationary { 40 } else { 0 });
        let dodge = self.dodge_roll_of(target, stats, now);
        // BN says nothing of a fight between others that nobody sees. A
        // record would also wake a sleeper, even one in the next square.
        let witnessed = !self.asleep() && !self.attacker_unseen(at);
        let mut blow = AttackReport::new(
            Combatant::Resident(id),
            self.combatant(Target::Monster(target.spawn_index)),
            attack,
            dodge,
        );
        let missed = blow.result != HitResult::Hit;
        if !missed {
            let weapon = self.swing_of(fighter, held);
            let clean = hit_roll(&mut rolls, accuracy) > dodge as f32 * 1.5;
            let chance = self.critical(fighter, weapon, clean);
            let crit = rolls.uniform() < chance;
            if crit {
                blow.result = HitResult::Critical;
            }
            blow.damage = weapon.roll(
                fighter.body,
                crit,
                Some(&mut rolls),
                stats,
                None,
                &Default::default(),
            );
            if plastic {
                let bash = &mut blow.damage[0];
                bash.dealt /= 2 + rolls.below(3) as u16;
                bash.blocked = bash.raw - bash.dealt;
            }
        }
        self.combat_state().rolls = rolls;
        if missed {
            if witnessed {
                self.record_blow(blow);
            }
        } else {
            let damage = blow.impact_damage();
            blow.cap_damage(self.zombies[index].hp);
            self.resident_hits_monster(id, index, blow, damage, witnessed);
        }
        missed
    }

    fn resident_strikes_survivor(
        &mut self,
        id: u32,
        fighter: &Fighter,
        held: Held,
        at: Point,
        accuracy: f32,
    ) -> bool {
        let now = self.elapsed_moves;
        let teaches = self.combat_practice_enabled();
        let contact = crate::world::combat::Contact::Contest;
        let melee = f32::from(fighter.body.melee);
        let buffs = self.martial_bonuses(self.weapon(), now);
        let avoidance = self.survivor_avoidance(now, &buffs) * 5.0;
        let dodge = avoidance as i32;
        let mut rolls = self.combat_state().rolls;
        let attack = hit_roll(&mut rolls, accuracy) as i32;
        let mut report =
            AttackReport::new(Combatant::Resident(id), Combatant::Player, attack, dodge);
        report.unseen_attacker = self.attacker_unseen(at);
        // BN on_dodge: match strikes.rs so a tie both dodges and hits.
        let evaded = if teaches {
            (attack as f32 - avoidance) < 1.0
        } else {
            attack <= dodge
        };
        if evaded {
            let state = self.combat_state();
            state.dodges = state.dodges.saturating_add(1);
        }
        let dodged = if teaches {
            evaded
        } else {
            report.result == HitResult::Dodge && !(self.sleep_rules() && self.in_sleep_state())
        };
        if report.result != HitResult::Hit {
            self.combat_state().rolls = rolls;
            self.record_blow(report);
            if dodged {
                if teaches {
                    self.practice_dodge(contact.dodged(0, melee));
                }
                self.trigger_buffs(crate::catalog::BuffEvent::Dodge, now, now);
            }
            return true;
        }
        let weapon = self.swing_of(fighter, held);
        let clean = hit_roll(&mut rolls, accuracy) > dodge as f32 * 1.5;
        let chance = self.critical(fighter, weapon, clean);
        let crit = rolls.uniform() < chance;
        if crit {
            report.result = HitResult::Critical;
        }
        let units: Vec<DamageUnit> = weapon
            .roll(
                fighter.body,
                crit,
                Some(&mut rolls),
                None,
                None,
                &Default::default(),
            )
            .into_iter()
            .map(|row: DamageReport| DamageUnit {
                kind: row.kind,
                amount: row.raw,
                penetration: if crit && row.kind == DamageType::Cut {
                    5
                } else {
                    0
                },
            })
            .collect();
        self.combat_state().rolls = rolls;
        if teaches && dodged {
            self.practice_dodge(contact.dodged(0, melee));
            self.trigger_buffs(crate::catalog::BuffEvent::Dodge, now, now);
        }
        let part = self.roll_hit_part();
        let guard = self.incoming_guard(now, part, &units, &buffs, false);
        let part = guard.target(part);
        self.resolve_incoming(report, part, units, false, None, guard);
        if teaches {
            self.practice_failed_dodge(contact.struck(melee));
        }
        self.shock_resident_attacker(id);
        self.check_balance_on_hit(now, false, Combatant::Resident(id));
        false
    }
}

#[cfg(test)]
mod tests;
