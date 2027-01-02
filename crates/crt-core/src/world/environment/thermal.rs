//! BN's temperature thresholds, clothing and wind protection, sampled on
//! CRT's minute clock. Hands, feet and mouth have independent frost timers
//! but share health with their corresponding arm, leg or head.

mod garments;
mod traits;

use super::{ensure, Deserialize, EnvironmentalHarm, Exposure, Result, Serialize, World};
use crate::{random::Random, BodyPart, Direction, FieldKind, Side};
use ThermalPart::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThermalPart {
    Torso,
    Head,
    ArmL,
    ArmR,
    LegL,
    LegR,
    Mouth,
    HandL,
    HandR,
    FootL,
    FootR,
}
impl ThermalPart {
    pub const ALL: [Self; 11] = [
        Torso, Head, ArmL, ArmR, LegL, LegR, Mouth, HandL, HandR, FootL, FootR,
    ];
    pub(in crate::world) fn extremity(self) -> bool {
        matches!(self, Mouth | HandL | HandR | FootL | FootR)
    }
    fn lower(self) -> bool {
        matches!(self, LegL | LegR | FootL | FootR)
    }
    pub(super) fn covered(self, stats: crate::ArmorStats, shield: Option<Side>) -> bool {
        match self {
            HandL => stats.covers_hand(Side::Left, shield),
            HandR => stats.covers_hand(Side::Right, shield),
            FootL => stats.covers_foot(Side::Left),
            FootR => stats.covers_foot(Side::Right),
            region => stats.covers_on(region.main(), shield),
        }
    }
    pub(super) fn contact(self, stats: crate::ArmorStats, shield: Option<Side>) -> bool {
        match self {
            HandL | HandR if stats.suit_contact[0] => true,
            FootL | FootR if stats.suit_contact[1] => true,
            Mouth => stats.suit_contact[2],
            region => region.covered(stats, shield),
        }
    }
    /// The percentage of a garment that already touches this region. A
    /// single-value garment has one for every region, a mask included.
    pub(super) fn cover(self, stats: crate::ArmorStats) -> u8 {
        if !stats.is_split() {
            return stats.coverage;
        }
        match self {
            HandL => stats.coverage_hand(Side::Left),
            HandR => stats.coverage_hand(Side::Right),
            FootL => stats.coverage_foot(Side::Left),
            FootR => stats.coverage_foot(Side::Right),
            Mouth => stats.coverage_mouth(),
            region => stats.coverage_on(region.main()),
        }
    }
    /// The same place among the twelve parts of the mutation data.
    pub(super) fn site(self) -> crate::BodySite {
        use crate::BodySite as Site;
        match self {
            Torso => Site::Torso,
            Head => Site::Head,
            Mouth => Site::Mouth,
            ArmL => Site::ArmL,
            ArmR => Site::ArmR,
            HandL => Site::HandL,
            HandR => Site::HandR,
            LegL => Site::LegL,
            LegR => Site::LegR,
            FootL => Site::FootL,
            FootR => Site::FootR,
        }
    }
    pub(super) fn main(self) -> BodyPart {
        match self {
            Torso => BodyPart::Torso,
            Head | Mouth => BodyPart::Head,
            ArmL | HandL => BodyPart::ArmL,
            ArmR | HandR => BodyPart::ArmR,
            LegL | FootL => BodyPart::LegL,
            LegR | FootR => BodyPart::LegR,
        }
    }
}

struct ThermalContext {
    outside: i32,
    ambient: i32,
    wind: i32,
    rain: u8,
    shallow: bool,
    deep: bool,
    fire: u8,
    local_heat: i32,
    regulated: bool,
    climate_gear: bool,
    offsets: [i32; 2],
    heat: i32,
    bed: Option<i32>,
    climate_ench: Option<crate::world::enchantments::ClimateControl>,
}

