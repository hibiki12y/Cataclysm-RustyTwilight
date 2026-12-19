//! A web is consumed on entry. Unlike the field, BN's permanent webbed
//! effect follows its victim until an escape attempt succeeds.
use super::{ensure, index, Deserialize, FieldKind::Web, Point, Random, Result, Serialize, World};
use crate::Monster;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Webs {
    pub(super) intensity: u8,
    rolls: Random,
}

pub(in crate::world) fn escape(rolls: &mut Random, force: u64, intensity: u8) -> bool {
    let resistance = 6 * u64::from(intensity);
    force >= resistance || rolls.below(resistance) < force
}

// effects.json: webbed has a base speed modifier of −20 and scales by −5.
pub(in crate::world) fn penalty(level: u8) -> u16 {
    if level == 0 {
        0
    } else {
        15 + 5 * u16::from(level)
    }
}

impl Monster<'_> {
    pub fn webbed(&self) -> u8 {
        self.timers.webbed
    }

    pub(in crate::world) fn web_speed(&self, speed: u16) -> u16 {
        if speed == 0 {
            return 0;
        }
        speed.saturating_sub(penalty(self.webbed())).max(1)
    }
}

impl World<'_> {
    /// Resolve the starting square once after importing equipment and traits.
    /// Later WEB_WEAVER deposits stay on the floor until someone enters it.
    pub fn enable_web_fields(&mut self) -> Result<()> {
        ensure!(
            self.hazard_fields_enabled()
                && self.elapsed_moves == 0
                && self.hp > 0
                && !self.web_fields_enabled(),
            "web contact requires a new hazard campaign"
        );
        let e = self.environment.as_mut().expect("hazard fields");
        e.webs = Some(Webs {
            intensity: self.imported_effects.map_or(0, |e| e.shared.webbed),
            rolls: Random(e.seed ^ 0x7765_625f_6669_656c),
        });
        // Imported floors are preloaded before the field rules. Never leave
        // a monster struggling in a bare world with no escape roll stream.
        if self.imported_effects.is_some() {
            let parked = self
                .zones
                .parked
                .values_mut()
                .flat_map(|z| &mut std::sync::Arc::make_mut(z).monsters);
            for actor in self.zombies.iter_mut().chain(parked) {
                if let Some(effects) = actor.native.as_ref().and_then(|m| m.effects) {
                    actor.timers.webbed = effects.webbed;
                }
            }
        }
        self.resolve_start_webs();
        Ok(())
    }

    // A remote campaign can place the initial hazard after switching floors.
    pub(in crate::world) fn resolve_start_webs(&mut self) {
        if self.web_fields_enabled() {
            // Native mounts share this cell before the mobility rules are finalized.
            if let Some(i) = self.zombies.iter().position(|m| m.position == self.player) {
                self.enter_monster_web(i);
            }
            self.enter_player_web();
            self.resolve_resident_webs();
            for i in 0..self.zombies.len() {
                self.enter_monster_web(i);
            }
        }
    }

    pub fn web_fields_enabled(&self) -> bool {
        self.environment.as_ref().is_some_and(|e| e.webs.is_some())
    }

    pub fn webbed(&self) -> u8 {
        self.environment
            .as_ref()
            .and_then(|e| e.webs.as_ref())
            .map_or(0, |w| w.intensity)
    }

    pub fn web_speed_penalty(&self) -> u16 {
        penalty(self.webbed())
    }

    fn webs_mut(&mut self) -> &mut Webs {
        self.environment
            .as_mut()
            .and_then(|e| e.webs.as_mut())
            .expect("web contact")
    }

    /// Remove just the web, including its line-of-sight obstruction.
    pub(in crate::world) fn tear_web(&mut self, p: Point) -> u8 {
        if !self.web_fields_enabled() {
            return 0;
        }
        let cells = &mut self.environment.as_mut().expect("enabled").here.cells;
        let at = index(&self.map, p);
        let Some(row) = cells.get_mut(&at) else {
            return 0;
        };
        let Some(web) = row.remove(&Web) else {
            return 0;
        };
        if row.is_empty() {
            cells.remove(&at);
        }
        self.invalidate_visibility();
        web.intensity
    }

    pub(in crate::world) fn enter_player_web(&mut self) {
        if !self.web_fields_enabled()
            || self.boarded_vehicle().is_some()
            || self.field_at(self.player, Web) == 0
            || self.immune_by_trait(Web)
            || self.has_mutation("WEB_WALKER")
        {
            return;
        }
        let level = self.tear_web(self.player);
        let webs = self.webs_mut();
        webs.intensity = (webs.intensity + level).min(3);
        self.running = false;
    }

    pub(in crate::world) fn struggle_web(&mut self) {
        let level = self.webbed();
        if let Some(i) = self.ridden_index() {
            if level == 0 {
                // game::walk_move asks monster::move_effects if only the mount is stuck.
                self.struggle_monster_web(i);
            } else {
                // Character::try_remove_webs uses the rider's web intensity and
                // the pet's dice. One successful attempt releases both.
                let stats = self.zombies[i].stats;
                let force = u64::from(stats.melee_dice) * u64::from(stats.melee_dice_sides);
                if escape(&mut self.webs_mut().rolls, force, level) {
                    self.webs_mut().intensity = 0;
                    self.zombies[i].timers.webbed = 0;
                }
            }
        } else {
            let strength = self.spell_survivor().expect("combat survivor").strength;
            if escape(&mut self.webs_mut().rolls, u64::from(strength), level) {
                self.webs_mut().intensity = 0;
            }
        }
        self.running = false;
        self.reset_aim();
    }

    pub(in crate::world) fn enter_monster_web(&mut self, i: usize) {
        if !self.web_fields_enabled() {
            return;
        }
        let actor = &self.zombies[i];
        let p = actor.position;
        if self.field_at(p, Web) == 0
            || self.vehicle_at(p).is_some()
            || actor
                .definition
                .or_else(|| self.monster_definition(actor.kind))
                .is_some_and(|d| d.flags.contains("WEBWALK") || d.flags.contains("DIGS"))
        {
            return;
        }
        let level = self.tear_web(p);
        let timers = &mut self.zombies[i].timers;
        timers.webbed = (timers.webbed + level).min(3);
    }

    pub(in crate::world) fn struggle_monster_web(&mut self, i: usize) {
        let victim = &self.zombies[i];
        let stats = victim.stats;
        let force = u64::from(stats.melee_dice) * u64::from(stats.melee_dice_sides);
        let level = victim.webbed();
        if escape(&mut self.webs_mut().rolls, force, level) {
            self.zombies[i].timers.webbed = 0;
        }
    }
}
