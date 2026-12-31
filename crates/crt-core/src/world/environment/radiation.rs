//! Separate streams keep exposure and fallout independent of ordinary weather,
//! monster behavior and melee rolls. Only changes to the starting map are saved.
use super::{
    index, BTreeMap, Context, Deserialize, FieldKind, Point, Random, Result, Serialize, World,
    SECOND,
};
use crate::{fingerprint::Fingerprint, BodyPart, Catalog, Map};
use anyhow::ensure;
mod scan;
pub use scan::{RadiationReading, Scan};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Radiation {
    rules: u64,
    initial: u16,
    exposure: Random,
    fallout: Random,
    emitted: Random,
    origins: BTreeMap<String, u64>,
    deposits: BTreeMap<String, BTreeMap<u32, u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last: Option<RadiationReading>,
}

#[derive(Default, Clone, Copy, Eq, PartialEq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RadiationProtection {
    #[default]
    None,
    Resistant,
    Immune,
}

const MAX: u32 = i32::MAX as u32;

impl Radiation {
    pub(super) fn resisted(&mut self, dose: u16) -> u16 {
        dose / 4 + u16::from(self.exposure.below(4) < u64::from(dose % 4))
    }
    fn rules(data: &Catalog) -> Result<u64> {
        let mut h = Fingerprint::new();
        for (item, d) in data.item_entries() {
            if d.flags.contains("RADIOACTIVE")
                || d.flags.contains("RAD_RESIST")
                || d.flags.contains("RAD_PROOF")
                || d.flags.iter().any(|s| s.starts_with("POWERARMOR_"))
                || d.use_actions.contains("GEIGER")
            {
                let suit = data.radiation_suit(item);
                h.record(&(d, &d.use_actions, &d.tool_cells, d.charges_per_use, suit))?;
            }
        }
        for def in data.mutations().filter(|m| m.no_radiation) {
            h.record(&def.id)?;
        }
        h.record(&data.bionic("bio_geiger"))?;
        Ok(h.finish())
    }
    pub(super) fn visit(&mut self, id: &str, map: &Map<'_>) {
        if let Some(hash) = map.radiation.fingerprint() {
            self.origins.insert(id.into(), hash);
        }
    }
    pub(super) fn untouched(&self, id: &str) -> bool {
        !self.origins.contains_key(id) && !self.deposits.contains_key(id)
    }

    pub(super) fn deposit(&mut self, id: &str, cell: u32, amount: u32) {
        if amount == 0 {
            return;
        }
        let site = if let Some(site) = self.deposits.get_mut(id) {
            site
        } else {
            self.deposits.entry(id.into()).or_default()
        };
        let at = site.entry(cell).or_default();
        *at = at.saturating_add(amount).min(MAX);
    }
    fn background(&self, zone: &str, map: &Map<'_>, p: Point) -> Option<u32> {
        let local = map.initial_radiation(p)?;
        let extra = self
            .deposits
            .get(zone)
            .and_then(|s| s.get(&index(map, p)))
            .copied()
            .unwrap_or_default();
        Some(local.saturating_add(extra).min(MAX))
    }
    fn check(&self, w: &World, baseline: &Self, body: u16) -> Result<()> {
        ensure!(
            self.rules == baseline.rules && self.initial == baseline.initial,
            "radiation rules or initial dose changed"
        );
        let original = w
            .visited_zones()
            .filter_map(|id| Some((id.to_owned(), w.zone_map(id)?.radiation.fingerprint()?)))
            .collect::<BTreeMap<_, _>>();
        ensure!(original == self.origins, "initial map radiation changed");
        let seconds = w.elapsed_moves / SECOND;
        // With the yield rules a fast creature can irradiate within the
        // first second, so only the start itself is fixed.
        let started = w.in_wave(crate::world::gates::ITEMS_BUTCHERY_YIELDS) && w.elapsed_moves > 0;
        if seconds == 0 && !started {
            ensure!(
                body == self.initial && self.exposure == baseline.exposure,
                "unexpected starting exposure"
            );
        }
        if seconds == 0 {
            ensure!(
                self.fallout == baseline.fallout
                    && self.emitted == baseline.emitted
                    && self.deposits.is_empty(),
                "unexpected starting exposure"
            );
        }
        // Each second the body leaves at most 1 on a tile, and every kind
        // there its own share. Only nuclear gas is older than rule wave 1.
        let all = w.in_wave(1);
        let worst = w
            .map
            .catalog()
            .climate
            .fields
            .iter()
            .filter(|(&kind, _)| kind == FieldKind::NuclearGas || all && !kind.classic())
            .filter_map(|(_, rules)| rules.radiation.iter().max())
            .fold(1u64, |sum, &n| sum.saturating_add(u64::from(n)));
        let bound = seconds.saturating_mul(worst).min(u64::from(MAX));
        for (id, cells) in &self.deposits {
            let map = w.zone_map(id).context("unknown fallout zone")?;
            let size = u32::from(map.width()) * u32::from(map.height());
            ensure!(
                !cells.is_empty()
                    && cells
                        .iter()
                        .all(|(&i, &n)| i < size && n > 0 && u64::from(n) <= bound),
                "invalid fallout square"
            );
        }
        if let Some(reading) = &self.last {
            reading.check(w, self)?;
        }
        Ok(())
    }
}

