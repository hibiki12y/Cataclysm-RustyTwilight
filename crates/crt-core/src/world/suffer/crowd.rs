//! The world option CROWD_CRUSH: many holders at once press the breath out
//! of the survivor (BN `suffer_while_grabbed`).

use super::Suffering;
use crate::{
    random::Random,
    world::{bionics::SignKind, World},
    BodyPart,
};

pub(super) const CRUSH: Suffering = Suffering {
    name: "crowd_crush",
    wave: crate::world::gates::UI_WORLD_SETUP,
    applies: |w| w.asked_bool("CROWD_CRUSH") == Some(true) && w.injuries().is_some() && w.grabbed(),
    act: |w, second, rolls| w.crushed_by_crowd(second, rolls),
};

impl World<'_> {
    /// The strength of everybody who holds the survivor.
    fn crowd(&self) -> u32 {
        let data = self.map.catalog();
        let strength = |actor: &crate::Monster| {
            let kind = data.monster_definition(actor.kind.id());
            kind.map_or(1, |kind| u32::from(kind.grab_strength()))
        };
        self.grabbers().map(strength).sum()
    }

    /// The holders that a body of this size stands.
    fn crowd_limit(&self) -> u32 {
        // creature_size + 1, less one, and never under two.
        match self.size_penalty() {
            -10 => 3,
            -20 => 4,
            _ => 2,
        }
    }

    /// CROWD_CRUSH_RESIST, the chance in 100 to breathe at the very limit.
    fn crowd_resistance(&self, second: u64) -> u64 {
        let mut chance = 5;
        for (held, add) in [
            (self.has_mutation("TRANSPIRATION"), 4),
            (self.has_mutation("SLIMESPAWNER"), 8),
            (self.mutation_powered("SHELL2"), 8),
            (
                self.combat_effects_enabled() && self.downed_at(second * super::SECOND),
                -4,
            ),
        ] {
            chance += if held { add } else { 0 };
        }
        chance.clamp(0, 95) as u64
    }

    fn crushed_by_crowd(&mut self, second: u64, mut rolls: Random) {
        let (crowd, limit) = (self.crowd(), self.crowd_limit());
        if crowd < limit {
            return;
        }
        let full = self.max_oxygen();
        let tactics = self.tactics.as_mut().expect("a held survivor");
        let breath = tactics.breath.filter(|&left| left > 0).unwrap_or(full);
        tactics.breath = Some(breath);
        if crowd == limit && rolls.below(100) < self.crowd_resistance(second) {
            return;
        }
        let lost = if crowd == limit {
            rolls.below(2)
        } else if crowd <= 2 * limit {
            1 + rolls.below(2)
        } else {
            2 + rolls.below(3)
        };
        let breath = breath.saturating_sub(lost as u8);
        self.tactics.as_mut().expect("a held survivor").breath = Some(breath);
        if breath <= 5 {
            self.effect_hurt(BodyPart::Torso, 1 + rolls.below(4) as i32, false);
        }
        // The sign of the last action lives with the implants.
        if !self.survival_implants() {
            return;
        }
        match breath {
            0..=15 => self.show_sign(SignKind::Crushed, second),
            16..=25 => self.show_sign(SignKind::Breathless, second),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::SECOND, *};
    use crate::{
        catalog::checkout::checkout, overmap::ScenarioStart, setup::WorldSetup, Calendar, Catalog,
        Point, Survivor, Wave,
    };

    /// A survivor whom `holders` zombies have held for `seconds`.
    fn held<'a>(data: &'a Catalog, holders: usize, seconds: u64) -> World<'a> {
        let mut w = fresh_held(data, holders, Wave::CURRENT);
        for z in &mut w.zombies {
            z.timers.set_holding_until(1000 * SECOND);
        }
        for second in 0..seconds {
            w.elapsed_moves = (second + 1) * SECOND;
            w.suffer_from(&[CRUSH], second * SECOND);
        }
        w
    }

    fn fresh_held<'a>(data: &'a Catalog, holders: usize, wave: Wave) -> World<'a> {
        let characters = data.character_catalog().unwrap();
        let start = ScenarioStart {
            seed: 42,
            location: characters.start_location("sloc_shelter").unwrap(),
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(data),
            wave,
        };
        let (mut w, _) = World::new_scenario(data, &checkout().1, start).unwrap();
        w.clear_starting_monsters(w.player()).unwrap();
        w.enable_injuries().unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.player = Point { x: 60, y: 60 };
        for x in 0..holders as u16 {
            let place = Point { x: 59 + x, y: 59 };
            w.spawn_native_monster(place, "mon_zombie", false).unwrap();
        }
        w
    }

    /// What: CROWD_CRUSH drains breath when enough grabbers hold the survivor,
    /// hurts the torso at <= 5 breath, persists across save/restore, and rejects
    /// breath records in worlds without CROWD_CRUSH or on pre-wave-14 saves.
    /// Why: BN's `suffer_while_grabbed` is gated behind `CROWD_CRUSH` and wave
    /// `UI_WORLD_SETUP`; snapshots must round-trip cleanly and refuse forged breath.
    /// How: hold a survivor with 1..=3 zombies, check breath/torso/restore, then
    /// verify rejection without the option, on 0.220.0, and above `max_oxygen()`.
    #[test]
    fn a_crowd_presses_the_breath_out() {
        let mut setup = WorldSetup::default();
        setup.set_option("CROWD_CRUSH", "true").unwrap();
        let data = checkout().0.for_world(&setup).unwrap();
        let breath = |w: &World<'_>| w.tactics.as_ref().unwrap().breath;
        let torso = |w: &World<'_>| w.injuries().unwrap().part(BodyPart::Torso).hp;

        let whole = torso(&held(&data, 3, 0));
        let mut w = held(&data, 3, 20);
        assert!((6..=26).contains(&breath(&w).unwrap()));
        assert_eq!(torso(&w), whole);
        assert!(torso(&held(&data, 3, 46)) < whole);

        // Breath survives snapshot save/restore byte-for-byte after grabs end.
        w.release_grabs(None);
        let snap = w.snapshot().unwrap();
        let bytes = serde_json::to_vec(&snap).unwrap();
        let mut resumed = fresh_held(&data, 3, Wave::CURRENT);
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(breath(&resumed), breath(&w));
        assert_eq!(
            serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap(),
            bytes
        );

        // Forged breath is rejected when CROWD_CRUSH is off, on 0.220.0, or above max_oxygen.
        let mut plain = fresh_held(&checkout().0, 3, Wave::CURRENT);
        assert!(plain.restore_snapshot(&snap, |_| unreachable!()).is_err());
        let mut older = fresh_held(&data, 3, Wave::of_release("0.220.0").unwrap());
        assert!(older.restore_snapshot(&snap, |_| unreachable!()).is_err());
        let mut forged = serde_json::to_value(&snap).unwrap();
        forged["tactics"]["breath"] = serde_json::json!(200);
        let mut check = fresh_held(&data, 3, Wave::CURRENT);
        assert!(check
            .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
            .is_err());

        assert!((26..=46).contains(&breath(&held(&data, 2, 20)).unwrap()));
        assert_eq!(breath(&held(&data, 1, 20)), None);
        let w = held(&checkout().0, 3, 46);
        assert_eq!((breath(&w), torso(&w)), (None, whole));
    }
}
