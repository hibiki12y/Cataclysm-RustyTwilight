//! The newer fields on a resident. BN runs `map::player_in_field` and the
//! `effects` rows of `field_type.json` for them as for the survivor.
//!
//! A resident has no ailments of their own, so what only the senses or the
//! abilities of the survivor feel (hallucinations, deafness, relaxing gas and
//! the pain of a sting) has nothing to act on.

use super::contact::{
    classic_handled, effect_seconds, effect_triggers, env_immune, sap_seconds, slip_odds,
};
use super::{penetrates, roll, Random};
use crate::world::{community::ResidentAil, gates, CombatCondition};
use crate::{BodyPart, DamageType, FieldKind, FieldLine, FieldNews, Point, World, WorldNews};
use FieldKind::*;

/// Seconds that one level of sludge holds a creature: BN takes 300 moves.
const SLUDGE_SECONDS: u32 = 3;
/// Keeps the dice of residents apart from those of monsters.
const DICE: u64 = 1 << 62;

impl World<'_> {
    /// The residents of this map that stand in a field that acts on them.
    fn residents_in_fields(&self) -> Vec<(u32, Point)> {
        if !self.in_wave(gates::SM_FIELD_CONTACT) || !self.hazard_fields_enabled() {
            return Vec::new();
        }
        self.npcs()
            .filter(|n| n.alive() && !self.is_hallu_npc_id(n.id) && n.zone == self.active_zone())
            .filter(|n| {
                self.fields_at(n.position)
                    .any(|(kind, _)| self.field_acts(kind))
            })
            .map(|n| (n.id, n.position))
            .collect()
    }

    pub(super) fn resident_fields_due(&self) -> bool {
        !self.residents_in_fields().is_empty()
    }

    /// The newer fields on every resident, for one second.
    pub(super) fn resident_field_contact(&mut self, second: u64) {
        for (id, at) in self.residents_in_fields() {
            if self.npc_in_vehicle(id) && self.vehicle_mount_flag(at, "NOFIELDS") {
                continue;
            }
            let kinds: Vec<_> = self
                .fields_at(at)
                .map(|(kind, _)| kind)
                .filter(|&kind| self.field_acts(kind))
                .collect();
            for kind in kinds {
                let level = self.field_at(at, kind);
                if level > 0 && self.npc(id).is_some_and(|n| n.alive() && n.position == at) {
                    self.resident_contact(second, id, at, kind, level);
                }
            }
        }
    }

    /// What the gear of a resident keeps out of a part.
    fn resident_seal(&self, id: u32, part: BodyPart) -> u16 {
        self.garments_over(id, part)
            .into_iter()
            .map(|(worn, _, profile)| {
                profile.environmental_protection(self.cargo_damage(worn).unwrap_or(0))
            })
            .fold(0, u16::saturating_add)
    }

    /// What the respirators and sealed suits of a resident keep out of their mouth.
    fn resident_mouth_seal(&self, id: u32) -> u16 {
        let Some(gear) = self.npc(id).and_then(|n| n.gear.as_ref()) else {
            return 0;
        };
        gear.worn
            .iter()
            .filter_map(|&worn| {
                let kind = self.cargo_item(worn)?.kind;
                let damage = self.cargo_damage(worn).unwrap_or(0);
                if let Some((_, mask, _)) = self.respirator(kind) {
                    return Some(mask.environmental_protection(damage));
                }
                let stats = self.armor_stats(kind)?;
                if !stats.covers_mouth() {
                    return None;
                }
                Some(self.armor_profile(kind)?.environmental_protection(damage))
            })
            .fold(0, u16::saturating_add)
    }

    /// Heat on one part of a resident, after what they wear.
    fn resident_heat(&mut self, id: u32, part: BodyPart, raw: u16) {
        let mut left = raw;
        for (worn, _, profile) in self.garments_over(id, part) {
            let damage = self.cargo_damage(worn).unwrap_or(0);
            left = left.saturating_sub(profile.resistance(DamageType::Heat, damage));
        }
        if left > 0 {
            self.hurt_npc(id, left);
        }
    }

    /// A line about a resident that the survivor sees.
    fn tell_contact(&mut self, id: u32, at: Point, line: FieldLine) {
        if !self.can_see(at) {
            return;
        }
        let Some(who) = self.npc(id).map(|n| n.name.clone()) else {
            return;
        };
        self.tell_field(line, Some(who));
    }

    /// BN repeats a line in each second. One of each is enough for an action.
    pub(super) fn tell_field(&mut self, line: FieldLine, who: Option<String>) {
        let news = WorldNews::Field(FieldNews { line, who });
        if !self.has_news(&news) {
            self.tell_news(news);
        }
    }

    fn resident_contact(&mut self, second: u64, id: u32, at: Point, kind: FieldKind, level: u8) {
        let mut rng: Random = self.field_rolls(second, kind, DICE | u64::from(id));
        let n = u16::from(level);
        let riding = self.npc_in_vehicle(id);
        let inside = self.inside_at(at);
        match kind {
            Sap if !riding => self.consume_field(at, Sap, 1),
            Sludge if !riding => {
                self.afflict_resident(id, ResidentAil::Stuck, u32::from(level) * SLUDGE_SECONDS);
                self.consume_field(at, Sludge, level);
            }
            TearGas => {
                let eyes = self.resident_seal(id, BodyPart::Eyes);
                if (level > 1 || rng.below(3) != 0)
                    && (!inside || rng.below(3) == 0)
                    && penetrates(&mut rng, 5, eyes)
                {
                    self.afflict_resident(id, ResidentAil::TearGas, 20);
                }
                if level > 1 && (!inside || rng.below(3) == 0) && penetrates(&mut rng, 2 * n, eyes)
                {
                    self.soil_resident(id, CombatCondition::Blinded);
                }
            }
            Dazzling => {
                let eyes = self.resident_seal(id, BodyPart::Eyes);
                let strength = if level > 1 || rng.below(5) == 0 {
                    10
                } else {
                    2
                };
                if penetrates(&mut rng, strength, eyes) {
                    self.soil_resident(id, CombatCondition::Blinded);
                }
            }
            FlameBurst if !inside => {
                self.tell_contact(id, at, FieldLine::Torched);
                for (part, low, high) in [
                    (BodyPart::LegL, 2, 6),
                    (BodyPart::LegR, 2, 6),
                    (BodyPart::Torso, 4, 9),
                ] {
                    let raw = roll(&mut rng, low, high);
                    self.resident_heat(id, part, raw);
                }
            }
            ShockVent | AcidVent => self.consume_field(at, kind, level),
            Incendiary => {
                let (line, low, high) = if level == 1 {
                    (FieldLine::IncendiaryBurn, 1, 3)
                } else {
                    (FieldLine::IncendiaryMelt, 2, 6)
                };
                self.tell_contact(id, at, line);
                let harm = roll(&mut rng, low, high);
                self.hurt_npc(id, harm);
            }
            InsecticidalGas if !inside => {
                let mouth = self.resident_mouth_seal(id);
                if penetrates(&mut rng, 5, mouth) {
                    self.afflict_resident(id, ResidentAil::Poison, u32::from(level) * 10);
                }
            }
            _ => {}
        }
        let rules = &self.map.catalog().climate.fields[&kind];
        if rules.effects_loaded {
            if env_immune(
                rules,
                self.resident_mouth_seal(id),
                self.resident_seal(id, BodyPart::Eyes),
            ) {
                return;
            }
            let rows = rules
                .effects
                .get(usize::from(level.saturating_sub(1)))
                .cloned()
                .unwrap_or_default();
            for fx in rows {
                if !self.npc(id).is_some_and(|n| n.alive()) {
                    break;
                }
                if fx.effect_id == "downed" || classic_handled(kind, &fx.effect_id) {
                    continue;
                }
                if !effect_triggers(&fx, riding, inside, &mut rng) {
                    continue;
                }
                if fx.is_environmental {
                    let resist = match fx.body_part.as_deref() {
                        Some("mouth") => self.resident_mouth_seal(id),
                        Some("eyes") => self.resident_seal(id, BodyPart::Eyes),
                        _ => 0,
                    };
                    if !penetrates(&mut rng, fx.intensity, resist) {
                        continue;
                    }
                }
                let seconds = effect_seconds(&fx, &mut rng);
                match fx.effect_id.as_str() {
                    "sap" => {
                        self.afflict_resident(id, ResidentAil::Sap, seconds);
                        if let Some(line) = FieldLine::sticks(kind) {
                            self.tell_contact(id, at, line);
                        }
                    }
                    "poison" => self.afflict_resident(id, ResidentAil::Poison, seconds),
                    "badpoison" => self.afflict_resident(id, ResidentAil::BadPoison, seconds),
                    "paralyzepoison" => self.afflict_resident(id, ResidentAil::Paralyzed, seconds),
                    "teargas" => self.afflict_resident(id, ResidentAil::TearGas, seconds),
                    "tpollen" => self.afflict_resident(id, ResidentAil::Pollen, seconds),
                    "migo_atmosphere" => self.afflict_resident(id, ResidentAil::Migo, seconds),
                    "blind" => self.soil_resident(id, CombatCondition::Blinded),
                    "stunned" => self.afflict_resident(id, ResidentAil::Stunned, seconds),
                    _ => {}
                }
            }
            return;
        }
        let sap = sap_seconds(kind, level);
        if sap > 0 && !riding && self.npc(id).is_some_and(|n| n.alive()) {
            self.afflict_resident(id, ResidentAil::Sap, sap);
            if let Some(line) = FieldLine::sticks(kind) {
                self.tell_contact(id, at, line);
            }
        }
        match kind {
            PollenTriffid if !inside => {
                let (strength, seconds) = if level == 1 { (2, 120) } else { (5, 180) };
                let mouth = self.resident_mouth_seal(id);
                if mouth < 15 && penetrates(&mut rng, strength, mouth) {
                    self.afflict_resident(id, ResidentAil::Pollen, seconds);
                }
            }
            MigoAtmosphere if !(level == 1 && inside) => {
                let (strength, low, high) = match level {
                    1 => (1, 5, 10),
                    2 => (2, 10, 25),
                    _ => (4, 15, 25),
                };
                let mouth = self.resident_mouth_seal(id);
                let seconds = u32::from(roll(&mut rng, low, high));
                if mouth < 15 && penetrates(&mut rng, strength, mouth) {
                    self.afflict_resident(id, ResidentAil::Migo, seconds);
                }
            }
            _ => {}
        }
    }

    /// BN applies `downed` to a creature that steps onto a spill.
    pub(in crate::world) fn resident_slips(&mut self, id: u32) {
        if !self.in_wave(gates::SM_FIELD_CONTACT)
            || !self.hazard_fields_enabled()
            || self.is_hallu_npc_id(id)
        {
            return;
        }
        let Some(at) = self.npc(id).filter(|n| n.alive()).map(|n| n.position) else {
            return;
        };
        if self.npc_in_vehicle(id) {
            return;
        }
        let spills: Vec<_> = self
            .fields_at(at)
            .filter_map(|(kind, level)| {
                let rules = &self.map.catalog().climate.fields[&kind];
                if rules.effects_loaded {
                    let row = rules
                        .effects
                        .get(usize::from(level.saturating_sub(1)))?
                        .iter()
                        .find(|fx| fx.effect_id == "downed")?;
                    Some((
                        kind,
                        row.chance_outside_vehicle.max(1) as u64,
                        Some(row.clone()),
                    ))
                } else {
                    slip_odds(kind).map(|odds| (kind, odds, None))
                }
            })
            .collect();
        for (kind, odds, row) in spills {
            let mut rng = self.field_rolls(self.elapsed_moves, kind, DICE | u64::from(id));
            let tripped = match row {
                Some(fx) => effect_triggers(&fx, false, false, &mut rng),
                None => rng.below(odds) == 0,
            };
            if tripped {
                self.afflict_resident(id, ResidentAil::Downed, 2);
                if let Some(line) = FieldLine::slips(kind) {
                    self.tell_contact(id, at, line);
                }
            }
        }
    }
}
