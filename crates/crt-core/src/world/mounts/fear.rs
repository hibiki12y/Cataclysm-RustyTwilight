//! BN checks a mount's willingness before moving and its fear once per
//! calendar turn. Previews share the threat calculation without rolling.
use super::{Fingerprint, Monster, Point, Posture, World, MOVES_PER_TURN};
use crate::{
    random::Random, BodyPart, BodySite, CombatCondition, DamageType, DamageUnit, Direction,
    InjuryKind, MonsterAttitude, Side,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

const SECOND: u64 = MOVES_PER_TURN as u64;
const FALL_MOVES: u32 = 150;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FearRules {
    pub(super) rules: u64,
    rolls: Random,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    refused: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    last: Option<MountFall>,
    #[serde(skip)]
    pending: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MountFall {
    pub from: Point,
    pub to: Point,
    /// The foot and leg use the same underlying limb health pool.
    pub body_part: BodyPart,
    pub foot: bool,
    pub damage: u16,
    pub moves: u32,
}

impl Monster<'_> {
    pub(super) fn set_mount_wait(&mut self, until: u64) {
        self.timers.stash_wait = None;
        // A paused training or play session shares the ai_waiting effect.
        if let Some(task) = self.timers.pet_play.as_mut() {
            if task.total != 0 {
                task.paused = true;
                task.waiting_until = until;
                return;
            }
            self.timers.pet_play = None;
        }
        self.timers.mount_wait = (until != 0 || self.original_wait() != 0).then_some(until);
    }
}

impl World<'_> {
    pub fn enable_native_mount_fear(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.companion_rules_open()
                && self.mounted_travel_enabled()
                && self.combat_effects_enabled()
                && !self.native_mount_fear_enabled(),
            "mount fear requires a new native campaign with mounted travel"
        );
        let mut hash = Fingerprint::new();
        for def in self
            .map
            .catalog()
            .monster_definitions()
            .filter(|d| d.animal_mount())
        {
            hash.record(&(
                &def.id,
                def.fear_triggers.contains("PLAYER_CLOSE"),
                def.flags.contains("COMBAT_MOUNT"),
                &def.pet_training,
            ))?;
        }
        self.mounts.as_mut().expect("mounted travel").fear = Some(FearRules {
            rules: hash.finish(),
            rolls: Random(self.combat.0 ^ 0x6d6f_756e_7466_6561),
            refused: false,
            last: None,
            pending: 0,
        });
        if self.knocked_down() {
            self.mobility.as_mut().expect("mount rules").posture = Posture::Prone;
        }
        Ok(())
    }

    fn mount_fear(&self) -> Option<&FearRules> {
        self.mounts.as_ref()?.fear.as_ref()
    }
    fn mount_fear_mut(&mut self) -> Option<&mut FearRules> {
        self.mounts.as_mut()?.fear.as_mut()
    }
    pub fn native_mount_fear_enabled(&self) -> bool {
        self.mount_fear().is_some()
    }
    pub fn last_mount_fall(&self) -> Option<MountFall> {
        self.mount_fear()?.last
    }
    pub fn last_mount_refusal(&self) -> bool {
        self.mount_fear().is_some_and(|f| f.refused)
    }

    pub(in crate::world) fn clear_mount_fear_feedback(&mut self) {
        if let Some(fear) = self.mount_fear_mut() {
            fear.refused = false;
            fear.last = None;
        }
    }

    pub(in crate::world) fn refuse_mounted_step(&mut self) {
        self.mount_fear_mut().expect("fear rules").refused = true;
    }

    pub(in crate::world) fn take_mount_fall_delay(&mut self) -> u32 {
        self.mount_fear_mut()
            .map_or(0, |f| std::mem::take(&mut f.pending))
    }

    pub(super) fn validate_mount_feedback(&self) -> Result<()> {
        if self.last_mount_refusal() {
            ensure!(self.elapsed_moves > 0, "invalid saved mount refusal");
        }
        if let Some(fall) = self.last_mount_fall() {
            ensure!(
                self.elapsed_moves >= SECOND
                    && !self.is_riding()
                    && self.map.at(fall.from).is_some()
                    && self.map.at(fall.to).is_some()
                    && Direction::ALL
                        .into_iter()
                        .any(|d| fall.from.neighbor(d) == Some(fall.to))
                    && BodyPart::MAIN.contains(&fall.body_part)
                    && (!fall.foot || matches!(fall.body_part, BodyPart::LegL | BodyPart::LegR))
                    && fall.damage <= 20
                    && (fall.moves == FALL_MOVES || fall.moves == FALL_MOVES + MOVES_PER_TURN),
                "invalid saved mount fall"
            );
        }
        Ok(())
    }

    pub fn knocked_down(&self) -> bool {
        self.native_mount_fear_enabled()
            && self.downed_at(self.elapsed_moves)
            && (!self.is_riding()
                // An overloaded mount gives way under its rider.
                || self.in_wave(crate::world::gates::CARRY_OVERLOAD) && self.crushed_by_load())
    }

    /// BN tries to stand immediately on forced dismount. If that fails,
    /// each subsequent walking attempt is spent trying to stand again.
    pub(in crate::world) fn try_stand(&mut self) {
        let s = self.spell_survivor().expect("mobile survivor");
        let threshold = u64::from(s.dexterity) + u64::from(s.strength) / 2;
        if self.mount_fear_mut().expect("fear rules").rolls.below(41) <= threshold {
            self.remove_downed();
        }
    }

    fn fearful_mount(&self) -> Option<&Monster<'_>> {
        self.mount_fear()?;
        let m = self.ridden_animal()?;
        (m.definition?.fear_triggers.contains("PLAYER_CLOSE")
            && !m.has_monster_flag("COMBAT_MOUNT"))
        .then_some(m)
    }

    fn mounted_threat(&self, foe: &Monster<'_>, from: Point, limit: u16) -> Option<u16> {
        let distance = self.distance_to(from, foe.position);
        (distance <= limit
            && foe.hp > 0
            && foe.attitude(self.player) == MonsterAttitude::Attack
            && self.can_see(foe.position))
        .then_some(distance)
    }

    /// Movement and terrain are checked independently of the mount's fear.
    pub fn mount_will_move(&self, dest: Point) -> bool {
        self.mount_will_move_from(self.player, dest)
    }

    pub(in crate::world) fn mount_will_move_from(&self, from: Point, dest: Point) -> bool {
        self.fearful_mount().is_none()
            || !self.zombies.iter().any(|foe| {
                self.mounted_threat(foe, from, 15)
                    .is_some_and(|d| self.distance_to(dest, foe.position) < d)
            })
    }

    /// Return the percentage chance for one visible hostile monster.
    /// BN divides by tack and empathy before deducting stats and skills.
    pub fn mount_spook_chance(&self, foe: &Monster<'_>) -> f64 {
        let Some(m) = self.fearful_mount() else {
            return 0.;
        };
        let Some(distance) = self.mounted_threat(foe, self.player, 10) else {
            return 0.;
        };
        let Some(s) = self.spell_survivor() else {
            return 0.;
        };
        let mut chance = 11. - f64::from(distance);
        // Larger sizes have a smaller accuracy penalty.
        if foe
            .definition
            .or_else(|| self.monster_definition(foe.kind))
            .is_some_and(|d| {
                d.combat.size_penalty <= m.definition.expect("mount").combat.size_penalty
            })
        {
            chance *= 2.;
        }
        if m.saddled() {
            chance /= 2.;
        }
        if self.has_mutation("ANIMALEMPATH") {
            chance /= 2.;
        }
        if self.has_mutation("ANIMALEMPATH2") {
            chance /= 4.;
        }
        chance -= 0.25 * f64::from(s.dexterity);
        chance -= 0.1 * f64::from(s.strength);
        chance -= 0.075 * f64::from(self.skill("survival"));
        chance -= 0.075 * f64::from(self.skill("driving"));
        chance.max(0.)
    }

    pub(super) fn wait_after_dismount(&mut self, now: u64) {
        if self.native_mount_fear_enabled() {
            if let Some(i) = self.ridden_index() {
                self.zombies[i].set_mount_wait(now.saturating_add(5 * SECOND));
            }
        }
    }

    pub(in crate::world) fn validate_mount_wait(&self, m: &Monster<'_>) -> Result<()> {
        if let Some(until) = m.timers.mount_wait {
            ensure!(
                self.native_mount_fear_enabled()
                    && (m.is_animal_mount() || self.native_companions_enabled() && m.is_mech())
                    && self.elapsed_moves > 0
                    && (until == 0 && m.original_wait() != 0
                        || until >= 5 * SECOND
                            && until <= self.elapsed_moves.saturating_add(5 * SECOND))
                    && m.timers.pet_play.is_none(),
                "invalid saved mount wait"
            );
        }
        Ok(())
    }

    pub(in crate::world) fn check_mount_spook(&mut self, now: u64) {
        if self.fearful_mount().is_none() {
            return;
        }
        for index in 0..self.zombies.len() {
            let chance = self.mount_spook_chance(&self.zombies[index]);
            if chance > 0.
                && self.mount_fear_mut().expect("fear rules").rolls.uniform() * 100. < chance
            {
                self.fall_from_mount(now);
                break;
            }
        }
    }

    fn fall_dodge(&self, now: u64) -> u16 {
        let Some(s) = self.spell_survivor() else {
            return 0;
        };
        let buffs = self.martial_bonuses(self.weapon(), now);
        let skill = self.cqb_skill("dodge");
        let mut dodge = (f32::from(s.dexterity) / 4.
            + f32::from(skill)
            + buffs.dodge
            + self.mutation_effects().dodge_modifier
            // The cached penalty still applies during forced_dismount.
            - self.mounted_dodge_penalty() as f32
            - self.combat_accuracy_penalty(now)
            - self.dodge_burden()
            - self.timed_fight(now).dodge)
            .max(0.);
        dodge *= (s.stamina_ratio(self.stamina_max()) * 2.).min(1.);
        if self.grabbed() {
            dodge *= 0.75;
        }
        let bonus_dodge = self.relic_bonus_dodges();
        if let Some(combat) = self
            .combat_rules
            .as_ref()
            .filter(|c| c.dodge_turn == now / SECOND)
        {
            dodge -= 2.
                * combat
                    .dodges
                    .saturating_sub((buffs.dodges + bonus_dodge).max(0) as u32)
                    as f32;
        }
        dodge.max(0.) as u16
    }

    fn fall_damage(&mut self, part: BodyPart, foot: bool, raw: u16) -> u16 {
        if raw == 0 || self.effect_feather_fall() {
            return 0;
        }
        let mut unit = DamageUnit {
            kind: DamageType::Bash,
            amount: raw,
            penetration: 0,
        };
        let mut incoming = raw;
        if self.combat_enabled() {
            let worn = if foot {
                let side = if part == BodyPart::LegL {
                    Side::Left
                } else {
                    Side::Right
                };
                let mut rolls = self.combat_state().armor;
                let worn = self.protect_layers(&mut unit, 100, &mut rolls, |armor, _| {
                    armor.covers_foot(side).then(|| armor.coverage_foot(side))
                });
                self.combat_state().armor = rolls;
                worn
            } else {
                self.protect(part, &mut unit, None, 100)
            };
            incoming = raw.saturating_add(worn.added);
            if self.natural_body() {
                let site = match (foot, part) {
                    (true, BodyPart::LegL) => BodySite::FootL,
                    (true, _) => BodySite::FootR,
                    _ => part.into(),
                };
                let left = self.passive_protect(site, part, &unit, worn.left, 100);
                unit.amount = left as u16;
            } else {
                self.implant_protect(part, &mut unit, 100);
                self.shell_protect(part, &mut unit, 100);
                unit.mitigate(u32::from(self.mutation_armor(unit.kind)));
                unit.mitigate(self.current_bonuses().damage(unit.kind).armor.max(0) as u32);
            }
        }
        let prevented = incoming.saturating_sub(unit.amount);
        self.blocked_damage = self.blocked_damage.saturating_add(prevented);
        self.last_hit = Some((part, prevented));
        let before = self.damage_taken;
        self.receive_damage(part, unit.amount, InjuryKind::Bash);
        self.damage_taken.saturating_sub(before)
    }

    fn fall_from_mount(&mut self, now: u64) {
        let from = self.player;
        let landings: Vec<_> = Direction::ALL
            .into_iter()
            .filter_map(|d| from.neighbor(d))
            .filter(|&p| self.free_square(p) && !self.deep(p))
            .collect();
        // A boxed-in pair cannot be separated without an invalid overlap.
        if landings.is_empty() {
            return;
        }
        self.drop_furniture_grip();
        let dodge = self.fall_dodge(now);
        let rolls = &mut self.mount_fear_mut().expect("fear rules").rolls;
        let to = landings[rolls.below(landings.len() as u64) as usize];
        let raw = (1 + rolls.below(20) as u16)
            .saturating_sub(dodge.saturating_add(rolls.below(u64::from(dodge) + 1) as u16));
        let hit = 1 + rolls.below(10);
        let body_part = match hit {
            1..=4 => {
                if rolls.below(2) == 0 {
                    BodyPart::LegL
                } else {
                    BodyPart::LegR
                }
            }
            5..=7 => {
                if rolls.below(2) == 0 {
                    BodyPart::ArmL
                } else {
                    BodyPart::ArmR
                }
            }
            8..=9 => BodyPart::Torso,
            _ => BodyPart::Head,
        };
        self.wait_after_dismount(now);
        self.release_mount();
        self.running = false;
        self.mobility.as_mut().expect("mount rules").posture = Posture::Standing;
        self.reset_aim();
        // BN setpos does not perform a walking action or automatically
        // pick up the items on the square where the rider landed.
        self.player = to;
        self.rider_scent(from);
        self.invalidate_visibility();
        let speed = self.speed();
        let foot = hit == 1;
        let damage = self.fall_damage(body_part, foot, raw);
        self.inflict(CombatCondition::Downed, now, super::FALL_DOWN_SECONDS);
        let mut moves = FALL_MOVES;
        if self.downed_at(now) {
            self.try_stand();
            moves += MOVES_PER_TURN;
        }
        let state = self.mount_fear_mut().expect("fear rules");
        state.last = Some(MountFall {
            from,
            to,
            body_part,
            foot,
            damage,
            moves,
        });
        state.pending = crate::world::movement::elapsed_at_speed(moves, speed);
    }
}

#[cfg(test)]
mod tests {
    use crate::{BodyPart, Catalog, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    /// Checks: a fall that a relic makes worse counts nothing as blocked. Why:
    /// ARMOR may be positive, and the damage then exceeds the fall. How: a
    /// fall on the body and one on a foot with ARMOR_BASH +10.
    #[test]
    fn a_relic_can_make_a_fall_worse() {
        let records = json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"GENERIC","id":"charm","relic_data":{"passive_effects":[
                {"values":[{"value":"ARMOR_BASH","add":10}]}]}}
        ]);
        let data = Catalog::from_json(&records.to_string()).unwrap();
        let map: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
        let mut w = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        let charm = data.item_kind("charm").unwrap();
        w.place_item(Point { x: 1, y: 0 }, charm, 1).unwrap();
        w.apply(crate::Action::Step(crate::Direction::East));
        let id = w.instances().next().expect("charm").id;
        w.apply(crate::Action::Pickup(id));
        for (part, foot) in [(BodyPart::Torso, false), (BodyPart::LegL, true)] {
            assert_eq!(w.fall_damage(part, foot, 5), 15);
            assert_eq!(w.last_hit_blocked(), 0);
        }
    }
}
