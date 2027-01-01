//! BN map::player_in_field. Roll each contact from the absolute turn and
//! field kind so changing action length never changes the next exposure.
use super::{
    ensure, Deserialize, Environment, EnvironmentalHarm, FieldKind, Random, Result, Serialize,
    ThermalPart, World,
};
use crate::{BodyPart, BodySite, DamageType, DamageUnit, Posture};
use FieldKind::{Acid, ColdAir, Electricity, Fire, FungalHaze};
use ThermalPart::*;

mod contact;
mod fungus;
mod residents;
mod step;
pub use fungus::FungalInfection;
pub use step::{StepDanger, StepWarning};
mod monsters;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Hazards {
    rules: u64,
    // Hands and feet have separate exposure timers, even though they
    // share HP with the arms and legs.
    corrosion: [u8; 11],
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    fungus: Option<fungus::FungalState>,
}

impl Hazards {
    pub(super) fn corroding(&self) -> bool {
        self.corrosion.iter().any(|&n| n != 0)
    }
}

fn roll(rng: &mut Random, low: u16, high: u16) -> u16 {
    low + rng.below(1 + u64::from(high - low)) as u16
}

/// Creature::add_env_effect compares two pools of three-sided dice.
/// The defender cannot lose once its minimum reaches the attacker's maximum.
pub(in crate::world) fn penetrates(rng: &mut Random, strength: u16, resistance: u16) -> bool {
    if resistance >= strength * 3 {
        return false;
    }
    let mut dice = |n| (0..n).map(|_| roll(rng, 1, 3)).sum::<u16>();
    dice(strength) > dice(resistance)
}

const MAIN: [ThermalPart; 6] = [Torso, Head, ArmL, ArmR, LegL, LegR];
const LOWER: [ThermalPart; 4] = [FootL, FootR, LegL, LegR];

