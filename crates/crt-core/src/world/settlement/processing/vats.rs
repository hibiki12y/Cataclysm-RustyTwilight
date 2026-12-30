//! Fermenting vats and kegs (`items-fermenters-vats`, `I06:food.vats`) from BN
//! `src/iexamine.cpp`: `fvat_empty`, `fvat_full`, `keg`.
//!
//! The liquid of a vessel is kept here, not as items on its sealed square.
//! Liquid that lies on the square (a BN save) is taken in at the first job.
//! When the vessel is gone, the liquid spills on its square.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::work::{Answer, Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Worker};
use crate::world::items::Marks;
use crate::world::{features::subsystem::Subsystem, gates, World};
use crate::{Direction, Item, MealRefusal, MealWarning, Outcome, Point, PouredOut, MOVES_PER_TURN};

const SECOND: u64 = MOVES_PER_TURN as u64;
const MINUTE: u32 = 60;
const HOUR: u32 = 3600;
const DAY: u32 = 24 * HOUR;
/// BN `vat_volume`.
const VAT_ML: u64 = 50_000;
const VAT_EMPTY: &str = "f_fvat_empty";
const VAT_FULL: &str = "f_fvat_full";

/// BN `brewable`: liquid, seconds and results. A test compares it with
/// `data/json`.
#[rustfmt::skip]
const BREWS: &[(&str, u32, &[&str])] = &[
    ("brew_burdock_wine", DAY + 12 * HOUR + 40 * MINUTE, &["burdock_wine", "yeast"]),
    ("brew_dandelion_wine", DAY + 12 * HOUR + 40 * MINUTE, &["dandelion_wine", "yeast"]),
    ("brew_fruit_wine", 12 * HOUR, &["fruit_wine", "yeast"]),
    ("brew_gin", DAY, &["gin_mash"]),
    ("brew_hb_beer", 9 * HOUR, &["hb_beer", "yeast"]),
    ("brew_mead", 5 * DAY, &["mead", "yeast"]),
    ("brew_milk_curdled", 4 * HOUR, &["milk_curdled"]),
    ("brew_moonshine", 6 * HOUR, &["wash_moonshine", "yeast"]),
    ("brew_mycus_wine", 15 * HOUR, &["wine_mycus", "yeast"]),
    ("brew_pine_wine", DAY + 16 * HOUR + 50 * MINUTE, &["pine_wine", "yeast"]),
    ("brew_rum", 12 * HOUR, &["wash_rum", "yeast"]),
    ("brew_sake", 12 * HOUR, &["sake", "yeast"]),
    ("brew_vinegar", 7 * HOUR, &["vinegar"]),
    ("brew_vodka", 6 * HOUR, &["wash_vodka", "yeast"]),
    ("brew_whiskey", 12 * HOUR, &["wash_whiskey", "yeast"]),
];

/// BN `keg_capacity` of the furniture with `examine_action: keg`, without the
/// plumbed tanks. A test compares it with `data/json`.
#[rustfmt::skip]
const KEGS: &[(&str, u64)] = &[
    ("f_atomic_butter_churn", 11_250),
    ("f_bathtub", 200_000),
    ("f_butter_churn", 11_250),
    ("f_clay_storage", 150_000),
    ("f_standing_tank", 300_000),
    ("f_water_dispenser", 18_750),
    ("f_water_heater", 60_000),
    ("f_wood_keg", 125_000),
];

fn brew(id: &str) -> Option<(u32, &'static [&'static str])> {
    BREWS.iter().find(|b| b.0 == id).map(|b| (b.1, b.2))
}

/// What one vat or keg holds.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Hold {
    zone: String,
    at: Point,
    liquid: String,
    charges: u32,
    /// The clock at which the liquid was made. For a sealed brew this is the
    /// start of the fermentation.
    born_at: i64,
    #[serde(default, skip_serializing_if = "clean")]
    poison: u8,
    #[serde(default, skip_serializing_if = "Marks::is_none")]
    marks: Marks,
}

fn clean(poison: &u8) -> bool {
    *poison == 0
}

impl Hold {
    fn key(&self) -> (&str, u16, u16) {
        (&self.zone, self.at.y, self.at.x)
    }

    fn mix(&mut self, born_at: i64, poison: u8, marks: Marks) {
        // BN `keg`: the worst rot wins.
        self.born_at = self.born_at.min(born_at);
        self.poison = self.poison.max(poison);
        self.marks.dirty |= marks.dirty;
        self.marks.hidden_poison |= marks.hidden_poison;
        self.marks.hidden_hallu |= marks.hidden_hallu;
        self.marks.radioactive |= marks.radioactive;
    }
}

/// Filled vats and kegs, sorted by `(zone, y, x)`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Vats {
    holds: Vec<Hold>,
}

impl Subsystem for Vats {
    fn wave() -> u16 {
        gates::ITEMS_FERMENTERS_VATS
    }

    fn pass(world: &mut World<'_>, _start: u64) {
        world.spill_lost_vessels();
    }

    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(!self.holds.is_empty(), "empty vat state");
        for hold in &self.holds {
            ensure!(
                !hold.zone.is_empty()
                    && hold.charges > 0
                    && hold.born_at <= i64::try_from(world.elapsed_moves)?
                    && (hold.zone != world.active_zone() || world.map.at(hold.at).is_some())
                    && world.liquid_kind(&hold.liquid).is_some(),
                "invalid vat content"
            );
        }
        ensure!(
            self.holds.windows(2).all(|w| w[0].key() < w[1].key()),
            "unsorted or duplicate vats"
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Vessel {
    Vat { sealed: bool },
    Keg { capacity_ml: u64 },
}

fn vessel(world: &World<'_>, at: Point) -> Option<Vessel> {
    let furn = world.map().at(at)?.furniture?;
    match furn.id.as_str() {
        VAT_EMPTY => Some(Vessel::Vat { sealed: false }),
        VAT_FULL => Some(Vessel::Vat { sealed: true }),
        id if furn.site.tank_ml.is_none() => KEGS
            .iter()
            .find(|k| k.0 == id)
            .map(|k| Vessel::Keg { capacity_ml: k.1 }),
        _ => None,
    }
}

/// What BN reads out about a vat or a keg.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VesselView {
    /// The liquid and its charges.
    pub content: Option<(Item, u32)>,
    pub percent: u32,
    /// A vat, not a keg.
    pub vat: bool,
    /// The lid is closed on a brew that is not finished.
    pub brewing: bool,
}

impl World<'_> {
    /// The vessel at `at` and its content, without any change.
    pub fn vessel_view(&self, at: Point) -> Option<VesselView> {
        let vessel = vessel(self, at).filter(|_| self.in_wave(gates::ITEMS_FERMENTERS_VATS))?;
        let hold = self.vessel_content(at).0;
        let content = hold
            .as_ref()
            .and_then(|h| Some((self.liquid_kind(&h.liquid)?, h.charges)));
        let room = content.map_or(1, |(kind, _)| self.vessel_room(vessel, kind).max(1));
        Some(VesselView {
            content,
            percent: content.map_or(0, |(_, n)| {
                u32::try_from(u64::from(n) * 100 / u64::from(room)).unwrap_or(100)
            }),
            vat: matches!(vessel, Vessel::Vat { .. }),
            brewing: vessel == Vessel::Vat { sealed: true }
                && hold.is_some_and(|h| brew(&h.liquid).is_some()),
        })
    }

