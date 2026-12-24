//! Monster `special_when_hit` reactions: `RETURN_FIRE` and `REVENGE_AGGRO`.
//!
//! Matches BN `src/mondefense.cpp:mdefense::return_fire` and
//! `mdefense::revenge_aggro`. Strictly gated on `gates::COMBAT_HIT_REACTIONS`.
//! `ZAPBACK` and `ACIDSPLASH` keep their existing path and RNG order in
//! `world/combat/armor.rs`.

use super::{Combatant, Target};
use crate::{world::gates, MonsterAttitude, Point, World};

/// Range in squares within which `REVENGE_AGGRO` rallies friendly allies.
const REVENGE_RANGE: u16 = 40;
/// Alert sound volume emitted when a monster engages return fire.
const RETURN_FIRE_VOLUME: u8 = 80;
/// Blind-fire dispersion added by BN `mdefense::return_fire`.
const BLIND_FIRE_DISPERSION: u16 = 150;

/// Describes the attacker that struck a monster, for `special_when_hit` reactions.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct HitOrigin {
    pub(in crate::world) at: Point,
    pub(in crate::world) is_player: bool,
    pub(in crate::world) target: Option<Target>,
}

impl HitOrigin {
    pub(in crate::world) fn from_attacker(
        world: &World<'_>,
        attacker: &Combatant,
        trajectory_origin: Option<Point>,
    ) -> Option<Self> {
        match attacker {
            Combatant::Player => Some(Self {
                at: world.player,
                is_player: true,
                target: Some(Target::Player),
            }),
            Combatant::Monster(_) => {
                let at = trajectory_origin?;
                let target = world
                    .zombies
                    .iter()
                    .find(|m| m.position == at)
                    .map(|m| Target::Monster(m.spawn_index));
                Some(Self {
                    at,
                    is_player: false,
                    target,
                })
            }
            _ => None,
        }
    }
}

