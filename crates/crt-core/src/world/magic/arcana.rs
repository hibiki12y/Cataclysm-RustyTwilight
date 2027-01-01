//! Effects that require the local map, a real inventory or an allied actor.
use super::{effects, Spell, SpellEffect, SpellPreview, SpellStatus, World};
use crate::{Item, Outcome, Point, SpawnKind, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub fn arcana_enabled(&self) -> bool {
        self.magic_enabled()
            && (self.map.catalog().arcana_enabled() || self.standalone_item_spells())
    }

    pub fn companion_spells(&self, id: u32) -> &[SpellStatus] {
        self.magic
            .as_ref()
            .and_then(|s| s.allies.get(&id))
            .map_or(&[], Vec::as_slice)
    }

    pub(in crate::world) fn companion_bonuses(&self, id: u32) -> (u32, u16) {
        self.companion_spells(id)
            .iter()
            .filter_map(|e| self.map.catalog().effect_rules(&e.spell))
            .fold((0, 0), |(speed, strength), r| {
                (
                    speed.saturating_add(r.speed.max(0) as u32),
                    strength.saturating_add(r.strength.max(0) as u16),
                )
            })
    }

    pub(super) fn can_aid(&self, spell: &Spell, p: Point) -> bool {
        self.arcana_enabled()
            && spell.targets.contains("ally")
            && self.npc_at(p).is_some_and(|n| !n.hostile)
            && (spell.effect == Some(SpellEffect::Heal)
                || spell
                    .rules
                    .as_ref()
                    .is_some_and(|r| r.speed > 0 || r.strength > 0))
    }

    pub(super) fn aid_companion(
        &mut self,
        spell: &Spell,
        cast: SpellPreview,
        power: i32,
    ) -> Result<u16> {
        let id = self.npc_at(cast.target).context("missing companion")?.id;
        if spell.effect == Some(SpellEffect::Heal) {
            let amount = power.unsigned_abs().min(u32::from(u16::MAX)) as u16;
            return Ok(self.heal_resident(id, amount));
        }
        let duration = spell
            .rules
            .as_ref()
            .expect("enchantment")
            .duration(cast.level);
        let buffs = self
            .magic
            .as_mut()
            .expect("magic")
            .allies
            .entry(id)
            .or_default();
        effects::apply(buffs, spell, cast.level, duration);
        Ok(0)
    }

    pub fn conjuration(&self, id: u64) -> Option<&SpellStatus> {
        self.magic.as_ref()?.creations.get(&id)
    }

    /// A carried burn covers the eyes, whether this game or BN conjured it.
    pub(in crate::world) fn conjured_blindness(&self) -> bool {
        let data = self.map.catalog();
        // Every query of a square asks this, so look for the item only when
        // the survivor carries one.
        data.extended_spells()
            && data
                .item_kind("overcharge_burn_scar")
                .filter(|&scar| self.count(scar) > 0)
                .is_some_and(|scar| {
                    self.instances().any(|it| {
                        it.kind == scar
                            && it.position.is_none()
                            && self.conjured_seconds(it.id).is_some()
                    })
                })
    }

    pub(in crate::world) fn conjured_light(&self) -> u16 {
        if !self.arcana_enabled() {
            return 0;
        }
        [
            "magic_light",
            "magic_lamp",
            "finger_firelighter",
            "flamesword",
            "stormhammer",
        ]
        .iter()
        .filter_map(|name| self.map.catalog().item_kind(name))
        .filter(|&kind| self.count(kind) > 0)
        .filter_map(|kind| {
            self.item_definition(kind)?
                .flags
                .iter()
                .find_map(|flag| flag.strip_prefix("LIGHT_")?.parse().ok())
        })
        .max()
        .unwrap_or(0)
    }

    /// An empty vessel for a conjured liquid. BN `consume_liquid( granted, 1 )`
    /// also offers those within one step. Carried ones come first.
    fn vessel(&self, kind: Item, n: u16) -> Option<u64> {
        let around = self.in_wave(crate::gates::ITEMS_FILL_BUCKETS);
        self.instances()
            .filter(|it| {
                (it.position.is_none() || around && self.usable_here(it.id, it.position))
                    && self.contents(it.id).is_none()
                    && self.remaining_charges(it.id, kind) >= n
            })
            .min_by_key(|it| it.position.is_some())
            .map(|it| it.id)
    }
    fn product(&self, spell: &Spell) -> Option<Item> {
        let name = spell.rules.as_ref()?.product.as_deref()?;
        let data = self.map.catalog();
        data.spawn_enabled(SpawnKind::Item, name)
            .then(|| data.item_kind(name))?
    }
    fn create(&mut self, spell: &Spell, level: u8, power: i32) -> Result<()> {
        let kind = self.product(spell).context("unavailable conjuration")?;
        let count = u16::try_from(power.max(1))?;
        ensure!(count <= 256, "too many conjured items");
        let def = self
            .map
            .catalog()
            .definition_for_item(kind)
            .expect("known creation");
        if def.liquid {
            let vessel = self
                .vessel(kind, count)
                .context("need an empty sealed vessel")?;
            self.fill_empty_vessel(vessel, kind, count)?;
            return Ok(());
        }
        let temporary =
            !spell.flags.contains("PERMANENT") && self.map.catalog().food_stats(kind).is_none();
        // A sub-second ethereal object expires in the casting turn.
        if temporary
            && self.map.catalog().extended_spells()
            && spell.rules.as_ref().expect("creation").duration(level) == 0
        {
            return Ok(());
        }
        let packed = self.map.catalog().extended_spells()
            && def.count_by_charges
            && count <= def.default_charges;
        for i in 0..if packed { 1 } else { count } {
            let stored = !self.manual_pickup() || self.can_store(kind, 1, false);
            let id = self.insert_items(kind, 1, None)?;
            if packed {
                self.set_conjured_count(id, count);
            }
            let change = self.gear_change(id);
            let equippable = matches!(change, Outcome::Worn(_))
                || !self.keep_hands_free()
                    && self.weapon().is_none()
                    && matches!(change, Outcome::Wielded(_));
            if i == 0 && equippable {
                self.toggle_instance(id);
            } else if !stored {
                ensure!(self.can_drop_at(self.player), "no room for creation");
                self.put_creation_down(id);
            }
            if temporary {
                let seconds = spell.rules.as_ref().expect("creation").duration(level);
                ensure!(seconds > 0, "missing conjuration lifetime");
                self.magic.as_mut().expect("magic").creations.insert(
                    id,
                    SpellStatus {
                        spell: spell.id.clone(),
                        level,
                        seconds,
                        intensity: 1,
                    },
                );
            }
        }
        self.invalidate_visibility();
        Ok(())
    }
    pub(in crate::world) fn free_square(&self, p: Point) -> bool {
        p != self.player
            && self.map.standing_cost(p).is_some()
            && self.vehicle_at(p).is_none()
            && self.npc_at(p).is_none()
            && !self.zombies.iter().any(|z| z.position == p)
    }
    pub(in crate::world) fn nearby_squares(
        &self,
        center: Point,
        radius: u16,
    ) -> impl Iterator<Item = Point> {
        let end_x = center.x.saturating_add(radius).min(self.map.width() - 1);
        let end_y = center.y.saturating_add(radius).min(self.map.height() - 1);
        (center.y.saturating_sub(radius)..=end_y).flat_map(move |y| {
            (center.x.saturating_sub(radius)..=end_x).map(move |x| Point { x, y })
        })
    }
    fn landings(&self, spell: &Spell, level: u8) -> Vec<Point> {
        let min = spell.range(level);
        let max = min.saturating_add(spell.radius(level));
        self.nearby_squares(self.player, max)
            .filter(|&p| {
                (min..=max).contains(&self.distance_to(self.player, p)) && self.free_square(p)
            })
            .collect()
    }
    pub(super) fn arcane_target(&self, spell: &Spell, level: u8, p: Point) -> bool {
        if !self.arcana_enabled()
            || (self.is_riding()
                && matches!(
                    spell.effect,
                    Some(SpellEffect::Blink | SpellEffect::Teleport)
                ))
        {
            return false;
        }
        match spell.effect {
            Some(SpellEffect::Transform) => {
                self.spell_terrain_targets(spell, level, p).next().is_some()
            }
            Some(SpellEffect::Teleport) => {
                p == self.player
                    && self.boarded_vehicle().is_none()
                    && !self.landings(spell, level).is_empty()
            }
            Some(SpellEffect::Blink) => self.boarded_vehicle().is_none() && self.free_square(p),
            Some(SpellEffect::Redistribute) => p == self.player && self.injuries.is_some(),
            Some(SpellEffect::Create) => {
                p == self.player
                    && self.product(spell).is_some_and(|kind| {
                        let n = spell.power(level).1.max(1);
                        n <= 256
                            && self.item_definition(kind).is_some_and(|it| {
                                !it.liquid || self.vessel(kind, n as u16).is_some()
                            })
                    })
            }
            Some(SpellEffect::Summon) => !self.summon_sites(spell, level, p).is_empty(),
            _ => false,
        }
    }
    pub(super) fn cast_arcane(
        &mut self,
        spell: &Spell,
        cast: SpellPreview,
        power: i32,
    ) -> Result<()> {
        match spell.effect.expect("supported") {
            SpellEffect::Transform => self.alter_terrain(spell, cast, power)?,
            SpellEffect::Create => self.create(spell, cast.level, power)?,
            SpellEffect::Summon => self.call_creatures(spell, cast, power)?,
            SpellEffect::Redistribute => self.redistribute_health(),
            SpellEffect::Teleport | SpellEffect::Blink => {
                let p = if spell.effect == Some(SpellEffect::Blink) {
                    cast.target
                } else {
                    let spots = self.landings(spell, cast.level);
                    ensure!(!spots.is_empty(), "no open landing place");
                    spots[self
                        .magic
                        .as_mut()
                        .expect("magic")
                        .rolls
                        .below(spots.len() as u64) as usize]
                };
                self.arrive(p);
                self.running = false;
                self.reset_aim();
                self.refresh_senses();
            }
            _ => unreachable!("utility spell"),
        }
        Ok(())
    }
    /// Drop conjuration entries whose physical item was destroyed immediately
    /// (for example by a 0-delay trap blast) without advancing durations.
    pub(in crate::world) fn prune_lost_conjurations(&mut self) {
        let Some(state) = self.magic.as_mut() else {
            return;
        };
        let mut created = std::mem::take(&mut state.creations);
        created.retain(|&id, _| self.conjured_kind(id).is_some());
        self.magic.as_mut().expect("magic").creations = created;
    }

    pub(super) fn expire_conjurations(&mut self, turns: u64) {
        let seconds = turns.min(u64::from(u32::MAX)) as u32;
        let before = (self.elapsed_moves / u64::from(MOVES_PER_TURN)).saturating_sub(turns);
        let state = self.magic.as_mut().expect("magic");
        state.allies.retain(|_, rows| {
            rows.retain_mut(|e| {
                e.seconds = e.seconds.saturating_sub(seconds);
                e.seconds != 0
            });
            !rows.is_empty()
        });
        let mut created = std::mem::take(&mut state.creations);
        created.retain(|&id, e| {
            let last = before + u64::from(e.seconds);
            e.seconds = e.seconds.saturating_sub(seconds);
            if e.seconds == 0 {
                self.fade_item(id, last);
                false
            } else {
                self.conjured_kind(id).is_some()
            }
        });
        self.magic.as_mut().expect("magic").creations = created;
        self.expire_summons();
    }
    pub(in crate::world) fn validate_conjurations(&self) -> Result<()> {
        let Some(state) = self.magic.as_ref() else {
            return Ok(());
        };
        ensure!(
            state.terrain.keys().all(|id| self.zone_map(id).is_some()),
            "unknown altered zone"
        );
        for (&id, effects) in &state.allies {
            ensure!(
                self.arcana_enabled() && self.npc(id).is_some() && !effects.is_empty(),
                "invalid ally enchantment"
            );
            self.validate_spell_effects(effects, true)?;
            for e in effects {
                let spell = self.spell(&e.spell).expect("validated");
                ensure!(
                    spell.targets.contains("ally")
                        && spell
                            .rules
                            .as_ref()
                            .is_some_and(|r| r.strength > 0 || r.speed > 0),
                    "invalid ally effect"
                );
            }
        }
        for (&id, e) in &state.creations {
            let spell = self.spell(&e.spell).context("unknown conjuration")?;
            let kind = self.conjured_kind(id).context("missing conjuration")?;
            ensure!(
                self.arcana_enabled()
                    && spell.effect == Some(SpellEffect::Create)
                    && !spell.flags.contains("PERMANENT")
                    && self.product(spell) == Some(kind)
                    && self.knows_effect_source(&e.spell, e.level)
                    && e.intensity == 1
                    && (1..=spell.rules.as_ref().expect("creation").duration(e.level))
                        .contains(&e.seconds),
                "invalid conjuration"
            );
        }
        Ok(())
    }
}
