//! A body of a creature that never lived on its map: a fish from a hook or a
//! trap. It is a birth and its death at the same moment, so that a load builds
//! the creature again from its species and finds only the body.

use super::{
    births::{Birth, BirthCause},
    Corpse, Fate, Side, SlotRange, World,
};
use crate::{fingerprint::Fingerprint, random::Random, Point};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    /// Lay the body of a `body_only` cause on any visited map. It died at
    /// `died_at`, held between the arrival on that map and now, and has rotted
    /// since then. It gives no kill credit. An error changes nothing.
    pub(in crate::world) fn lay_body(
        &mut self,
        zone: &str,
        cause: &BirthCause,
        kind: &str,
        at: Point,
        died_at: u64,
    ) -> Result<usize> {
        ensure!(cause.body_only, "this cause brings living creatures");
        ensure!(
            self.zone_map(zone).is_some_and(|map| map.at(at).is_some()),
            "a body outside the map"
        );
        let rot_rate = self.world_options().rot_rate(3600);
        let life = self.lifecycle.as_ref().context("missing lifecycle")?;
        let rules = life.corpse_rules();
        let decays = life.decay_rules.is_some();
        let population = life
            .zones
            .get(zone)
            .context("bodies need a population record")?;
        let count = population.births.len();
        let now = self.elapsed_moves;
        let died_at = died_at.max(population.arrived).min(now);
        let slot = SlotRange::Births.start() + count;
        ensure!(SlotRange::of(slot) == SlotRange::Births, "too many births");
        let birth = Birth {
            at: self.elapsed_moves,
            cause: cause.name.into(),
            kind: kind.to_owned(),
            maker: None,
            side: Side::Wild,
            position: at,
        };
        // Refuses whatever a load would refuse.
        birth.template(self, zone, slot)?;
        let data = self.map.catalog();
        let def = data.monster_definition(kind).context("unknown body")?;
        ensure!(def.can_leave_corpse(rules), "this species leaves no body");
        let mut body = Corpse {
            slot,
            monster: kind.to_owned(),
            position: at,
            died_at,
            revive_at: None,
            pulped: false,
            damage: 0,
            gibbed: false,
            age_seconds: None,
            rot_remainder: 0,
            carved: Default::default(),
            water_left: None,
            burnt: 0,
            zlave: None,
        };
        let rots = decays && data.corpse_shelf_seconds(def) > 0;
        if rots {
            body.start_rot(now, rot_rate);
        }
        let population = std::sync::Arc::make_mut(
            self.lifecycle
                .as_mut()
                .and_then(|life| life.zones.get_mut(zone))
                .expect("checked population"),
        );
        population.births.push(birth);
        let fate = Fate {
            dead: true,
            non_player_deaths: 1,
            remains: Some(body),
            // `body.start_rot(now, rot_rate)` already accounts for `[died_at..now]`,
            // and `advance_corpse_decay` runs before `Traps::pass` on this tick.
            rots_from: 0,
            ..Fate::default()
        };
        population.changed.insert(slot, fate);
        population.sync_rotting_fate(slot);
        Ok(slot)
    }

    /// The dice of one trap. They do not depend on where the survivor is.
    pub(in crate::world) fn trap_rolls(&self, id: u64, due: u64) -> Random {
        let mut key = Fingerprint::new();
        let seed = self.lifecycle.as_ref().map_or(0, |life| life.seed);
        key.record(&("fish trap", seed, id, due))
            .expect("trap identity");
        Random(key.finish())
    }
}