impl World<'_> {
    /// Native import and profession equipment are chosen before weather
    /// starts. Permit sealed suits there only for new radiation campaigns.
    pub fn prepare_radiation_gear(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.environment.is_none(),
            "prepare protective suits before weather"
        );
        self.radiation_gear = true;
        Ok(())
    }

    /// Opt in at the beginning of a campaign, before any time has passed.
    pub fn enable_radiation(&mut self, initial: u16) -> Result<()> {
        let e = self
            .environment
            .as_ref()
            .context("radiation requires weather")?;
        ensure!(
            self.hp > 0 && self.elapsed_moves == 0 && e.radiation.is_none(),
            "radiation requires a fresh world"
        );
        let mut r = Radiation {
            rules: Radiation::rules(self.map.catalog())?,
            initial,
            exposure: Random(e.seed ^ 0x7261_645f_646f_7365),
            fallout: Random(e.seed ^ 0x6661_6c6c_6f75_7421),
            emitted: Random(e.seed ^ 0x7261_645f_6d75_7421),
            origins: BTreeMap::new(),
            deposits: BTreeMap::new(),
            last: None,
        };
        for id in self.visited_zones() {
            r.visit(id, self.zone_map(id).context("unknown initial zone")?);
        }
        let e = self.environment.as_mut().expect("checked");
        e.exposure.radiation = initial;
        e.radiation = Some(r);
        self.radiation_gear = true;
        Ok(())
    }
    pub(in crate::world) fn reduce_radiation(&mut self, amount: u16) {
        if let Some(e) = self.environment.as_mut().filter(|e| e.radiation.is_some()) {
            e.exposure.radiation = e.exposure.radiation.saturating_sub(amount);
        }
    }

    /// Lay radiation on a square, as BN `map::adjust_radiation`.
    pub(in crate::world) fn contaminate(&mut self, p: Point, amount: u32) {
        let Some(cell) = self.map.at(p).map(|_| index(&self.map, p)) else {
            return;
        };
        let id = self.zones.active.as_deref().unwrap_or("valley");
        let radiation = self.environment.as_mut().and_then(|e| e.radiation.as_mut());
        if let Some(radiation) = radiation {
            radiation.deposit(id, cell, amount);
        }
    }

    /// A dose that reached the survivor, past what they wear.
    pub(in crate::world) fn expose_to_radiation(&mut self, dose: u16) {
        if let Some(e) = self.environment.as_mut().filter(|e| e.radiation.is_some()) {
            e.exposure.radiation = e.exposure.radiation.saturating_add(dose);
        }
    }

    pub fn radiation_enabled(&self) -> bool {
        self.environment
            .as_ref()
            .is_some_and(|e| e.radiation.is_some())
    }
    /// The background reading in mSv/h. Gas on the square is tracked separately.
    pub fn radiation_at(&self, p: Point) -> Option<u32> {
        self.environment
            .as_ref()?
            .radiation
            .as_ref()?
            .background(self.active_zone(), &self.map, p)
    }
    pub fn radiation_protection(&self) -> RadiationProtection {
        if self.mutations().any(|m| m.no_radiation) {
            return RadiationProtection::Immune;
        }
        self.suit_protection()
    }

    /// What the equipment alone keeps out.
    fn suit_protection(&self) -> RadiationProtection {
        use RadiationProtection::*;
        let mut protection = None;
        for id in self.worn_armor_ids() {
            let Some(it) = self.instance(id) else {
                continue;
            };
            let Some(def) = self.item_definition(it.kind) else {
                continue;
            };
            let exo = def.flags.contains("POWERARMOR_EXO");
            let powered = exo
                || [
                    "POWERARMOR_EXTERNAL",
                    "POWERARMOR_PLATING",
                    "POWERARMOR_MOD",
                ]
                .iter()
                .any(|&s| def.flags.contains(s));
            if def.flags.contains("RAD_PROOF")
                || powered
                    && self
                        .armor_stats(it.kind)
                        .is_some_and(|a| a.covers(BodyPart::Head))
            {
                return Immune;
            }
            if exo || def.flags.contains("RAD_RESIST") {
                protection = Resistant;
            }
        }
        protection
    }

    /// BN's Character::irradiate for one hit of an IRRADIATED creature.
    /// `hundredths` is the damage before armour times 100, and `through` is
    /// whether the hit did damage, which passes the equipment.
    pub(in crate::world) fn expose_to_strike(&mut self, hundredths: u64, through: bool) {
        use RadiationProtection::*;
        if !self.radiation_enabled() || self.mutations().any(|m| m.no_radiation) {
            return;
        }
        let divisor = match (through, self.suit_protection()) {
            (false, Immune) => return,
            (false, Resistant) => 400,
            _ => 100,
        };
        let e = self.environment.as_mut().expect("radiation");
        let r = e.radiation.as_mut().expect("radiation");
        let mut most = hundredths / divisor;
        let rest = hundredths % divisor;
        if rest != 0 {
            most += u64::from(r.exposure.below(divisor) < rest);
        }
        let most = most.min(u64::from(u16::MAX));
        if most == 0 {
            return;
        }
        let dose = r.exposure.below(most + 1) as u16;
        e.exposure.radiation = e.exposure.radiation.saturating_add(dose);
    }

    /// BN inventory::leak_level sums leaking items in the pack, excluding
    /// worn and wielded pieces. Intact LEAK_DAM equipment contributes zero.
    pub fn item_radiation(&self) -> u32 {
        if !self.inventory().any(|(kind, _)| {
            self.item_definition(kind)
                .is_some_and(|d| d.flags.contains("RADIOACTIVE"))
        }) {
            return 0;
        }
        self.items
            .batches()
            .filter(|(_, batch)| batch.position.is_none())
            .filter_map(|(id, batch)| {
                let def = self.item_definition(batch.kind)?;
                if !def.flags.contains("RADIOACTIVE") {
                    return None;
                }
                let always = def.flags.contains("LEAK_ALWAYS");
                let damaged = def.flags.contains("LEAK_DAM");
                let mut level = 0u32;
                for n in id..=id + u64::from(batch.units() - 1) {
                    if self.instance(n)?.equipped {
                        continue;
                    }
                    let leak = if always {
                        let count = self.pack_charges(n).unwrap_or(1);
                        u32::try_from(def.volume_for(count) / 250).unwrap_or(u32::MAX)
                    } else if damaged {
                        self.weapon_condition(n)
                            .map(|w| u32::from(w.level))
                            .or_else(|| {
                                Some(u32::from(
                                    self.armor_profile(batch.kind)?
                                        .damage_level(self.armor_damage(n)?),
                                ))
                            })
                            .unwrap_or_default()
                    } else {
                        0
                    };
                    level = level.saturating_add(leak);
                }
                Some(level)
            })
            .fold(0, u32::saturating_add)
    }

    pub(in crate::world) fn emitter(&self) -> u32 {
        if self.has_mutation("RADIOACTIVE3") {
            3
        } else if self.has_mutation("RADIOACTIVE2") {
            2
        } else {
            u32::from(self.has_mutation("RADIOACTIVE1"))
        }
    }

    pub(super) fn radiation_tick_needed(&self) -> bool {
        self.radiation_enabled()
            && (self.radiation_at(self.player).is_some_and(|n| n != 0)
                || self.emitter() != 0
                || self.item_radiation() != 0
                || self.environment.as_ref().is_some_and(|e| {
                    e.here
                        .cells
                        .values()
                        .any(|row| row.contains_key(&FieldKind::NuclearGas))
                }))
    }
    pub(super) fn check_radiation(&self, saved: &super::Environment) -> Result<()> {
        let fresh = &self.environment.as_ref().expect("enabled").radiation;
        ensure!(
            saved.radiation.is_some() == fresh.is_some(),
            "incompatible radiation settings"
        );
        if let Some(r) = &saved.radiation {
            r.check(
                self,
                fresh.as_ref().expect("checked"),
                saved.exposure.radiation,
            )?;
        }
        Ok(())
    }

    pub(super) fn irradiate(&mut self) {
        let Some(local) = self.radiation_at(self.player) else {
            return;
        };
        let leak = self.item_radiation();
        let protection = self.radiation_protection();
        let emitted = self.emitter();
        let sleeping = self.needs.as_ref().is_some_and(|n| n.sleeping);
        let new_rad = self.in_wave(crate::gates::SM_RADIATION);
        let iodine = new_rad
            && self.whole_body_modifier_active_at(
                "iodine",
                self.elapsed_moves / crate::MOVES_PER_TURN as u64,
            );
        let id = self.zones.active.as_deref().unwrap_or("valley");
        let e = self.environment.as_mut().expect("enabled");
        let r = e.radiation.as_mut().expect("enabled");
        let mut hundredths = u64::from(local) + 10 * u64::from(leak);
        if emitted > 0 {
            let chance = if sleeping { 10800 } else { 1800 };
            let proc = r.emitted.below(chance) < u64::from(emitted);
            let contained = protection == RadiationProtection::Immune
                || (protection == RadiationProtection::Resistant && r.emitted.below(4) != 0);
            if contained {
                hundredths += u64::from(emitted);
            } else if proc {
                let mut shift = |axis: u16| axis.checked_add_signed(r.emitted.below(7) as i16 - 3);
                let p = shift(self.player.x)
                    .zip(shift(self.player.y))
                    .map(|(x, y)| Point { x, y });
                if let Some(p) =
                    p.filter(|&p| r.background(id, &self.map, p).is_some_and(|n| n < emitted))
                {
                    r.deposit(id, index(&self.map, p), 1);
                } else {
                    hundredths += 100 * u64::from(emitted);
                }
            }
        }
        // Character::irradiate uses stochastic rounding, then a uniform
        // inclusive dose. Integer arithmetic keeps partial turns reproducible.
        let mut badge_max = 0;
        let mut badge_rng = None;
        if hundredths > 0 && protection != RadiationProtection::Immune {
            if iodine {
                hundredths = hundredths * (3 + u64::from(emitted)) / 10;
            }
            let scale = if protection == RadiationProtection::Resistant {
                400
            } else {
                100
            };
            let max = hundredths / scale + u64::from(r.exposure.below(scale) < hundredths % scale);
            let dose = r.exposure.below(max + 1);
            e.exposure.radiation = e
                .exposure
                .radiation
                .saturating_add(u16::try_from(dose).unwrap_or(u16::MAX));
            if new_rad && max > 0 {
                badge_max = max;
                badge_rng = Some(crate::random::Random(
                    r.exposure.0 ^ self.elapsed_moves ^ 0x7261_645f_6261_6467,
                ));
            }
        }
        let limits = &self.map.catalog().climate.fields[&FieldKind::NuclearGas].radiation;
        for (&i, cell) in &e.here.cells {
            if let Some(gas) = cell.get(&FieldKind::NuclearGas) {
                let max = limits[usize::from(gas.intensity - 1)];
                let amount = r.fallout.below(1 + u64::from(max)) as u32;
                r.deposit(id, i, amount);
            }
        }
        if let Some(mut rng) = badge_rng {
            self.record_rad_badges(badge_max, &mut rng);
        }
    }
}
