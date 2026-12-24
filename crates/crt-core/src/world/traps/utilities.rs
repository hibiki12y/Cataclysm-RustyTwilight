//! Trap effects that depend on the surrounding map and the weather clock.
use super::{effects, index, Deserialize, Point, Random, Serialize, Trap, TrapEffect, World};
use crate::{fingerprint::Fingerprint, FieldKind};
use anyhow::{ensure, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Effects {
    pads: Random,
    rain: Random,
}

impl World<'_> {
    pub fn enable_trap_effects(&mut self, seed: u64) -> Result<()> {
        ensure!(
            self.trap_deployment_enabled()
                && !self.trap_effects_enabled()
                && self.hp > 0
                && self.elapsed_moves == 0,
            "trap effects require a new deployment campaign"
        );
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        hash.record(&("trap_effects", self.trap_rules_hash(), seed))?;
        for t in data.traps() {
            hash.record(&(&t.id, t.comfort, t.funnel_radius))?;
        }
        for id in ["water", "water_acid", "water_clean", "acid"] {
            hash.record(&data.item_definition(id))?;
        }
        hash.record(&data.monster_definition("mon_manhack"))?;
        hash.record(&data.climate.fields[&FieldKind::Water])?;
        hash.record(&data.climate.fields[&FieldKind::Acid])?;
        for tank in data.fluid_tanks() {
            hash.record(&tank)?;
        }
        let state = self.traps.as_mut().expect("enabled");
        state.rules = hash.finish();
        state.utilities = Some(Effects {
            pads: Random(seed ^ 0x7465_6c65_7061_6473),
            rain: Random(seed ^ 0x6675_6e6e_656c_7300),
        });
        Ok(())
    }

    pub fn trap_effects_enabled(&self) -> bool {
        self.traps.as_ref().is_some_and(|s| s.utilities.is_some())
    }

    fn effect_rolls(&mut self) -> &mut Effects {
        self.traps
            .as_mut()
            .and_then(|s| s.utilities.as_mut())
            .expect("trap effects enabled")
    }

    pub(super) fn scripted_trap(&self, t: &Trap) -> bool {
        matches!(
            t.id.as_str(),
            "tr_tesla_wire" | "tr_manhack_hatch" | "tr_sprinkler"
        )
    }

    pub(in crate::world) fn trap_scripts_enabled(&self) -> bool {
        #[cfg(feature = "lua")]
        {
            self.trap_effects_enabled()
                && self
                    .lua_session
                    .as_ref()
                    .is_some_and(|s| s.has_trap_module())
        }
        #[cfg(not(feature = "lua"))]
        {
            false
        }
    }

    pub(super) fn trap_active(&self, t: &Trap) -> bool {
        effects::active(t)
            || self.strange_active(t)
            || super::temple::from_temple(t) && self.temple_traps_enabled()
            || (t.action == "map_regen"
                && self.settlement_enabled()
                && self.map.shift.as_ref().is_some_and(|s| s.trap == t.id))
            || self.trap_effects_enabled()
                && (t.action == "telepad"
                    || t.action == "lua" && self.scripted_trap(t) && self.trap_scripts_enabled())
    }

    pub(super) fn trap_removable(&self, t: &Trap) -> bool {
        super::removable(t) || t.difficulty < 99 && self.trap_active(t)
    }

    pub(super) fn clear_landing(&self, p: Point) -> bool {
        self.free_square(p)
            && !self.deep(p)
            && !self.harmful_field(p)
            && !self
                .trap_area()
                .is_some_and(|area| area.active(&self.map, p).is_some())
    }

    /// Keep BN's twenty attempts and 2..12 tile range. Reject hazardous and
    /// occupied cells instead of killing or displacing a second creature.
    pub(super) fn telepad(&mut self, actor: Option<usize>) -> TrapEffect {
        if actor.is_none()
            && self.worn_armor_ids().any(|id| {
                self.instance(id)
                    .and_then(|it| self.item_definition(it.kind))
                    .is_some_and(|d| d.flags.contains("DIMENSIONAL_ANCHOR"))
            })
        {
            return TrapEffect::Anchored;
        }
        let from = actor.map_or(self.player, |i| self.zombies[i].position);
        for _ in 0..20 {
            let rng = &mut self.effect_rolls().pads;
            let angle = rng.below(361) as f64;
            let distance = 2. + rng.below(11) as f64;
            let (Some(x), Some(y)) = (
                from.x
                    .checked_add_signed((distance * angle.cos()).round() as i16),
                from.y
                    .checked_add_signed((distance * angle.sin()).round() as i16),
            ) else {
                continue;
            };
            let to = Point { x, y };
            if !(2..=12).contains(&self.distance_to(from, to)) || !self.clear_landing(to) {
                continue;
            }
            if let Some(i) = actor {
                let victim = &mut self.zombies[i];
                if victim.definition.is_some_and(|def| {
                    !def.allows_water_depth(self.map.at(to).expect("clear landing"))
                }) {
                    continue;
                }
                victim.position = to;
            } else {
                self.release_mount();
                self.player = to;
                self.running = false;
                self.reset_aim();
                self.enter_water();
                self.refresh_senses();
            }
            self.release_grabs(actor);
            return TrapEffect::Teleported;
        }
        TrapEffect::NoLanding
    }

    /// Comfort and warmth of the trap under the survivor, for a bed.
    pub(in crate::world) fn resting_trap(&self) -> Option<(i16, i32)> {
        let trap = self.trap_area()?.active(&self.map, self.player)?;
        Some((trap.comfort, trap.bedding_warmth))
    }

    /// BN base_comfort_value considers hard floors and furniture before a
    /// portable bed. The bonus affects sleep debt, leaving fatigue unchanged.
    pub fn bedding_bonus(&self) -> i32 {
        if self.sleep_rules() {
            return self.sleep_comfort().debt_bonus();
        }
        if !self.trap_effects_enabled() || self.vehicle_at(self.player).is_some() {
            return 0;
        }
        let Some(cell) = self.map.at(self.player) else {
            return 0;
        };
        if cell.furniture.is_some()
            || self.field_at(self.player, FieldKind::Web) >= 3
            || matches!(
                cell.terrain.id.as_str(),
                "t_improvised_shelter"
                    | "t_floor"
                    | "t_floor_waxed"
                    | "t_carpet_red"
                    | "t_carpet_yellow"
                    | "t_carpet_green"
                    | "t_carpet_purple"
            )
        {
            return 0;
        }
        match self
            .trap_area()
            .and_then(|a| a.active(&self.map, self.player))
            .map_or(0, |t| t.comfort)
        {
            10.. => 30,
            5.. => 20,
            3.. => 10,
            _ => 0,
        }
    }

    /// Integrate BN's area × rain depth over one minute. Work in mm³, since
    /// one mg of water fills one mm³. Only a physical vessel receives water.
    pub(in crate::world) fn collect_rain(&mut self) {
        let Some(weather) = self.weather().cloned() else {
            return;
        };
        self.collect_rain_with(&weather, None);
    }

    /// Collect one minute of rain from `weather`. When `rng` is `Some`, uses
    /// that dedicated stream (leaving the active zone's `effect_rolls().rain`
    /// untouched for parked zones).
    pub(in crate::world) fn collect_rain_with(
        &mut self,
        weather: &crate::Weather,
        mut rng: Option<&mut Random>,
    ) {
        if !(weather.rain && weather.precipitation > 0 && self.trap_effects_enabled()) {
            return;
        }
        let acidic = weather.acidic;
        let rate = [0., 0.5, 1., 2., 4.][usize::from(weather.precipitation)];
        let data = self.map.catalog();
        let Some(kind) = data.item_kind(if acidic { "water_acid" } else { "water" }) else {
            return;
        };
        let Some(weight) = data
            .item_definition("water")
            .map(|d| d.weight_for(1))
            .filter(|n| *n > 0)
        else {
            return;
        };
        let Some(area) = self.trap_area() else { return };
        // Filled vessels occupy their own batch. Only the first copy of a
        // batch of identical empty containers can be selected in this tick.
        // Looking up the trap at each vessel also covers terrain downspouts.
        let mut collectors = std::collections::BTreeMap::new();
        for (id, batch) in self.items.batches() {
            let Some(p) = batch.position else { continue };
            let Some(slot) = self.item_definition(batch.kind).and_then(|d| d.container) else {
                continue;
            };
            let Some(r) = area
                .active(&self.map, p)
                .map(|t| t.funnel_radius)
                .filter(|r| *r > 0)
            else {
                continue;
            };
            if self.sheltered(p) {
                continue;
            }
            let free = self.remaining_charges(id, kind);
            if free > 0 {
                let entry = collectors
                    .entry(index(&self.map, p))
                    .or_insert((0, id, free, r));
                if slot.capacity_ml > entry.0 {
                    *entry = (slot.capacity_ml, id, free, r);
                }
            }
        }
        for (_, id, free, r) in collectors.into_values() {
            let count = std::f64::consts::PI * f64::from(r).powi(2) * rate / (weight as f64 * 60.);
            let draw = match rng.as_deref_mut() {
                Some(r) => r.uniform(),
                None => self.effect_rolls().rain.uniform(),
            };
            let charges = (count.floor() as u16)
                .saturating_add(u16::from(draw < count.fract()))
                .min(free);
            if charges > 0 {
                let first = !acidic && self.contents(id).is_none();
                if self.add_liquid(id, kind, charges).is_ok() && first {
                    self.check_funnel_water_with(id, rng.as_deref_mut());
                }
            }
        }
    }
}