impl ThermalContext {
    fn part_target(&self, p: &BodyTemperature, clothes: &ThermalClothing) -> (i32, i32, bool) {
        let in_water = self.deep || self.shallow && p.part.lower();
        let gust = self.wind * i32::from(100 - clothes.wind_resist) / 100;
        // BN maps deviations from 19 C to one fifth of the temperature
        // difference. Clothing adds 30..60 legacy units (2 mC) per point.
        let wind_chill = if self.ambient < 1000 && gust >= 5 {
            let temp = self.ambient as f64 / 100.;
            let power = (gust as f64).powf(0.16);
            ((13.12 + 0.6215 * temp - 11.37 * power + 0.3965 * temp * power - temp).min(0.) * 20.)
                .round() as i32
        } else {
            0
        };
        let temp = i32::from(p.centi_c);
        let warmth = clothes.warmth * (6 + (4300 - temp).clamp(0, 1200) / 200);
        let air = 3700 + (self.ambient - 1900) / 5 + wind_chill - i32::from(p.wetness) * 2;
        let lift = |x| {
            self.bed.map_or(x, |bonus| {
                crate::world::sleep::lifted(x, temp, bonus, 0.1130795633)
            })
        };
        let x = lift(air + warmth);
        let insulated = x - (x - 3700).max(0).min(warmth.max(0)) / 2;
        let mut target = if in_water {
            // BN's 0..30 C water scale corresponds to 27..37 C skin.
            2700 + self.outside.clamp(0, 4000) / 3
                + warmth / 5
                + self.bed.map_or(0, |b| b.max(0) / 5)
        } else {
            insulated
        };
        target += 20 * (self.local_heat + self.heat);
        if self.climate_gear || cfg!(feature = "lua") {
            target = 3700_i32.clamp(target + self.offsets[0], target + self.offsets[1]);
        }
        if self.regulated {
            target = target.clamp(3500, 3900);
        }
        if let Some(ench) = &self.climate_ench {
            target = ench.adjust(p.part, target);
        }
        (target.clamp(1500, 5500), gust, in_water)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyTemperature {
    pub part: ThermalPart,
    pub centi_c: i16,
    pub wetness: u8,
    pub frostbite_timer: u16,
    pub recovering: bool,
}
impl BodyTemperature {
    pub(in crate::world) fn new(part: ThermalPart) -> Self {
        Self {
            part,
            centi_c: 3700,
            wetness: 0,
            frostbite_timer: 0,
            recovering: false,
        }
    }
    /// Whether these values can be those of `part`.
    pub(in crate::world) fn valid(&self, part: ThermalPart) -> bool {
        self.part == part
            && (1500..=5500).contains(&self.centi_c)
            && self.wetness <= 100
            && self.frostbite_timer <= 4200
            && (part.extremity() || self.frostbite_timer == 0)
            && (!self.recovering || (1..3600).contains(&self.frostbite_timer))
    }
    pub fn cold(self) -> u8 {
        match self.centi_c {
            ..=2799 => 3,
            2800..=3099 => 2,
            3100..=3399 => 1,
            _ => 0,
        }
    }
    pub fn hot(self) -> u8 {
        match self.centi_c {
            4601.. => 3,
            4301..=4600 => 2,
            4001..=4300 => 1,
            _ => 0,
        }
    }
    pub fn frostbite(self) -> u8 {
        match self.frostbite_timer {
            3600.. => 2,
            1800.. => 1,
            _ => 0,
        }
    }

    // Character::apply_frostbite uses whole Fahrenheit and kilometres per hour.
    // Compute one minute of risk at once. Low risk never reaches full frostbite.
    fn frost(&mut self, ambient: i32, wind: i32, warmth: i32, fire: u8) {
        if !self.part.extremity() {
            return;
        }
        let f = (ambient * 9 + 16000 + 100 * (warmth - i32::from(self.wetness))) / 500;
        let line = -400 * f + 186 * wind;
        let before = self.frostbite();
        let timer = self.frostbite_timer.saturating_sub(60 * u16::from(fire));
        self.frostbite_timer = if self.cold() == 0 || f >= 30 {
            timer.saturating_sub(180)
        } else if f >= 10 || f >= -5 && wind < 32 && line >= 2000 {
            if timer < 2000 {
                (timer + 180).min(2000)
            } else {
                timer
            }
        } else if f >= -5 || wind < 16 || line >= 17000 {
            (timer + 480).min(4200)
        } else {
            4200
        };
        self.recovering =
            self.frostbite_timer > 0 && self.frostbite() < 2 && (before == 2 || self.recovering);
    }
    fn penalty(self) -> u32 {
        let cold = if self.cold() > 0 {
            2 + 7 * u32::from(self.cold() - 1)
        } else {
            0
        };
        let hot = if self.hot() > 0 && !self.part.extremity() {
            2 + 4 * u32::from(self.hot() - 1)
        } else {
            0
        };
        cold + hot + 5 * u32::from(self.frostbite() == 2)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ThermalClothing {
    pub warmth: i32,
    pub waterproof: bool,
    pub wind_resist: u8,
}

impl Exposure {
    pub(super) fn summarize_temperature(&mut self) {
        if let Some(parts) = &self.parts {
            self.body_temp_centi_c = parts[0].centi_c;
            self.wetness = mean_wetness(parts);
        }
    }
    /// `initial` is the exposure of the world that restores the save. Body
    /// temperature and frostbite change once a minute, so before the first
    /// minute they are still the ones that it started with.
    pub(super) fn validate_parts(&self, elapsed: u64, initial: &Exposure) -> Result<()> {
        let Some(parts) = &self.parts else {
            return Ok(());
        };
        ensure!(
            self.body_temp_centi_c == parts[0].centi_c && self.wetness == mean_wetness(parts),
            "inconsistent thermal summary"
        );
        let start = initial.parts.as_ref().expect("same temperature model");
        for ((p, part), start) in parts.iter().zip(ThermalPart::ALL).zip(start) {
            ensure!(
                p.valid(part)
                    && (elapsed >= super::MINUTE
                        || p.centi_c == start.centi_c
                            && p.frostbite_timer == start.frostbite_timer),
                "invalid body part exposure"
            );
        }
        Ok(())
    }
    pub(super) fn regional_penalty(&self) -> Option<u32> {
        Some(self.parts.as_ref()?.iter().map(|p| p.penalty()).sum())
    }
}
fn mean_wetness(parts: &[BodyTemperature; 11]) -> u8 {
    ((parts.iter().map(|p| u16::from(p.wetness)).sum::<u16>() + 5) / 11) as u8
}

impl World<'_> {
    pub fn enable_thermoregulation(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.hp > 0 && !self.thermoregulation_enabled(),
            "body climate requires a fresh world"
        );
        let e = self
            .environment
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("missing climate"))?;
        e.rules = self.map.catalog().thermal_hash(e.rules)?;
        e.exposure.parts = Some(ThermalPart::ALL.map(BodyTemperature::new));
        if let Some(parts) = self.imported_climate.take() {
            self.import_body_climate(parts);
        }
        Ok(())
    }
    /// The body parts of an imported survivor. An import can come before the
    /// weather or the body temperature rules, so the parts wait for them.
    pub(in crate::world) fn import_body_climate(&mut self, parts: [BodyTemperature; 11]) {
        let exposure = self.environment.as_mut().map(|e| &mut e.exposure);
        match exposure.filter(|e| e.parts.is_some()) {
            Some(e) => {
                e.parts = Some(parts);
                e.summarize_temperature();
            }
            None => self.imported_climate = Some(parts),
        }
    }
    pub fn thermoregulation_enabled(&self) -> bool {
        self.exposure().is_some_and(|e| e.parts.is_some())
    }
    pub(in crate::world) fn too_cold_to_sleep(&self) -> bool {
        self.exposure()
            .and_then(|e| e.parts.as_ref())
            .is_some_and(|parts| {
                parts
                    .iter()
                    .any(|p| p.centi_c <= if p.part == Torso { 3400 } else { 3100 })
            })
    }

    /// Clear wetness on every body part and the summary reading. Returns `true`
    /// if the survivor was wet before drying.
    pub(in crate::world) fn dry_body(&mut self) -> bool {
        let Some(e) = &mut self.environment else {
            return false;
        };
        let mut was_wet = e.exposure.wetness > 0;
        e.exposure.wetness = 0;
        if let Some(parts) = &mut e.exposure.parts {
            for part in parts {
                if part.wetness > 0 {
                    was_wet = true;
                    part.wetness = 0;
                }
            }
        }
        was_wet
    }
    /// Read worn gear on demand. A dropped coat, a changed shield side and
    /// clothing dried by a fire all change the next reading immediately.
    pub fn thermal_clothing(&self) -> Option<[ThermalClothing; 11]> {
        let parts = self.exposure()?.parts.as_ref()?;
        let mut layers = [ThermalClothing::default(); 11];
        let climate_gear = self.in_wave(crate::world::gates::SM_CLIMATE_GEAR);
        let mut bonus = garments::BonusWarmth::default();
        for id in self.worn_armor_ids() {
            let item = self.instance(id)?.kind;
            let Some(def) = self.item_definition(item) else {
                continue;
            };
            let Some(stats) = self.armor_stats(item) else {
                continue;
            };
            if climate_gear {
                bonus.record(&def.flags, self.garment_warmth(id, def));
            }
            for (layer, part) in layers.iter_mut().zip(parts) {
                let worn = match part.part {
                    region
                        if self.hazard_fields_enabled()
                            && region.contact(stats, self.shield_side()) =>
                    {
                        true
                    }
                    Mouth => {
                        self.respirator(item).is_some() || stats.is_split() && stats.covers_mouth()
                    }
                    region => region.covered(stats, self.shield_side()),
                };
                if !worn {
                    continue;
                }
                let dry = 10_000 - i32::from(part.wetness) * i32::from(def.wet_loss);
                layer.warmth = layer
                    .warmth
                    .saturating_add(i32::from(self.garment_warmth(id, def)) * dry / 10_000)
                    .clamp(-1000, 1000);
                layer.waterproof |= def.flags.contains("WATERPROOF");
                let cover = part.part.cover(stats).saturating_sub(100 - def.wind_resist);
                layer.wind_resist =
                    100 - (u16::from(100 - layer.wind_resist) * u16::from(100 - cover) / 100) as u8;
            }
        }
        if climate_gear {
            let weapon_volume_ml = self
                .weapon()
                .and_then(|item| self.item_definition(item))
                .map_or(0, |def| def.volume_ml);
            bonus.apply(
                &mut layers,
                weapon_volume_ml,
                self.site_encumbrance(crate::BodySite::Head),
                self.site_encumbrance(crate::BodySite::Mouth),
            );
        }
        Some(layers)
    }
    pub(super) fn soak_parts(&mut self) {
        let Some(layers) = self.thermal_clothing() else {
            return;
        };
        let e = &mut self.environment.as_mut().expect("enabled").exposure;
        for (part, layer) in e.parts.as_mut().expect("enabled").iter_mut().zip(layers) {
            if !layer.waterproof {
                part.wetness = 100;
            }
        }
        e.summarize_temperature();
    }

    /// The end of BN `finish_wash`: 2 °C warmer after warm water, at least
    /// 37 °C and at most 40 °C, or 2.4 °C cooler after a wash in the cold, at
    /// least 34 °C. BN's `hot` of the wash ends with the next turn, because
    /// only more than 40 °C keeps it.
    pub(in crate::world) fn wash_temperature(&mut self, warm: bool) {
        let Some(e) = self.environment.as_mut().map(|e| &mut e.exposure) else {
            return;
        };
        for part in e.parts.iter_mut().flatten() {
            part.centi_c = if warm {
                (part.centi_c + 200).clamp(3700, 4000)
            } else {
                (part.centi_c - 240).max(3400)
            };
        }
        e.summarize_temperature();
    }

    /// BN `Character::drench` that ignores waterproof clothing. Only a shell
    /// that is closed stays dry.
    pub(in crate::world) fn drench(&mut self) {
        if self.mutation_powered("SHELL2") {
            return;
        }
        let Some(e) = self.environment.as_mut().map(|e| &mut e.exposure) else {
            return;
        };
        e.wetness = 100;
        for part in e.parts.iter_mut().flatten() {
            part.wetness = 100;
        }
    }

    fn thermal_context(&self) -> Option<ThermalContext> {
        let weather = self.weather()?;
        let outside = (weather.temperature_c * 100.)
            .round()
            .clamp(-10000., 10000.) as i32;
        let sheltered = self.sheltered(self.player);
        let ambient = self.terrain_temperature_c().map_or_else(
            || {
                if sheltered {
                    outside / 2 + 1000
                } else {
                    outside
                }
            },
            |t| (t * 100.).round() as i32,
        );
        let wind = if sheltered || self.mutation_powered("SHELL2") {
            0
        } else {
            i32::from(weather.wind_kmh.min(200))
        };
        let rain = if weather.rain && !sheltered {
            weather.precipitation * 2
        } else {
            0
        };
        let cell = self.map.at(self.player)?;
        let shallow = !self.in_vehicle() && cell.terrain.flags.contains("SWIMMABLE");
        let deep = shallow && cell.terrain.flags.contains("DEEP_WATER");
        let (fire, offset, local_heat) = if self.hazard_fields_enabled() {
            let (fire, fahrenheit) = self.field_temperature(true);
            (fire, fahrenheit * 500 / 9, 0)
        } else {
            let fire = Direction::ALL
                .into_iter()
                .filter_map(|d| self.player.neighbor(d))
                .chain([self.player])
                .map(|p| self.field_at(p, FieldKind::Fire))
                .max()
                .unwrap_or(0);
            let cold = [0, 6, 16, 20][usize::from(self.field_at(self.player, FieldKind::ColdAir))];
            (fire, 0, i32::from(fire) * 8 - cold)
        };
        let ambient = ambient + offset;
        let ambient = if self.in_wave(crate::world::gates::VEH_COMFORT) {
            ambient + (self.vehicle_cabin_temp_delta_c(self.player) * 100.).round() as i32
        } else {
            ambient
        };
        let regulated = self.bionic_active("bio_climate");
        let climate_ench = self.relic_climate_control();
        let climate_gear = self.in_wave(crate::world::gates::SM_CLIMATE_GEAR);
        // A legacy body-temperature unit is 2 mC. The lower adjustment
        // always applies. Only use the rest to approach normal temperature.
        let base_offsets = if climate_gear {
            traits::bodytemp_offsets(self.mutations().filter(|m| {
                !matches!(
                    m.power.as_ref().map(|p| &p.action),
                    Some(crate::MutationAction::Thermal)
                ) || self.mutation_powered(&m.id)
            }))
        } else {
            [0, 0]
        };
        #[cfg(feature = "lua")]
        let offsets = {
            let rpg = self
                .selected_rpg_mutations()
                .map(|m| m.selection.bodytemp_modifiers)
                .fold([0, 0], |[lo, hi], [a, b]| {
                    [lo + i32::from(a.min(b)) / 5, hi + i32::from(a.max(b)) / 5]
                });
            [base_offsets[0] + rpg[0], base_offsets[1] + rpg[1]]
        };
        #[cfg(not(feature = "lua"))]
        let offsets = base_offsets;
        let heat = i32::from(self.implant_heat() / 10).min(80);
        let bed = self.bed_bonus();
        Some(ThermalContext {
            outside,
            ambient,
            wind,
            rain,
            shallow,
            deep,
            fire,
            local_heat,
            regulated,
            climate_gear,
            offsets,
            heat,
            bed,
            climate_ench,
        })
    }

    /// BN `get_temp_conv` target temperature (centi-°C, clamped to 15..=55 °C)
    /// for each of the 11 body parts in `exposure().parts` order (#211).
    pub fn target_temperatures(&self) -> Option<[i16; 11]> {
        let layers = self.thermal_clothing()?;
        let parts = self.exposure()?.parts.as_ref()?;
        let ctx = self.thermal_context()?;
        let mut out = [3700_i16; 11];
        for (slot, (p, clothes)) in out.iter_mut().zip(parts.iter().zip(layers.iter())) {
            let (target, _, _) = ctx.part_target(p, clothes);
            *slot = target as i16;
        }
        Some(out)
    }

    pub(super) fn body_climate_tick(&mut self, second: u64) {
        let layers = self.thermal_clothing().expect("body climate enabled");
        let ctx = self.thermal_context().expect("body climate context");
        let rainproof = ctx.climate_gear && self.wears("RAINPROOF");
        let e = self.environment.as_mut().expect("climate");
        let rain_blocked = ctx.rain > 0
            && garments::rain_blocked(
                rainproof,
                &mut Random(e.seed ^ 0x7261_696e_7072_0000 ^ second),
            );
        let rain = if rain_blocked { 0 } else { ctx.rain };
        let exp = &mut e.exposure;
        let parts = exp.parts.as_mut().expect("body climate");
        for (p, clothes) in parts.iter_mut().zip(layers) {
            let in_water = ctx.deep || ctx.shallow && p.part.lower();
            p.wetness = if in_water && !clothes.waterproof {
                100
            } else if rain > 0 && !clothes.waterproof {
                p.wetness.saturating_add(rain).min(100)
            } else {
                p.wetness.saturating_sub(1 + ctx.fire * 2)
            };
            let temp = i32::from(p.centi_c);
            let (target, gust, in_water) = ctx.part_target(p, &clothes);
            // One minute of BN's exponential relaxation in air or water.
            let rate = if in_water { 0.3812166082 } else { 0.1130795633 };
            let change = (f64::from(target - temp) * rate).round() as i32;
            p.centi_c = (temp + change) as i16;
            p.frost(ctx.ambient, gust, clothes.warmth, ctx.fire);
        }
        let updated = *parts;
        exp.summarize_temperature();
        let seed = e.seed;
        self.thermal_effects(
            updated,
            second,
            Random(seed ^ 0x7468_6572_6d61_6c00 ^ second),
        );
        self.wash_scent();
    }
    fn thermal_effects(&mut self, parts: [BodyTemperature; 11], second: u64, mut rng: Random) {
        let mut drain = 0;
        let mut thirst = 0;
        let mut pain = 0;
        for p in parts {
            let cold = p.cold();
            let hot = p.hot();
            if cold == 0 && hot == 0 && !p.recovering {
                continue;
            }
            let harm = if hot == 0 {
                EnvironmentalHarm::Cold
            } else {
                EnvironmentalHarm::Heat
            };
            if self.hazard_immune(harm.kind()) {
                continue;
            }
            drain += i32::from(cold.saturating_sub(1)) * 60 + i32::from(hot.saturating_sub(1)) * 30;
            if hot > 1 && second % (2400 - 600 * u64::from(hot - 1)) == 0 && rng.below(2) == 0 {
                thirst += i32::from(hot - 1);
            }
            if p.recovering || hot > 1 {
                pain += 1;
            }
            let hurt = cold >= 2 && rng.below(200) < 60 || hot == 3 && rng.below(100) < 60;
            if hurt && self.hp > 0 {
                let before = self.damage_taken;
                self.take_harm(p.part.main(), harm, 1);
                if harm == EnvironmentalHarm::Cold && self.damage_taken > before {
                    let news = crate::world::WorldNews::ColdHarm {
                        part: p.part.main(),
                        frostbite: p.frostbite() > 0,
                    };
                    if !self.has_news(&news) {
                        self.tell_news(news);
                    }
                }
            }
        }
        if self.hp == 0 {
            return;
        }
        if let Some(n) = &mut self.needs {
            n.charge_needs(0, thirst, 0);
            if n.death.is_some() {
                self.die_from_needs();
                return;
            }
        }
        let max = self.stamina_max();
        if let Some(s) = &mut self.survivor {
            s.stamina = s.stamina.saturating_sub(drain as u32);
            if self.running && !s.can_run(max) {
                self.running = false;
                self.stopped_running = true;
            }
        }
        if let Some(h) = self.injuries() {
            let limit: u16 = if parts.iter().any(|p| p.recovering) {
                40
            } else {
                20
            };
            let amount = pain.min(limit.saturating_sub(h.pain()));
            if amount > 0 {
                self.spell_pain(-i64::from(amount));
            }
        }
    }
}