    fn liquid_kind(&self, id: &str) -> Option<Item> {
        let kind = self.map.catalog().item_kind(id)?;
        self.item_definition(kind)
            .filter(|d| d.liquid && d.count_by_charges && d.volume_ml > 0)
            .map(|_| kind)
    }

    /// The most charges of `kind`: BN fills until the volume reaches the size.
    fn vessel_room(&self, vessel: Vessel, kind: Item) -> u32 {
        let ml = match vessel {
            Vessel::Vat { .. } => VAT_ML,
            Vessel::Keg { capacity_ml } => capacity_ml,
        };
        self.item_definition(kind).map_or(0, |d| {
            let n = (ml * u64::from(d.stack_size.max(1))).div_ceil(d.volume_ml.max(1) as u64);
            u32::try_from(n).unwrap_or(u32::MAX)
        })
    }

    /// The clock at which the liquid of the item `id` was made, as far as
    /// its freshness tells.
    fn made_at(&self, id: u64) -> i64 {
        let age = self.food(id).map_or(0, |f| f.age_seconds);
        i64::try_from(i128::from(self.elapsed_moves) - i128::from(age) * i128::from(SECOND))
            .unwrap_or(0)
    }

    fn stored(&self, at: Point) -> Option<&Hold> {
        let zone = self.active_zone();
        self.features
            .vats
            .as_deref()?
            .holds
            .iter()
            .find(|h| h.zone == zone && h.at == at)
    }

    /// The liquid of the vessel at `at`, and the items on the square that are
    /// part of it but not yet taken in.
    fn vessel_content(&self, at: Point) -> (Option<Hold>, Vec<u64>) {
        let mut hold = self.stored(at).cloned();
        let mut loose = Vec::new();
        for item in self.instances().filter(|i| i.position == Some(at)) {
            let (kind, charges) = match self.contents(item.id) {
                Some(stack) => (stack.kind, stack.charges),
                None => (item.kind, self.pack_charges(item.id).unwrap_or(0)),
            };
            let id = self.item_id(kind);
            if charges == 0
                || self.liquid_kind(id).is_none()
                || hold.as_ref().is_some_and(|h| h.liquid != id)
            {
                continue;
            }
            let born_at = self.made_at(item.id);
            let (poison, marks) = self.taint_of(item.id);
            let poison = u8::try_from(poison.max(0)).unwrap_or(u8::MAX);
            let entry = hold.get_or_insert_with(|| Hold {
                zone: self.active_zone().to_owned(),
                at,
                liquid: id.to_owned(),
                charges: 0,
                born_at,
                poison: 0,
                marks: Marks::default(),
            });
            entry.charges = entry.charges.saturating_add(charges.into());
            entry.mix(born_at, poison, marks);
            loose.push(item.id);
        }
        (hold, loose)
    }

    /// Replace the record of `at`. `None` or no charges removes it.
    fn put_hold(&mut self, at: Point, hold: Option<Hold>) {
        let zone = self.active_zone().to_owned();
        let mut state = self.features.vats.take().unwrap_or_default();
        state.holds.retain(|h| h.zone != zone || h.at != at);
        state.holds.extend(hold.filter(|h| h.charges > 0));
        state.holds.sort_by(|a, b| a.key().cmp(&b.key()));
        self.features.vats = (!state.holds.is_empty()).then_some(state);
    }

    fn take_in(&mut self, at: Point) -> Option<Hold> {
        let (hold, loose) = self.vessel_content(at);
        if !loose.is_empty() {
            for id in loose {
                self.dismiss_item(id);
            }
            self.put_hold(at, hold.clone());
        }
        hold
    }

    fn spill_lost_vessels(&mut self) {
        let zone = self.active_zone();
        let Some(state) = self.features.vats.as_deref() else {
            return;
        };
        let lost: Vec<Hold> = state
            .holds
            .iter()
            .filter(|h| h.zone == zone && vessel(self, h.at).is_none())
            .cloned()
            .collect();
        for hold in lost {
            self.put_hold(hold.at, None);
            let Some(kind) = self.liquid_kind(&hold.liquid) else {
                continue;
            };
            let mut left = hold.charges;
            while left > 0 {
                let part = u16::try_from(left).unwrap_or(u16::MAX);
                left -= u32::from(part);
                // As in BN, liquid without room is lost.
                let _ = self.drop_loose_liquid(hold.at, kind, part, Some(hold.born_at.into()));
            }
        }
    }

    /// The liquid of the keg at `at` without taking it out: its id.
    pub(in crate::world) fn keg_liquid(&self, at: Point) -> Option<String> {
        matches!(vessel(self, at), Some(Vessel::Keg { .. }))
            .then(|| self.vessel_content(at).0.map(|h| h.liquid))
            .flatten()
    }

    /// Take all out of the keg at `at`, as BN does when it plumbs it: the
    /// liquid and its charges.
    pub(in crate::world) fn drain_keg(&mut self, at: Point) -> Option<(String, u32)> {
        let hold = self.take_in(at)?;
        self.put_hold(at, None);
        Some((hold.liquid, hold.charges))
    }

    pub(in crate::world) fn set_vessel_furniture(&mut self, at: Point, id: &str) {
        if let Some(mut cell) = self.map.at(at) {
            cell.furniture = self.map.catalog().furniture(id);
            self.edit_site(at, cell);
        }
    }

    /// Carried vessels with liquid that can be poured out.
    fn carried_liquids(&self) -> Vec<(u64, Item, u16)> {
        self.instances()
            .filter(|i| i.position.is_none() && self.conjured_seconds(i.id).is_none())
            .filter_map(|i| self.contents(i.id).map(|s| (i.id, s.kind, s.charges)))
            .collect()
    }

    /// The liquids that the survivor can put into the vessel at `at`, with the
    /// number of charges that would go in.
    fn pourable(&self, at: Point) -> Vec<(String, u32)> {
        let Some(vessel) = vessel(self, at) else {
            return Vec::new();
        };
        if vessel == (Vessel::Vat { sealed: true }) {
            return Vec::new();
        }
        let hold = self.vessel_content(at).0;
        let mut found = std::collections::BTreeMap::<&str, u32>::new();
        for (_, kind, charges) in self.carried_liquids() {
            let id = self.item_id(kind);
            if self.liquid_kind(id).is_some()
                && hold.as_ref().map_or(true, |h| h.liquid == id)
                && (matches!(vessel, Vessel::Keg { .. }) || brew(id).is_some())
            {
                *found.entry(id).or_default() += u32::from(charges);
            }
        }
        found
            .into_iter()
            .filter_map(|(id, have)| {
                let kind = self.liquid_kind(id)?;
                let used = hold.as_ref().map_or(0, |h| h.charges);
                let n = self
                    .vessel_room(vessel, kind)
                    .saturating_sub(used)
                    .min(have);
                (n > 0).then(|| (id.to_owned(), n))
            })
            .collect()
    }