impl World<'_> {
    pub fn enable_hazard_fields(&mut self) -> Result<()> {
        self.enable_hazard_fields_with_water(true)
    }

    /// The original hazard campaign predates the water field added by trap effects.
    pub fn enable_hazard_fields_with_water(&mut self, include_water: bool) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && self.combat_enabled()
                && self.thermoregulation_enabled()
                && !self.hazard_fields_enabled()
                && self.zones.parked.is_empty(),
            "hazard fields require a new combat and body climate world"
        );
        self.environment.as_mut().expect("body climate").hazards = Some(Hazards {
            rules: self.map.catalog().hazard_fields_hash(include_water)?,
            corrosion: self.imported_effects.map_or([0; 11], |e| e.corrosion),
            fungus: None,
        });
        if self.imported_effects.is_some_and(|e| e.fungus > 0) {
            self.apply_fungal_infection();
        }
        Ok(())
    }

    pub fn hazard_fields_enabled(&self) -> bool {
        self.environment
            .as_ref()
            .is_some_and(|e| e.hazards.is_some())
    }

    pub fn corrosion_seconds(&self, part: ThermalPart) -> u8 {
        let old = self
            .environment
            .as_ref()
            .and_then(|e| e.hazards.as_ref())
            .map_or(0, |h| h.corrosion[part as usize]);
        let dosed = self
            .native_modifiers()
            .filter(|e| e.id == "corroding" && e.part == part_id(part))
            .map(|e| (e.remaining_moves / u64::from(crate::MOVES_PER_TURN)) as u8)
            .max()
            .unwrap_or(0);
        old.max(dosed)
    }

    pub(super) fn check_hazards(&self, saved: &Environment) -> Result<()> {
        let rules = self
            .environment
            .as_ref()
            .and_then(|e| e.hazards.as_ref())
            .map(|h| h.rules);
        ensure!(
            rules == saved.hazards.as_ref().map(|h| h.rules),
            "incompatible hazard field rules"
        );
        if let Some(h) = &saved.hazards {
            self.validate_fungal_state(saved, h.fungus.as_ref())?;
            ensure!(
                h.corrosion[Mouth as usize] == 0
                    && h.corrosion.iter().all(|&n| n <= 30)
                    && matches!(saved.exposure.fungal_penalty, 0 | 5 | 10),
                "invalid field exposure"
            );
        } else {
            ensure!(
                saved.exposure.fungal_penalty == 0,
                "unexpected fungal infection"
            );
        }
        Ok(())
    }

    pub(in crate::world) fn field_rolls(&self, second: u64, kind: FieldKind, actor: u64) -> Random {
        let seed = self.environment.as_ref().expect("enabled").seed;
        let mut rng = Random(seed ^ 0x6861_7a61_7264_7300 ^ kind as u64);
        Random(Random(rng.next() ^ second).next() ^ actor)
    }

    pub(in crate::world) fn hazard_immune(&self, kind: DamageType) -> bool {
        if self.spell_immune(kind) || self.implant_immunity(kind) || self.effect_immunity(kind) {
            return true;
        }
        if !self.hazard_fields_enabled() {
            return false;
        }
        let flag = match kind {
            DamageType::Heat if self.has_mutation("M_SKIN2") || self.has_mutation("M_SKIN3") => {
                return true
            }
            DamageType::Acid if self.has_mutation("ACIDPROOF") => return true,
            DamageType::Heat => "HEAT_IMMUNE",
            DamageType::Cold => "COLD_IMMUNE",
            DamageType::Electric
                if self.has_artifact_effect(crate::catalog::ArtifactPassive::ResistElectricity) =>
            {
                return true
            }
            DamageType::Electric => "ELECTRIC_IMMUNE",
            DamageType::Acid => "ACID_IMMUNE",
            DamageType::Biological => "BIO_IMMUNE",
            _ => return false,
        };
        self.worn_armor_ids().any(|id| {
            self.instance(id)
                .and_then(|i| self.item_definition(i.kind))
                .is_some_and(|d| {
                    d.flags.contains(flag) || kind == DamageType::Heat && d.id == "rm13_armor_on"
                })
        })
    }

    pub(super) fn immune_by_trait(&self, kind: FieldKind) -> bool {
        self.map.catalog().climate.fields[&kind]
            .immune_traits
            .iter()
            .any(|id| self.has_mutation(id))
    }

    /// Total acid and environmental resistance before a particular coverage roll.
    fn acid_gear(&self, part: ThermalPart) -> (u16, u16) {
        let (mut acid, mut env) = (0u16, 0u16);
        for id in self.worn_armor_ids() {
            let item = self.instance(id).expect("worn").kind;
            if self
                .armor_stats(item)
                .is_some_and(|a| part.contact(a, self.shield_side()))
            {
                if let Some(profile) = self.armor_profile(item) {
                    let wear = self.armor_damage(id).unwrap_or(0);
                    acid = acid.saturating_add(profile.resistance(DamageType::Acid, wear));
                    env = env.saturating_add(profile.environmental_protection(wear));
                }
            }
        }
        if self.natural_body() {
            let skin = self.mutation_resistance(part.site(), DamageType::Acid);
            acid = acid.saturating_add(skin as u16);
        }
        (acid, env)
    }

    /// get_heat_radiation and get_convection_temperature contribute
    /// Fahrenheit differences. A wall or dense smoke blocks radiant heat.
    /// Only the actual field on this square contributes convection.
    pub(super) fn field_temperature(&self, protected: bool) -> (u8, i32) {
        self.field_temperature_at(self.active_zone(), self.player, protected)
    }

    pub(super) fn field_temperature_at(
        &self,
        zone: &str,
        location: crate::Point,
        protected: bool,
    ) -> (u8, i32) {
        let e = self.environment.as_ref().expect("hazard fields");
        let active = zone == self.active_zone();
        let map = self.zone_map(zone).expect("field map");
        let Some(fields) = (if active {
            Some(&e.here)
        } else {
            e.parked.get(zone).map(std::sync::Arc::as_ref)
        }) else {
            return (0, 0);
        };
        let rules = &map.catalog().climate.fields;
        let mut best = 0;
        let mut offset = 0;
        let heat_immune = protected && self.hazard_immune(DamageType::Heat);
        let cold_immune = protected && self.hazard_immune(DamageType::Cold);
        for (&i, row) in &fields.cells {
            let at = super::point(map, i);
            let dist = location.x.abs_diff(at.x).max(location.y.abs_diff(at.y));
            if dist > 6 {
                continue;
            }
            if let Some(cloud) = row.get(&Fire) {
                if !heat_immune
                    && (if active {
                        self.sees(location, at)
                    } else {
                        map.sees(location, at)
                    })
                    && fields.unobscured(map, location, at)
                {
                    best = best.max(cloud.intensity);
                    let power = i32::from(cloud.intensity);
                    offset += 6 * power * power / i32::from(dist.max(1));
                }
            }
            if dist == 0 {
                for (&kind, cloud) in row {
                    if kind == Fire && heat_immune
                        || kind == ColdAir && cold_immune
                        || protected && self.immune_by_trait(kind)
                    {
                        continue;
                    }
                    offset += i32::from(rules[&kind].convection[usize::from(cloud.intensity - 1)]);
                }
            }
        }
        (best, offset)
    }

    /// Effective intensity after vehicle and whole-body immunities. Partial
    /// armor coverage and environmental resistance are resolved per contact.
    pub fn contact_intensity(&self, kind: FieldKind) -> u8 {
        let level = self.field_at(self.player, kind);
        if level == 0 || !self.hazard_fields_enabled() {
            return level;
        }
        if self.immune_by_trait(kind) {
            return 0;
        }
        let seated = self.in_vehicle();
        // A sealed part keeps every field off whoever is on its mount.
        if seated
            && self.in_wave(super::super::gates::VEH_ACCESS_DOORS)
            && self.vehicle_mount_flag(self.player, "NOFIELDS")
        {
            return 0;
        }
        let blocked = match kind {
            FieldKind::Web if self.web_fields_enabled() => seated,
            Acid => {
                seated
                    || self.hazard_immune(DamageType::Acid)
                    || self.posture() != Posture::Prone
                        && LOWER.into_iter().all(|part| {
                            let (acid, env) = self.acid_gear(part);
                            acid >= 5 && env >= 15
                        })
            }
            Fire => {
                if self.hazard_immune(DamageType::Heat)
                    || (self.in_wave(super::super::gates::ENCHANTMENT_FIRE_FIELD_IMMUNE)
                        && self.has_enchantment_flag("FIRE_FIELD_IMMUNE"))
                {
                    return 0;
                }
                return level.saturating_sub(u8::from(seated) + u8::from(self.inside_vehicle()));
            }
            Electricity => self.hazard_immune(DamageType::Electric),
            ColdAir => self.hazard_immune(DamageType::Cold),
            FieldKind::Smoke | FieldKind::ToxicGas => level < 3 && self.inside_vehicle(),
            FungalHaze => self.has_mutation("THRESH_MYCUS"),
            FieldKind::FungicidalGas => self.inside_vehicle(),
            _ => false,
        };
        if blocked {
            0
        } else {
            level
        }
    }

    fn contact_hit(
        &mut self,
        region: ThermalPart,
        harm: EnvironmentalHarm,
        amount: u16,
        rng: &mut Random,
    ) -> u16 {
        if self.hp == 0 {
            return 0;
        }
        let part = region.main();
        let kind = harm.kind();
        let mut unit = DamageUnit {
            kind,
            amount,
            penetration: 0,
        };
        let worn = self.protect_layers(&mut unit, 100, rng, |stats, shield| {
            region.contact(stats, shield).then(|| region.cover(stats))
        });
        self.catch_fire(part, worn.fuel);
        self.body_protect(region.site(), part, &mut unit, worn.left);
        let lost = unit
            .amount
            .min(self.injuries().expect("combat").part(part).hp);
        if lost > 0 {
            self.take_harm(part, harm, unit.amount);
        }
        if harm == EnvironmentalHarm::Heat {
            self.heat_landed(part, lost, Some(rng));
        }
        lost
    }

    /// What the body itself takes off a contact that the armor let through.
    pub(in crate::world) fn body_protect(
        &mut self,
        site: BodySite,
        part: BodyPart,
        unit: &mut DamageUnit,
        left: f32,
    ) {
        if self.natural_body() {
            unit.amount = self.passive_protect(site, part, unit, left, 100) as u16;
        } else {
            self.implant_protect(part, unit, 100);
            self.shell_protect(part, unit, 100);
            unit.mitigate(u32::from(self.mutation_armor(unit.kind)));
        }
    }

    fn acid_contact(&mut self, level: u8, second: u64, mut rng: Random) {
        let prone = self.posture() == Posture::Prone;
        let injured = [BodyPart::ArmL, BodyPart::ArmR]
            .into_iter()
            .any(|p| self.injuries().expect("combat").part(p).hp == 0);
        let upper = prone && (injured && rng.below(4) == 0 || rng.below(2) == 0);
        let sticky = !self.has_mutation("SLIMY") && !self.has_mutation("VISCOUS");
        for region in [
            FootL, FootR, LegL, LegR, HandL, HandR, Torso, ArmL, ArmR, Head,
        ] {
            let scale = match region {
                FootL | FootR => 2,
                ArmL | ArmR | Head if upper => 1,
                LegL | LegR | HandL | HandR | Torso if prone => 2,
                _ => continue,
            };
            let raw = roll(&mut rng, 1, (scale + u16::from(level)) / 2);
            let (resist, env) = self.acid_gear(region);
            if resist < raw {
                self.contact_hit(region, EnvironmentalHarm::Acid, raw, &mut rng);
            }
            if sticky && penetrates(&mut rng, 2 + u16::from(level), env) {
                let duration = roll(&mut rng, 2, 1 + u16::from(level)) as u8;
                if self.in_wave(crate::world::gates::COMBAT_CONDITIONS) && self.ailments_enabled() {
                    self.corrode_part(region, duration, second);
                    continue;
                }
                let timer = &mut self
                    .environment
                    .as_mut()
                    .expect("enabled")
                    .hazards
                    .as_mut()
                    .expect("enabled")
                    .corrosion[region as usize];
                *timer = (*timer + duration).min(30);
            }
        }
    }

    /// Under the new rules a burn is a dose of the timed effect store.
    fn corrode_part(&mut self, region: ThermalPart, seconds: u8, second: u64) {
        // A death, a ward or an immunity simply leaves no burn.
        if self.hp == 0 {
            return;
        }
        let dose = crate::Dose {
            id: "corroding",
            seconds: seconds.into(),
            part: Some(part_id(region)),
            intensity: 0,
        };
        self.dose_at(dose, second)
            .expect("a dose of a known effect on a known part");
    }

    /// Seconds of the old timer that a corrosion dose on `part` takes over.
    pub(in crate::world) fn old_corrosion(&self, id: &str, part: &str) -> u8 {
        if id != "corroding" {
            return 0;
        }
        ThermalPart::ALL
            .into_iter()
            .find(|&r| part_id(r) == part)
            .and_then(|r| {
                let hazards = self.environment.as_ref()?.hazards.as_ref()?;
                Some(hazards.corrosion[r as usize])
            })
            .unwrap_or(0)
    }

    pub(in crate::world) fn clear_old_corrosion(&mut self, part: &str) {
        let region = ThermalPart::ALL.into_iter().find(|&r| part_id(r) == part);
        let hazards = self.environment.as_mut().and_then(|e| e.hazards.as_mut());
        if let (Some(region), Some(hazards)) = (region, hazards) {
            hazards.corrosion[region as usize] = 0;
        }
    }

    pub(super) fn advance_corrosion(&mut self, second: u64) {
        let mut rng = self.field_rolls(second, Acid, u64::MAX);
        let immune = self.hazard_immune(DamageType::Acid)
            || self.has_mutation("SLIMY")
            || self.has_mutation("VISCOUS");
        for region in ThermalPart::ALL {
            let timer = &mut self
                .environment
                .as_mut()
                .expect("enabled")
                .hazards
                .as_mut()
                .expect("enabled")
                .corrosion[region as usize];
            if *timer == 0 {
                continue;
            }
            if immune {
                *timer = 0;
                continue;
            }
            let intensity = (*timer / 5).clamp(1, 5);
            *timer -= 1;
            if self.hp > 0 && rng.below(10) < u64::from(intensity) {
                self.take_harm(region.main(), EnvironmentalHarm::Acid, 1);
            }
        }
    }

    pub(in crate::world) fn cure_fungus(&mut self) {
        self.remove_fungal_infection();
        self.environment
            .as_mut()
            .expect("enabled")
            .exposure
            .fungal_penalty = 0;
    }

    pub(super) fn fungal_contact(&mut self, second: u64, mouth: u16, eyes: u16) {
        let spec = &self.map.catalog().climate.fields[&FungalHaze];
        if self.contact_intensity(FungalHaze) == 0
            || mouth >= spec.protection && eyes >= spec.eye_protection
        {
            return;
        }
        let mut rng = self.field_rolls(second, FungalHaze, 0);
        if self.inside_vehicle() && rng.below(4) != 0 {
            return;
        }
        let inhaled = penetrates(&mut rng, 4, mouth);
        let contacted = penetrates(&mut rng, 4, eyes);
        if inhaled || contacted {
            if self.fungal_infections_enabled() {
                self.queue_fungal_contact(second, u8::from(inhaled) + u8::from(contacted));
            } else {
                self.apply_fungal_infection();
            }
        }
    }

    fn apply_fungal_infection(&mut self) {
        let penalty = if self.has_mutation("POISRESIST") {
            5
        } else {
            10
        };
        self.environment
            .as_mut()
            .expect("enabled")
            .exposure
            .fungal_penalty = penalty;
    }

    fn burn_contact(&mut self, fire: u8, mut rng: Random) {
        let regions: &[ThermalPart] = if self.posture() == Posture::Prone {
            &MAIN
        } else {
            const FIRE: [ThermalPart; 9] =
                [HandL, HandR, ArmL, ArmR, Torso, FootL, FootR, LegL, LegR];
            &FIRE[match fire {
                3 => 0,
                2 => 4,
                _ => 5,
            }..]
        };
        for &region in regions {
            let raw = roll(&mut rng, u16::from(fire), 3 * u16::from(fire) + 3);
            self.contact_hit(region, EnvironmentalHarm::Heat, raw, &mut rng);
        }
    }

    /// Acid and fire on the survivor at once, for a field that appears on
    /// them. The next second brings the usual contact.
    pub(in crate::world) fn touch_fields(&mut self, rolls: &mut Random) {
        if !self.hazard_fields_enabled() {
            return;
        }
        let acid = self.contact_intensity(Acid);
        if acid > 0 {
            let second = self.elapsed_moves / u64::from(crate::MOVES_PER_TURN);
            self.acid_contact(acid, second, Random(rolls.next()));
        }
        let fire = self.contact_intensity(Fire);
        if fire > 0 {
            self.burn_contact(fire, Random(rolls.next()));
        }
    }

    pub(super) fn contact_fields(&mut self, second: u64) {
        let acid = self.contact_intensity(Acid);
        if acid > 0 {
            self.acid_contact(acid, second, self.field_rolls(second, Acid, 0));
        }
        let fire = self.contact_intensity(Fire);
        if fire > 0 {
            let rng = self.field_rolls(second, Fire, 0);
            self.burn_contact(fire, rng);
        }
        let electric = self.contact_intensity(Electricity);
        if electric > 0 {
            let mut rng = self.field_rolls(second, Electricity, 0);
            let mut lost = 0;
            for region in MAIN {
                let raw = roll(&mut rng, 1, u16::from(electric));
                lost += self.contact_hit(region, EnvironmentalHarm::Electricity, raw, &mut rng);
            }
            if lost > 0 && self.has_mutation("ELECTRORECEPTORS") {
                self.spell_pain(-i64::from(lost / 2));
            }
        }
        self.new_field_contact(second);
        self.resident_field_contact(second);
        if self.hp == 0 {
            self.running = false;
        }
    }
}

/// The BN name of a body part.
fn part_id(region: ThermalPart) -> &'static str {
    match region {
        Torso => "torso",
        Head => "head",
        ArmL => "arm_l",
        ArmR => "arm_r",
        LegL => "leg_l",
        LegR => "leg_r",
        Mouth => "mouth",
        HandL => "hand_l",
        HandR => "hand_r",
        FootL => "foot_l",
        FootR => "foot_r",
    }
}