impl World<'_> {
    /// Run `RETURN_FIRE` (on damaging projectile hits) and `REVENGE_AGGRO`
    /// (on any hit) for a monster identified by `slot`.
    pub(in crate::world) fn monster_hit_reaction(
        &mut self,
        slot: usize,
        origin: HitOrigin,
        dealt_damage: u32,
        projectile: bool,
        now: u64,
    ) {
        if !self.in_wave(gates::COMBAT_HIT_REACTIONS) || !self.combat_enabled() {
            return;
        }
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let kind = self.zombies[index].kind;
        let Some(def) = self.monster_definition(kind) else {
            return;
        };
        let (return_fire, revenge_aggro) = (def.combat.return_fire, def.combat.revenge_aggro);
        if return_fire.is_none() && revenge_aggro.is_none() {
            return;
        }
        if projectile && dealt_damage > 0 {
            if let Some(chance) = return_fire {
                self.try_return_fire(slot, chance, origin, now);
            }
        }
        if let Some(chance) = revenge_aggro {
            self.try_revenge_aggro(slot, chance, origin, now);
        }
    }

    /// BN `mdefense::return_fire`: if the monster cannot see its attacker and
    /// carries a loaded firearm in range, emit an alert noise and fire one
    /// round back blindly.
    fn try_return_fire(&mut self, slot: usize, chance: u8, origin: HitOrigin, now: u64) {
        let Some(defender) = origin.target else {
            return;
        };
        if self.combat_state().rolls.below(101) > u64::from(chance) {
            return;
        }
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let actor = &self.zombies[index];
        if actor.hp == 0 || actor.timers.disarmed {
            return;
        }
        // BN: no return fire if attacker is already seen.
        if self.sees_actor_at(actor, origin.at, 100, now) {
            return;
        }
        let dist = self.distance_to(actor.position, origin.at);
        if dist == 0 {
            return;
        }
        let ammo = actor.ammunition().into_owned();
        let chosen = self.firearms(actor).iter().find_map(|gun| {
            if actor.gun_clock(&gun.id).disabled {
                return None;
            }
            let (round, available) = gun.loaded(&ammo)?;
            if round.shot.range < dist || available < u32::from(gun.ammo_per_shot) {
                return None;
            }
            Some((gun, round))
        });
        let Some((gun, round)) = chosen else {
            return;
        };
        let (actor_pos, kind) = (self.zombies[index].position, self.zombies[index].kind);
        let mut updated = ammo;
        if let Some(count) = updated.get_mut(&round.id) {
            *count -= u32::from(gun.ammo_per_shot);
            if *count == 0 {
                updated.remove(&round.id);
            }
        }
        self.zombies[index].set_ammunition(updated);
        self.monster_noise(kind, actor_pos, RETURN_FIRE_VOLUME, now);
        self.fire_retaliation(index, defender, gun, round, now, BLIND_FIRE_DISPERSION);
    }

    /// BN `mdefense::revenge_aggro`: rally friendly allies within 40 squares
    /// by raising their anger and morale to at least 100 and directing hostile
    /// allies toward the attacker's square.
    pub(in crate::world) fn try_revenge_aggro(
        &mut self,
        slot: usize,
        chance: u8,
        origin: HitOrigin,
        now: u64,
    ) -> usize {
        if self.combat_state().rolls.below(101) > u64::from(chance) {
            return 0;
        }
        let Some(index) = self.monster_index(slot) else {
            return 0;
        };
        let center = self.zombies[index].position;
        let faction = self
            .monster_definition(self.zombies[index].kind)
            .map(|d| d.default_faction.clone())
            .unwrap_or_default();
        if faction.is_empty() {
            return 0;
        }
        let mut aggroed = 0;
        for i in 0..self.zombies.len() {
            let ally_pos = self.zombies[i].position;
            if self.distance_to(ally_pos, center) > REVENGE_RANGE {
                continue;
            }
            let ally_kind = self.zombies[i].kind;
            let Some(ally_def) = self.monster_definition(ally_kind) else {
                continue;
            };
            if ally_def.default_faction != faction {
                continue;
            }
            let hostile_to_source = origin.is_player
                && self.zombies[i].attitude(self.player) != MonsterAttitude::Friend;
            self.zombies[i].raise_revenge_mood(ally_def);
            if hostile_to_source && self.zombies[i].last_seen.map(|(p, _)| p) != Some(origin.at) {
                self.zombies[i].last_seen = Some((origin.at, now));
                aggroed += 1;
            }
        }
        aggroed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::sync::OnceLock;

    const HERE: Point = Point { x: 0, y: 0 };
    const TARGET: Point = Point { x: 4, y: 0 };
    const ALLY: Point = Point { x: 6, y: 0 };

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::from_json(
                &json!([
                    {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
                    {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#","flags":[]},
                    {"type":"MONSTER","id":"mon_zapper","name":"zapper","default_faction":"zombie","speed":100,"hp":50,"special_when_hit":["ZAPBACK",100]},
                    {"type":"MONSTER","id":"mon_acid","name":"acid","default_faction":"zombie","speed":100,"hp":50,"special_when_hit":["ACIDSPLASH",50]},
                    {"type":"MONSTER","id":"mon_commander","name":"commander","default_faction":"zombie","speed":100,"hp":50,"aggression":10,"morale":20,"special_when_hit":["REVENGE_AGGRO",100]},
                    {"type":"MONSTER","id":"mon_ally","name":"ally","default_faction":"zombie","speed":100,"hp":50,"aggression":0,"morale":0},
                    {"type":"MONSTER","id":"mon_other","name":"other","default_faction":"robot","speed":100,"hp":50,"aggression":0,"morale":0},
                    {"type":"MONSTER","id":"mon_turret_rf","name":"rf turret","default_faction":"bot","speed":100,"hp":50,"vision_day":0,"vision_night":0,"special_when_hit":["RETURN_FIRE",100],"starting_ammo":{"9mm":5},"special_attacks":[{"type":"gun","cooldown":1,"gun_type":"rf_gun","ammo_type":["9mm"],"move_cost":150,"ranges":[[0,16,"SINGLE"]]}]},
                    {"type":"MONSTER","id":"mon_turret_rf_seen","name":"rf turret seen","default_faction":"bot","speed":100,"hp":50,"vision_day":20,"vision_night":20,"flags":["SEES"],"special_when_hit":["RETURN_FIRE",100],"starting_ammo":{"9mm":5},"special_attacks":[{"type":"gun","cooldown":1,"gun_type":"rf_gun","ammo_type":["9mm"],"move_cost":150,"ranges":[[0,16,"SINGLE"]]}]},
                    {"type":"ammunition_type","id":"9mm","name":"9mm","default":"9mm"},
                    {"type":"GUN","id":"rf_gun","name":"rf gun","skill":"pistol","ammo":"9mm","clip_size":10,"range":16,"dispersion":10,"recoil":30,"reload":80,"weight":"1 kg","volume":"1 L"},
                    {"type":"AMMO","id":"9mm","name":"9mm","ammo_type":"9mm","range":16,"damage":{"damage_type":"bullet","amount":10},"dispersion":10,"recoil":120,"count":10,"weight":"10 g","volume":"10 ml"},
                    {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,"autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
                    {"type":"weather_type","id":"clear","precip":"none"}
                ])
                .to_string(),
            )
            .unwrap()
        })
    }

    fn world(wave: Wave, rows: &[&str]) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_floor",
            "terrain": { "#": "t_wall" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.seed_combat(7);
        w
    }

    /// Parsing `RETURN_FIRE` and `REVENGE_AGGRO` leaves `ZAPBACK` and
    /// `ACIDSPLASH` fields untouched.
    #[test]
    fn catalog_parses_return_fire_and_revenge_aggro_without_affecting_zapback_or_acid_splash() {
        let cat = data();
        let zap = &cat.monster_definition("mon_zapper").unwrap().combat;
        assert_eq!(zap.zapback, Some(100));
        assert_eq!(zap.acid_splash, None);
        assert_eq!(zap.return_fire, None);
        assert_eq!(zap.revenge_aggro, None);

        let acid = &cat.monster_definition("mon_acid").unwrap().combat;
        assert_eq!(acid.acid_splash, Some(50));
        assert_eq!(acid.zapback, None);
        assert_eq!(acid.return_fire, None);
        assert_eq!(acid.revenge_aggro, None);

        let cmd = &cat.monster_definition("mon_commander").unwrap().combat;
        assert_eq!(cmd.revenge_aggro, Some(100));
        assert_eq!(cmd.return_fire, None);
        assert_eq!(cmd.zapback, None);
        assert_eq!(cmd.acid_splash, None);

        let rf = &cat.monster_definition("mon_turret_rf").unwrap().combat;
        assert_eq!(rf.return_fire, Some(100));
        assert_eq!(rf.revenge_aggro, None);
    }

    /// `REVENGE_AGGRO` raises anger and morale to 100 for friendly allies of
    /// the same faction within 40 squares and directs them toward the attacker.
    #[test]
    fn revenge_aggro_raises_ally_anger_and_morale_within_range() {
        let mut w = world(Wave::CURRENT, &["........"]);
        w.spawn_monster(TARGET, "mon_commander").unwrap();
        let cmd = w.zombies.last().unwrap().spawn_index;
        w.spawn_monster(ALLY, "mon_ally").unwrap();
        let ally = w.zombies.last().unwrap().spawn_index;
        w.spawn_monster(Point { x: 7, y: 0 }, "mon_other").unwrap();
        let other = w.zombies.last().unwrap().spawn_index;

        let origin = HitOrigin {
            at: HERE,
            is_player: true,
            target: Some(Target::Player),
        };
        w.monster_hit_reaction(cmd, origin, 5, false, 0);

        let ally_idx = w.monster_index(ally).unwrap();
        let ally_kind = w.zombies[ally_idx].kind;
        let ally_def = w.monster_definition(ally_kind).unwrap();
        assert_eq!(w.zombies[ally_idx].anger_and_morale(ally_def), (100, 100));
        assert_eq!(w.zombies[ally_idx].last_seen, Some((HERE, 0)));

        let other_idx = w.monster_index(other).unwrap();
        let other_kind = w.zombies[other_idx].kind;
        let other_def = w.monster_definition(other_kind).unwrap();
        assert_eq!(w.zombies[other_idx].anger_and_morale(other_def), (0, 0));
    }

    /// Before `gates::COMBAT_HIT_REACTIONS`, neither `RETURN_FIRE` nor
    /// `REVENGE_AGGRO` triggers or consumes combat RNG.
    #[test]
    fn hit_reactions_gate_keeps_earlier_waves_unchanged() {
        let mut w = world(Wave::of_release("0.209.0").unwrap(), &["........"]);
        w.spawn_monster(TARGET, "mon_commander").unwrap();
        let cmd = w.zombies.last().unwrap().spawn_index;
        w.spawn_monster(ALLY, "mon_ally").unwrap();
        let ally = w.zombies.last().unwrap().spawn_index;
        let before_rolls = w.combat_state().rolls;

        let origin = HitOrigin {
            at: HERE,
            is_player: true,
            target: Some(Target::Player),
        };
        w.monster_hit_reaction(cmd, origin, 5, true, 0);

        assert_eq!(w.combat_state().rolls, before_rolls);
        let ally_idx = w.monster_index(ally).unwrap();
        let ally_kind = w.zombies[ally_idx].kind;
        let ally_def = w.monster_definition(ally_kind).unwrap();
        assert_eq!(w.zombies[ally_idx].anger_and_morale(ally_def), (0, 0));
    }

    fn gun_world() -> World<'static> {
        let mut w = world(Wave::CURRENT, &["........"]);
        w.prepare_gun_mods().unwrap();
        w.enable_ranged().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_monster_guns().unwrap();
        let calendar = crate::Calendar::new(0, 12, 14).unwrap();
        w.enable_environment(calendar, 1).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_animal_mounts(175).unwrap();
        w
    }

    /// `RETURN_FIRE` spends 1 round, emits volume-80 alert noise, marks the
    /// attack `retaliation == true` so two `RETURN_FIRE` monsters never recurse
    /// into each other, and skips when seen, zero damage, or dead.
    #[test]
    fn return_fire_shoots_back_without_recursion_and_respects_sight_and_damage() {
        let mut w = gun_world();
        w.spawn_monster(TARGET, "mon_turret_rf").unwrap();
        let turret = w.zombies.last().unwrap().spawn_index;
        let origin = HitOrigin {
            at: HERE,
            is_player: true,
            target: Some(Target::Player),
        };

        // Zero damage does not return fire.
        w.monster_hit_reaction(turret, origin, 0, true, 0);
        let idx = w.monster_index(turret).unwrap();
        assert_eq!(w.zombies[idx].ammunition().get("9mm").copied(), Some(5));

        // Damaging shot from unseen attacker returns fire once with retaliation = true.
        let idx = w.monster_index(turret).unwrap();
        let firearms = w.firearms(&w.zombies[idx]);
        let ammo_before = w.zombies[idx].ammunition().into_owned();
        let sees = w.sees_actor_at(&w.zombies[idx], origin.at, 100, 0);
        w.monster_hit_reaction(turret, origin, 5, true, 0);
        let idx = w.monster_index(turret).unwrap();
        let def = w.monster_definition(w.zombies[idx].kind).unwrap();
        let gun_kind = data().item_kind("rf_gun");
        let gun_stats = gun_kind.and_then(|k| data().gun_stats(k));
        let ammo_kind = data().item_kind("9mm");
        let shot = gun_stats
            .zip(ammo_kind)
            .and_then(|(g, a)| data().configured_shot(g, a, 16));
        assert_eq!(
            w.zombies[idx].ammunition().get("9mm").copied(),
            Some(4),
            "firearms={} def_guns={} gun_stats={} shot={} ammo={ammo_before:?} sees={sees}",
            firearms.len(),
            def.guns.len(),
            gun_stats.is_some(),
            shot.is_some(),
        );
        let last = w
            .combat_state()
            .report
            .as_ref()
            .unwrap()
            .attacks
            .last()
            .unwrap();
        assert!(last.retaliation);

        // Seen attacker does not trigger return fire.
        w.spawn_monster(Point { x: 5, y: 0 }, "mon_turret_rf_seen")
            .unwrap();
        let seen = w.zombies.last().unwrap().spawn_index;
        w.monster_hit_reaction(seen, origin, 5, true, 0);
        let seen_idx = w.monster_index(seen).unwrap();
        assert_eq!(
            w.zombies[seen_idx].ammunition().get("9mm").copied(),
            Some(5)
        );

        // Dead monster does not trigger return fire.
        w.monster_hit_reaction(9999, origin, 5, true, 0);

        // Two unseen RETURN_FIRE monsters shooting each other do not recurse.
        let mut duel = gun_world();
        duel.spawn_monster(Point { x: 1, y: 0 }, "mon_turret_rf")
            .unwrap();
        let a = duel.zombies.last().unwrap().spawn_index;
        duel.spawn_monster(Point { x: 6, y: 0 }, "mon_turret_rf")
            .unwrap();
        let b = duel.zombies.last().unwrap().spawn_index;
        let from_b = HitOrigin {
            at: Point { x: 6, y: 0 },
            is_player: false,
            target: Some(Target::Monster(b)),
        };
        duel.monster_hit_reaction(a, from_b, 5, true, 0);
        let a_idx = duel.monster_index(a).unwrap();
        let b_idx = duel.monster_index(b).unwrap();
        assert_eq!(
            duel.zombies[a_idx].ammunition().get("9mm").copied(),
            Some(4)
        );
        assert_eq!(
            duel.zombies[b_idx].ammunition().get("9mm").copied(),
            Some(5)
        );
    }
}