    /// BN pours all carried charges of one liquid, up to the size. A full vat
    /// closes and starts to ferment. Returns the charges that went in.
    fn pour_into_vessel(&mut self, at: Point, id: &str) -> Result<u32> {
        let (_, amount) = self
            .pourable(at)
            .into_iter()
            .find(|p| p.0 == id)
            .context("nothing to pour")?;
        let kind = self.liquid_kind(id).context("no liquid")?;
        let sources = self.carried_liquids();
        let sources = sources.iter().filter(|c| c.1 == kind).map(|c| c.0);
        self.pour_from(at, id, sources.collect(), amount)
    }

    /// Pour up to `amount` charges of the liquid `id` out of these vessels.
    fn pour_from(&mut self, at: Point, id: &str, from: Vec<u64>, amount: u32) -> Result<u32> {
        let vessel = vessel(self, at).context("no vessel")?;
        let kind = self.liquid_kind(id).context("no liquid")?;
        let mut hold = self.take_in(at);
        let mut left = amount;
        for from in from {
            let stack = self.contents(from).context("no vessel")?;
            let n = u16::try_from(left.min(stack.charges.into()))?;
            if n == 0 {
                break;
            }
            let born_at = self.made_at(from);
            self.remove_liquid_portions(from, n);
            let entry = hold.get_or_insert_with(|| Hold {
                zone: self.active_zone().to_owned(),
                at,
                liquid: id.to_owned(),
                charges: 0,
                born_at,
                poison: 0,
                marks: Marks::default(),
            });
            entry.charges += u32::from(n);
            entry.mix(born_at, stack.poison, stack.marks);
            left -= u32::from(n);
        }
        let full = hold
            .as_ref()
            .is_some_and(|h| h.charges >= self.vessel_room(vessel, kind));
        self.put_hold(at, hold);
        if full && matches!(vessel, Vessel::Vat { .. }) {
            self.start_fermenting(at)?;
        }
        Ok(amount - left)
    }

    /// The kegs in reach, which BN offers for the drink in the hands.
    pub fn pour_out_kegs(&self) -> Vec<Point> {
        let here = self.player();
        Direction::ALL
            .into_iter()
            .filter_map(|dir| here.neighbor(dir))
            .chain([here])
            .filter(|&at| {
                self.in_wave(gates::ITEMS_FERMENTERS_VATS)
                    && matches!(vessel(self, at), Some(Vessel::Keg { .. }))
                    && !self.vehicle_wall(here, at)
            })
            .collect()
    }

    /// Pour the drink in the hands into the keg at `at`. BN `pour_into_keg`
    /// takes no second liquid.
    pub fn pour_out_into_keg(&mut self, at: Point) -> Result<PouredOut> {
        let (from, stack) = self.held_open_drink().context("no open drink in hand")?;
        ensure!(self.pour_out_kegs().contains(&at), "no keg in reach");
        let vessel = vessel(self, at).context("no keg")?;
        let id = self.item_id(stack.kind).to_owned();
        let kind = self.liquid_kind(&id).context("no liquid")?;
        let hold = self.vessel_content(at).0;
        ensure!(
            hold.as_ref().map_or(true, |h| h.liquid == id),
            "the keg holds another liquid"
        );
        let used = hold.map_or(0, |h| h.charges);
        let room = self.vessel_room(vessel, kind).saturating_sub(used);
        ensure!(room > 0, "the keg is full");
        let mut next = self.clone();
        let poured = next.pour_from(at, &id, vec![from], room.min(stack.charges.into()))?;
        self.finish_pour_out(next, stack, u16::try_from(poured)?)
    }

    fn start_fermenting(&mut self, at: Point) -> Result<()> {
        ensure!(
            vessel(self, at) == Some(Vessel::Vat { sealed: false }),
            "not an open vat"
        );
        let mut hold = self.take_in(at).context("the vat is empty")?;
        ensure!(brew(&hold.liquid).is_some(), "not a brew");
        hold.born_at = i64::try_from(self.elapsed_moves)?;
        self.put_hold(at, Some(hold));
        self.set_vessel_furniture(at, VAT_FULL);
        Ok(())
    }

    /// Seconds until the brew at `at` is ready, `None` without a sealed brew.
    fn brewing_left(&self, at: Point) -> Option<u64> {
        if vessel(self, at) != Some(Vessel::Vat { sealed: true }) {
            return None;
        }
        let hold = self.vessel_content(at).0?;
        let (seconds, _) = brew(&hold.liquid)?;
        let age = i64::try_from(self.elapsed_moves)
            .ok()?
            .saturating_sub(hold.born_at)
            .max(0) as u64;
        Some(u64::from(seconds).saturating_sub(age / SECOND))
    }

    /// BN `fvat_full`, "Finish brewing?". The liquid result stays in the vat,
    /// the yeast comes out at the feet of the survivor.
    fn finish_brewing(&mut self, at: Point) -> Result<Vec<String>> {
        ensure!(self.brewing_left(at) == Some(0), "the brew is not ready");
        let hold = self.take_in(at).context("the vat is empty")?;
        let (seconds, results) = brew(&hold.liquid).context("not a brew")?;
        let mut made = Vec::new();
        let mut booze = None;
        for &result in results {
            let Some(kind) = self.map.catalog().item_kind(result) else {
                continue;
            };
            let def = self.item_definition(kind).context("unknown result")?;
            let (liquid, pack) = (def.liquid, def.default_charges.max(1));
            if liquid {
                booze = Some(Hold {
                    liquid: result.to_owned(),
                    ..hold.clone()
                });
            } else {
                // BN gives each result the charges of the brew.
                let amount = u16::try_from(hold.charges).unwrap_or(u16::MAX);
                let packs = amount.div_ceil(pack);
                let first = self.insert_items(kind, packs, Some(self.player))?;
                for _ in amount..packs.saturating_mul(pack) {
                    self.spend_portion(first + u64::from(packs - 1));
                }
            }
            made.push(result.to_owned());
        }
        if booze.is_none() {
            self.set_vessel_furniture(at, VAT_EMPTY);
        }
        self.put_hold(at, booze);
        self.practice("cooking", (seconds / 60 / 10).min(100), 10);
        Ok(made)
    }

