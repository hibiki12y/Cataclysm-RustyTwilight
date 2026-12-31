//! How a resident defends: the dodge of BN's person, the clothes over the
//! struck part, and the bleeding of deep cuts.
//!
//! The dodge is a quarter of the dexterity and the skill, less what the
//! clothes hinder. Each dodge after the first of a turn costs 2 points. A
//! resident who bleeds loses one point of the part in 1 turn of 36, 18 or 12.
//! The draw of a turn depends only on the campaign, the resident, the part and
//! the turn, so long and short waits bleed alike.
use super::features::{Case, Feature};
use super::{
    body::{Affliction, Parts, Profile, ResidentPart, PARTS},
    teachers::Distribution,
    World,
};
use crate::{
    random::Random,
    world::{
        combat::{wear, Target},
        gates,
    },
    ArmorProfile, AttackReport, BodyPart, Combatant, DamageReport, DamageType, DamageUnit,
    HitResult, MOVES_PER_TURN,
};
use anyhow::{ensure, Result};
pub(in crate::world) use rules::{bleeds, Swing};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const DEXTERITY_SALT: u64 = 0x6e70_635f_6465_7874;
const BLEED_SALT: u64 = 0x6e70_635f_626c_6565;
const BLEED: &str = "bleed";

/// What a fight left with a resident.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Defense {
    /// A turn and the number of dodges in it. Left out when that turn is over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dodges: Option<(u64, u32)>,
    /// Garments that fell apart on the body.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ruined: Vec<u64>,
}

pub(super) const DEFENSE: Feature = Feature {
    name: "defense",
    wave: gates::NPC_DEFENSE,
    check: Some(check),
    gear: |npc, gear| {
        if let Some(defense) = &npc.features.defense {
            gear.worn.retain(|id| !defense.ruined.contains(id));
            gear.carried.retain(|id| !defense.ruined.contains(id));
        }
    },
    pass: |w, id, _| w.recover(id),
    ..Feature::NONE
};

fn check(case: &Case<'_, '_>) -> Result<()> {
    let Some(state) = &case.npc.features.defense else {
        return Ok(());
    };
    let turn = case.world.elapsed_moves / u64::from(MOVES_PER_TURN);
    let dodges = state.dodges.map_or(true, |(t, n)| t <= turn && n > 0);
    let started = case.start.and_then(|npc| npc.gear.as_ref());
    let ruined = state.ruined.iter().enumerate().all(|(i, &id)| {
        !state.ruined[..i].contains(&id)
            && (started.is_some_and(|gear| {
                gear.worn.contains(&id)
                    || gear.carried.contains(&id)
                        && case
                            .npc
                            .features
                            .kit
                            .as_ref()
                            .is_some_and(|kit| kit.worn.is_some())
            }) || case.late_gear_loss(id))
            && case.world.cargo_item(id).is_none()
            && case.world.instance(id).is_none()
    });
    ensure!(
        case.world.combat_enabled()
            && case.npc.alive()
            && *state != Defense::default()
            && dodges
            && ruined,
        "invalid resident defense"
    );
    Ok(())
}

/// The part of the body on which an effect on `part` costs health.
fn pool(part: &str) -> BodyPart {
    match part {
        "head" | "eyes" | "mouth" => BodyPart::Head,
        "arm_l" | "hand_l" => BodyPart::ArmL,
        "arm_r" | "hand_r" => BodyPart::ArmR,
        "leg_l" | "foot_l" => BodyPart::LegL,
        "leg_r" | "foot_r" => BodyPart::LegR,
        _ => BodyPart::Torso,
    }
}

/// The dexterity of a class. An imported person has the saved number.
#[derive(Clone, Debug, Serialize)]
pub(super) enum Dexterity {
    Class(Option<Distribution>),
    Saved(u8),
}

impl Dexterity {
    pub(super) fn class(row: &Value) -> Self {
        Self::Class(Distribution::read(&row["bonus_dex"]))
    }

    pub(super) fn plain(&self) -> bool {
        matches!(self, Self::Class(None))
    }

