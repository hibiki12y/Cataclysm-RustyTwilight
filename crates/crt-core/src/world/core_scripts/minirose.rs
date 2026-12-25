//! BN `data/json/lua/minirose.lua`: the mininuke implant. Switching it on arms
//! the dead man's switch; the survivor may instead set it off at once. A death
//! with the switch armed sets it off. The bionic is gone before the blast.

use anyhow::{ensure, Context, Result};

use crate::world::{gates, rules::Wave, World};

const BIONIC: &str = "bio_minirose";
const BOMB: &str = "mininuke_act";

/// Whether the rules of `wave` know `id` as this implant, also as a switch.
pub(in crate::world) fn in_rules(id: &str, wave: Option<Wave>) -> bool {
    id == BIONIC && wave.is_some_and(|w| w.reaches(gates::LUA_CORE_EVENTS_OTHERS))
}

impl World<'_> {
    /// Whether switching the minirose on has to ask first: detonate now, or
    /// arm the dead man's switch with [`World::set_bionic`].
    pub fn minirose_asks(&self) -> bool {
        self.hp > 0
            && self.in_wave(gates::LUA_CORE_EVENTS_OTHERS)
            && self.has_bionic(BIONIC)
            && !self.bionic_active(BIONIC)
            && self
                .map
                .catalog()
                .bionic(BIONIC)
                .is_some_and(|b| self.bionic_power_j() >= u64::from(b.activation_j))
    }

    /// The "yes" of BN's question: pay the activation and set the bomb off.
    pub fn detonate_minirose(&mut self) -> Result<()> {
        ensure!(self.minirose_asks(), "cannot detonate the minirose");
        let cost = self
            .map
            .catalog()
            .bionic(BIONIC)
            .context("unknown bionic")?
            .activation_j;
        self.blow_up_minirose(cost);
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }

    /// BN `on_character_death` for the survivor. Does nothing while alive.
    pub fn minirose_dead_mans_switch(&mut self) {
        if self.hp == 0 && self.in_wave(gates::LUA_CORE_EVENTS_OTHERS) && self.bionic_active(BIONIC)
        {
            self.blow_up_minirose(0);
        }
    }

    fn blow_up_minirose(&mut self, cost: u32) {
        self.use_up_bionic(BIONIC, cost);
        let data = self.map.catalog();
        let stats = data
            .item_kind(BOMB)
            .and_then(|kind| data.explosion_stats(kind).or(data.timed_blast(kind)?));
        if let Some(stats) = stats {
            self.detonate_tool(BOMB, self.player, stats, self.elapsed_moves, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Calendar, Catalog, MapSpec, Point, Survivor};
    use serde_json::json;
    use std::path::Path;
    use std::sync::OnceLock;

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_for_mission(&root).unwrap()
        })
    }

    fn yard(wave: Wave) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".".repeat(13); 13],
            "fill_ter": "t_dirt",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 6, y: 6 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w
    }

    fn implanted() -> World<'static> {
        let mut w = yard(Wave::CURRENT);
        w.enable_bionics(&[BIONIC, "bio_power_storage"], 1000)
            .unwrap();
        w
    }

    fn resume(w: &World<'_>) -> World<'static> {
        let state = w.snapshot().unwrap();
        let mut loaded = implanted();
        loaded
            .restore_snapshot(&state, |_| Ok(yard(Wave::CURRENT)))
            .unwrap();
        assert_eq!(
            serde_json::to_value(loaded.snapshot().unwrap()).unwrap(),
            serde_json::to_value(state).unwrap()
        );
        loaded
    }

    /// "Yes" removes the implant and then sets the mininuke off where the
    /// survivor stands. Checked by the lost bionic and the deadly blast.
    #[test]
    fn detonating_removes_the_implant_and_blasts_the_survivor() {
        let mut w = implanted();
        assert!(w.minirose_asks());
        w.detonate_minirose().unwrap();
        assert!(!w.has_bionic(BIONIC));
        assert_eq!(w.hp(), 0);
        assert!(w.detonate_minirose().is_err());
    }

    /// "No" leaves the switch armed, a save keeps it, and the death of the
    /// survivor sets it off. The death is staged by taking the last hit point.
    #[test]
    fn an_armed_switch_survives_a_save_and_fires_on_death() {
        let mut w = implanted();
        w.set_bionic(BIONIC, true).unwrap();
        assert!(w.bionic_active(BIONIC) && !w.minirose_asks());
        w.apply(Action::Wait);
        assert!(w.has_bionic(BIONIC), "a living survivor keeps it");
        let mut w = resume(&w);
        assert!(w.bionic_active(BIONIC));
        w.hp = 0;
        w.apply(Action::Wait);
        assert!(!w.has_bionic(BIONIC));
        assert!(!resume(&w).has_bionic(BIONIC), "a spent one stays spent");
    }

    /// A disarmed switch does nothing on death, as BN asks for an active one.
    #[test]
    fn a_disarmed_switch_stays_in_the_body() {
        let mut w = implanted();
        w.hp = 0;
        w.apply(Action::Wait);
        assert!(w.has_bionic(BIONIC));
    }

    /// A campaign of an older release never knew the implant, so nothing there
    /// can change. Checked by the refused setup.
    #[test]
    fn an_older_campaign_has_no_minirose() {
        let mut w = yard(Wave::of_release("0.209.0").unwrap());
        assert!(w.enable_bionics(&[BIONIC], 0).is_err());
        assert!(!w.minirose_asks());
    }
}
