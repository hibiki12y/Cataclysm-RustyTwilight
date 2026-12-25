//! Residents share BN's Character escape rules. Their own roll stream keeps
//! a companion's struggle from changing the survivor's next escape attempt.
use super::{Npc, Random, World};
use crate::world::environment::webs::{escape, penalty};
use anyhow::{ensure, Result};

impl Npc {
    pub fn web_speed_penalty(&self) -> u16 {
        penalty(self.webbed)
    }
}

impl World<'_> {
    /// Apply imported effects before checking the starting squares. A native
    /// web walker can already be trapped but never consumes a fresh field.
    pub fn enable_resident_webs(&mut self) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && self.web_fields_enabled()
                && self.community_enabled()
                && !self.resident_webs_enabled(),
            "resident webs require a new community with web contact"
        );
        let seed = self.environment.as_ref().expect("web fields").seed;
        let residents = self.community.as_mut().expect("community");
        residents.state.web_rolls = Some(Random(seed ^ 0x6e70_635f_7765_6273));
        for (id, level, walker) in std::mem::take(&mut residents.imported_webs) {
            let npc = self.npc_mut(id);
            npc.webbed = level;
            npc.web_walker = walker;
        }
        self.resolve_resident_webs();
        Ok(())
    }

    pub fn resident_webs_enabled(&self) -> bool {
        self.community
            .as_ref()
            .is_some_and(|c| c.state.web_rolls.is_some())
    }

    pub(in crate::world) fn resolve_resident_webs(&mut self) {
        if self.resident_webs_enabled() {
            for id in 1..=self.npcs().count() as u32 {
                self.enter_resident_web(id);
            }
        }
    }

    pub(in crate::world) fn enter_resident_web(&mut self, id: u32) {
        if !self.resident_webs_enabled() || self.is_hallu_npc_id(id) {
            return;
        }
        let n = self.npc(id).expect("resident");
        if n.alive() && n.zone == self.active_zone() && !n.web_walker && !self.npc_in_vehicle(id) {
            let level = self.tear_web(n.position);
            if level > 0 {
                // Creature::add_effect replaces an existing explicit intensity.
                // Only two live fields on the same square add their strengths.
                self.npc_mut(id).webbed = level;
                self.spoil_aim(id);
            }
        }
    }

    pub(super) fn struggle_resident_web(&mut self, id: u32, strength: u16) {
        let state = &mut self.community.as_mut().expect("community").state;
        let rolls = state.web_rolls.as_mut().expect("resident web rules");
        let npc = &mut state.npcs[id as usize - 1];
        if escape(rolls, u64::from(strength), npc.webbed) {
            npc.webbed = 0;
        }
    }
}
