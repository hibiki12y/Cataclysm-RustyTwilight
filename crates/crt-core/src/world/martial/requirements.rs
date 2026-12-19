//! Read conditions from the current weapon, live stance buffs and the exact
//! target of a strike. A dormant selection survives equipment and buff changes.
use super::{ensure, Context, DamageType, Direction, Item, Result, Technique, World};
use crate::MeleeAttack;

impl World<'_> {
    pub fn enable_martial_techniques(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.combat_effects_enabled()
                && self.weapon_attacks_enabled()
                && !self.martial_techniques_enabled(),
            "conditional techniques require new combat and weapon rules"
        );
        let arts = self.arts.as_mut().context("martial arts disabled")?;
        arts.requirements = Some(self.map.catalog().technique_requirements_hash()?);
        Ok(())
    }
    pub fn martial_techniques_enabled(&self) -> bool {
        self.arts.as_ref().is_some_and(|a| a.requirements.is_some())
    }
    pub(super) fn technique_skill(&self, starting: u8) -> u8 {
        if self.martial_techniques_enabled() {
            starting.max(self.skill("unarmed"))
        } else {
            starting
        }
    }
    pub(in crate::world) fn technique_supported(&self, t: &Technique) -> bool {
        if self.martial_selection_enabled() {
            t.supported_for_selection()
        } else if self.martial_techniques_enabled() {
            t.supported_with_requirements()
        } else {
            t.supported_in(self.advanced_tactics_enabled())
        }
    }
    pub fn technique_is_attack(&self, t: &Technique) -> bool {
        self.technique_supported(t)
            && !t.dodge_counter
            && !t.block_counter
            && !t.grab_break
            && (!self.martial_selection_enabled()
                || !t.selection.defensive && !t.selection.miss_recovery)
            && t.cost_percent > 0
    }
    /// Return the remembered choice, including a move whose timed buff expired.
    pub fn selected_technique(&self) -> Option<&Technique> {
        self.map
            .catalog()
            .technique(self.arts.as_ref()?.attack.as_deref()?)
    }
    /// A plating module is a substitute for the style's skill threshold,
    /// never for a functional limb. The guard checks the wounds separately.
    pub fn martial_plating(&self) -> [bool; 2] {
        self.martial_style()
            .filter(|_| self.martial_techniques_enabled())
            .map_or([false; 2], |s| {
                [
                    s.arm_block_with_bio_armor_arms && self.has_bionic("bio_armor_arms"),
                    s.leg_block_with_bio_armor_legs && self.has_bionic("bio_armor_legs"),
                ]
            })
    }
    pub(super) fn meets_technique_requirements(
        &self,
        t: &Technique,
        weapon: Option<Item>,
        now: u64,
    ) -> bool {
        let r = &t.requirements;
        if r.wall_adjacent
            && !Direction::ALL
                .into_iter()
                .filter_map(|d| self.player.neighbor(d))
                .filter_map(|p| self.map.at(p))
                .any(|cell| cell.terrain.flags.contains("WALL"))
        {
            return false;
        }
        if !r.req_buffs.iter().all(|id| {
            self.active_buffs(weapon, now)
                .any(|(buff, _, _)| buff.id == *id)
        }) {
            return false;
        }
        let Some(item) = weapon else {
            return r.weapon_damage_requirements.is_empty();
        };
        if !r.weapon_categories_allowed.is_empty()
            && !self.item_definition(item).is_some_and(|def| {
                !def.weapon_categories
                    .is_disjoint(&r.weapon_categories_allowed)
            })
        {
            return false;
        }
        if r.weapon_damage_requirements.is_empty() {
            return true;
        }
        if self.weapon() == Some(item)
            && self.selected_weapon_attack().is_none()
            && self
                .weapon_attacks()
                .any(|p| self.technique_profile(t, item, Some(p)))
        {
            return true;
        }
        self.technique_profile(t, item, self.preview_weapon_attack(item))
    }
    pub(in crate::world) fn technique_profile(
        &self,
        t: &Technique,
        item: Item,
        profile: Option<&MeleeAttack>,
    ) -> bool {
        if !self.martial_techniques_enabled()
            || t.requirements.weapon_damage_requirements.is_empty()
        {
            return true;
        }
        let Some(def) = self.item_definition(item) else {
            return false;
        };
        let level = self
            .preferred_gear_id(item)
            .filter(|_| self.implant_weapon() != Some(item))
            .and_then(|id| self.weapon_condition(id))
            .map_or(0, |c| c.level);
        t.requirements
            .weapon_damage_requirements
            .iter()
            .all(|(&kind, &minimum)| {
                let damage = match (kind, profile) {
                    (DamageType::Bash, Some(a)) => a.bash(def, level),
                    (_, Some(a)) => a.amount(kind, level),
                    (DamageType::Bash, None) => def.bashing_at_level(level),
                    (_, None) if def.edge_type() == kind => def.cutting_at_level(level),
                    _ => 0,
                };
                damage >= minimum
            })
    }
    pub(in crate::world) fn technique_target(&self, t: &Technique, index: usize, now: u64) -> bool {
        if !self.martial_techniques_enabled() {
            return true;
        }
        let target = &self.zombies[index];
        (!t.requirements.downed_target || target.down_until() > now)
            && (!t.requirements.stunned_target || target.stunned_until() > now)
            && (!self.martial_selection_enabled()
                || t.effects.down == 0
                || target.down_until() <= now)
    }
}
