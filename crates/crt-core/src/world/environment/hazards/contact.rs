//! What the newer fields do to a creature that stays in them: the rest of BN
//! `map::player_in_field`, `map::monster_in_field` and the `effects` rows of
//! `field_type.json`. The classic fields keep their own rules.
//!
//! The rows of the data are a table here, so that the fingerprints of saved
//! fields stay as they are. Each roll comes from the second, the field and the
//! creature, so a long action and many short ones give the same result.

use super::{part_id, penetrates, roll, Random};
use crate::catalog::FieldEffect;
use crate::world::{environment::index, gates, CombatCondition, MonsterCondition};
use crate::{
    DamageType, Dose, EnvironmentalHarm, FieldKind, FieldLine, Point, ThermalPart, World,
    MOVES_PER_TURN,
};
use FieldKind::*;

const SECOND: u64 = MOVES_PER_TURN as u64;
/// Moves that one level of sludge costs the creature that struggles free.
const SLUDGE_MOVES: u32 = 300;
/// The longest stun and sap that a monster keeps, in seconds.
/// BN gives one turn, which also acts in the turn after the step.
const DOWNED_SECONDS: u16 = 2;
const STUN_LIMIT: u64 = 255;
const SAP_LIMIT: u64 = 1800;

pub(super) fn acts(kind: FieldKind) -> bool {
    matches!(
        kind,
        Sap | Sludge
            | TearGas
            | Dazzling
            | FlameBurst
            | Fatigue
            | ShockVent
            | AcidVent
            | Bees
            | Incendiary
            | InsecticidalGas
            | PhysicalStatic
            | PollenTriffid
            | Plasma
            | RelaxGas
            | MigoAtmosphere
            | Soda
            | Syrup
            | Glue
            | StickyFuel
    )
}

/// The odds, one in this, of slipping on a spill.
pub(super) fn slip_odds(kind: FieldKind) -> Option<u64> {
    match kind {
        Oil | CookingOil | SoapyWater => Some(8),
        IndustrialLubricant => Some(2),
        _ => None,
    }
}

/// Seconds that one contact adds to the `sap` effect.
pub(super) fn sap_seconds(kind: FieldKind, level: u8) -> u32 {
    match (kind, level) {
        (Sap, n) => 2 * u32::from(n),
        (Soda, _) | (Syrup, 2..) => 1,
        (Glue | StickyFuel, 2..) => 5,
        _ => 0,
    }
}

/// Whether BN `map::creature_in_field` allows `fx` under the vehicle and roll
/// checks (`immune_*`, `chance_*`).
pub(super) fn effect_triggers(
    fx: &FieldEffect,
    riding: bool,
    inside: bool,
    rng: &mut Random,
) -> bool {
    if riding && fx.immune_in_vehicle
        || inside && fx.immune_inside_vehicle
        || !inside && fx.immune_outside_vehicle
    {
        return false;
    }
    if riding && fx.chance_in_vehicle > 1 && rng.below(u64::from(fx.chance_in_vehicle)) != 0 {
        return false;
    }
    if inside && fx.chance_inside_vehicle > 1 && rng.below(u64::from(fx.chance_inside_vehicle)) != 0
    {
        return false;
    }
    if !inside
        && fx.chance_outside_vehicle > 1
        && rng.below(u64::from(fx.chance_outside_vehicle)) != 0
    {
        return false;
    }
    true
}

/// Duration drawn uniformly from `[min_seconds, max_seconds]`.
pub(super) fn effect_seconds(fx: &FieldEffect, rng: &mut Random) -> u32 {
    if fx.max_seconds <= fx.min_seconds {
        fx.min_seconds
    } else {
        fx.min_seconds + rng.below(u64::from(fx.max_seconds - fx.min_seconds) + 1) as u32
    }
}