    /// The charges that the vessel `to` can take from `at`. BN's
    /// `handle_liquid` lists what is carried and what stands at the feet.
    fn drawable(&self, at: Point, to: u64) -> u16 {
        let Some(vessel) = vessel(self, at) else {
            return 0;
        };
        let Some(hold) = self.vessel_content(at).0 else {
            return 0;
        };
        // A sealed brew stays closed until it is ready.
        if vessel == (Vessel::Vat { sealed: true }) && brew(&hold.liquid).is_some() {
            return 0;
        }
        let Some(kind) = self.liquid_kind(&hold.liquid) else {
            return 0;
        };
        let near = |at: Option<Point>| {
            at.is_none() || at == Some(self.player) && self.in_wave(gates::ITEMS_FILL_BUCKETS)
        };
        if !self
            .instance(to)
            .is_some_and(|i| near(i.position) && self.conjured_seconds(to).is_none())
        {
            return 0;
        }
        self.remaining_charges(to, kind)
            .min(u16::try_from(hold.charges).unwrap_or(u16::MAX))
    }

    /// BN `handle_liquid` into a vessel.
    fn draw_from_vessel(&mut self, at: Point, to: u64) -> Result<u16> {
        let n = self.drawable(at, to);
        ensure!(n > 0, "nothing to take");
        let mut hold = self.take_in(at).context("the vessel is empty")?;
        let kind = self.liquid_kind(&hold.liquid).context("no liquid")?;
        let before = self.load();
        let age = i128::from(self.elapsed_moves) - i128::from(hold.born_at);
        self.add_aged_liquid(to, kind, n, age)?;
        if let Some(stack) = &mut self.items.isolate(to).contents {
            stack.poison = stack.poison.max(hold.poison);
            stack.marks.dirty |= hold.marks.dirty;
            stack.marks.hidden_poison |= hold.marks.hidden_poison;
            stack.marks.hidden_hallu |= hold.marks.hidden_hallu;
            stack.marks.radioactive |= hold.marks.radioactive;
        }
        self.validate_liquid_load(before)?;
        hold.charges -= u32::from(n);
        let empty = hold.charges == 0;
        self.put_hold(at, Some(hold));
        if empty && matches!(vessel(self, at), Some(Vessel::Vat { sealed: true })) {
            self.set_vessel_furniture(at, VAT_EMPTY);
        }
        Ok(n)
    }

    /// A keg, or a vat whose brew is done, which BN lets one drink from
    /// (`handle_liquid`, "Consume").
    fn tappable(&self, at: Point) -> bool {
        match vessel(self, at) {
            Some(Vessel::Keg { .. }) => true,
            Some(Vessel::Vat { sealed: true }) => self
                .vessel_content(at)
                .0
                .is_some_and(|h| brew(&h.liquid).is_none()),
            _ => false,
        }
    }

    /// One charge of the keg as an item in hand, ready to be drunk.
    fn pour_glass(&mut self, at: Point) -> Result<(u64, Hold)> {
        ensure!(self.tappable(at), "nothing to drink from");
        let hold = self.take_in(at).context("the keg is empty")?;
        let kind = self.liquid_kind(&hold.liquid).context("no liquid")?;
        let serving = self.insert_items(kind, 1, None)?;
        self.date_items(&[serving], hold.born_at.into());
        for _ in 1..self.pack_charges(serving).unwrap_or(1) {
            self.spend_portion(serving);
        }
        self.set_taint(serving, hold.poison.into(), hold.marks)?;
        Ok((serving, hold))
    }

    /// What BN `Character::eat` says before the drink from the keg at `at`:
    /// the warnings that it asks about, or why it refuses.
    fn drink_doubts(&self, at: Point) -> Result<Vec<MealWarning>, Words> {
        self.serving_doubts(|world| {
            let (serving, hold) = world.pour_glass(at)?;
            Ok((serving, hold.marks.dirty))
        })
    }

    /// The same for any one serving that `pour` puts in hand. It also says
    /// whether the liquid is dirty.
    pub(in crate::world) fn serving_doubts(
        &self,
        pour: impl FnOnce(&mut Self) -> Result<(u64, bool)>,
    ) -> Result<Vec<MealWarning>, Words> {
        let cannot = || Words::new("이 액체는 마실 수 없습니다.", "You can't drink this.");
        let mut next = self.clone();
        let (serving, dirty) = pour(&mut next).map_err(|_| cannot())?;
        let preview = next.meal_preview(serving);
        if matches!(next.consume_preview(serving), Outcome::Consumed(_)) {
            return Ok(preview.map_or_else(Vec::new, |p| p.warnings));
        }
        Err(match preview.and_then(|p| p.refusal) {
            _ if dirty => Words::new(
                "땅에 떨어져 흙투성이라 마실 수 없습니다.",
                "It is full of dirt after being on the ground.",
            ),
            Some(MealRefusal::UnderWater) => Words::new(
                "물속에서는 마실 수 없습니다.",
                "You can't drink under water.",
            ),
            Some(MealRefusal::Mycus) => {
                Words::new("우리에게 맞지 않는 음료입니다.", "It is not right for us.")
            }
            Some(_) => Words::new(
                "몸이 받아들이지 않는 음료입니다.",
                "Your body cannot take this drink.",
            ),
            None => cannot(),
        })
    }

    /// BN `keg`, "Have a drink": one charge, with the rules of any drink.
    /// `consent` is the answer to BN's "Drink your %s anyway?".
    fn drink_from_keg(&mut self, at: Point, consent: bool) -> Result<Item> {
        let (serving, mut hold) = self.pour_glass(at)?;
        let kind = self
            .consume_food(serving, consent)
            .map_err(|refused: Outcome| anyhow::anyhow!("cannot drink this: {refused:?}"))?;
        hold.charges -= 1;
        let empty = hold.charges == 0;
        self.put_hold(at, Some(hold));
        if empty && matches!(vessel(self, at), Some(Vessel::Vat { sealed: true })) {
            self.set_vessel_furniture(at, VAT_EMPTY);
        }
        Ok(kind)
    }

    fn liquid_name(&self, id: &str) -> String {
        let data = self.map.catalog();
        data.item_kind(id)
            .and_then(|kind| data.definition_for_item(kind))
            .map_or_else(|| id.to_owned(), |def| def.name.clone())
    }
}

/// The pick of a drink that the player takes in spite of the warnings.
pub(in crate::world) const ANYWAY: &str = "anyway";

/// The row of a drink: `text`, or the drink in spite of the warnings.
pub(in crate::world) fn drink_choice(text: String, doubts: Vec<MealWarning>) -> Choice {
    let (ko, en): (Vec<_>, Vec<_>) = doubts.into_iter().map(doubt_words).unzip();
    if ko.is_empty() {
        return labelled(String::new(), text.clone(), text);
    }
    labelled(
        ANYWAY.to_owned(),
        format!("{text}, 그래도 ({})", ko.join(", ")),
        format!("{text}, anyway ({})", en.join(", ")),
    )
}

fn doubt_words(warning: MealWarning) -> (&'static str, &'static str) {
    match warning {
        MealWarning::Rotten => ("상함", "rotten"),
        MealWarning::HumanFlesh => ("인육", "human flesh"),
        MealWarning::Allergy => ("알레르기", "allergy"),
        MealWarning::NotRotten => ("덜 썩음", "not rotten enough"),
        MealWarning::Full => ("남으면 버림", "excess is wasted"),
        MealWarning::Poisonous => ("독", "poisonous"),
        MealWarning::Unhealthy => ("몸에 나쁨", "unhealthy"),
        MealWarning::Unclean => ("더러움", "unclean"),
        MealWarning::Plantable => ("심을 수 있음", "plantable"),
    }
}

