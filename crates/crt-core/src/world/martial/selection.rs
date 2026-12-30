//! Automatic attacks draw after the actual hit and critical rolls. No menu,
//! preview, failed action or legacy campaign consumes a selection roll.
use super::{ensure, gates, Context, Deserialize, Result, Serialize, Technique, World};
use crate::{random::Random, MeleeAttack};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    pub(super) rules: u64,
    pub(super) automatic: bool,
}

#[derive(Clone, Copy)]
pub(in crate::world) enum Trigger {
    Strike { critical: bool },
    Dodge,
    Block,
}

impl<'a> World<'a> {
    pub fn enable_martial_selection(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.martial_techniques_enabled()
                && !self.martial_selection_enabled(),
            "selection requires new martial techniques"
        );
        let rules = self.map.catalog().technique_selection_hash()?;
        let automatic = self.in_wave(gates::COMBAT_AUTO_TECHNIQUES);
        self.arts.as_mut().expect("martial arts").selection = Some(Selection { rules, automatic });
        Ok(())
    }

    pub fn martial_selection_enabled(&self) -> bool {
        self.arts.as_ref().is_some_and(|a| a.selection.is_some())
    }

    pub fn automatic_techniques(&self) -> bool {
        self.arts
            .as_ref()
            .and_then(|a| a.selection)
            .is_some_and(|s| s.automatic)
    }

    /// Manual selection and automatic selection are mutually exclusive.
    pub fn select_automatic_techniques(&mut self) -> Result<()> {
        ensure!(self.hp > 0, "survivor cannot fight");
        let arts = self.arts.as_mut().context("martial arts disabled")?;
        arts.selection
            .as_mut()
            .context("automatic techniques disabled")?
            .automatic = true;
        arts.attack = None;
        Ok(())
    }

    pub fn weapon_techniques(&self) -> impl Iterator<Item = &'a Technique> + '_ {
        self.weapon_techniques_at(self.elapsed_moves)
    }

    fn weapon_techniques_at(&self, now: u64) -> impl Iterator<Item = &'a Technique> + '_ {
        let data = self.map.catalog();
        let style = self
            .martial_style()
            .or_else(|| data.martial_style("style_none"));
        self.martial_weapon(self.weapon())
            .filter(|_| self.martial_selection_enabled())
            .and_then(|w| self.item_definition(w))
            .into_iter()
            .flat_map(|def| &def.techniques)
            .filter_map(move |id| data.technique(id))
            .filter(move |t| style.is_some_and(|s| self.eligible(s, t, self.weapon(), now)))
    }

    pub fn miss_recovery(&self) -> Option<&'a Technique> {
        if !self.martial_selection_enabled() {
            return None;
        }
        self.weapon_techniques()
            .chain(self.available_techniques())
            .find(|t| t.selection.miss_recovery)
    }

    pub(in crate::world) fn valid_for_strike(
        &self,
        t: &Technique,
        index: usize,
        now: u64,
        profile: Option<&MeleeAttack>,
    ) -> bool {
        self.technique_target(t, index, now)
            && (!t.effects.disarm || self.zombies[index].armed())
            && self
                .weapon()
                .map_or(true, |kind| self.technique_profile(t, kind, profile))
            && t.effects
                .area
                .map_or(true, |area| !self.area_targets(index, area).is_empty())
    }

    pub(in crate::world) fn pick_technique(
        &self,
        trigger: Trigger,
        index: usize,
        now: u64,
        profile: Option<&MeleeAttack>,
        rolls: &mut Random,
    ) -> Option<&'a Technique> {
        // BN appends style moves to the weapon's list. A shared move therefore
        // gets both tickets without expanding large weights into repeated rows.
        let mut pool = Vec::new();
        let mut total = 0u64;
        for t in self
            .weapon_techniques_at(now)
            .chain(self.techniques_at(now))
        {
            let applies = match trigger {
                Trigger::Strike { critical } => {
                    self.technique_is_attack(t) && t.permits_hit(critical)
                }
                Trigger::Dodge => t.dodge_counter && t.permits_counter(false),
                Trigger::Block => t.block_counter && t.permits_counter(false),
            };
            if !applies || t.selection.defensive || !self.valid_for_strike(t, index, now, profile) {
                continue;
            }
            let weight = t.selection.weighting;
            if weight < -1 && rolls.below(u64::from(weight.unsigned_abs())) != 0 {
                continue;
            }
            total += weight.max(1) as u64;
            pool.push((total, t));
        }
        if total == 0 {
            return None;
        }
        let pick = rolls.below(total);
        pool.into_iter()
            .find(|(end, _)| pick < *end)
            .map(|(_, t)| t)
    }
}
