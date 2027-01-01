//! Wild monsters choose residents and unridden pets as targets, walk to
//! them, and fight them even when the survivor is far away.
//!
//! No resident id is saved on a monster. `compute_plan` chooses again before
//! each action; only the goal square is kept in `Monster::last_seen`.

use super::targets::{survivor_power, Held, Rating};
use super::World;
use crate::attitude::flees;
use crate::world::combat::{creature_damage, Impact, Target};
use crate::world::community::{Duty, Npc};
use crate::world::{gates, Monster};
use crate::{AttackReport, Combatant, FactionRelation, MonsterAttitude};

impl World<'_> {
    /// Residents are targets of wild monsters at any distance.
    pub fn residents_hunted(&self) -> bool {
        self.in_wave(gates::COMBAT_RESIDENT_TARGETS)
    }

    /// The death of a pet without the survivor's credit needs the same
    /// lifecycle balance as a fight between monsters.
    pub fn pets_hunted(&self) -> bool {
        self.residents_hunted() && self.faction_fights()
    }

    /// Whether an attack involves a resident and neither the survivor nor
    /// their mount.
    pub fn resident_only(attack: &AttackReport) -> bool {
        !matches!(attack.attacker, Combatant::Player)
            && !matches!(attack.defender, Combatant::Player)
            && attack.aimed_mount.is_none()
            && (matches!(attack.attacker, Combatant::Resident(_))
                || matches!(attack.defender, Combatant::Resident(_)))
    }

    /// Whether an attack in the last report should halt a wait.
    pub(super) fn concerns_survivor(&self, attack: &AttackReport) -> bool {
        if Self::between_monsters(attack) {
            return false;
        }
        // Trap hits attributed to the player against distant monsters or
        // non-following residents do not attack the survivor (#541).
        if self.in_wave(gates::COMBAT_REMOTE_TRAP_HALT)
            && attack.source == crate::AttackSource::Trap
            && !matches!(attack.defender, Combatant::Player)
            && attack.aimed_mount.is_none()
            && !matches!(attack.defender, Combatant::Resident(id) if self.npc(id).is_some_and(|n| n.duty == Duty::Follow))
        {
            return false;
        }
        if !self.residents_hunted() || !Self::resident_only(attack) {
            return true;
        }
        match attack.defender {
            Combatant::Resident(id) => self.npc(id).is_some_and(|n| {
                n.duty == Duty::Follow
                    || !n.alive() && n.zone == self.active_zone() && self.can_see(n.position)
            }),
            _ => false,
        }
    }

    /// Whether a friendly monster may be chosen as a target by a wild monster.
    /// Intact or damaged hub turrets and animals of active missions stay safe.
    pub(super) fn may_be_hunted(&self, other: &Monster<'_>) -> bool {
        !other.hub_turret && !self.mission_animal(other)
    }

    /// `Character::power_rating` for a resident, using their held weapon and
    /// worn power armor.
    pub(super) fn resident_power_of(&self, npc: &Npc) -> i8 {
        let gear = npc.gear.as_ref();
        let held = gear
            .and_then(|g| g.weapon)
            .and_then(|id| self.kind_of_batch(id))
            .and_then(|item| self.item_definition(item))
            .map(Held::of);
        let powered = gear.map_or(&[][..], |g| &g.worn).iter().any(|&id| {
            self.kind_of_batch(id)
                .and_then(|item| self.item_definition(item))
                .is_some_and(|d| d.flags.contains("POWERARMOR_EXO"))
        });
        survivor_power(held, false, powered)
    }

    /// The resident this wild monster would go for, beating `survivor` if one
    /// is in sight. A clever monster gives a tie with the survivor to the
    /// resident; ties between residents keep the lower id with no RNG draw.
    pub(super) fn resident_quarry(
        &self,
        index: usize,
        survivor: Option<Rating>,
        now: u64,
    ) -> Option<(u32, Rating, bool)> {
        let actor = &self.zombies[index];
        let def = self.monster_def(actor)?;
        let sight = def.vision_day.max(def.vision_night);
        let clever = actor.has_monster_flag("PRIORITIZE_TARGETS");
        let zone = self.active_zone();
        let mine = self.faction_of(actor);
        let (own_morale, own_anger) = self.temper(actor, None);
        let already_flees = actor.retreat_until().is_some()
            || flees(own_morale, own_anger, actor.hp, actor.stats.hp);
        let mut fleeing = already_flees
            || survivor.is_some()
                && own_anger < 100
                && own_morale < 100
                && match actor.attitude(self.player) {
                    MonsterAttitude::Flee => true,
                    MonsterAttitude::Follow => self.distance_to(actor.position, self.player) <= 4,
                    _ => false,
                };
        let mut best: Option<(u32, Rating)> = None;
        for npc in self.npcs().filter(|n| n.alive() && n.zone == zone) {
            let distance = self.distance_to(actor.position, npc.position);
            if !(1..=sight).contains(&distance) {
                continue;
            }
            let fac = self.resident_monster_faction(npc);
            let relation = self.map.catalog().faction_relation(mine, fac);
            // NEUTRAL and FRIENDLY skip the resident regardless of anger.
            if matches!(
                relation,
                FactionRelation::Neutral | FactionRelation::Friendly
            ) {
                continue;
            }
            let power = if clever {
                self.resident_power_of(npc)
            } else {
                1
            };
            if power <= 0 {
                continue;
            }
            let rating = Rating { distance, power };
            let attitude = actor.attitude_to_person(npc.position, fac, relation);
            let flees_this = attitude == MonsterAttitude::Flee;
            let better = match (best, survivor) {
                (Some((_, held)), _) => rating.better_than(held),
                (None, Some(held)) if clever => !held.better_than(rating),
                (None, Some(held)) => rating.better_than(held),
                (None, None) => rating.within_reach(clever, sight),
            };
            let wants = better && (attitude == MonsterAttitude::Attack || fleeing)
                || !fleeing && flees_this;
            if wants && self.sees_actor_at(actor, npc.position, 100, now) {
                best = Some((npc.id, rating));
                if flees_this {
                    fleeing = true;
                }
            }
        }
        best.map(|(id, rating)| (id, rating, fleeing))
    }

    /// Plain blow against a resident when `residents_defend()` is off. The
    /// action cost has already been paid.
    pub(super) fn strike_resident_plain(&mut self, index: usize, id: u32) {
        let actor = &self.zombies[index];
        let (from, slot, disarmed, stats) = (
            actor.position,
            actor.spawn_index,
            actor.disarmed(),
            actor.melee_stats(),
        );
        let def = self.monster_def(actor);
        let mut report = AttackReport::landed(
            self.combatant(Target::Monster(slot)),
            self.combatant(Target::Resident(id)),
        );
        let seen = !self.asleep() && !self.attacker_unseen(from);
        let bash = self.roll_melee_dice(stats);
        let units = creature_damage(def, bash, disarmed);
        if seen {
            self.hit_resident(id, report, Impact::ordinary(&units));
        } else {
            self.wound_resident(id, &mut report, Impact::ordinary(&units));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::bn_save::monsters::NativeMonster;
    use crate::{Catalog, MapSpec, Point, Survivor, Wave};
    use serde_json::json;
    use std::path::Path;
    use std::sync::Arc;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    /// BN `data/json` relations to `human`, `player`, and `robofac` match
    /// brief table 2.2.
    #[test]
    fn core_faction_relations_to_residents_match_bn() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let mut factions: Vec<_> = data
            .monster_definitions()
            .map(|d| d.default_faction.as_str())
            .collect();
        factions.sort_unstable();
        factions.dedup();
        // Verify representative core factions for all three resident targets.
        for (target, expected_neutral, expected_friendly) in [
            ("human", &[][..], &["human", "player"][..]),
            ("player", &["mech_bot"][..], &["human", "player"][..]),
            (
                "robofac",
                &[
                    "bot",
                    "military",
                    "defense_bot",
                    "science",
                    "cop_bot",
                    "mech_bot",
                    "nurse_bot",
                    "bee",
                    "aquatic_predator",
                    "plant",
                    "triffid",
                ][..],
                &["robofac"][..],
            ),
        ] {
            for &fac in expected_neutral {
                assert_eq!(
                    data.faction_relation(fac, target),
                    FactionRelation::Neutral,
                    "{fac} -> {target}"
                );
            }
            for &fac in expected_friendly {
                assert_eq!(
                    data.faction_relation(fac, target),
                    FactionRelation::Friendly,
                    "{fac} -> {target}"
                );
            }
            for &fac in &factions {
                assert_ne!(
                    data.faction_relation(fac, target),
                    FactionRelation::Hate,
                    "{fac} -> {target}"
                );
            }
        }
    }

    /// `FACTION_MEMORY` checks remembered anger against the resident's own
    /// monster faction, neutral ignores even with anger 100, and extreme
    /// `i32::MIN` / `i32::MAX` values never overflow.
    #[test]
    fn attitude_to_person_uses_faction_memory_without_overflow() {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,
                "flags":["TRANSPARENT"]},
            {"type":"MONSTER_FACTION","name":"","by_mood":""},
            {"type":"MONSTER_FACTION","name":"memory_fac","by_mood":["human","player"]},
            {"type":"MONSTER","id":"rem","default_faction":"memory_fac","hp":100,"speed":100,
                "aggression":0,"morale":100,"vision_day":20,"vision_night":20,
                "melee_dice":1,"melee_dice_sides":1,"flags":["SEES","FACTION_MEMORY"]},
        ]);
        let data = Catalog::from_json(&rows.to_string()).unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".........."], "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), at(0, 0)).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.spawn_monster(at(2, 0), "rem").unwrap();

        let set_native =
            |w: &mut World<'_>, anger: i32, morale: i32, player_a: i32, human_a: i32| {
                let native: NativeMonster = serde_json::from_value(json!({
                    "position": [2, 0],
                    "kind": "rem",
                    "speed": 100,
                    "credit": 0,
                    "mood": {
                        "anger": anger,
                        "morale": morale,
                        "player_anger": player_a,
                        "friendly": false
                    },
                    "mount_anger": { "human": human_a },
                    "bleeding": 0,
                    "bleed_seconds": 0,
                    "stunned": 0,
                    "downed": 0,
                    "cooldowns": {},
                    "disabled": [],
                    "no_extra_death_drops": false,
                    "items": []
                }))
                .unwrap();
                w.zombies[0].native = Some(Arc::new(native));
            };

        // player 50, human -5 -> cook Ignore, follower Attack.
        set_native(&mut w, 0, 100, 50, -5);
        assert_eq!(
            w.zombies[0].attitude_to_person(at(5, 0), "human", FactionRelation::ByMood),
            MonsterAttitude::Ignore
        );
        assert_eq!(
            w.zombies[0].attitude_to_person(at(5, 0), "player", FactionRelation::ByMood),
            MonsterAttitude::Attack
        );

        // player 0, human 50 -> cook Attack, follower Ignore.
        set_native(&mut w, 0, 100, 0, 50);
        assert_eq!(
            w.zombies[0].attitude_to_person(at(5, 0), "human", FactionRelation::ByMood),
            MonsterAttitude::Attack
        );
        assert_eq!(
            w.zombies[0].attitude_to_person(at(5, 0), "player", FactionRelation::ByMood),
            MonsterAttitude::Ignore
        );

        // Neutral relation with own anger 100 and remembered 0 -> Ignore.
        set_native(&mut w, 100, 100, 0, 0);
        assert_eq!(
            w.zombies[0].attitude_to_person(at(5, 0), "human", FactionRelation::Neutral),
            MonsterAttitude::Ignore
        );

        // Extreme values never overflow.
        for (anger, morale, remembered) in [
            (i32::MIN, i32::MIN, i32::MIN),
            (i32::MAX, i32::MAX, i32::MAX),
            (i32::MIN, i32::MAX, i32::MAX),
            (i32::MAX, i32::MIN, i32::MIN),
        ] {
            set_native(&mut w, anger, morale, remembered, remembered);
            let _ = w.zombies[0].attitude_to_person(at(5, 0), "human", FactionRelation::ByMood);
            let _ = w.zombies[0].attitude_to_person(at(5, 0), "human", FactionRelation::Neutral);
            let _ = w.zombies[0].attitude_to_person(at(5, 0), "human", FactionRelation::Hate);
            let _ = w.zombies[0].attitude_to_person(at(5, 0), "human", FactionRelation::Friendly);
        }
    }

    /// A wild monster hunts a tame pet with `KillCredit::Other` (`kills()`
    /// stays 0), ignores an unridden mech, and leaves intact or damaged
    /// `hub_turret`s and friendly monsters' targets alone.
    #[test]
    fn pets_mechs_and_hub_turrets_follow_bn_exceptions() {
        let rows = json!([
            {"type": "terrain", "id": "t_floor", "name": "floor", "symbol": ".", "move_cost": 2,
                "flags": ["TRANSPARENT"]},
            {"type": "MONSTER_FACTION", "name": "", "by_mood": ""},
            {"type": "MONSTER_FACTION", "name": "hunters", "by_mood": ["human", "player", "herbivore"]},
            {"type": "MONSTER", "id": "hunter", "default_faction": "hunters", "hp": 200, "speed": 100,
                "attack_cost": 100, "aggression": 100, "morale": 100, "vision_day": 40,
                "vision_night": 40, "melee_skill": 50, "melee_dice": 5, "melee_dice_sides": 1,
                "flags": ["SEES"]},
            {"type": "MONSTER", "id": "cow", "default_faction": "herbivore", "hp": 20, "dodge": 0,
                "speed": 100, "melee_dice": 0, "aggression": -5, "flags": ["SEES", "PET_WONT_FOLLOW"]},
            {"type": "MONSTER", "id": "mech", "default_faction": "mech_bot", "hp": 200, "speed": 100,
                "melee_dice": 0, "aggression": -5, "flags": ["SEES", "RIDEABLE_MECH"]},
            {"type": "MONSTER", "id": "mon_robofac_turret_light", "default_faction": "robofac",
                "hp": 100, "speed": 100, "melee_dice": 0, "aggression": 100, "flags": ["SEES"]},
        ]);
        let data = Catalog::from_json(&rows.to_string()).unwrap();
        let make = |kind: &str| {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": [".............................."], "fill_ter": "t_floor"
            }))
            .unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), at(0, 0)).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.seed_combat(42);
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_lifecycle(42).unwrap();
            w.spawn_monster(at(8, 0), "hunter").unwrap();
            w.spawn_monster(at(12, 0), kind).unwrap();
            w
        };

        // Tame pet is hunted and killed without survivor kill credit.
        let mut w = make("cow");
        w.zombies[1].timers.friendly_until = Some(10_000);
        assert!(w.zombies[1].on_survivors_side());
        assert_eq!(w.monster_quarry(0), Some(1));
        for _ in 0..8 {
            w.advance_time(100).unwrap();
        }
        assert_eq!(w.monsters().len(), 1);
        assert_eq!(w.kills(), 0);
        let snap = w.snapshot().unwrap();
        let mut copy = make("cow");
        copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(copy.monsters().len(), 1);

        // Unridden mech is Neutral and never struck.
        let mut mech = make("mech");
        mech.zombies[0].position = at(11, 0);
        assert_eq!(mech.monster_quarry(0), None);
        mech.advance_time(100).unwrap();
        assert_eq!(mech.zombies[1].hp, 200);

        // Hub turret (intact or damaged) is never hunted.
        let mut turret = make("mon_robofac_turret_light");
        turret.zombies[1].hub_turret = true;
        turret.zombies[0].position = at(11, 0);
        assert_eq!(turret.monster_quarry(0), None);
        turret.zombies[1].hp = 50;
        assert_eq!(turret.monster_quarry(0), None);
        assert!(!turret.may_be_hunted(&turret.zombies[1]));
    }

    /// What: a trap hit attributed to the player against a monster does not
    /// trigger `survivor_fought()` on the current wave, while trap hits on the
    /// survivor still halt work and pre-gate `0.266.0` keeps legacy behavior
    /// (#541).
    /// Why: a monster triggering a pit trap 104 tiles away interrupted bank
    /// safe cracking with "You were attacked by zombie!".
    /// How: test `concerns_survivor` directly with `AttackSource::Trap` on
    /// `Monster`, `Player`, and `Wave::of_release("0.266.0")`.
    #[test]
    fn remote_trap_hit_on_monster_does_not_halt_survivor() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","color":"white","move_cost":2}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
        let make = |wave: Wave| {
            let mut w = World::new(spec.build(&data).unwrap(), at(0, 0)).unwrap();
            w.enable_wave(wave).unwrap();
            w
        };
        let trap_report = |defender: Combatant| AttackReport {
            effects: Vec::new(),
            source: crate::AttackSource::Trap,
            technique: None,
            trajectory: None,
            aimed_mount: None,
            weapon_attack: None,
            spell: None,
            block: None,
            attacker: Combatant::Player,
            unseen_attacker: false,
            defender,
            result: crate::HitResult::Hit,
            part: None,
            attack_roll: 0,
            dodge_roll: 0,
            retaliation: false,
            mutation: None,
            damage: Vec::new(),
        };
        let w = make(Wave::CURRENT);
        let mon = || Combatant::Monster("mon_zombie_gasbag_crawler".to_owned());
        assert!(!w.concerns_survivor(&trap_report(mon())));
        assert!(w.concerns_survivor(&trap_report(Combatant::Player)));

        let old = make(Wave::of_release("0.266.0").unwrap());
        assert!(old.concerns_survivor(&trap_report(mon())));
    }
}