/// Classic field effects already resolved by `physiology.rs` and `monsters.rs`.
pub(super) fn classic_handled(kind: FieldKind, id: &str) -> bool {
    kind == Smoke && id == "smoke" || kind == ToxicGas && matches!(id, "poison" | "badpoison")
}

/// Whether `immunity_data.body_part_env_resistance` fully blocks the field:
/// immune once at least one threshold is configured and all configured ones are met.
pub(super) fn env_immune(rules: &crate::catalog::FieldRules, mouth: u16, eyes: u16) -> bool {
    let any = rules.protection > 0 || rules.eye_protection > 0;
    any && (rules.protection == 0 || mouth >= rules.protection)
        && (rules.eye_protection == 0 || eyes >= rules.eye_protection)
}

/// What the newer fields take from a monster in one second.
#[derive(Default)]
pub(super) struct Exposure {
    pub damage: u16,
    pub moves: u16,
    /// Seconds of fire.
    pub ignition: Option<u16>,
}

impl World<'_> {
    fn field_contact_rules(&self) -> bool {
        self.in_wave(gates::SM_FIELD_CONTACT) && self.hazard_fields_enabled()
    }

    /// True if `kind` runs either hardcoded contact or JSON `effects` rows.
    pub(super) fn field_acts(&self, kind: FieldKind) -> bool {
        acts(kind) || self.map.catalog().climate.fields[&kind].has_effects()
    }

    /// Whether the survivor's square needs a look every second.
    pub(in crate::world) fn field_contact_due(&self) -> bool {
        self.field_contact_rules()
            && (self
                .fields_at(self.player)
                .any(|(kind, _)| self.field_acts(kind))
                || self.resident_fields_due())
    }

    /// BN applies `downed` only to a step, never to standing still.
    pub(in crate::world) fn slip_on_fields(&mut self) {
        if !self.field_contact_rules() || self.in_vehicle() || self.hp == 0 {
            return;
        }
        let inside = self.inside_vehicle();
        let spills: Vec<_> = self
            .fields_at(self.player)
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
            let mut rng = self.field_rolls(self.elapsed_moves, kind, 0);
            let tripped = match row {
                Some(fx) => effect_triggers(&fx, false, inside, &mut rng),
                None => rng.below(odds) == 0,
            };
            if !tripped || self.holds_footing() {
                continue;
            }
            if let Some(line) = FieldLine::slips(kind) {
                self.tell_field(line, None);
            }
            if self.combat_effects_enabled() {
                self.inflict_if_active(CombatCondition::Downed, self.elapsed_moves, DOWNED_SECONDS);
            } else {
                let second = self.elapsed_moves / SECOND;
                self.field_dose("downed", DOWNED_SECONDS.into(), None, second);
            }
        }
    }

    fn holds_footing(&self) -> bool {
        let shod = |flag: Option<&str>| {
            self.worn_armor_ids().any(|id| {
                self.instance(id).is_some_and(|i| {
                    self.armor_stats(i.kind).is_some_and(|a| {
                        [ThermalPart::FootL, ThermalPart::FootR]
                            .into_iter()
                            .any(|foot| foot.contact(a, self.shield_side()))
                    }) && flag.map_or(true, |f| {
                        self.item_definition(i.kind)
                            .is_some_and(|d| d.flags.contains(f))
                    })
                })
            })
        };
        shod(Some("NOSLIP")) || self.has_mutation("LEG_TENT_BRACE") && !shod(None)
    }

    fn field_dose(&mut self, id: &str, seconds: u32, part: Option<&str>, second: u64) {
        let known = self
            .map
            .catalog()
            .effect_rule(id)
            .is_some_and(|rule| self.in_wave(rule.wave));
        if !known || !self.ailments_enabled() || self.hp == 0 {
            return;
        }
        let second = second.min(self.elapsed_moves / SECOND);
        self.dose_at(
            Dose {
                id,
                seconds,
                part,
                intensity: 0,
            },
            second,
        )
        .expect("a dose of a known effect on a known part");
    }

    /// Take a level or all of a field off a square.
    pub(super) fn consume_field(&mut self, at: Point, kind: FieldKind, levels: u8) {
        let i = index(&self.map, at);
        let Some(e) = &mut self.environment else {
            return;
        };
        let Some(row) = e.here.cells.get_mut(&i) else {
            return;
        };
        match row.get_mut(&kind) {
            Some(cloud) if cloud.intensity > levels => cloud.intensity -= levels,
            _ => {
                row.remove(&kind);
            }
        }
        if row.is_empty() {
            e.here.cells.remove(&i);
        }
        e.here.invalidate_fire();
        self.invalidate_visibility();
    }

    /// BN `Character::hurtall`: the same wound to each part, past all armor.
    fn field_hurt_all(&mut self, amount: u16, harm: EnvironmentalHarm) {
        if self.hp == 0 || self.injuries.is_none() {
            return;
        }
        let before = self.damage_taken;
        self.hurt_all(i32::from(amount));
        let lost = self.damage_taken.saturating_sub(before);
        let total = &mut self.environment.as_mut().expect("enabled").harm[harm as usize];
        *total = total.saturating_add(lost);
    }

    /// The newer fields on the survivor, for one second.
    pub(super) fn new_field_contact(&mut self, second: u64) {
        if !self.field_contact_rules() {
            return;
        }
        let at = self.player;
        // A sealed part keeps every field off whoever is on its mount.
        if self.in_vehicle() && self.vehicle_mount_flag(at, "NOFIELDS") {
            return;
        }
        let kinds: Vec<_> = self
            .fields_at(at)
            .map(|(kind, _)| kind)
            .filter(|&kind| self.field_acts(kind))
            .collect();
        for &kind in &kinds {
            let level = self.field_at(at, kind);
            if level > 0 && self.hp > 0 && self.player == at {
                self.hardcoded_contact(second, kind, level);
            }
        }
        for &kind in &kinds {
            let level = self.field_at(self.player, kind);
            if level > 0 && self.hp > 0 {
                self.effect_contact(second, kind, level);
            }
        }
    }

    fn hardcoded_contact(&mut self, second: u64, kind: FieldKind, level: u8) {
        let mut rng = self.field_rolls(second, kind, 0);
        let n = u16::from(level);
        let riding = self.in_vehicle();
        let inside = self.inside_vehicle();
        let fire_proof = self.bionic_active("bio_heatsink") || self.wears_item("rm13_armor_on");
        match kind {
            Sap if !riding => self.consume_field(self.player, Sap, 1),
            Sludge if !riding => {
                self.suffer_delay = self
                    .suffer_delay
                    .saturating_add(u32::from(level) * SLUDGE_MOVES);
                self.consume_field(self.player, Sludge, level);
                self.tell_field(FieldLine::Sludge, None);
            }
            TearGas => {
                let (_, eyes, _) = self.breathing_guard();
                if (level > 1 || rng.below(3) != 0)
                    && (!inside || rng.below(3) == 0)
                    && penetrates(&mut rng, 5, eyes)
                {
                    self.field_dose("teargas", 20, Some("eyes"), second);
                }
                if level > 1 && (!inside || rng.below(3) == 0) && penetrates(&mut rng, 2 * n, eyes)
                {
                    self.field_dose("blind", 10, Some("eyes"), second);
                }
            }
            Dazzling => {
                let (_, eyes, _) = self.breathing_guard();
                let (strength, seconds) = if level > 1 || rng.below(5) == 0 {
                    (10, 10)
                } else {
                    (2, 2)
                };
                if penetrates(&mut rng, strength, eyes) {
                    self.field_dose("blind", seconds, Some("eyes"), second);
                }
            }
            FlameBurst if !inside && fire_proof => {
                self.tell_field(FieldLine::FlameProof, None);
            }
            FlameBurst if !inside => {
                self.tell_field(FieldLine::Torched, None);
                for (region, low, high) in [
                    (ThermalPart::LegL, 2, 6),
                    (ThermalPart::LegR, 2, 6),
                    (ThermalPart::Torso, 4, 9),
                ] {
                    let raw = roll(&mut rng, low, high);
                    self.contact_hit(region, EnvironmentalHarm::Heat, raw, &mut rng);
                }
            }
            Fatigue if !riding && rng.below(3) < u64::from(level) => {
                self.tell_field(FieldLine::Teleported, None);
                self.field_hurt_all(n, EnvironmentalHarm::Electricity);
                self.field_teleport(&mut rng, second);
            }
            ShockVent | AcidVent => self.consume_field(self.player, kind, level),
            Bees => self.bee_stings(second, n, &mut rng),
            Incendiary => {
                let tough = self.has_mutation("M_SKIN2") || self.has_mutation("M_SKIN3");
                if tough || level == 1 {
                    self.tell_field(FieldLine::IncendiaryBurn, None);
                    let harm = roll(&mut rng, 1, 3);
                    self.field_hurt_all(harm, EnvironmentalHarm::Heat);
                } else {
                    if !self.hazard_immune(DamageType::Heat) {
                        self.field_dose("onfire", 8, Some("torso"), second);
                    }
                    self.tell_field(FieldLine::IncendiaryMelt, None);
                    let harm = roll(&mut rng, 2, 6);
                    self.field_hurt_all(harm, EnvironmentalHarm::Heat);
                }
            }
            InsecticidalGas if !inside => self.insecticide(second, n, &mut rng),
            _ => {}
        }
    }

    fn wears_item(&self, id: &str) -> bool {
        self.worn_armor_ids().any(|item| {
            self.instance(item)
                .and_then(|i| self.item_definition(i.kind))
                .is_some_and(|d| d.id == id)
        })
    }

    /// `teleport::teleport`. As for a telepad, no landing hurts anybody.
    pub(in crate::world) fn field_teleport(&mut self, rng: &mut Random, second: u64) {
        if self.hp == 0 || self.wears_flag("DIMENSIONAL_ANCHOR") {
            return;
        }
        let Some(to) = self.field_landing(self.player, rng) else {
            return;
        };
        if !self.leave_vehicle_on_teleport() {
            return;
        }
        self.release_mount();
        self.player = to;
        self.running = false;
        self.reset_aim();
        self.enter_water();
        self.refresh_senses();
        self.release_grabs(None);
        self.field_dose("teleglow", 1800, None, second);
    }

    fn wears_flag(&self, flag: &str) -> bool {
        self.worn_armor_ids().any(|item| {
            self.instance(item)
                .and_then(|i| self.item_definition(i.kind))
                .is_some_and(|d| d.flags.contains(flag))
        })
    }

    /// BN's twenty attempts, 2 to 12 squares away.
    fn field_landing(&self, from: Point, rng: &mut Random) -> Option<Point> {
        (0..20).find_map(|_| {
            let angle = rng.below(361) as f64;
            let distance = 2. + rng.below(11) as f64;
            let to = Point {
                x: from
                    .x
                    .checked_add_signed((distance * angle.cos()).round() as i16)?,
                y: from
                    .y
                    .checked_add_signed((distance * angle.sin()).round() as i16)?,
            };
            (to != self.player && self.free_square(to) && !self.harmful_field(to)).then_some(to)
        })
    }

    fn bee_stings(&mut self, second: u64, level: u16, rng: &mut Random) {
        let underwater = !self.in_vehicle()
            && self
                .map
                .at(self.player)
                .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"));
        if underwater {
            return;
        }
        let mut tries = 0;
        while tries < 1 + rng.below(7) {
            tries += 1;
            let region = ThermalPart::ALL[rng.below(ThermalPart::ALL.len() as u64) as usize];
            let (mut cover, mut cut) = (0u32, 0u32);
            for id in self.worn_armor_ids() {
                let item = self.instance(id).expect("worn").kind;
                let Some(stats) = self
                    .armor_stats(item)
                    .filter(|&a| region.contact(a, self.shield_side()))
                else {
                    continue;
                };
                cover += u32::from(region.cover(stats));
                if let Some(profile) = self.armor_profile(item) {
                    let wear = self.armor_damage(id).unwrap_or(0);
                    cut += u32::from(profile.resistance(DamageType::Cut, wear));
                }
            }
            let bare = cut <= 1 || cover < 100 && rng.below(100) < u64::from(100 - cover);
            if bare && penetrates(rng, level, self.acid_gear(region).1) {
                self.field_dose("stung", 9 * 60, Some(part_id(region)), second);
                self.tell_field(FieldLine::Stung, None);
            }
        }
    }

    fn insecticide(&mut self, second: u64, level: u16, rng: &mut Random) {
        let (mouth, eyes, sealed) = self.breathing_guard();
        if sealed && mouth >= 15 && eyes >= 15 {
            return;
        }
        let seconds = u32::from(level) * 10;
        if penetrates(rng, 5, mouth) {
            self.field_dose("poison", seconds, Some("mouth"), second);
            self.tell_field(FieldLine::GasSick, None);
        }
        let mut scores: Vec<_> = self.mutation_scores().into_iter().collect();
        scores.sort_by_key(|&(_, score)| std::cmp::Reverse(score));
        let kin = scores.first().is_some_and(|&(category, score)| {
            score > 0
                && scores.get(1).map_or(true, |&(_, next)| next < score)
                && matches!(category, "INSECT" | "SPIDER")
        });
        if kin || self.has_mutation("THRESH_MYCUS") || self.has_mutation("THRESH_MARLOSS") {
            if penetrates(rng, 5, mouth) {
                self.field_dose("badpoison", seconds, Some("mouth"), second);
            }
            let harm = roll(rng, level, 2 * level);
            self.field_hurt_all(harm, EnvironmentalHarm::Poison);
        }
    }

    /// The `effects` rows of the field type on the survivor.
    fn effect_contact(&mut self, second: u64, kind: FieldKind, level: u8) {
        if self.immune_by_trait(kind) {
            return;
        }
        let mut rng = self.field_rolls(second, kind, u64::MAX - 1);
        let riding = self.in_vehicle();
        let inside = self.inside_vehicle();
        let (mouth, eyes, _) = self.breathing_guard();
        let n = u16::from(level);
        let rules = &self.map.catalog().climate.fields[&kind];
        if rules.effects_loaded {
            if env_immune(rules, mouth, eyes) {
                return;
            }
            let rows = rules
                .effects
                .get(usize::from(level.saturating_sub(1)))
                .cloned()
                .unwrap_or_default();
            for fx in rows {
                if fx.effect_id == "downed" || classic_handled(kind, &fx.effect_id) {
                    continue;
                }
                if !effect_triggers(&fx, riding, inside, &mut rng) {
                    continue;
                }
                if fx.is_environmental {
                    let resist = match fx.body_part.as_deref() {
                        Some("mouth") => mouth,
                        Some("eyes") => eyes,
                        _ => 0,
                    };
                    if !penetrates(&mut rng, fx.intensity, resist) {
                        continue;
                    }
                }
                if fx.effect_id == "onfire" && self.hazard_immune(DamageType::Heat) {
                    continue;
                }
                let seconds = effect_seconds(&fx, &mut rng);
                self.field_dose(&fx.effect_id, seconds, fx.body_part.as_deref(), second);
                match fx.effect_id.as_str() {
                    "sap" => {
                        if let Some(line) = FieldLine::sticks(kind) {
                            self.tell_field(line, None);
                        }
                    }
                    "deaf" if kind == PhysicalStatic => self.tell_field(FieldLine::Static, None),
                    "tpollen" => self.tell_field(FieldLine::Pollen, None),
                    _ => {}
                }
            }
            return;
        }
        let sap = sap_seconds(kind, level);
        if sap > 0 && !riding {
            self.field_dose("sap", sap, Some("torso"), second);
            if let Some(line) = FieldLine::sticks(kind) {
                self.tell_field(line, None);
            }
        }
        match kind {
            PhysicalStatic => {
                let seconds = u32::from(roll(&mut rng, 60, 180));
                self.field_dose("hallu", seconds, None, second);
                let seconds = u32::from(roll(&mut rng, 60, 180));
                self.field_dose("deaf", seconds, None, second);
                self.tell_field(FieldLine::Static, None);
            }
            PollenTriffid if mouth < 15 && !inside => {
                let (strength, seconds) = if level == 1 { (2, 120) } else { (5, 180) };
                if penetrates(&mut rng, strength, mouth) {
                    self.field_dose("tpollen", seconds, Some("mouth"), second);
                    self.tell_field(FieldLine::Pollen, None);
                }
            }
            Plasma if !self.hazard_immune(DamageType::Heat) => {
                self.field_dose("onfire", 4 * u32::from(level), Some("torso"), second);
            }
            RelaxGas if mouth < 15 => {
                let lands = match level {
                    1 => !inside && rng.below(3) == 0,
                    _ => !inside || rng.below(3) == 0,
                };
                if lands && penetrates(&mut rng, 2 * n, mouth) {
                    self.field_dose("relax_gas", 3, Some("mouth"), second);
                }
            }
            MigoAtmosphere if mouth < 15 && !(level == 1 && inside) => {
                let (strength, low, high) = match level {
                    1 => (1, 5, 10),
                    2 => (2, 10, 25),
                    _ => (4, 15, 25),
                };
                let seconds = u32::from(roll(&mut rng, low, high));
                if penetrates(&mut rng, strength, mouth) {
                    self.field_dose("migo_atmosphere", seconds, Some("mouth"), second);
                }
            }
            _ => {}
        }
    }

    /// The newer fields on the monster in slot `i`, for one second.
    pub(super) fn new_field_exposure(&mut self, i: usize, second: u64) -> Exposure {
        let mut out = Exposure::default();
        if !self.field_contact_rules() {
            return out;
        }
        let actor = &self.zombies[i];
        let (at, slot) = (actor.position, actor.spawn_index);
        let def = actor
            .definition
            .or_else(|| self.monster_definition(actor.kind));
        let flag = |f: &str| {
            def.is_some_and(|d| d.flags.contains(f)) || self.zombies[i].has_monster_flag(f)
        };
        let made =
            |set: &[&str]| def.is_some_and(|d| set.iter().any(|m| d.combat.materials.contains(*m)));
        let species = |s: &str| def.is_some_and(|d| d.species.contains(s));
        let immune = |ty| def.is_some_and(|d| d.combat.immune(ty));
        let (digs, fly) = (flag("DIGS"), flag("FLIES"));
        let riding = self.vehicle_at(at).is_some();
        let buried = digs || riding;
        let sees = flag("SEES");
        let electronic = flag("ELECTRONIC");
        let breathes = !flag("NO_BREATHE");
        let soft = made(&["flesh", "iflesh", "veggy"]);
        let plant = made(&["veggy"]);
        let flesh = made(&["flesh", "iflesh"]);
        let liquid = made(&["liquid"]);
        let dry = made(&["paper", "powder", "wood", "cotton", "wool"]);
        let hard = made(&["stone", "kevlar", "steel"]);
        let fire_proof = flag("FIREPROOF") || flag("FIREY") || immune(DamageType::Heat);
        let burns = !fire_proof && !liquid && self.death_blasts_enabled();
        let no_slip = fly || digs || riding || flag("NO_SLIP");
        let unstunnable = flag("STUN_IMMUNE");
        let sludge_proof = digs || fly || flag("SLUDGEPROOF");
        let insect = species("INSECT") || species("SPIDER");
        let signal_proof = def.is_some_and(|d| {
            self.map.catalog().climate.fields[&PhysicalStatic]
                .nature
                .immune_monsters
                .contains(&d.id)
        });
        let kinds: Vec<_> = self
            .fields_at(at)
            .map(|(kind, _)| kind)
            .filter(|&kind| self.field_acts(kind) || slip_odds(kind).is_some())
            .collect();
        let now = second * SECOND;
        let inside = self.inside_at(at);
        let (
            mut stun,
            mut blind,
            mut deaf,
            mut sap,
            mut down,
            mut jump,
            mut corrode,
            mut poison,
            mut bad_poison,
            mut paralyze,
        ) = (0u64, 0u32, 0u32, 0u64, false, false, 0u32, 0u32, 0u32, 0u32);
        for kind in kinds {
            let mut level = self.field_at(at, kind);
            let mut rng = self.field_rolls(second, kind, 1 + slot as u64);
            let n = u16::from(level);
            if !buried {
                match kind {
                    Sap => {
                        out.moves += 5 * n;
                        self.consume_field(at, Sap, 1);
                        level -= 1;
                    }
                    Sludge if !sludge_proof => {
                        out.moves += n * SLUDGE_MOVES as u16;
                        self.consume_field(at, Sludge, level);
                    }
                    TearGas if soft && breathes => {
                        let (low, high, harm) = match level {
                            1 => (1, 5, None),
                            2 => (5, 10, Some((2, 5))),
                            _ => (60, 120, Some((4, 10))),
                        };
                        stun = stun.max(u64::from(roll(&mut rng, low, high)));
                        if let Some((low, high)) = harm {
                            out.damage += roll(&mut rng, low, high);
                        }
                        if plant {
                            out.moves += roll(&mut rng, 5 * n, 12 * n);
                            out.damage += n * roll(&mut rng, 8, 14);
                        }
                        if sees {
                            blind = blind.max(8 * u32::from(n));
                        }
                    }
                    RelaxGas if soft && breathes => {
                        stun = stun.max(u64::from(roll(&mut rng, 4 * n, 8 * n)));
                    }
                    Dazzling if sees && !electronic => {
                        blind = blind.max(12 * u32::from(n));
                        stun = stun.max(u64::from(n * roll(&mut rng, 5, 12)));
                    }
                    FlameBurst if !fire_proof => {
                        let heat = 3 * i32::from(flesh)
                            + 12 * i32::from(plant)
                            + 50 * i32::from(liquid || dry)
                            - 25 * i32::from(hard)
                            + i32::from(roll(&mut rng, 0, 8));
                        out.damage += heat.max(0) as u16;
                        out.moves += 20;
                    }
                    Incendiary if !fire_proof => {
                        let (low, high) =
                            [(2, 6), (6, 12), (10, 20)][usize::from(level.min(3) - 1)];
                        let heat = 3 * i32::from(flesh)
                            + 12 * i32::from(plant)
                            + 20 * i32::from(liquid || dry)
                            - 5 * i32::from(hard)
                            + i32::from(roll(&mut rng, low, high));
                        out.damage += heat.max(0) as u16;
                        if level > 1 {
                            out.moves += 20 * (n - 1);
                            if burns && !hard {
                                let (low, high) = if level == 2 { (8, 12) } else { (12, 16) };
                                out.ignition = Some(roll(&mut rng, low, high));
                            }
                        }
                    }
                    Fatigue if rng.below(3) < u64::from(level) => {
                        out.damage += n;
                        jump = true;
                    }
                    InsecticidalGas if insect => {
                        out.moves += roll(&mut rng, 10 * n, 30 * n);
                        out.damage += roll(&mut rng, 4, 7 * n);
                    }
                    _ => {}
                }
            }
            if level == 0 {
                continue;
            }
            // The `effects` rows reach a buried monster too.
            let rules = &self.map.catalog().climate.fields[&kind];
            if rules.effects_loaded {
                let immune_mon = def.is_some_and(|d| rules.nature.immune_monsters.contains(&d.id));
                if !immune_mon {
                    let rows = rules
                        .effects
                        .get(usize::from(level.saturating_sub(1)))
                        .cloned()
                        .unwrap_or_default();
                    for fx in rows {
                        if classic_handled(kind, &fx.effect_id)
                            || !effect_triggers(&fx, riding, inside, &mut rng)
                        {
                            continue;
                        }
                        let secs = effect_seconds(&fx, &mut rng);
                        match fx.effect_id.as_str() {
                            "sap" => sap += u64::from(secs),
                            "downed" => down |= !no_slip,
                            "stunned" => stun = stun.max(u64::from(secs)),
                            "blind" => blind = blind.max(secs),
                            "deaf" => deaf = deaf.max(secs),
                            "onfire" if burns => {
                                out.ignition = out
                                    .ignition
                                    .max(Some(u16::try_from(secs).unwrap_or(u16::MAX)));
                            }
                            "corroding" => corrode = corrode.max(secs),
                            "poison" => poison = poison.max(secs),
                            "badpoison" => bad_poison = bad_poison.max(secs),
                            "paralyzepoison" => paralyze = paralyze.max(secs),
                            _ => {}
                        }
                    }
                }
            } else {
                sap += u64::from(sap_seconds(kind, level));
                match kind {
                    PhysicalStatic if !signal_proof => {
                        deaf = deaf.max(u32::from(roll(&mut rng, 60, 180)));
                    }
                    Plasma if burns => {
                        out.ignition = out.ignition.max(Some(4 * n));
                    }
                    _ => {
                        if let Some(odds) = slip_odds(kind) {
                            down |= !no_slip && rng.below(odds) == 0;
                        }
                    }
                }
            }
        }
        if stun > 0 && !unstunnable && self.advanced_tactics_enabled() {
            let timers = &mut self.zombies[i].timers;
            timers.stunned_until = timers
                .stunned_until
                .max(now + stun * SECOND)
                .min(now + STUN_LIMIT * SECOND);
        }
        if sap > 0 && self.advanced_tactics_enabled() {
            let timers = &mut self.zombies[i].timers;
            timers.sap_until =
                (timers.sap_until.max(now) + sap * SECOND).min(now + SAP_LIMIT * SECOND);
        }
        if down && self.advanced_tactics_enabled() {
            let timers = &mut self.zombies[i].timers;
            timers.down_until = timers.down_until.max(now + SECOND);
        }
        for (kind, seconds) in [
            (MonsterCondition::Blind, blind),
            (MonsterCondition::Deaf, deaf),
            (MonsterCondition::Corroding, corrode),
            (MonsterCondition::Poisoned, poison),
            (MonsterCondition::BadlyPoisoned, bad_poison),
            (MonsterCondition::Paralyzed, paralyze),
        ] {
            // A monster that cannot see or hear refuses its state.
            if seconds > 0 && self.in_wave(gates::COMBAT_CONDITIONS) && self.combat_enabled() {
                let _ = self.afflict_monster(slot, kind, seconds, 0);
            }
        }
        if jump {
            let mut rng = self.field_rolls(second, Fatigue, u64::MAX - 1 - slot as u64);
            if let Some(to) = self.field_landing(at, &mut rng) {
                let swims = self.zombies[i].definition.map_or(true, |d| {
                    d.allows_water_depth(self.map.at(to).expect("free"))
                });
                if swims {
                    self.zombies[i].position = to;
                    self.release_grabs(Some(i));
                }
            }
        }
        out
    }
}