    /// BN rolls `dice(4, 3)` and adds the bonus of the class. The roll comes
    /// from its own seed, so it is the same at every call and after a reload.
    fn value(&self, seed: u64) -> i32 {
        match self {
            Self::Saved(value) => i32::from(*value),
            Self::Class(bonus) => {
                let mut rolls = Random(seed);
                let dice: i32 = (0..4).map(|_| 1 + rolls.below(3) as i32).sum();
                let bonus = bonus.as_ref().and_then(|b| b.roll(&mut rolls));
                dice.saturating_add(bonus.unwrap_or(0)).max(0)
            }
        }
    }
}

impl World<'_> {
    /// Whether residents dodge, wear armor and bleed.
    pub(in crate::world) fn residents_defend(&self) -> bool {
        self.in_wave(gates::NPC_DEFENSE) && self.combat_enabled()
    }

    /// The dexterity that serves every blow and dodge of a resident.
    pub(in crate::world) fn resident_dexterity(&self, id: u32) -> i32 {
        let (Some(c), Some(npc)) = (self.community.as_ref(), self.npc(id)) else {
            return 8;
        };
        let class = c.data.templates().get(&npc.template).map(|t| &t.class);
        let Some(class) = class.and_then(|class| c.data.classes().get(class)) else {
            return 8;
        };
        if npc.zapped(self.elapsed_moves) {
            return 0;
        }
        if let Some(own) = npc.stand_dexterity() {
            return own.into();
        }
        let seed = c.teacher_seed.unwrap_or(0);
        class
            .dexterity
            .value(seed ^ DEXTERITY_SALT ^ u64::from(npc.id))
    }

    /// The dodge of a resident at this moment.
    pub(in crate::world) fn resident_dodge(&self, id: u32) -> f32 {
        self.resident_agility(id, self.elapsed_moves)
    }

    /// dexterity / 4 + dodge skill - encumbrance, not below zero. Under the
    /// rules of this package also the traits, sleep, snares and the dodges of
    /// this turn (BN `Character::get_dodge`).
    pub(in crate::world) fn resident_agility(&self, id: u32, now: u64) -> f32 {
        let (Some(c), Some(npc)) = (self.community.as_ref(), self.npc(id)) else {
            return 0.0;
        };
        if c.data
            .templates()
            .get(&npc.template)
            .and_then(|t| c.data.classes().get(&t.class))
            .is_none()
        {
            return 0.0;
        }
        if npc.zapped(now) {
            return 0.0;
        }
        let seed = c.teacher_seed.unwrap_or(0);
        let dexterity = self.resident_dexterity(id);
        // One level serves lessons and fights.
        let skill = c
            .skill_levels(npc, seed)
            .and_then(|mut levels| levels.find(|&(skill, _, _)| skill == "dodge"))
            .map_or(0, |(_, _, level)| level);
        let burden = |part| {
            npc.gear
                .iter()
                .flat_map(|gear| &gear.worn)
                .filter_map(|&worn| {
                    let armor = self.armor_stats(self.cargo_item(worn)?.kind)?;
                    let part = armor.encumbrance_on(part);
                    let sewn = self.clothing_mod_stats(worn).encumbrance.round() as i32;
                    Some(if part == 0 {
                        0
                    } else {
                        part.saturating_add_signed(sewn)
                    })
                })
                .sum::<u32>()
        };
        let mut agility = rules::Agility {
            dexterity,
            skill,
            legs: burden(BodyPart::LegL) + burden(BodyPart::LegR),
            torso: burden(BodyPart::Torso),
            ..rules::Agility::default()
        };
        if self.residents_defend() {
            let profile = npc.profile();
            let lasting = |wanted: &[&str]| {
                profile
                    .into_iter()
                    .flat_map(|p| &p.afflictions)
                    .any(|a| wanted.contains(&a.id.as_str()) && a.lasts(now))
            };
            if npc.needs.sleeping || lasting(&["sleep", "lying_down", "npc_suspend", "narcosis"]) {
                return 0.0;
            }
            agility.snared = lasting(&["beartrap", "lightsnare", "heavysnare"]);
            agility.traits = profile
                .into_iter()
                .flat_map(|p| &p.mutations)
                .filter(|(_, m)| m.current)
                .filter_map(|(name, _)| self.map.catalog().mutation(name))
                .map(|m| m.effects.dodge_modifier)
                .sum::<f32>()
                .floor() as i32;
            let turn = now / u64::from(MOVES_PER_TURN);
            agility.dodged = npc
                .features
                .defense
                .as_ref()
                .and_then(|d| d.dodges)
                .filter(|&(t, _)| t == turn)
                .map_or(0, |(_, n)| n);
        }
        if self.in_wave(crate::world::gates::SM_SKATE_BALANCE) {
            agility.skates = self.resident_wears_flag(id, "ROLLER_INLINE")
                || self.resident_wears_flag(id, "ROLLER_QUAD")
                || self.resident_wears_flag(id, "ROLLER_ONE");
            agility.skater = self.resident_has_trait(id, "PROF_SKATER");
        }
        rules::agility(&agility)
    }

    pub(in crate::world) fn resident_wears_flag(&self, id: u32, flag: &str) -> bool {
        self.npc(id)
            .and_then(|npc| npc.gear.as_ref())
            .is_some_and(|gear| gear.worn.iter().any(|&w| self.instance_has_flag(w, flag)))
    }

    pub(in crate::world) fn resident_has_trait(&self, id: u32, trait_id: &str) -> bool {
        self.npc(id)
            .and_then(super::Npc::profile)
            .is_some_and(|p| p.mutations.get(trait_id).is_some_and(|m| m.current))
    }

    /// BN `Character::on_hit` balance check for residents hit in melee.
    fn check_resident_balance_on_hit(
        &mut self,
        id: u32,
        now: u64,
        witnessed: bool,
        attacker: Combatant,
    ) {
        if !self.in_wave(crate::world::gates::SM_SKATE_BALANCE)
            || !self.npc(id).is_some_and(super::Npc::alive)
            || self.is_hallu_npc_id(id)
        {
            return;
        }
        let downed = self
            .resident_ails(id)
            .contains_key(&super::ResidentAil::Downed)
            || self.npc(id).and_then(super::Npc::profile).is_some_and(|p| {
                p.afflictions
                    .iter()
                    .any(|a| a.id == "downed" && a.lasts(now))
            });
        if downed {
            return;
        }
        let Some(at) = self.npc(id).map(|n| n.position) else {
            return;
        };
        let in_skater_vehicle =
            self.npc_in_vehicle(id) && self.vehicle_mount_flag(at, "SEAT_REQUIRES_BALANCE");
        if !self.resident_wears_flag(id, "REQUIRES_BALANCE") && !in_skater_vehicle {
            return;
        }
        let mut rolls: i32 = 4;
        if self.resident_wears_flag(id, "ROLLER_ONE") && !in_skater_vehicle {
            rolls += 2;
        }
        if self.resident_has_trait(id, "PROF_SKATER") {
            rolls -= 1;
        }
        if self.resident_has_trait(id, "DEFT") {
            rolls -= 1;
        }
        let strength = self.npc(id).map_or(8, |n| n.strength);
        let stability = f32::from(self.resident_skill(id, "melee"))
            + f32::from(strength)
            + f32::from(self.resident_perception(id)) / 3.0
            + self.resident_dexterity(id) as f32 / 4.0;
        let rolled: u64 = (0..rolls.max(0))
            .map(|_| 1 + self.combat_state().rolls.below(10))
            .sum();
        if stability < rolled as f32 {
            if witnessed {
                if let Some(name) = self.npc(id).map(|n| n.name.clone()) {
                    self.tell_news(crate::WorldNews::LostBalance { who: Some(name) });
                }
            }
            if in_skater_vehicle {
                self.fling_for_balance(Target::Resident(id), now, attacker);
            }
            self.afflict_resident(id, super::ResidentAil::Downed, 2);
        }
    }

    /// Weighs one melee attack against a resident, spends a dodge and picks
    /// the struck part. `attack` is the hit roll and `size` the melee size
    /// penalty of the attacker. BN `Creature::deal_melee_attack`.
    pub(in crate::world) fn face(
        &mut self,
        id: u32,
        attacker: Combatant,
        attack: i32,
        size: i16,
        now: u64,
    ) -> AttackReport {
        let dodge = self.resident_agility(id, now) * 5.0;
        let defender = self.combatant(Target::Resident(id));
        let mut report = AttackReport::new(attacker, defender, attack, dodge.floor() as i32);
        // BN cuts the spread towards zero, so a narrow hit is also a dodge.
        if attack <= dodge.ceil() as i32 {
            let turn = now / u64::from(MOVES_PER_TURN);
            let state = self
                .npc_mut(id)
                .features
                .defense
                .get_or_insert_with(Default::default);
            let spent = state.dodges.filter(|&(t, _)| t == turn).map_or(0, |d| d.1);
            state.dodges = Some((turn, spent.saturating_add(1)));
        }
        if report.result == HitResult::Hit {
            let spread = (attack as f32 - dodge) as i32;
            let ticket = self.combat_state().rolls.uniform();
            let table = self.map.catalog().hit_table();
            report.part = Some(rules::pick_part(table, size, spread.max(0), ticket));
        }
        report
    }

    /// A monster attacks a resident beside it. It has paid its moves.
    pub(in crate::world) fn strike_resident(&mut self, index: usize, id: u32, now: u64) {
        let actor = &self.zombies[index];
        let from = actor.position;
        let def = self.monster_definition(actor.kind);
        let kind = actor.kind.id().to_owned();
        let accuracy = def.map_or(0.0, |d| actor.trained_melee(d.combat.melee_skill))
            + self.condition_hit(actor, now);
        let stats = actor.melee_stats();
        if stats.melee_dice == 0 {
            return;
        }
        let disarmed = actor.disarmed();
        let size = self.monster_defenses(actor).map_or(0, |s| s.size_penalty);
        let savage = def.is_some_and(|d| d.flags.contains("BLEED"));
        if self.npc(id).is_some_and(|n| self.is_ally(n)) {
            self.mark_struck(index);
        }
        let attack =
            crate::world::combat::hit_roll(&mut self.combat_state().rolls, accuracy) as i32;
        // BN rolls the damage also for a miss.
        let bash = self.roll_melee_dice(stats);
        let mut report = self.face(id, Combatant::Monster(kind), attack, size, now);
        report.unseen_attacker = self.attacker_unseen(from);
        // BN tells nothing of a fight that nobody sees, and a record would
        // also wake a sleeper.
        let at = self.npc(id).expect("target").position;
        let witnessed = !self.asleep() && !(report.unseen_attacker && self.attacker_unseen(at));
        if report.result == HitResult::Hit {
            let swings = Swing::of_monster(def, bash, disarmed);
            self.hit_resident_swings(id, report, swings, savage, witnessed, now);
        } else if witnessed {
            self.record_blow(report);
        }
    }

    /// A melee hit with a part: armor, bleeding, health. Returns the loss.
    pub(in crate::world) fn hit_resident_swings(
        &mut self,
        id: u32,
        mut report: AttackReport,
        mut swings: Vec<Swing>,
        savage: bool,
        witnessed: bool,
        now: u64,
    ) -> u16 {
        if self.vanish_hallu_npc(id) {
            if witnessed {
                self.record_blow(report);
            }
            return 0;
        }
        let part = report.part.expect("struck part");
        let shock = if report.attacker == Combatant::Player && report.mutation.is_none() {
            self.shock_swing(&mut swings, report.retaliation)
        } else {
            None
        };
        report.damage = self.resident_guard(id, part, swings);
        let lost = self.wound(id, &mut report, savage, now);
        let attacker = report.attacker.clone();
        if let Some(cost) = shock {
            self.finish_shock(cost, &report, None);
        }
        self.check_resident_balance_on_hit(id, now, witnessed, attacker);
        self.release_dead_riders();
        if witnessed {
            self.record_blow(report);
        }
        lost
    }

    /// Every swing against every garment over the part, outermost first.
    fn resident_guard(&mut self, id: u32, part: BodyPart, swings: Vec<Swing>) -> Vec<DamageReport> {
        let layers = self.garments_over(id, part);
        let mut rows = Vec::with_capacity(swings.len());
        for mut swing in swings {
            let raw = swing.value();
            for &(worn, coverage, profile) in layers.iter().rev() {
                self.garment_guard(id, worn, coverage, profile, &mut swing);
            }
            let dealt = swing.value();
            rows.push(DamageReport {
                kind: swing.kind,
                raw,
                blocked: raw.saturating_sub(dealt),
                dealt,
                flared: crate::world::Flared::None,
            });
        }
        rows
    }

    /// The wear of one hit, and the end of a garment past its last step.
    pub(in crate::world) fn wear_resident(
        &mut self,
        id: u32,
        worn: u64,
        profile: ArmorProfile,
        unit: DamageUnit,
    ) {
        let reinforced = self.garment_reinforced(worn);
        let mut rolls = self.combat_state().armor;
        let steps = wear(&mut rolls, profile, unit, reinforced);
        self.combat_state().armor = rolls;
        if steps == 0 {
            return;
        }
        let damage = self.cargo_damage(worn).expect("worn garment");
        let damage = damage.saturating_add(self.absorb_reinforcement(worn, steps));
        if damage <= profile.max_damage {
            self.set_cargo_damage(worn, damage);
            return;
        }
        let npc = self.npc_mut(id);
        let at = npc.position;
        if let Some(gear) = &mut npc.gear {
            gear.worn.retain(|&other| other != worn);
            if gear.ids().next().is_none() {
                npc.gear = None;
            }
        }
        if !npc.forget_ruined_garment(worn) && !npc.exchanged() {
            npc.features
                .defense
                .get_or_insert_with(Default::default)
                .ruined
                .push(worn);
        }
        self.refresh_companion_layers(id);
        self.destroy_cargo_item(worn, at);
    }

    /// What a blow does after the armor: bleeding, then health. The rows are
    /// not capped yet: BN decides on the bleeding before the health of the
    /// part limits the loss. Returns the loss.
    pub(in crate::world) fn wound(
        &mut self,
        id: u32,
        report: &mut AttackReport,
        savage: bool,
        now: u64,
    ) -> u16 {
        let part = report.part.expect("struck part");
        self.give_parts(id);
        let immune = self
            .npc(id)
            .and_then(|n| n.profile())
            .into_iter()
            .flat_map(|p| &p.mutations)
            .filter(|(_, m)| m.current)
            .filter_map(|(name, _)| self.map.catalog().mutation(name))
            .any(|m| m.bleed_resist);
        if !immune {
            for row in &report.damage {
                for _ in 0..bleeds(row.kind, row.dealt) {
                    let seconds = 60 * (1 + self.injury_rolls.below(u64::from(row.dealt)) as u32);
                    self.start_bleeding(id, part, seconds, now);
                }
            }
            let total = report.impact_damage();
            let sharp = report
                .damage
                .iter()
                .any(|r| matches!(r.kind, DamageType::Cut | DamageType::Stab) && r.dealt > 0);
            if savage && total > 6 && sharp {
                self.start_bleeding(id, part, 360, now);
            }
        }
        let lost = report.cap_damage(self.npc(id).expect("target").part_hp(part));
        self.hurt_part(id, part, lost);
        lost
    }

    /// Health per part from the first blow that has a part, as BN's person.
    fn give_parts(&mut self, id: u32) {
        let npc = self.npc_mut(id);
        if !npc.alive() || npc.profile().is_some_and(|p| p.parts.is_some()) {
            return;
        }
        let (hp, max) = (npc.hp, npc.max_hp());
        let mut parts = [ResidentPart {
            hp: max,
            max,
            broken: false,
        }; 6];
        parts[BodyPart::Torso.main_index()].hp = hp;
        npc.features
            .profile
            .get_or_insert_with(Box::<Profile>::default)
            .parts = Some(Parts::new(parts));
    }

    /// BN `add_effect( bleed, .. )`: the time adds up and the level rises.
    fn start_bleeding(&mut self, id: u32, part: BodyPart, seconds: u32, now: u64) {
        // The turns before this wound count with the old level.
        self.bleed(id, now);
        let data = self.map.catalog();
        if data.effect_kind(BLEED).is_none() {
            return;
        }
        let rules = data.injury_rules();
        let on = part.main().id();
        let npc = self.npc_mut(id);
        if !npc.alive() {
            return;
        }
        let list = &mut npc
            .features
            .profile
            .get_or_insert_with(Box::<Profile>::default)
            .afflictions;
        let found = list.binary_search_by(|a| (a.id.as_str(), a.part.as_str()).cmp(&(BLEED, on)));
        match found {
            Ok(i) => {
                let a = &mut list[i];
                let age = if a.permanent { 0 } else { a.age(now) };
                let mut left = a
                    .seconds
                    .saturating_sub(u32::try_from(age).unwrap_or(u32::MAX));
                rules.add_bleed(&mut a.intensity, &mut left, seconds);
                a.seconds = left.min(i32::MAX as u32);
                a.start = now;
            }
            Err(i) => {
                let (mut intensity, mut left) = (0, 0);
                rules.add_bleed(&mut intensity, &mut left, seconds);
                list.insert(
                    i,
                    Affliction {
                        id: BLEED.into(),
                        part: on.into(),
                        start: now,
                        seconds: left,
                        intensity,
                        permanent: false,
                    },
                );
            }
        }
    }

    /// Lose the blood of all whole turns up to now.
    fn bleed(&mut self, id: u32, now: u64) {
        let seed = self
            .community
            .as_ref()
            .and_then(|c| c.teacher_seed)
            .unwrap_or(0);
        let turn = u64::from(MOVES_PER_TURN);
        let mut at = 0;
        while let Some(a) = self
            .npc(id)
            .and_then(|n| n.profile())
            .and_then(|p| p.afflictions.get(at))
        {
            let index = at;
            at += 1;
            if a.id != BLEED {
                continue;
            }
            let age = a.age(now);
            let turns = if a.permanent {
                age
            } else {
                age.min(u64::from(a.seconds))
            };
            let code = PARTS.iter().position(|&p| p == a.part).unwrap_or(0) as u64;
            let key = BLEED_SALT ^ seed ^ u64::from(id) << 48 ^ code << 40;
            let odds = 36 / u64::from(a.intensity.clamp(1, 3));
            let first = a.start / turn + 1;
            let lost = (first..first + turns)
                .filter(|&t| Random(key ^ t).below(odds) == 0)
                .count();
            let part = pool(&a.part);
            let profile = self.npc_mut(id).features.profile.as_mut();
            let a = &mut profile.expect("bleeding").afflictions[index];
            a.start += turns * turn;
            if !a.permanent {
                a.seconds -= turns as u32;
            }
            for _ in 0..lost {
                // One hit per bleed event keeps a long wait and short waits
                // identical for pain and dressings (BN `eff_fun_bleed`).
                self.feel_resident_pain(id, 1);
                self.hurt_part(id, part, 1);
                if !self.npc(id).is_some_and(|n| n.alive()) {
                    self.release_dead_riders();
                    return;
                }
            }
        }
    }

    /// Time has passed: forget old dodges and lose blood.
    fn recover(&mut self, id: u32) {
        if !self.residents_defend() {
            return;
        }
        let turn = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        let npc = self.npc_mut(id);
        if let Some(state) = &mut npc.features.defense {
            state.dodges = state.dodges.filter(|&(t, _)| t >= turn);
            if *state == Defense::default() {
                npc.features.defense = None;
            }
        }
        self.bleed(id, self.elapsed_moves);
    }
}

mod rules;
#[cfg(test)]
mod tests;
