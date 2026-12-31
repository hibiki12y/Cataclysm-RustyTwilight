//! A long weapon strikes any square in its reach, BN
//! `Character::reach_attack`. Whoever and whatever is on the way can take the
//! blow instead.
use super::{Meeting, ShotLine, ShotStop, Target};
use crate::{
    random::Random,
    world::gates::{COMBAT_REACH_SQUARES, COMBAT_WHIP_DISARM},
    Outcome, Point, World,
};

/// The size of an empty square in the contest of a blow past somebody.
const NOBODY: u64 = 2;

impl World<'_> {
    /// Whether a long weapon can strike off the eight straight lines. The
    /// cursor for it is the one of the guns.
    pub fn reaches_squares(&self) -> bool {
        self.in_wave(COMBAT_REACH_SQUARES)
            && self.ranged_enabled()
            && self.combat_enabled()
            && self.reach() > 1
    }

    /// Whether the weapon in the hands gets as far as this square.
    pub fn weapon_reaches(&self, target: Point) -> bool {
        self.reaches_squares()
            && target != self.player
            && self.map.at(target).is_some()
            && self.distance_to(self.player, target) <= u16::from(self.reach())
    }

    /// What the survivor sees on the way to this square: who can take the blow
    /// instead, and what stops the weapon.
    pub fn reach_line(&self, target: Point) -> ShotLine {
        let mut line = ShotLine::default();
        let mut last = self.player;
        for p in self.player.line_to(target) {
            if let Some(walls) = self.vehicle_corner(last, p) {
                if walls.iter().all(|&wall| self.can_see(wall)) {
                    line.stop = Some(ShotStop::Corner { walls, behind: p });
                    break;
                }
            }
            line.reach.push(p);
            if p != target && self.can_see(p) {
                let monster = self
                    .zombies
                    .iter()
                    .any(|m| m.position == p && self.can_see_monster(m));
                let resident = !monster && self.npc_at(p).is_some();
                if line.meets.is_none() && (monster || resident) {
                    line.meets = Some(Meeting { at: p, resident });
                }
                let spear = self.weapon_flag("SPEAR") && self.shot_thin(p);
                if self.bars_reach(p) && !(spear && self.skill("stabbing") > 0) {
                    line.stop = Some(ShotStop::Obstacle(p));
                    break;
                }
            }
            last = p;
        }
        line
    }

    /// `agreed` is the peaceful resident whom the player said to strike.
    pub(in crate::world) fn reach_attack(
        &mut self,
        target: Point,
        agreed: Option<u32>,
        cost: &mut u32,
    ) -> Outcome {
        if !self.reaches_squares() {
            return Outcome::NoTarget;
        }
        if !self.weapon_reaches(target) {
            return Outcome::OutOfRange;
        }
        let peaceful = self
            .npc_at(target)
            .filter(|n| !n.hostile && self.can_see(target))
            .map(|n| n.id);
        if peaceful != agreed {
            return Outcome::Blocked;
        }
        *cost = self.attack_cost();
        let mut rolls = self.combat_state().rolls;
        let whip_disarm = self.in_wave(COMBAT_WHIP_DISARM)
            && self.advanced_tactics_enabled()
            && self.combat_enabled()
            && !self.piloting_mech()
            && self.weapon_flag("WHIP")
            && self.skill("melee") > 5
            && rolls.below(3) == 0;
        let (struck, barrier) = self.follow_reach(target, &mut rolls);
        self.combat_state().rolls = rolls;
        if let Some(at) = barrier {
            self.strike_barrier(at);
            return Outcome::StruckBarrier;
        }
        match struck {
            Some(Target::Monster(slot)) => {
                let index = self.monster_index(slot).expect("a monster in reach");
                if whip_disarm {
                    self.whip_disarm_strike(index, cost)
                } else {
                    self.strike(index, cost, true)
                }
            }
            Some(Target::Resident(id)) => {
                let at = self.npc(id).expect("a resident in reach").position;
                let outcome = self.strike_person(at, cost, true);
                if outcome != Outcome::Blocked {
                    self.anger(id);
                }
                outcome
            }
            _ => {
                // "Probing" is faster than a regular miss.
                if self.miss_recovery().is_some() {
                    *cost = (*cost / 3).max(1);
                }
                Outcome::SwungAtAir
            }
        }
    }

    /// Who takes the blow, or else the square that stops the weapon.
    fn follow_reach(&self, target: Point, rolls: &mut Random) -> (Option<Target>, Option<Point>) {
        let skill = u64::from(self.skill("stabbing").min(10));
        let aimed = self.creature_at(target);
        let size = aimed.map_or(NOBODY, |t| self.size_step(t));
        let mut last = self.player;
        for p in self.player.line_to(target) {
            if p != target {
                if let Some(between) = self.creature_at(p) {
                    let width = self.size_step(between);
                    let odds = (size * size + 1) * skill;
                    if rolls.below((width * width + 1) * 10) >= odds {
                        return (Some(between), None);
                    }
                }
            }
            if let Some(walls) = self.vehicle_corner(last, p) {
                return (None, Some(walls[rolls.below(2) as usize]));
            }
            // Spears go through fences.
            if p != target
                && self.bars_reach(p)
                && !(self.weapon_flag("SPEAR") && self.shot_thin(p) && rolls.below(10) < skill)
            {
                return (None, Some(p));
            }
            last = p;
        }
        (aimed, None)
    }

    fn creature_at(&self, p: Point) -> Option<Target> {
        self.target_at(p)
            .filter(|t| matches!(t, Target::Monster(_) | Target::Resident(_)))
    }

    /// 1 for tiny to 5 for huge.
    fn size_step(&self, target: Target) -> u64 {
        let Target::Monster(slot) = target else {
            return 3;
        };
        let kind = self.zombies[self.monster_index(slot).expect("a live target")].kind;
        self.monster_definition(kind)
            .map_or(3, |def| 1 + u64::from(def.size_rank()))
    }

    fn weapon_flag(&self, flag: &str) -> bool {
        self.weapon()
            .and_then(|kind| self.item_definition(kind))
            .is_some_and(|def| def.flags.contains(flag))
    }

    fn bars_reach(&self, p: Point) -> bool {
        self.vehicle_obstacle(p)
            || self.vehicle_at(p).is_none()
                && self.map.at(p).and_then(|cell| cell.move_cost()).is_none()
    }

    /// BN `map::bash` with the weapon that did not get past this square.
    fn strike_barrier(&mut self, p: Point) {
        if self.vehicle_at(p).is_some() {
            let force = self.smash_force();
            let mut rolls = self.combat_state().rolls;
            self.batter_vehicle(p, force, &mut rolls);
            self.combat_state().rolls = rolls;
        } else {
            // What cannot break simply stands.
            let _ = self.smash_blow(p);
            self.noise(p, 95, self.elapsed_moves);
        }
        self.wear_after_strike();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        world::combat::line_of_fire::tests::{at, car_field, field, load, save},
        Action, Combatant, Direction, Item, Wave,
    };

    const HOME: Point = Point { x: 13, y: 10 };
    const BROKER: &str = "NPC_homeless_broker";

    /// The survivor at `HOME` with this weapon in the hands.
    fn armed(seed: u64, weapon: &str) -> World<'static> {
        wield(field(Some(Wave::CURRENT), HOME, seed), weapon)
    }

    fn wield(mut w: World<'static>, weapon: &str) -> World<'static> {
        let kind = w.map.catalog().item_kind(weapon).unwrap();
        let id = w.give_starting_item(kind).unwrap();
        w.wield_starting_item(id).unwrap();
        w
    }

    fn strike(w: &mut World<'_>, target: Point) -> Outcome<Item> {
        w.apply(Action::ReachAt {
            target,
            resident: None,
        })
    }

    fn struck(w: &World<'_>) -> Vec<Combatant> {
        let log = w.combat_report().into_iter();
        log.flat_map(|log| &log.attacks)
            .filter(|a| a.attacker == Combatant::Player)
            .map(|a| a.defender.clone())
            .collect()
    }

    /// What: a pike gets at a square that is on none of the eight straight
    /// lines, and not at one beyond its reach.
    /// Why: BN aims a long weapon with a free cursor, and CRT only knew
    /// directions.
    /// How: strike a zombie a knight's move away, then the squares around the
    /// limit, then open the game again.
    #[test]
    fn a_pike_strikes_off_the_straight_lines() {
        let start = || {
            let mut w = field(Some(Wave::CURRENT), HOME, 3);
            w.spawn_monster(at(15, 11), "mon_zombie").unwrap();
            w
        };
        let mut w = wield(start(), "pike");
        assert_eq!(w.reach(), 3);
        assert!(matches!(
            strike(&mut w, at(15, 11)),
            Outcome::Hit | Outcome::Missed | Outcome::Killed
        ));
        assert_eq!(struck(&w), [Combatant::Monster("mon_zombie".into())]);
        let before = w.elapsed_moves;
        assert_eq!(strike(&mut w, at(17, 10)), Outcome::OutOfRange);
        assert_eq!(strike(&mut w, HOME), Outcome::OutOfRange);
        assert_eq!(w.elapsed_moves, before);
        let saved = save(&w);
        assert_eq!(save(&load(start(), &saved).unwrap()), saved);
    }

    /// What: a blow at an empty square costs the time of an attack and tires
    /// nobody.
    /// Why: BN takes the moves and prints one line, but the stamina belongs to
    /// a melee attack.
    /// How: compare the clock and the stamina around the blow.
    #[test]
    fn a_blow_at_the_air_only_takes_time() {
        let mut w = armed(3, "pike");
        let (cost, before) = (w.attack_cost(), w.elapsed_moves);
        let stamina = w.survivor.unwrap().stamina;
        assert_eq!(strike(&mut w, at(14, 12)), Outcome::SwungAtAir);
        assert_eq!(
            w.elapsed_moves - before,
            u64::from(w.elapsed_cost(cost)),
            "one attack"
        );
        assert!(w.survivor.unwrap().stamina >= stamina);
    }

    /// What: without skill in stabbing whoever stands between takes the blow,
    /// and the sight names them before.
    /// Why: BN rolls (target size squared + 1) times the skill against ten
    /// times the same of the creature between.
    /// How: put a zombie before another one, and check the sizes that go into
    /// the roll with a rat and a hulk.
    #[test]
    fn a_creature_between_takes_the_blow() {
        let mut w = armed(1, "pike");
        for x in [14, 16] {
            w.spawn_monster(at(x, 10), "mon_zombie").unwrap();
        }
        let near = w.zombies[0].spawn_index;
        let (met, barrier) = w.follow_reach(at(16, 10), &mut Random(5));
        assert_eq!((met, barrier), (Some(Target::Monster(near)), None));
        assert_eq!(w.reach_line(at(16, 10)).meets.unwrap().at, at(14, 10));
        // Tiny 1, medium 3 and huge 5 are the sizes of BN plus one.
        w.zombies.clear();
        w.spawn_monster(at(14, 10), "mon_sewer_rat").unwrap();
        w.spawn_monster(at(16, 10), "mon_zombie_hulk").unwrap();
        let sizes = [0, 1].map(|i| w.size_step(Target::Monster(w.zombies[i].spawn_index)));
        assert_eq!(sizes, [1, 5]);
    }

    /// What: a wall on the way takes the blow, and the zombie behind it is
    /// safe. A fence stops a survivor who cannot stab.
    /// Why: BN bashes the first square that cannot be passed.
    /// How: strike through both and look at who was struck.
    #[test]
    fn a_wall_takes_the_blow() {
        for barrier in ["t_brick_wall", "t_chainfence"] {
            let mut w = field(Some(Wave::CURRENT), HOME, 1);
            w.enable_settlement(crate::Calendar::new(15, 12, 30).unwrap())
                .unwrap();
            w.lay_terrain(at(14, 10), barrier).unwrap();
            let mut w = wield(w, "pike");
            w.spawn_monster(at(15, 10), "mon_zombie").unwrap();
            let before = w.elapsed_moves;
            assert_eq!(strike(&mut w, at(15, 10)), Outcome::StruckBarrier);
            assert!(w.elapsed_moves > before);
            assert!(struck(&w).is_empty(), "{barrier}");
            assert_eq!(
                w.reach_line(at(15, 10)).stop,
                Some(ShotStop::Obstacle(at(14, 10)))
            );
        }
    }

    /// What: the walls of a turned car close a diagonal step to a weapon too.
    /// Why: BN asks `obstructed_by_vehicle_rotation` for each step.
    /// How: strike from (6,18) past the closed corner at (8,16).
    #[test]
    fn a_turned_car_stops_the_weapon() {
        let car = car_field(Some(Wave::CURRENT), Direction::SouthEast, at(6, 18));
        let mut w = wield(car, "pike");
        assert_eq!(strike(&mut w, at(8, 16)), Outcome::StruckBarrier);
    }

    /// What: a peaceful resident is only struck after a yes, and is angry
    /// then. One who stands in the way is struck without a question.
    /// Why: BN asks "Really attack %s?" about the chosen target alone.
    /// How: strike the broker without and with their id, then past them.
    #[test]
    fn a_peaceful_resident_needs_a_yes() {
        let mut w = armed(4, "pike");
        let id = w.spawn_npc(BROKER, at(15, 11)).unwrap();
        let before = w.elapsed_moves;
        assert_eq!(w.non_enemy_target(at(15, 11)), Some(id));
        assert_eq!(strike(&mut w, at(15, 11)), Outcome::Blocked);
        assert_eq!(w.elapsed_moves, before);
        assert!(!w.npc(id).unwrap().hostile);
        let mut past = w.clone();
        let yes = Action::ReachAt {
            target: at(15, 11),
            resident: Some(id),
        };
        assert_ne!(w.apply(yes), Outcome::Blocked);
        assert_eq!(struck(&w), [Combatant::Resident(id)]);
        assert!(w.npc(id).unwrap().hostile);
        past.npc_mut(id).position = at(14, 10);
        assert_ne!(strike(&mut past, at(16, 10)), Outcome::Blocked);
        assert_eq!(struck(&past), [Combatant::Resident(id)]);
    }

    /// What: older games keep the eight directions.
    /// Why: their saves and replays must give the same result.
    /// How: the new blow does nothing in a game of 0.211.0.
    #[test]
    fn older_games_keep_the_directions() {
        let old = Wave::of_release("0.211.0").unwrap();
        let mut w = wield(field(Some(old), HOME, 1), "pike");
        w.spawn_monster(at(15, 11), "mon_zombie").unwrap();
        let before = w.elapsed_moves;
        assert!(!w.reaches_squares());
        assert_eq!(strike(&mut w, at(15, 11)), Outcome::NoTarget);
        assert_eq!(w.elapsed_moves, before);
    }

    /// What: a bullwhip reach attack disarms an armed monster when melee > 5,
    /// does not trigger at melee 5, and stays off in waves before the gate.
    /// Why: BN `Character::reach_attack` forces `WHIP_DISARM` with `one_in(3)`
    /// for `WHIP` weapons when melee skill exceeds 5.
    /// How: strike a pipe-wielding feral human at reach 2 across seeds with
    /// melee 6 on the current wave, melee 5 on the current wave, and melee 6
    /// on 0.231.0.
    #[test]
    fn a_bullwhip_disarms_with_melee_above_five() {
        let setup = |wave, melee, seed| {
            let mut w = wield(field(Some(wave), HOME, seed), "bullwhip");
            let mut profile = crate::character::CharacterProfile::valley(w.survivor.unwrap(), 0);
            profile.skills.insert("melee".into(), melee);
            w.survivor = Some(profile.survivor(w.map.catalog()));
            w.enable_training(&profile).unwrap();
            w.enable_martial_arts(0, &[]).unwrap();
            w.enable_martial_techniques().unwrap();
            w.enable_martial_selection().unwrap();
            w.enable_equipment_blocks().unwrap();
            w.enable_martial_conditions().unwrap();
            w.spawn_monster(at(15, 10), "mon_feral_human_pipe").unwrap();
            w.zombies[0].hp = 500;
            assert!(w.zombies[0].armed());
            w
        };
        let disarms = |wave, melee| {
            (0..60).any(|seed| {
                let mut w = setup(wave, melee, seed);
                strike(&mut w, at(15, 10)) == Outcome::Hit
                    && w.zombies[0].disarmed()
                    && w.combat_report()
                        .and_then(|r| r.attacks.first())
                        .and_then(|a| a.technique.as_deref())
                        == Some("WHIP_DISARM")
            })
        };
        assert!(disarms(Wave::CURRENT, 6));
        assert!(!disarms(Wave::CURRENT, 5));
        assert!(!disarms(Wave::of_release("0.231.0").unwrap(), 6));
    }
}
