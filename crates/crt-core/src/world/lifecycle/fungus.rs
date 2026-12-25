//! BN monster::make_fungus and fungal_effects::fungalize. Permanent monsters
//! keep their spawn slot and original equipment through conversion. The
//! checkpoint records when to apply the catalog's rule, never a target id.
use super::{Lifecycle, Monster, World, MOVES_PER_TURN};
use crate::Wave;
use crate::{
    fingerprint::Fingerprint, random::Random, Catalog, Direction, FieldKind, MonsterDefinition,
    Point, SpawnKind,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Conversion {
    pub(in crate::world) at: u64,
    /// Number of ordinary upgrades already applied to this spawn slot.
    pub(in crate::world) stage: u8,
    /// A later mutation cannot change the decision made at contact.
    pub(in crate::world) loyal: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rules {
    hash: u64,
    rolls: Random,
}

impl Lifecycle {
    pub(super) fn rules(&self) -> (u64, Option<u64>, Option<u64>) {
        (
            self.rules,
            self.decay_rules,
            self.fungus.as_ref().map(|f| f.hash),
        )
    }
}

enum Reaction<'a> {
    Immune,
    Vulnerable,
    Transform(&'a MonsterDefinition),
}

fn reaction<'a>(data: &'a Catalog, id: &str) -> Reaction<'a> {
    let Some(def) = data.monster_definition(id) else {
        return Reaction::Immune;
    };
    // The BN importer removes hallucinations before assigning physical slots.
    if def.species.contains("FUNGUS")
        || def.flags.contains("NO_FUNG_DMG")
        || !["flesh", "hflesh", "veggy", "iflesh", "bone"]
            .iter()
            .any(|material| def.combat.materials.contains(*material))
    {
        return Reaction::Immune;
    }
    def.fungalize_into
        .as_deref()
        .filter(|target| data.spawn_enabled(SpawnKind::Monster, target))
        .and_then(|target| data.monster_definition(target))
        .filter(|m| m.hp != 0 && m.attack_cost != 0 && m.species.contains("FUNGUS"))
        .map_or(Reaction::Vulnerable, Reaction::Transform)
}

impl<'a> Monster<'a> {
    fn fungal_form(
        &mut self,
        def: &'a MonsterDefinition,
        turn: Conversion,
        effects: bool,
        projectiles: bool,
        // None for a replay, where the saved clocks replace these.
        named: Option<(&Catalog, Wave)>,
    ) {
        // monster::poly truncates the ratio after multiplying by the new
        // maximum. An injured creature can die when the result is zero.
        let fraction = f64::from(self.hp) / f64::from(self.max_hp());
        let web = self.timers.webbed;
        let stunned = self.timers.stunned_until;
        let down = self.timers.down_until;
        let sap = self.timers.sap_until;
        let marked = self.timers.marked_until;
        self.transform(def);
        self.hp = (fraction * f64::from(self.max_hp())) as u16;
        self.timers.webbed = web;
        self.timers.stunned_until = stunned;
        self.timers.down_until = down;
        self.timers.sap_until = sap;
        self.timers.marked_until = marked;
        self.timers
            .reset_attacks(def, turn.at, effects, projectiles);
        if let Some((data, wave)) = named {
            self.restart_named_attacks(data, turn.at, Some(wave));
        }
        if !turn.loyal {
            self.mission_pet = None;
            self.timers.nickname = None;
            self.forget_feeding();
            self.timers.pet_play = None;
            self.timers.allegiance = None;
            if let Some(origin) = self.offspring.as_mut().filter(|o| o.pet) {
                origin.pet = false;
                origin.side = super::Side::Wild;
            }
            if let Some(native) = &mut self.native {
                let n = std::sync::Arc::make_mut(native);
                n.mood.friendly = false;
                n.pet = None;
            }
        }
    }

    /// Rebuild the form before checking the live actor or its corpse. The
    /// original monster may already have risen before it was converted.
    pub(in crate::world) fn restore_fungus(
        &mut self,
        data: &'a Catalog,
        turn: Conversion,
    ) -> Result<bool> {
        let Reaction::Transform(def) = reaction(data, self.kind.id()) else {
            anyhow::bail!("invalid fungal conversion source");
        };
        let revives = data
            .monster_definition(self.kind.id())
            .is_some_and(|m| m.flags.contains("REVIVES"));
        self.fungal_form(def, turn, false, false, None);
        Ok(revives)
    }
}