/// The square of the order, if a vessel stands there next to the survivor.
fn reach(world: &World<'_>, worker: Worker, target: &Target) -> Option<(Point, Vessel)> {
    let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
        return None;
    };
    let near = world.player().x.abs_diff(at.x) <= 1 && world.player().y.abs_diff(at.y) <= 1;
    Some((at, vessel(world, at).filter(|_| near)?))
}

fn gone() -> Words {
    Words::new("지금은 할 수 없습니다.", "You can't do that now.")
}

fn labelled(pick: String, ko: String, en: String) -> Choice {
    Choice {
        pick,
        label: Some(Words::new(ko, en)),
        ..Choice::default()
    }
}

fn says(words: Words) -> Result<Finish> {
    Ok(Finish {
        said: vec![words],
        next: None,
    })
}

fn moves(moves: u32) -> Result<Plan, Words> {
    Ok(Plan { moves, note: None })
}

/// Whether the choices of `job` still offer the pick of the order.
fn offered(world: &World<'_>, job: &Job, order: &Order) -> Result<(), Words> {
    (job.choices)(world, order.worker, &order.target)
        .iter()
        .any(|c| c.pick == order.pick)
        .then_some(())
        .ok_or_else(gone)
}

fn square_of(order: &Order) -> Result<Point> {
    match order.target {
        Target::Square(at) => Ok(at),
        _ => anyhow::bail!("a vessel stands on a square"),
    }
}

fn saved(order: &Order, pick: bool) -> Result<()> {
    ensure!(
        pick && matches!(order.target, Target::Square(_)) && order.answer == Answer::None,
        "invalid vat work"
    );
    Ok(())
}

/// Do `act` on a copy, so a refusal changes nothing.
fn attempt<'a, T>(
    world: &mut World<'a>,
    act: impl FnOnce(&mut World<'a>) -> Result<T>,
) -> Option<T> {
    let mut next = world.clone();
    let done = act(&mut next).ok()?;
    *world = next;
    Some(done)
}

pub(in crate::world::settlement) const POUR: Job = Job {
    id: "vat_pour",
    wave: gates::ITEMS_FERMENTERS_VATS,
    name: ("액체 붓기", "Pour in"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let Some((at, _)) = reach(world, worker, target) else {
            return Vec::new();
        };
        world
            .pourable(at)
            .into_iter()
            .map(|(id, n)| {
                let text = format!("{n} {}", world.liquid_name(&id));
                labelled(id, text.clone(), text)
            })
            .collect()
    },
    plan: |world, order| {
        offered(world, &POUR, order)?;
        moves(match order.target {
            Target::Square(at) if matches!(vessel(world, at), Some(Vessel::Keg { .. })) => 1000,
            _ => 2000,
        })
    },
    ready: |world, work| offered(world, &POUR, &work.order),
    check: |world, work| saved(&work.order, world.liquid_kind(&work.order.pick).is_some()),
    finish: |world, work| {
        let at = square_of(&work.order)?;
        let id = work.order.pick.clone();
        let Some(n) = attempt(world, |w| w.pour_into_vessel(at, &id)) else {
            return says(gone());
        };
        let name = world.liquid_name(&id);
        says(if vessel(world, at) == Some(Vessel::Vat { sealed: true }) {
            Words::new(
                format!("{name} {n}개를 붓고 가득 찬 통을 닫았습니다. 발효가 시작됩니다."),
                format!("You pour in {n} {name}. The vat is full, so it starts to ferment."),
            )
        } else {
            Words::new(
                format!("{name} {n}개를 부었습니다."),
                format!("You pour in {n} {name}."),
            )
        })
    },
    ..Job::PLAIN
};

