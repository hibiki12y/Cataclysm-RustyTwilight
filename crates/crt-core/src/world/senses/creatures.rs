//! Dynamic light emitted by glowing or burning creatures, and visibility rules
//! for creatures with `NIGHT_INVISIBILITY` or `CAMOUFLAGE`.
//!
//! Matches BN `map::generate_lightmap` (`src/map/lightmap.cpp:1316-1326`),
//! `Creature::sees` (`src/creature.cpp:419-422`), and
//! `Character::spotting_range` (`src/character.cpp:953-958`).
//! Gated strictly on `gates::COMBAT_STEALTH_AND_GLOW`.

use super::{distance, Monster, SightPass, World};
use crate::{world::gates, Point};

/// BN `map::generate_lightmap`: a burning creature emits intensity 8 light.
pub(in crate::world) const BURNING_GLOW: u16 = 8;

/// BN `LIGHT_AMBIENT_LIT` (`src/map/lightmap.h:16`): anything strictly below
/// this threshold is `lit_level::LOW` or `DARK`, where `NIGHT_INVISIBILITY`
/// hides a creature beyond adjacent distance.
const LOW_LIGHT_LIMIT: u8 = 10;

impl World<'_> {
    /// BN shows an anonymous contact for an electric creature behind cover.
    /// Keep the square, the creature's identity and targeting rules separate.
    pub fn electrosense(&self) -> Vec<Point> {
        if !self.bionic_active("bio_electrosense") {
            return Vec::new();
        }
        let gaze = self.gaze();
        let mut contacts: Vec<_> = self
            .monsters()
            .iter()
            .filter(|m| {
                m.hp > 0
                    && m.position != gaze.from()
                    && distance(gaze.from(), m.position) <= super::VIEW
                    && self.monster_def(m).is_some_and(|def| {
                        def.species.contains("ROBOT")
                            || def.species.contains("ROBOT_FLYING")
                            || def.flags.contains("ELECTRIC")
                            || def.flags.contains("ELECTRONIC")
                    })
                    && !gaze.sees_creature(m)
            })
            .map(|m| m.position)
            .collect();
        contacts.sort_unstable_by_key(|p| (p.y, p.x));
        contacts.dedup();
        contacts
    }

    /// Whether the survivor sees a body that dies in its own fire. The flames
    /// still light the square, as the light of the turn does in BN, although
    /// the dead monster is no longer among [`Self::creature_lights`].
    pub(in crate::world) fn sees_burning_death(&self, at: Point) -> bool {
        let mut pass = self.sight_pass();
        if self.in_wave(gates::COMBAT_STEALTH_AND_GLOW) {
            pass.sight.passive.ground.push((at, BURNING_GLOW));
            self.relight(&mut pass);
        }
        self.can_see_with(&pass, at)
    }

    /// The sight of the survivor while a fire of `glow` burns at `at`.
    pub(in crate::world) fn sight_beside_fire(&self, at: Point, glow: u16) -> SightPass {
        let mut pass = self.sight_pass();
        pass.sight.passive.ground.push((at, glow));
        self.relight(&mut pass);
        pass
    }

    /// Dynamic point lights from living monsters on the active floor: species
    /// `luminance` and burning light (`BURNING_GLOW`), whichever is stronger.
    /// Empty before `gates::COMBAT_STEALTH_AND_GLOW`.
    pub(super) fn creature_lights(&self) -> Vec<(Point, u16)> {
        if !self.in_wave(gates::COMBAT_STEALTH_AND_GLOW) {
            return Vec::new();
        }
        let now = self.elapsed_moves;
        self.zombies
            .iter()
            .filter_map(|m| {
                if m.hp == 0 {
                    return None;
                }
                let species_glow = self.monster_def(m).map_or(0, |d| d.traits.glow);
                let fire_glow = if m.burning_until() > now {
                    BURNING_GLOW
                } else {
                    0
                };
                let power = species_glow.max(fire_glow);
                (power > 0).then_some((m.position, power))
            })
            .collect()
    }

    /// BN `Character::spotting_range`: current perception plus half of survival
    /// skill (rounded down).
    pub(in crate::world) fn spotting_range(&self) -> u16 {
        u16::from(self.perception()) + u16::from(self.skill("survival")) / 2
    }

    /// Whether a monster on a visible square stays hidden because of
    /// `NIGHT_INVISIBILITY` or `CAMOUFLAGE`. Adjacent monsters
    /// (distance <= 1) are always visible, matching BN `Creature::sees`.
    fn monster_hidden_with(&self, pass: &SightPass, monster: &Monster<'_>) -> bool {
        if !self.in_wave(gates::COMBAT_STEALTH_AND_GLOW) {
            return false;
        }
        let dist = pass.shape.between(pass.player, monster.position);
        if dist <= 1 {
            return false;
        }
        let Some(def) = monster
            .definition
            .or_else(|| self.map.catalog().monster_definition(monster.kind.id()))
        else {
            return false;
        };
        if def.flags.contains("NIGHT_INVISIBILITY")
            && self.light_at_with(pass, monster.position) < LOW_LIGHT_LIMIT
        {
            return true;
        }
        if def.flags.contains("CAMOUFLAGE") && dist > self.spotting_range() {
            return true;
        }
        false
    }

    /// The same hiding places for a monster of a floor below, under its light.
    /// The eyes and the creature may use different area-local coordinates.
    pub(super) fn hidden_at_distance(&self, dist: u16, monster: &Monster<'_>, light: u8) -> bool {
        let def = monster
            .definition
            .or_else(|| self.map.catalog().monster_definition(monster.kind.id()));
        self.in_wave(gates::COMBAT_STEALTH_AND_GLOW)
            && dist > 1
            && def.is_some_and(|def| {
                def.flags.contains("NIGHT_INVISIBILITY") && light < LOW_LIGHT_LIMIT
                    || def.flags.contains("CAMOUFLAGE") && dist > self.spotting_range()
            })
    }

    /// Whether the survivor can currently see `monster`, combining square
    /// visibility with `NIGHT_INVISIBILITY` and `CAMOUFLAGE`.
    pub fn can_see_monster(&self, monster: &Monster<'_>) -> bool {
        if self.drone_shows(monster) {
            return true;
        }
        if let Some(s) = &self.senses {
            let unified = self.in_wave(gates::W_MONSTER_SIGHT_SHADOWCAST);
            let unrestricted = unified && (self.debug_clairvoyance() || self.zones.edge.is_some());
            if !unrestricted {
                let d = s.optics.shape.between(self.player, monster.position);
                if d > super::VIEW || self.map.at(monster.position).is_none() {
                    return false;
                }
                if !(unified && self.casts_light())
                    && (!s.unobstructed(&self.map, self.player, monster.position)
                        || !self
                            .fleet
                            .as_ref()
                            .map_or(true, |f| f.sight.clear(self.player, monster.position))
                        || !self.environment.as_ref().map_or(true, |e| {
                            e.unobscured(&self.map, self.player, monster.position)
                        }))
                {
                    return false;
                }
            }
        }
        let pass = self.sight_pass();
        self.can_see_monster_with(&pass, monster)
    }

    /// Same check as [`Self::can_see_monster`], reusing a precomputed [`SightPass`].
    pub(in crate::world) fn can_see_monster_with(
        &self,
        pass: &SightPass,
        monster: &Monster<'_>,
    ) -> bool {
        self.drone_shows(monster)
            || self.can_see_with(pass, monster.position) && !self.monster_hidden_with(pass, monster)
    }

    /// BN `Character::sees`: a creature that a friendly eyebot marked shows to
    /// whoever has a drone camera view, also through walls.
    fn drone_shows(&self, monster: &Monster<'_>) -> bool {
        self.in_wave(gates::ROBOT_SOCIAL)
            && monster.timers.marked_until > self.elapsed_moves
            && self.drone_view()
    }

    fn drone_view(&self) -> bool {
        self.items.batches().any(|(first, batch)| {
            batch.position.is_none()
                && (self
                    .item_definition(batch.kind)
                    .is_some_and(|d| d.flags.contains("DRONE_CAM"))
                    || (0..batch.units())
                        .flat_map(|n| self.item_passives(first + u64::from(n)))
                        .any(|p| p.drone_cam))
        }) || self
            .installed_bionics()
            .any(|(b, _)| b.drone_cam || b.drone_cam_active && self.bionic_active(&b.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::implants, character::CharacterOptions, Calendar, Catalog, MapSpec,
        Survivor, Wave, MOVES_PER_TURN,
    };
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    const HOME: Point = Point { x: 10, y: 10 };
    const SCANNER: &str = "bio_electrosense";
    const METER: &str = "bio_electrosense_voltmeter";

    /// A lab technician gets the scanner with its meter. Other lab staff
    /// can buy the pair for three points, but neither part is sold on its own
    /// to ordinary evacuees.
    #[test]
    fn electrosense_is_a_single_purchase_or_profession_grant() -> anyhow::Result<()> {
        let data = implants();
        let characters = data.character_catalog()?;
        let mut options = CharacterOptions {
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        let choices = characters.available_bionics(data, &options);
        assert!(!choices.contains(&SCANNER) && !choices.contains(&METER));
        options.profession = "bionic_labtech".into();
        let granted = characters.preview(data, &options, 42)?;
        for id in [SCANNER, METER] {
            assert_eq!(granted.implants.iter().filter(|b| *b == id).count(), 1);
        }
        options.scenario = "lab_staff".into();
        options.profession = "labtech".into();
        let choices = characters.available_bionics(data, &options);
        assert!(choices.contains(&SCANNER) && !choices.contains(&METER));
        let base = characters.preview(data, &options, 42)?;
        options.bionics.push(SCANNER.into());
        let bought = characters.preview(data, &options, 42)?;
        assert_eq!(bought.advantages, base.advantages + 3);
        assert_eq!(bought.implants, [SCANNER, METER]);
        options.bionics.push(METER.into());
        assert!(characters.preview(data, &options, 42).is_err());
        Ok(())
    }

    /// Place robots, an electric zombie and an ordinary zombie behind a wall.
    /// Only hidden electrical contacts appear, even after reloading, and they
    /// grant neither a line of fire nor terrain memory.
    #[test]
    fn electrosense_reports_hidden_contacts_until_power_runs_out() -> anyhow::Result<()> {
        let data = implants();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["..#....", "..#....", "..#....", "..#...."],
            "fill_ter": "t_floor",
            "terrain": { ".": "t_floor", "#": "t_wall" },
        }))?;
        let robot = Point { x: 4, y: 1 };
        let drone = Point { x: 3, y: 0 };
        let shocker = Point { x: 4, y: 2 };
        let start = || -> anyhow::Result<World<'static>> {
            let mut w = World::new(spec.build(data)?, Point { x: 1, y: 1 })?;
            w.enable_wave(Wave::CURRENT)?;
            w.set_survivor(Survivor::new(data))?;
            w.enable_injuries()?;
            w.enable_combat()?;
            w.enable_senses(Calendar::new(0, 12, 14)?)?;
            w.enable_starting_surgery(&["bio_power_storage", SCANNER, METER], 8)?;
            w.spawn_monster(robot, "mon_copbot")?;
            w.spawn_monster(drone, "mon_eyebot")?;
            w.spawn_monster(shocker, "mon_zombie_electric")?;
            w.spawn_monster(Point { x: 4, y: 3 }, "mon_zombie")?;
            w.spawn_monster(Point { x: 0, y: 1 }, "mon_eyebot")?;
            Ok(w)
        };
        let mut w = start()?;
        assert!(w.electrosense().is_empty());
        let line = w.shot_line(robot);
        w.set_bionic(SCANNER, true)?;
        assert_eq!(w.bionic_power_j(), 99_980);
        assert_eq!(w.electrosense(), [drone, robot, shocker]);
        assert!(!w.can_see(robot) && !w.can_see_monster(&w.monsters()[0]));
        assert!(w.remembered(robot).is_none());
        assert_eq!(w.shot_line(robot), line);
        let saved = serde_json::to_vec(&w.snapshot()?)?;
        let mut resumed = start()?;
        resumed.restore_snapshot(&serde_json::from_slice(&saved)?, |_| unreachable!())?;
        assert_eq!(resumed.electrosense(), [drone, robot, shocker]);
        resumed.advance_time(MOVES_PER_TURN)?;
        assert_eq!(resumed.bionic_power_j(), 99_980);
        resumed.advance_time(MOVES_PER_TURN)?;
        assert_eq!(resumed.bionic_power_j(), 99_960);
        resumed.drain_bionic_power_j(99_941);
        resumed.advance_time(MOVES_PER_TURN)?;
        assert!(!resumed.bionic_active(SCANNER));
        assert!(resumed.electrosense().is_empty());
        assert!(resumed.set_bionic(SCANNER, true).is_err());
        Ok(())
    }

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        })
    }

    fn night_world(wave: Wave) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".".repeat(21); 21],
            "fill_ter": "t_floor",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
        let midnight = Calendar::new(0, 0, 14).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_senses(midnight).unwrap();
        w
    }

    /// What: a burning monster emits BN intensity 8 light on its own square and
    /// illuminates adjacent squares, disappears when extinguished or dead, and
    /// stays dark before `COMBAT_STEALTH_AND_GLOW`.
    /// Why: verifies `creature_lights` and wave gating directly with
    /// `ignite_monster`.
    /// How: spawn a plain zombie at midnight 4 squares east and ignite it.
    #[test]
    fn burning_monster_emits_intensity_8_until_out_or_dead() {
        let at = Point { x: 14, y: 10 };
        let beside = Point { x: 15, y: 10 };

        let mut w = night_world(Wave::CURRENT);
        w.spawn_monster(at, "mon_zombie").unwrap();
        assert_eq!(w.light_at(at), 0);

        w.zombies[0].timers.burning_until = w.elapsed_moves + 300;
        assert_eq!(w.light_at(at), 8);
        // BN `light_calc`: 8 / e^0.038 one square away.
        assert_eq!(w.light_at(beside), 7);

        // Moves with the monster.
        let moved = Point { x: 13, y: 10 };
        w.zombies[0].position = moved;
        assert_eq!(w.light_at(moved), 8);
        // 8 / (2 e^0.077) = 3.7 is little more than a dark room has.
        assert_eq!(w.light_at(beside), 1);

        // Disappears when extinguished.
        w.zombies[0].timers.burning_until = w.elapsed_moves;
        assert_eq!(w.light_at(moved), 0);

        // Disappears when dead.
        w.zombies[0].timers.burning_until = w.elapsed_moves + 300;
        assert_eq!(w.light_at(moved), 8);
        w.zombies[0].hp = 0;
        assert_eq!(w.light_at(moved), 0);

        // Gated off in wave 0.209.0.
        let mut old = night_world(Wave::of_release("0.209.0").unwrap());
        old.spawn_monster(at, "mon_zombie").unwrap();
        old.zombies[0].timers.burning_until = old.elapsed_moves + 300;
        assert_eq!(old.light_at(at), 0);
    }

    /// What: `spotting_range` equals perception plus half of survival skill.
    /// Why: matches BN `Character::spotting_range` (`src/character.cpp:953`).
    /// How: compare a default survivor (PER 8, survival 0 -> 8) and a trained
    /// one (survival 5 -> 10).
    #[test]
    fn spotting_range_matches_bn_formula() {
        let mut w = night_world(Wave::CURRENT);
        assert_eq!(w.spotting_range(), 8);
        let mut profile = crate::character::CharacterProfile::valley(w.survivor().unwrap(), 15);
        profile.skills.insert("survival".into(), 5);
        w.enable_training(&profile).unwrap();
        assert_eq!(w.spotting_range(), 10);
    }

    /// What: `can_see_monster` must match `gaze().sees_creature` on shadowcast
    /// daylight sight lines where Bresenham `los_ray` disagrees with the
    /// shadowcast field of view, while pre-gate `0.245.0` keeps the legacy
    /// `unobstructed` early-out.
    /// Why: reproduces #363 (visible monster on map missing from sidebar/aim).
    /// How: place opaque walls around an offset diagonal until a monster tile
    /// has `gaze().sees_creature(m) != unobstructed`, then compare waves.
    #[test]
    fn can_see_monster_agrees_with_gaze_shadowcast() {
        let day = Calendar::new(0, 12, 14).unwrap();
        let make = |wave: Wave, rows: Vec<String>, target: Point| {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": rows,
                "fill_ter": "t_grass",
                "terrain": { ".": "t_grass", "#": "t_wall" },
            }))
            .unwrap();
            let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 12 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(data())).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_senses(day).unwrap();
            w.spawn_monster(target, "mon_zombie").unwrap();
            w
        };
        let target = Point { x: 10, y: 10 };
        let mut found = None;
        for wx in 1..10usize {
            for wy in 10..=12usize {
                let mut rows = vec![".".repeat(13); 13];
                rows[wy].replace_range(wx..=wx, "#");
                let w = make(Wave::CURRENT, rows.clone(), target);
                let s = w.senses.as_ref().unwrap();
                let m = &w.monsters()[0];
                if w.gaze().sees_creature(m) && !s.unobstructed(&w.map, w.player, target) {
                    found = Some(rows);
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        let rows = found.expect("expected a shadowcast vs los_ray split diagonal");
        let w = make(Wave::CURRENT, rows.clone(), target);
        assert!(w.gaze().sees_creature(&w.monsters()[0]));
        assert!(w.can_see_monster(&w.monsters()[0]));

        let old = make(Wave::of_release("0.245.0").unwrap(), rows, target);
        assert!(old.gaze().sees_creature(&old.monsters()[0]));
        assert!(!old.can_see_monster(&old.monsters()[0]));
    }
}