impl World<'_> {
    /// Enable the separate fungal rules only for campaigns that track
    /// spawn histories and the stunned status.
    pub fn enable_fungal_monsters(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.advanced_tactics_enabled()
                && !self.fungal_monsters_enabled(),
            "fungal monsters require a new tactical world"
        );
        let state = self
            .lifecycle
            .as_mut()
            .context("monster lifecycle disabled")?;
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        // Bile and milk absorption belong to the native companion rules, and
        // kinds from later waves have a checksum of their own.
        for (kind, rules) in &data.climate.fields {
            if kind.classic() && !kind.companion_field() {
                hash.record(&(kind, rules.gas_absorption))?;
            }
        }
        let gas = &data.climate.fields[&FieldKind::FungicidalGas];
        hash.record(&(
            gas,
            gas.underwater_age,
            &gas.convection,
            gas.eye_protection,
            &gas.dangerous,
            &gas.immune_traits,
        ))?;
        for kind in [
            crate::CombatCondition::Poisoned,
            crate::CombatCondition::BadlyPoisoned,
        ] {
            hash.record(&data.gas_rule(kind).map(|r| (r, &r.symptoms)))?;
        }
        hash.record(
            &data
                .bionic("bio_taste_blocker")
                .map(|b| (b, b.taste_blocker())),
        )?;
        for (item, def) in data.item_entries() {
            let id = &def.id;
            if let Some(filter) = data.gas_mask_filter(item) {
                hash.record(&(id, filter, def.charges_per_use))?;
                if let Some(hood) = data.filter_hood(item) {
                    hash.record(&(hood, def.wind_resist, def.wet_loss, &def.flags))?;
                }
            }
            if let Some(stats) = def.fungicide {
                hash.record(&(id, stats))?;
            }
        }
        for def in data.monster_definitions() {
            hash.record(&(
                &def.id,
                &def.species,
                &def.combat.materials,
                &def.fungalize_into,
                data.spawn_enabled(SpawnKind::Monster, &def.id),
            ))?;
        }
        state.fungus = Some(Rules {
            hash: hash.finish(),
            rolls: Random(state.seed ^ 0x6675_6e67_7573_0001),
        });
        Ok(())
    }

    pub fn fungal_monsters_enabled(&self) -> bool {
        self.lifecycle.as_ref().is_some_and(|s| s.fungus.is_some())
    }

    /// Direct BN conversion. Immune species return true. False means
    /// that the calling spore, haze or fungicide handles the failed roll.
    pub fn make_fungus(&mut self, pos: Point) -> Option<bool> {
        if !self.fungal_monsters_enabled() {
            return None;
        }
        let index = self.zombies.iter().position(|m| m.position == pos)?;
        Some(self.convert_monster(index, self.elapsed_moves))
    }

    pub(in crate::world) fn convert_monster(&mut self, index: usize, at: u64) -> bool {
        let actor = &self.zombies[index];
        // BN counts a phantasm as immune.
        if actor.is_hallucination() {
            return true;
        }
        let def = match reaction(self.map.catalog(), actor.kind.id()) {
            Reaction::Immune => return true,
            Reaction::Vulnerable => return false,
            Reaction::Transform(def) => def,
        };
        let loyal = self.has_mutation("THRESH_MYCUS") || self.has_mutation("MYCUS_FRIEND");
        let slot = actor.spawn_index;
        // A wild creature must not continue to share the rider's square.
        let mut position = actor.position;
        if self.ridden_slot() == Some(slot) && (!loyal || !def.animal_mount()) {
            let Some(p) = Direction::ALL
                .into_iter()
                .filter_map(|d| position.neighbor(d))
                .find(|&p| {
                    self.free_square(p) && self.map.at(p).is_some_and(|c| def.allows_water_depth(c))
                })
            else {
                return false;
            };
            self.release_mount();
            position = p;
        }
        if !self
            .map
            .at(position)
            .is_some_and(|c| def.allows_water_depth(c))
        {
            return false;
        }
        let effects = self.combat_effects_enabled();
        let projectiles = self.native_companion_actions_enabled();
        let named = self.wave.map(|wave| (self.map.catalog(), wave));
        let actor = &mut self.zombies[index];
        let mut turn = Conversion {
            at,
            stage: 0,
            loyal,
        };
        if let Some(summon) = &mut actor.summon {
            summon.fungus = Some(turn);
        } else {
            let id = self.zones.active.as_deref().unwrap_or("valley");
            let state = self.lifecycle.as_mut().expect("enabled");
            let history = state
                .zones
                .get_mut(id)
                .expect("zone")
                .changed
                .entry(slot)
                .or_default();
            turn.stage = history.stages.len() as u8;
            history.fungus = Some(turn);
        }
        actor.position = position;
        actor.fungal_form(def, turn, effects, projectiles, named);
        let credit = crate::world::death::KillCredit::Shared;
        if actor.hp == 0 && self.apply_monster_hit(index, 0, credit) != crate::Outcome::Killed {
            self.zombies[index].hp = 1;
        }
        true
    }

    /// An occupied square consumes the spores even if the monster is
    /// immune. Failed conversions stun and damage without an armor roll.
    pub fn fungalize_monster(&mut self, pos: Point) -> bool {
        match self.make_fungus(pos) {
            None => return false,
            Some(true) => return true,
            Some(false) => {}
        }
        let rng = &mut self
            .lifecycle
            .as_mut()
            .and_then(|s| s.fungus.as_mut())
            .expect("enabled")
            .rolls;
        let duration = (1 + rng.below(3)) * u64::from(MOVES_PER_TURN);
        let damage = 25 + rng.below(26) as u16;
        let index = self
            .zombies
            .iter()
            .position(|m| m.position == pos)
            .expect("occupied");
        let m = &mut self.zombies[index];
        m.timers.stunned_until = m
            .timers
            .stunned_until
            .max(self.elapsed_moves.saturating_add(duration));
        let credit = crate::world::death::KillCredit::Shared;
        self.apply_monster_hit(index, u32::from(damage), credit);
        true
    }

    /// iuse::fungicide kills a vulnerable monster when no form exists.
    pub fn fungicide_monster(&mut self, pos: Point) -> bool {
        match self.make_fungus(pos) {
            None => false,
            Some(true) => true,
            Some(false) => {
                let index = self
                    .zombies
                    .iter()
                    .position(|m| m.position == pos)
                    .expect("occupied");
                self.kill_monster(index)
            }
        }
    }
}