pub(in crate::world::settlement) const FERMENT: Job = Job {
    id: "vat_ferment",
    wave: gates::ITEMS_FERMENTERS_VATS,
    name: ("발효 시작하기", "Start fermenting"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| match reach(world, worker, target) {
        Some((at, Vessel::Vat { sealed: false })) => world
            .vessel_content(at)
            .0
            .filter(|h| brew(&h.liquid).is_some())
            .map(|h| {
                let text = format!("{} {}", h.charges, world.liquid_name(&h.liquid));
                labelled(String::new(), text.clone(), text)
            })
            .into_iter()
            .collect(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        offered(world, &FERMENT, order)?;
        moves(100)
    },
    ready: |world, work| offered(world, &FERMENT, &work.order),
    check: |_, work| saved(&work.order, work.order.pick.is_empty()),
    finish: |world, work| {
        let at = square_of(&work.order)?;
        says(match attempt(world, |w| w.start_fermenting(at)) {
            Some(()) => Words::new(
                "뚜껑을 닫고 발효를 시작합니다.",
                "You close the lid and start the fermenting cycle.",
            ),
            None => gone(),
        })
    },
    ..Job::PLAIN
};

pub(in crate::world::settlement) const CHECK: Job = Job {
    id: "vat_check",
    wave: gates::ITEMS_FERMENTERS_VATS,
    name: ("발효 마치기", "Finish brewing"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| match reach(world, worker, target) {
        Some((at, Vessel::Vat { sealed: true })) => match world.vessel_content(at).0 {
            Some(h) if brew(&h.liquid).is_none() => Vec::new(),
            content => {
                let text = content.map_or_else(String::new, |h| {
                    format!("{} {}", h.charges, world.liquid_name(&h.liquid))
                });
                vec![labelled(String::new(), text.clone(), text)]
            }
        },
        _ => Vec::new(),
    },
    plan: |world, order| {
        offered(world, &CHECK, order)?;
        let at = square_of(order).map_err(|_| gone())?;
        match world.brewing_left(at) {
            Some(left) if left >= u64::from(HOUR) => {
                let hours = left / u64::from(HOUR);
                Err(Words::new(
                    format!("양조 작업이 완료되기까지 약 {hours}시간 남았습니다."),
                    format!("It will finish brewing in about {hours} hours."),
                ))
            }
            Some(left) if left > 0 => Err(Words::new(
                "한 시간 이내로 양조가 완료될 것입니다.",
                "It will finish brewing in less than an hour.",
            )),
            _ => moves(500),
        }
    },
    ready: |world, work| offered(world, &CHECK, &work.order),
    check: |_, work| saved(&work.order, work.order.pick.is_empty()),
    finish: |world, work| {
        let at = square_of(&work.order)?;
        if world.vessel_content(at).0.is_none() {
            // BN `fvat_full` without content.
            world.set_vessel_furniture(at, VAT_EMPTY);
            return says(Words::new("통이 비어 있습니다.", "The vat is empty."));
        }
        let Some(made) = attempt(world, |w| w.finish_brewing(at)) else {
            return says(gone());
        };
        let names = made
            .iter()
            .map(|id| world.liquid_name(id))
            .collect::<Vec<_>>()
            .join(", ");
        says(Words::new(
            format!("이제 {names}을(를) 병입할 수 있습니다."),
            format!("The {names} is now ready for bottling."),
        ))
    },
    ..Job::PLAIN
};

pub(in crate::world::settlement) const DRAW: Job = Job {
    id: "vat_draw",
    wave: gates::ITEMS_FERMENTERS_VATS,
    name: ("용기에 담기", "Fill a container"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let Some((at, _)) = reach(world, worker, target) else {
            return Vec::new();
        };
        let Some(hold) = world.vessel_content(at).0 else {
            return Vec::new();
        };
        let liquid = world.liquid_name(&hold.liquid);
        world
            .instances()
            .filter_map(|i| {
                let n = world.drawable(at, i.id);
                let name = &world.item_definition(i.kind)?.name;
                (n > 0).then(|| {
                    let text = format!("{name}: {n}/{} {liquid}", hold.charges);
                    labelled(i.id.to_string(), text.clone(), text)
                })
            })
            .collect()
    },
    plan: |world, order| {
        offered(world, &DRAW, order)?;
        moves(100)
    },
    ready: |world, work| offered(world, &DRAW, &work.order),
    check: |_, work| saved(&work.order, work.order.pick.parse::<u64>().is_ok()),
    finish: |world, work| {
        let at = square_of(&work.order)?;
        let to: u64 = work.order.pick.parse()?;
        says(match attempt(world, |w| w.draw_from_vessel(at, to)) {
            Some(n) => Words::new(
                format!("{n}개를 담았습니다."),
                format!("You fill the container with {n}."),
            ),
            None => Words::new("담을 수 없습니다.", "You can't carry that."),
        })
    },
    ..Job::PLAIN
};

pub(in crate::world::settlement) const DRINK: Job = Job {
    id: "keg_drink",
    wave: gates::ITEMS_FERMENTERS_VATS,
    name: ("마시기", "Have a drink"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| match reach(world, worker, target) {
        Some((at, _)) if world.tappable(at) => world
            .vessel_content(at)
            .0
            .filter(|h| {
                world
                    .liquid_kind(&h.liquid)
                    .is_some_and(|k| world.map().catalog().food_stats(k).is_some())
            })
            .map(|h| {
                let text = format!("{} {}", h.charges, world.liquid_name(&h.liquid));
                drink_choice(text, world.drink_doubts(at).unwrap_or_default())
            })
            .into_iter()
            .collect(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        offered(world, &DRINK, order)?;
        world.drink_doubts(square_of(order).map_err(|_| gone())?)?;
        moves(500)
    },
    ready: |world, work| offered(world, &DRINK, &work.order),
    check: |_, work| {
        saved(
            &work.order,
            work.order.pick.is_empty() || work.order.pick == ANYWAY,
        )
    },
    finish: |world, work| {
        let at = square_of(&work.order)?;
        let consent = work.order.pick == ANYWAY;
        says(match attempt(world, |w| w.drink_from_keg(at, consent)) {
            Some(kind) => {
                let name = world.liquid_name(world.item_id(kind));
                Words::new(
                    format!("{name}을(를) 마셨습니다."),
                    format!("You drink {name}."),
                )
            }
            None => Words::new("지금은 마실 수 없습니다.", "You can't drink that now."),
        })
    },
    ..Job::PLAIN
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, Cell, Map, Wave};
    use std::path::{Path, PathBuf};

    const AT: Point = Point { x: 2, y: 1 };

    fn data_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
    }

    fn world(furniture: &str, wave: Wave) -> World<'static> {
        let data = Box::leak(Box::new(Catalog::load(&data_root()).unwrap()));
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut cells = vec![floor; 9];
        // `AT`: the furniture must be there before the settlement starts.
        cells[5].furniture = data.furniture(furniture);
        let map = Map::from_cells(data, 3, 3, cells);
        let mut w = World::new(map, Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_needs().unwrap();
        let calendar = Calendar::new(0, 8, 91).unwrap();
        w.enable_environment(calendar, 7).unwrap();
        w.enable_settlement(calendar).unwrap();
        w
    }

    fn kind(w: &World<'_>, id: &str) -> Item {
        w.map.catalog().item_kind(id).unwrap()
    }

    /// Give a vessel, filled with `charges` of `liquid` (all it takes for `None`).
    fn carry(w: &mut World<'_>, vessel: &str, liquid: Option<(&str, u16)>) -> u64 {
        let id = w.give_starting_item(kind(w, vessel)).unwrap();
        if let Some((liquid, charges)) = liquid {
            let liquid = kind(w, liquid);
            let n = charges.min(w.remaining_charges(id, liquid));
            w.add_liquid(id, liquid, n).unwrap();
        }
        id
    }

    fn order(w: &World<'_>, job: &Job, pick: &str) -> Order {
        let target = Target::Square(AT);
        assert!(
            (job.choices)(w, Worker::Survivor, &target)
                .iter()
                .any(|c| c.pick == pick),
            "{} does not offer {pick:?}",
            job.id
        );
        Order {
            worker: Worker::Survivor,
            target,
            pick: pick.to_owned(),
            tool: None,
            answer: Answer::None,
        }
    }

    fn run(w: &mut World<'_>, job: &'static Job, pick: &str) -> Words {
        let order = order(w, job, pick);
        let plan = (job.plan)(w, &order).unwrap();
        let mut work = crate::work::Work::new(w, job, order, &plan);
        (job.check)(w, &work).unwrap();
        (job.finish)(w, &mut work).unwrap().said.remove(0)
    }

    fn offers(w: &World<'_>, job: &Job) -> usize {
        (job.choices)(w, Worker::Survivor, &Target::Square(AT)).len()
    }

    fn furniture<'a>(w: &'a World<'_>) -> &'a str {
        w.map.at(AT).unwrap().furniture.unwrap().id.as_str()
    }

    fn held<'a>(w: &'a World<'_>) -> Option<(&'a str, u32)> {
        w.stored(AT).map(|h| (h.liquid.as_str(), h.charges))
    }

    fn reload(fresh: &World<'static>, w: &World<'static>) -> World<'static> {
        let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let mut next = fresh.clone();
        next.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| {
            anyhow::bail!("no zone")
        })
        .unwrap();
        next
    }

    /// What: the brew and keg tables are those of the BN data.
    /// Why: the catalog keeps neither `brewable` nor most `keg_capacity`.
    /// How: read every JSON record and compare both tables.
    #[test]
    fn tables_match_the_data() {
        fn walk(dir: &Path, rows: &mut Vec<serde_json::Value>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, rows);
                } else if path.extension().is_some_and(|e| e == "json") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    if let Ok(serde_json::Value::Array(list)) = serde_json::from_str(&text) {
                        rows.extend(list);
                    }
                }
            }
        }
        let mut rows = Vec::new();
        walk(&data_root(), &mut rows);
        let brews: std::collections::BTreeMap<_, _> = rows
            .iter()
            .filter_map(|r| {
                let b = r.get("brewable")?;
                let words: Vec<_> = b["time"].as_str().unwrap().split(' ').collect();
                let seconds: u32 = words
                    .chunks(2)
                    .map(|p| {
                        let unit = match p[1].trim_end_matches('s') {
                            "day" => DAY,
                            "hour" => HOUR,
                            "minute" => MINUTE,
                            other => panic!("unit {other}"),
                        };
                        p[0].parse::<u32>().unwrap() * unit
                    })
                    .sum();
                let results: Vec<_> = b["results"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap())
                    .collect();
                Some((r["id"].as_str().unwrap(), (seconds, results)))
            })
            .collect();
        let table: std::collections::BTreeMap<_, _> =
            BREWS.iter().map(|b| (b.0, (b.1, b.2.to_vec()))).collect();
        assert_eq!(brews, table);

        let data = Catalog::load(&data_root()).unwrap();
        let kegs: std::collections::BTreeSet<_> = data
            .furnishings()
            // The menu of a bathtub is a script that opens the menu of a keg.
            .filter(|f| {
                let action = f.site.examine.as_deref();
                matches!(action, Some("keg" | "lua:PLUMBING_BATHTUB_EXAMINE"))
            })
            .filter(|f| f.site.tank_ml.is_none())
            .map(|f| f.id.as_str())
            .collect();
        assert_eq!(kegs, KEGS.iter().map(|k| k.0).collect());
        for (id, ml) in KEGS {
            let mut at = rows.iter().find(|r| r["id"] == *id).unwrap();
            while at.get("keg_capacity").is_none() {
                at = rows.iter().find(|r| r["id"] == at["copy-from"]).unwrap();
            }
            let text = at["keg_capacity"].as_str().unwrap();
            let (n, unit) = text.split_once(' ').unwrap();
            let scale = if unit == "L" { 1000 } else { 1 };
            assert_eq!(n.parse::<u64>().unwrap() * scale, *ml, "{id}");
        }
    }

    /// What: a vat gives its product only after `brewing_time` (6 h for vodka),
    /// also over a save in the middle.
    /// Why: acceptance 1.
    /// How: pour, close, reload, wait to one second short, then finish.
    #[test]
    fn vat_ferments_for_the_brewing_time_and_resumes() {
        let mut w = world(VAT_EMPTY, Wave::CURRENT);
        let fresh = w.clone();
        let bottle = carry(&mut w, "bottle_glass", Some(("brew_vodka", 5)));
        let n = u32::from(w.contents(bottle).unwrap().charges);
        // Starting items come before any time passes.
        let to = carry(&mut w, "bottle_glass", None);
        run(&mut w, &POUR, "brew_vodka");
        assert_eq!(held(&w), Some(("brew_vodka", n)));
        assert!(w.contents(bottle).is_none());
        assert_eq!(furniture(&w), VAT_EMPTY);
        assert_eq!(offers(&w, &CHECK), 0);
        run(&mut w, &FERMENT, "");
        assert_eq!(furniture(&w), VAT_FULL);
        assert_eq!((offers(&w, &POUR), offers(&w, &DRAW)), (0, 0));

        w.work(3 * HOUR * MOVES_PER_TURN).unwrap();
        let mut w = reload(&fresh, &w);
        assert_eq!(w.brewing_left(AT), Some(u64::from(3 * HOUR)));
        w.work((3 * HOUR - 1) * MOVES_PER_TURN).unwrap();
        let early = order(&w, &CHECK, "");
        assert!((CHECK.plan)(&w, &early).is_err());
        assert!(w.clone().finish_brewing(AT).is_err());
        w.work(MOVES_PER_TURN).unwrap();
        run(&mut w, &CHECK, "");
        assert_eq!(held(&w), Some(("wash_vodka", n)));
        assert_eq!(furniture(&w), VAT_FULL);
        let yeast: u32 = w
            .instances()
            .filter(|i| i.position == Some(w.player()) && w.item_id(i.kind) == "yeast")
            .map(|i| u32::from(w.pack_charges(i.id).unwrap()))
            .sum();
        assert_eq!(yeast, n);

        let mut w = reload(&fresh, &w);
        run(&mut w, &DRAW, &to.to_string());
        assert_eq!(w.contents(to).unwrap().charges, n as u16);
        assert_eq!(furniture(&w), VAT_EMPTY);
        assert!(w.features.vats.is_none());
    }

    /// What: a finished brew is drunk from the vat, one charge at a time, and
    /// the last one leaves it empty. Why: BN lets one consume from a vat that
    /// has finished. How: ferment, check, save, then drink all of it.
    #[test]
    fn a_finished_vat_is_drunk_from() {
        let mut w = world(VAT_EMPTY, Wave::CURRENT);
        let fresh = w.clone();
        carry(&mut w, "bottle_glass", Some(("brew_vodka", 2)));
        run(&mut w, &POUR, "brew_vodka");
        run(&mut w, &FERMENT, "");
        assert_eq!(offers(&w, &DRINK), 0, "not while it ferments");
        w.work(6 * HOUR * MOVES_PER_TURN).unwrap();
        run(&mut w, &CHECK, "");
        let mut w = reload(&fresh, &w);
        let (_, n) = held(&w).unwrap();
        for left in (0..n).rev() {
            let pick = (DRINK.choices)(&w, Worker::Survivor, &Target::Square(AT))
                .remove(0)
                .pick;
            run(&mut w, &DRINK, &pick);
            assert_eq!(held(&w).map_or(0, |h| h.1), left);
        }
        assert_eq!(furniture(&w), VAT_EMPTY);
    }

    /// What: a keg holds one liquid up to its size, and gives it out as drinks
    /// and into containers.
    /// Why: acceptance 2.
    /// How: pour water into a butter churn (11.25 L, 45 charges) past its
    /// size, then offer milk, drink once and fill a bottle, with a reload.
    #[test]
    fn keg_holds_one_liquid_to_its_size_and_serves_it() {
        let mut w = world("f_butter_churn", Wave::CURRENT);
        let fresh = w.clone();
        let size = w.vessel_room(vessel(&w, AT).unwrap(), kind(&w, "water_clean"));
        assert_eq!(size, 45);
        let jugs: Vec<u64> = (0..4)
            .map(|_| carry(&mut w, "jug_plastic", Some(("water_clean", u16::MAX))))
            .collect();
        let carried: u32 = jugs
            .iter()
            .map(|&j| u32::from(w.contents(j).unwrap().charges))
            .sum();
        assert!(carried > size);
        carry(&mut w, "bottle_glass", Some(("milk", 1)));
        let to = carry(&mut w, "bottle_glass", None);
        run(&mut w, &POUR, "water_clean");
        assert_eq!(held(&w), Some(("water_clean", size)));
        let left: u32 = jugs
            .iter()
            .filter_map(|&j| w.contents(j))
            .map(|s| u32::from(s.charges))
            .sum();
        assert_eq!(left, carried - size);
        assert_eq!(offers(&w, &POUR), 0, "full");

        let mut w = reload(&fresh, &w);
        // Without thirst BN asks before the drink, so the line says why.
        run(&mut w, &DRINK, ANYWAY);
        assert_eq!(held(&w), Some(("water_clean", size - 1)));
        assert_eq!(offers(&w, &POUR), 1, "water only, never milk");
        assert_eq!(
            (POUR.choices)(&w, Worker::Survivor, &Target::Square(AT))[0].pick,
            "water_clean"
        );
        run(&mut w, &DRAW, &to.to_string());
        let drawn = u32::from(w.contents(to).unwrap().charges);
        assert!(drawn > 0);
        assert_eq!(held(&w), Some(("water_clean", size - 1 - drawn)));
    }

    /// What: a keg fills a bucket at the feet, and neither one in the bag nor
    /// one a square away.
    /// Why: BN `handle_liquid` with a radius of 0 lists the own square, and a
    /// bucket takes a liquid only off the body or in the hand.
    /// How: put a bucket in each place and ask the job for its choices. A
    /// game of 0.210.0 offers none.
    #[test]
    fn a_keg_fills_a_bucket_at_the_feet() {
        for wave in [Wave::CURRENT, Wave::of_release("0.210.0").unwrap()] {
            let mut w = world("f_wood_keg", wave);
            let water = kind(&w, "water_clean");
            w.place_loose_liquid(AT, water, 9, None).unwrap();
            carry(&mut w, "bucket", None);
            let far = Point { x: 0, y: 0 };
            w.place_single_by_id(far, "bucket").unwrap();
            let near = carry(&mut w, "bucket", None);
            let position = w.player();
            w.apply(crate::Action::Drop {
                id: near,
                count: 1,
                position,
            });
            let picks: Vec<_> = (DRAW.choices)(&w, Worker::Survivor, &Target::Square(AT))
                .into_iter()
                .map(|c| c.pick)
                .collect();
            if wave != Wave::CURRENT {
                assert!(picks.is_empty());
                continue;
            }
            assert_eq!(picks, [near.to_string()]);
            run(&mut w, &DRAW, &near.to_string());
            assert_eq!(w.contents(near).unwrap().charges, 9);
            assert_eq!(held(&w), None);
        }
    }

    /// What: a full mug in the hand is poured into a keg, and only the mug.
    /// Why: BN offers the kegs in reach before an open vessel is put away.
    /// How: hold a mug beside a bottle of the same water, pour, load the game,
    /// and then try milk, which a keg with water refuses.
    #[test]
    fn a_keg_takes_the_drink_in_the_hand_and_no_second_liquid() {
        let mut w = world("f_wood_keg", Wave::CURRENT);
        w.items.native_inventory = true;
        let fresh = w.clone();
        let bottle = carry(&mut w, "bottle_glass", Some(("water_clean", 1)));
        let mug = carry(&mut w, "ceramic_mug", None);
        w.apply(crate::Action::ToggleInstance(mug));
        assert_eq!(w.weapon_instance(), Some(mug));
        // The ladle of a cook asks for a lid, so put the drink in directly.
        let fill = |w: &mut World<'_>, id| {
            let mut drink = w.contents(bottle).unwrap();
            w.items.last_id += 1;
            (drink.id, drink.kind) = (w.items.last_id, kind(w, id));
            w.items.isolate(mug).contents = Some(drink);
        };
        fill(&mut w, "water_clean");
        assert_eq!(w.pour_out_kegs(), [AT]);
        let before = w.elapsed_moves();
        let out = w.pour_out_into_keg(AT).unwrap();
        assert_eq!((out.poured, out.left), (1, 0));
        assert_eq!(w.elapsed_moves() - before, 100);
        assert_eq!(held(&w), Some(("water_clean", 1)));
        assert_eq!((w.contents(mug), w.weapon_instance()), (None, Some(mug)));
        assert_eq!(w.contents(bottle).unwrap().charges, 1);
        let mut w = reload(&fresh, &w);
        fill(&mut w, "milk");
        assert!(w.pour_out_into_keg(AT).is_err());
        assert_eq!(w.contents(mug).unwrap().charges, 1);
    }

    /// What: liquid lying on the vessel square (a BN save) belongs to the
    /// vessel, and the liquid of a destroyed vessel spills.
    /// Why: an imported keg must work, and no liquid may stay in a gone keg.
    /// How: lay loose water on a keg, drink, then remove the furniture.
    #[test]
    fn keg_takes_loose_liquid_and_spills_when_it_is_gone() {
        let mut w = world("f_wood_keg", Wave::CURRENT);
        let water = kind(&w, "water_clean");
        w.place_loose_liquid(AT, water, 10, None).unwrap();
        w.needs.as_mut().unwrap().thirst = 100;
        run(&mut w, &DRINK, "");
        assert_eq!(held(&w), Some(("water_clean", 9)));
        assert_eq!(w.instances().filter(|i| i.position == Some(AT)).count(), 0);
        let mut cell = w.map.at(AT).unwrap();
        cell.furniture = None;
        w.edit_site(AT, cell);
        w.work(100).unwrap();
        assert!(w.features.vats.is_none());
        // Water spills as its field, as liquid on open ground does in BN.
        let puddle = crate::FieldKind::from_id("fd_water").unwrap();
        assert!(w.field_at(AT, puddle) > 0);
    }

    /// What: a drink that BN refuses shows the reason and takes nothing.
    /// Why: a silent failure would look like a broken keg.
    /// How: mark the water in a keg as dirty and plan the drink.
    #[test]
    fn keg_says_why_it_refuses_a_drink() {
        let mut w = world("f_wood_keg", Wave::CURRENT);
        let water = kind(&w, "water_clean");
        w.place_loose_liquid(AT, water, 5, None).unwrap();
        let mut hold = w.take_in(AT).unwrap();
        hold.marks.dirty = true;
        w.put_hold(AT, Some(hold));
        let order = order(&w, &DRINK, "");
        let reason = (DRINK.plan)(&w, &order).unwrap_err();
        assert!(format!("{reason:?}").contains("dirt"), "{reason:?}");
        assert!(w.clone().drink_from_keg(AT, true).is_err());
        assert_eq!(held(&w), Some(("water_clean", 5)));
    }

    /// What: an older campaign has none of these jobs and saves no new state.
    /// Why: released saves must replay unchanged.
    /// How: ask the job menu of a wave-1 world at a vat and a keg.
    #[test]
    fn older_campaigns_do_not_change() {
        for furn in [VAT_EMPTY, "f_wood_keg"] {
            let mut w = world(furn, Wave::of_release("0.209.0").unwrap());
            carry(&mut w, "bottle_glass", Some(("brew_vodka", 5)));
            let offered: Vec<_> = w
                .work_offers(Worker::Survivor, &Target::Square(AT))
                .into_iter()
                .filter(|o| o.job.id.starts_with("vat_") || o.job.id == "keg_drink")
                .collect();
            assert!(offered.is_empty());
            w.work(100).unwrap();
            let saved = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
            assert!(!saved.contains("\"vats\""));
        }
    }
}
