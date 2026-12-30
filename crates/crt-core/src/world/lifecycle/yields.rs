//! BN's butchery yields, the mood of cutting up a person, and the blood,
//! gibs and pieces that a death or a ruined cut leaves.
//!
//! Every rule here applies to a game that has `yield_rules`, which
//! `enable_lifecycle` sets at the gate of this package.

mod amounts;

pub(super) use amounts::Condition;
pub(in crate::world) use amounts::Hands;
pub(super) use amounts::{damage_level, death_damage};

use super::dissection::{FAULT_NONSTERILE, FAULT_SALVAGED};
use super::{ButcheryReport, Corpse, Monster, World, MOVES_PER_TURN};
use crate::{
    character::{MoraleGain, MoraleSubject},
    crafting::RecipeCatalog,
    random::Random,
    world::gates,
    FieldKind, MonsterDefinition, Part, Point, SpawnKind, Yield,
};
use amounts::range;
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

/// How far outside a map a random square may fall.
const MARGIN: u16 = 16;

/// What a cut gave. `practice` is None for a species with the list "null".
pub(super) struct Taken {
    pub items: Vec<u64>,
    pub practice: Option<i32>,
    pub failed: Vec<String>,
}

/// What became of one entry before it turned into items.
pub(super) enum Share {
    /// The method leaves it alone.
    Skip,
    /// Somebody took it before. It still limits a bad tool.
    TakenBefore,
    Left(i32),
}

/// BN's "Full butchery" of a body that may have been cut before.
pub(super) fn full_share(state: Condition, part: Part, n: i32, rolls: &mut Random) -> Share {
    let dressed = state.dressed || state.botched;
    if part == Part::Blood || state.skinned && part == Part::Skin {
        return Share::TakenBefore;
    }
    if part == Part::Offal && dressed {
        return Share::Skip;
    }
    if part == Part::Offal && state.quartered {
        return Share::TakenBefore;
    }
    let mut n = n;
    let bone = |n: i32, rolls: &mut Random| (n / 2).saturating_add(range(n / 2, n, rolls));
    if state.dressed && part == Part::Bone {
        n = bone(n, rolls);
    }
    if state.botched && part == Part::Bone {
        n = bone(n, rolls);
    }
    if state.botched && matches!(part, Part::Flesh | Part::Skin) {
        n = range(0, n, rolls);
    }
    if state.quartered {
        n = if part == Part::Skin { 0 } else { n / 4 };
    }
    Share::Left(n)
}

/// The squares that a death or a cut soils, in the order of the dice.
#[derive(Default)]
struct Splash(BTreeMap<FieldKind, Vec<(Point, u8)>>);

impl Splash {
    fn put(&mut self, kind: Option<FieldKind>, at: Option<Point>, intensity: i32) {
        if let (Some(kind), Some(at)) = (kind, at) {
            // No blood or gib field is stronger than 3.
            let n = intensity.clamp(0, 3) as u8;
            self.0.entry(kind).or_default().push((at, n));
        }
    }
}

/// A random square within `radius` of `at`, on a grid moved by [`MARGIN`].
fn near(at: Point, radius: i32, rolls: &mut Random) -> Point {
    let step = |n: u16, rolls: &mut Random| {
        let moved = i32::from(n) + i32::from(MARGIN) + range(-radius, radius, rolls);
        moved.clamp(0, i32::from(u16::MAX)) as u16
    };
    let x = step(at.x, rolls);
    Point {
        x,
        y: step(at.y, rolls),
    }
}

/// The line from `at` to a square of [`near`]. Squares off the grid are None.
fn path(at: Point, to: Point) -> Vec<Option<Point>> {
    let from = Point {
        x: at.x.saturating_add(MARGIN),
        y: at.y.saturating_add(MARGIN),
    };
    from.line_to(to)
        .map(|p| {
            Some(Point {
                x: p.x.checked_sub(MARGIN)?,
                y: p.y.checked_sub(MARGIN)?,
            })
        })
        .collect()
}

impl World<'_> {
    /// Whether bodies, products and the mess of a death follow BN here.
    pub fn yields_enabled(&self) -> bool {
        self.lifecycle
            .as_ref()
            .is_some_and(|s| s.yield_rules.is_some())
    }

    /// The best BUTCHER quality in reach. None with claws alone or, with BN's
    /// methods, a switched-off implant alone, and an error without any.
    pub fn butcher_level(&self, recipes: &RecipeCatalog) -> Result<Option<i16>> {
        // BN takes every implant that is not switched off.
        let implants: Vec<&str> = if self.butchery_methods_enabled() {
            self.installed_bionics()
                .filter(|(b, _)| !b.flags.contains("BIONIC_TOGGLED") || self.bionic_active(&b.id))
                .filter_map(|(b, _)| b.fake_item.as_deref())
                .collect()
        } else {
            self.crafting_implants().collect()
        };
        let tools = self
            .instances()
            .filter(|item| self.usable_here(item.id, item.position))
            .map(|item| self.item_id(item.kind))
            .chain(implants)
            // Extended claws and blades are never physical items.
            .chain(self.implant_weapon().map(|item| self.item_id(item)));
        let best = tools.filter_map(|id| recipes.quality(id, "BUTCHER")).max();
        // BN starts the work with any installed implant, on or off.
        let folded = || {
            self.butchery_methods_enabled()
                && self.installed_bionics().any(|(b, _)| {
                    let item = b.fake_item.as_deref();
                    item.is_some_and(|id| recipes.quality(id, "BUTCHER").is_some())
                })
        };
        ensure!(
            best.is_some() || self.mutation_modifiers().butchering_quality > 0 || folded(),
            "a butcher tool is needed"
        );
        Ok(best)
    }

    fn open_to_butchery(&self) -> bool {
        let data = self.map.catalog();
        data.mutations()
            .filter(|m| {
                crate::catalog::HARDENED
                    .iter()
                    .any(|f| m.traits.flags.contains(*f))
            })
            .any(|m| match self.mutations {
                Some(_) => self.has_mutation(&m.id),
                None => self.training.as_ref().is_some_and(|t| t.has_trait(&m.id)),
            })
    }

    fn grieves_for(&self, body: &Corpse) -> bool {
        let def = self.map.catalog().monster_definition(&body.monster);
        self.yields_enabled()
            && def.is_some_and(MonsterDefinition::human_remains)
            && !self.open_to_butchery()
    }

    /// Whether the body in `slot` is that of a person.
    pub fn human_remains(&self, slot: usize) -> bool {
        let data = self.map.catalog();
        self.corpses().filter(|c| c.slot == slot).any(|c| {
            data.monster_definition(&c.monster)
                .is_some_and(MonsterDefinition::human_remains)
        })
    }

    /// Whether the survivor asks before cutting up the body in `slot`.
    pub fn dreads_butchering(&self, slot: usize) -> bool {
        self.corpses()
            .any(|c| c.slot == slot && self.grieves_for(c))
    }

    /// MORALE_BUTCHER, at the start of the work. An imported body can lie
    /// beside the survivor before the first move, so the caller must move the
    /// clock before the world can be saved. Whether an entry was added.
    pub(super) fn mourn_remains(&mut self, body: &Corpse) -> Result<bool> {
        if !self.grieves_for(body) {
            return Ok(false);
        }
        let gain = MoraleGain {
            kind: "morale_butcher",
            subject: MoraleSubject::None,
            bonus: -50,
            max: 0,
            lasts: 172_800,
            fades: 10_800,
            capped: false,
        };
        gain.check(self.map.catalog())?;
        Ok(match &mut self.training {
            Some(training) if training.has_ledger() => {
                training.add_morale(&gain);
                true
            }
            _ => false,
        })
    }

    pub(super) fn condition_of(&self, body: &Corpse) -> Condition {
        let found = self
            .lifecycle
            .as_ref()
            .and_then(|s| s.zones.get(self.active_zone())?.found_state(body.slot));
        let marked = |mark: &str| found.is_some_and(|f| f.marked(mark));
        let (skinned, quartered, dressed, botched) = if self.butchery_methods_enabled() {
            body.carved.condition()
        } else {
            (
                marked("SKINNED"),
                marked("QUARTERED"),
                marked("FIELD_DRESS"),
                marked("FIELD_DRESS_FAILED"),
            )
        };
        Condition {
            damage_level: damage_level(body.damage.into()),
            gibbed: body.gibbed,
            bled: marked("BLED") || body.carved.is_bled(),
            skinned,
            quartered,
            dressed,
            botched,
        }
    }

    /// The mass, the practice roll and then each entry of the harvest list.
    pub(super) fn take_products(
        &mut self,
        body: &Corpse,
        hands: &mut Hands,
        share: &mut dyn FnMut(Part, i32, &mut Random) -> Share,
        rolls: &mut Random,
    ) -> Result<Taken> {
        self.take_products_at(self.player, body, hands, share, rolls)
    }

    /// The same as [`Self::take_products`], placing dropped items at `at`.
    pub(super) fn take_products_at(
        &mut self,
        at: Point,
        body: &Corpse,
        hands: &mut Hands,
        share: &mut dyn FnMut(Part, i32, &mut Random) -> Share,
        rolls: &mut Random,
    ) -> Result<Taken> {
        let data = self.map.catalog();
        let def = data
            .monster_definition(&body.monster)
            .context("unknown species")?;
        let state = self.condition_of(body);
        let species_g = u32::try_from(def.life.weight_mg / 1000).context("excessive weight")?;
        let mass = amounts::mass(species_g, amounts::between(-0.1, 0.1, rolls), state);
        let mut taken = Taken {
            items: Vec::new(),
            practice: Some(4 + hands.care(rolls)),
            failed: Vec::new(),
        };
        let Some(entries) = data.body_yields(def) else {
            taken.practice = None;
            return Ok(taken);
        };
        for entry in entries {
            let skill = hands.care(rolls);
            if matches!(entry.part, Part::Bionic | Part::BionicGroup) {
                continue;
            }
            let amount = amounts::raw_amount(entry, mass, skill, state, rolls);
            let (amount, before) = match share(entry.part, amount, rolls) {
                Share::Skip => continue,
                Share::TakenBefore => (0, true),
                Share::Left(n) => (n, false),
            };
            let item = data
                .item_definition(&entry.drop)
                .filter(|_| data.spawn_enabled(SpawnKind::Item, &entry.drop));
            let item_g = item.map_or(0, |d| u32::try_from(d.weight_mg / 1000).unwrap_or(0));
            let mut count = amount;
            if entry.mass_ratio != 0. {
                let efficiency = hands.efficiency();
                hands.limit();
                if item_g == 0 {
                    continue;
                }
                count = amounts::to_items(entry, amount, efficiency, species_g, item_g);
            }
            if before {
                continue;
            }
            let Some(item) = item else {
                continue;
            };
            if count <= 0 || item.liquid || item.flags.contains("NO_DROP") {
                taken.failed.push(entry.drop.clone());
                continue;
            }
            self.drop_cut(entry, count as u32, body, at, &mut taken.items)?;
            taken.practice = taken.practice.map(|p| p + 1);
        }
        Ok(taken)
    }

    /// Take blood entries from `body` via `ACT_BLEED`.
    pub(super) fn take_blood(
        &mut self,
        body: &Corpse,
        hands: &mut Hands,
        rolls: &mut Random,
    ) -> Result<Vec<u64>> {
        let data = self.map.catalog();
        let def = data
            .monster_definition(&body.monster)
            .context("unknown species")?;
        let state = self.condition_of(body);
        let species_g = u32::try_from(def.life.weight_mg / 1000).context("excessive weight")?;
        let mass = amounts::mass(species_g, amounts::between(-0.1, 0.1, rolls), state);
        let mut out = Vec::new();
        let Some(entries) = data.body_yields(def) else {
            return Ok(out);
        };
        for entry in entries {
            if entry.part != Part::Blood {
                continue;
            }
            let skill = hands.care(rolls);
            let amount = amounts::raw_amount(entry, mass, skill, state, rolls);
            let Some(item_def) = data
                .item_definition(&entry.drop)
                .filter(|_| data.spawn_enabled(SpawnKind::Item, &entry.drop))
            else {
                continue;
            };
            let item_g = u32::try_from(item_def.weight_mg / 1000).unwrap_or(0);
            let count = if entry.mass_ratio != 0. && item_g > 0 {
                amounts::to_items(entry, amount, hands.efficiency(), species_g, item_g)
            } else {
                amount
            };
            if count <= 0 {
                continue;
            }
            let Some(kind) = data.item_kind(&entry.drop) else {
                continue;
            };
            let age = body
                .age_seconds
                .map(|s| s as i128 * i128::from(MOVES_PER_TURN));
            let dropped = self.place_loose_liquid(
                self.player,
                kind,
                count.min(i32::from(u16::MAX)) as u16,
                age,
            )?;
            out.extend(dropped);
        }
        Ok(out)
    }

    /// Extract bionic entries from `body` via `ACT_DISSECT`. Intact CBMs
    /// receive `fault_bionic_nonsterile`; failed or `BIONIC_FAULTY` implants
    /// become `burnt_out_bionic` without faults.
    pub(super) fn take_bionics(
        &mut self,
        body: &Corpse,
        roll: i32,
        rolls: &mut Random,
    ) -> Result<(Vec<u64>, usize)> {
        self.take_bionics_at(self.player, body, roll, rolls)
    }

    pub(super) fn take_bionics_at(
        &mut self,
        at: Point,
        body: &Corpse,
        roll: i32,
        rolls: &mut Random,
    ) -> Result<(Vec<u64>, usize)> {
        let data = self.map.catalog();
        let def = data
            .monster_definition(&body.monster)
            .context("unknown species")?;
        let Some(entries) = data.body_yields(def) else {
            return Ok((Vec::new(), 0));
        };
        let mut out = Vec::new();
        let mut discovered = 0usize;
        let burnt_kind = data.item_kind("burnt_out_bionic");
        let roll = roll.max(1);
        let mut budget = usize::from(u16::MAX);
        for entry in entries {
            if !matches!(entry.part, Part::Bionic | Part::BionicGroup) {
                continue;
            }
            let drawn = match entry.part {
                Part::Bionic => vec![(entry.drop.clone(), 1)],
                Part::BionicGroup => {
                    if !data.item_groups.contains(&entry.drop) {
                        continue;
                    }
                    data.item_groups.roll(&entry.drop, rolls, &mut budget)?
                }
                _ => unreachable!(),
            };
            for (item_id, count) in drawn {
                let def_opt = data
                    .item_definition(&item_id)
                    .filter(|_| data.spawn_enabled(SpawnKind::Item, &item_id));
                let is_bionic = def_opt.is_some_and(|d| d.kind == "BIONIC_ITEM");
                let faulty = def_opt.is_some_and(|d| d.flags.contains("BIONIC_FAULTY"));
                for _ in 0..count {
                    discovered += 1;
                    let success = (rolls.below(10) as i32) < roll;
                    if is_bionic {
                        if success && !faulty {
                            if let Some(kind) = data.item_kind(&item_id) {
                                let id = self.insert_items(kind, 1, Some(at))?;
                                let salvaged = !self.in_wave(gates::ITEMS_CBM_FAULTS);
                                self.update_item_state(id, |s| {
                                    s.faults.insert(FAULT_NONSTERILE.into());
                                    if salvaged {
                                        s.faults.insert(FAULT_SALVAGED.into());
                                    }
                                })?;
                                out.push(id);
                            }
                        } else if let Some(kind) = burnt_kind {
                            let id = self.insert_items(kind, 1, Some(at))?;
                            out.push(id);
                        }
                    } else if success {
                        if let Some(kind) = data.item_kind(&item_id) {
                            let id = self.insert_items(kind, 1, Some(at))?;
                            out.push(id);
                        }
                    }
                }
            }
        }
        Ok((out, discovered))
    }

    /// Butchery copies the rot of the body, not its share of the shelf life.
    fn drop_cut(
        &mut self,
        entry: &Yield,
        mut count: u32,
        body: &Corpse,
        at: Point,
        out: &mut Vec<u64>,
    ) -> Result<()> {
        let data = self.map.catalog();
        let perishable = self.needs().is_some()
            && data
                .item_kind(&entry.drop)
                .and_then(|k| data.food_stats(k))
                .is_some_and(|stats| stats.spoils_seconds > 0);
        let age = body.age_seconds.filter(|_| perishable).unwrap_or(0);
        let age = age.min(i32::MAX as u64);
        while count > 0 {
            let n = count.min(u32::from(u16::MAX));
            self.make_aged_product(&entry.drop, n, at, None, age, out)?;
            count -= n;
        }
        Ok(())
    }

    /// `practice(survival, ...)` with BN's cap for the size of the body.
    pub(super) fn practise_butchery(&mut self, species: &MonsterDefinition, taken: &Taken) {
        if let Some(practice) = taken.practice {
            let cap = species.size_rank().saturating_sub(2) + 4;
            self.practice("survival", practice.max(0) as u32, cap);
        }
    }

    /// The one command of a new game: BN's "Full butchery".
    pub(super) fn butcher_by_mass(
        &mut self,
        slot: usize,
        survival: u8,
        recipes: &RecipeCatalog,
    ) -> Result<ButcheryReport> {
        let body = self.reachable_body(slot)?.clone();
        let data = self.map.catalog();
        let def = data
            .monster_definition(&body.monster)
            .context("unknown species")?;
        self.butcher_level(recipes)?;
        let weight = self.body_share(slot, def.life.weight_mg);
        let time = (60 + weight / 250_000).min(3600) as u32 * MOVES_PER_TURN;
        let mut trial = self.clone();
        trial.reset_aim();
        trial.running = false;
        let mourned = trial.mourn_remains(&body)?;
        trial.advance_activity(time)?;
        let moves = (trial.elapsed_moves - self.elapsed_moves) as u32;
        ensure!(moves > 0, "no time passed");
        // A revival or a second kill cannot yield the meat of the first.
        let remaining = trial.reachable_body(slot).ok().filter(|c| {
            c.died_at == body.died_at && c.monster == body.monster && c.position == body.position
        });
        let remaining = remaining.cloned();
        let tool = trial.butcher_level(recipes).ok();
        let mut report = ButcheryReport {
            moves,
            completed: false,
            produced: Vec::new(),
            ruined: false,
            mourned,
            failed: Vec::new(),
        };
        let finished = moves == time && trial.hp > 0;
        if let (true, Some(now), Some(quality)) = (finished, remaining, tool) {
            report.completed = true;
            let dexterity = trial.spell_survivor().map_or(8, |s| s.dexterity);
            let mut hands = Hands {
                survival,
                quality,
                dexterity,
            };
            let mut rolls = trial.lifecycle_rolls(slot, body.died_at, b"butchery");
            if hands.care(&mut rolls) <= -15 && rolls.below(2) == 0 {
                report.ruined = true;
                *trial.body_mut(slot)? = None;
                trial.mess(trial.player, def, &mut rolls);
            } else {
                let state = trial.condition_of(&now);
                let mut share = |part, n, rolls: &mut Random| full_share(state, part, n, rolls);
                let taken = trial.take_products(&now, &mut hands, &mut share, &mut rolls)?;
                trial.practise_butchery(def, &taken);
                *trial.body_mut(slot)? = None;
                report.produced = taken.items;
                report.failed = taken.failed;
            }
        }
        *self = trial;
        Ok(report)
    }

    /// One on each square of the line. A wall takes what is left of it.
    fn trail(&self, splash: &mut Splash, kind: Option<FieldKind>, at: Point, to: Point) {
        let line = path(at, to);
        for (i, &square) in line.iter().enumerate() {
            let wall = square.map_or(true, |p| self.map.standing_cost(p).is_none());
            let n = if wall { (line.len() - i) as i32 } else { 1 };
            splash.put(kind, square.filter(|&p| self.map.at(p).is_some()), n);
            if wall {
                break;
            }
        }
    }

    fn soil(&mut self, splash: Splash) {
        if self.environment.is_none() || !self.death_effects_enabled() {
            return;
        }
        for (kind, mut cells) in splash.0 {
            cells.retain(|&(p, _)| self.map.at(p).is_some());
            self.place_field_area(kind, cells);
        }
    }

    /// The first gibs of a dismembering, on the square of the worker.
    pub(super) fn gib_blot(&mut self, at: Point, species: &MonsterDefinition, rolls: &mut Random) {
        let size = i32::from(species.size_rank());
        let mut splash = Splash::default();
        let n = range(size + 2, 2 * (size + 1), rolls);
        splash.put(species.gibs(), Some(at), n);
        self.soil(splash);
    }

    /// The mess of a ruined body, around the worker. Remove the body first.
    pub(super) fn mess(&mut self, at: Point, species: &MonsterDefinition, rolls: &mut Random) {
        let size = i32::from(species.size_rank());
        let (gibs, blood) = (species.gibs(), species.blood());
        let mut splash = Splash::default();
        for kind in [gibs, blood] {
            let n = range(size + 2, 2 * (size + 1), rolls);
            splash.put(kind, Some(at), n);
        }
        for _ in 0..size {
            for kind in [gibs, blood] {
                let to = near(at, size + 1, rolls);
                self.trail(&mut splash, kind, at, to);
            }
        }
        self.soil(splash);
    }

    /// BN's bleed and splatter of `mdeath::normal`. A burst that took the
    /// body never gets there.
    pub(in crate::world) fn splatter_death(
        &mut self,
        slain: &Monster<'_>,
        excess: u32,
        consumed: bool,
    ) {
        let Some(def) = slain.definition.filter(|d| d.dies_normally()) else {
            return;
        };
        if consumed || !self.yields_enabled() {
            return;
        }
        let at = slain.position;
        let max_hp = slain.max_hp().max(1);
        let mut rolls = self.lifecycle_rolls(slain.spawn_index, self.elapsed_moves, b"splatter");
        let (blood, gib) = (def.blood(), def.gibs());
        let mut splash = Splash::default();
        splash.put(blood, Some(at), 1);
        if def.flags.contains("NOGIB") {
            self.soil(splash);
            return;
        }
        let torn = death_damage(excess, max_hp).1 || def.bursts_apart();
        let mut rounds = amounts::gibs(excess, max_hp);
        if torn && def.size_rank() >= 2 {
            rounds += range(1, 6, &mut rolls);
        }
        let around = |rolls: &mut Random| {
            let moved = near(at, 1, rolls);
            Some(Point {
                x: moved.x.checked_sub(MARGIN)?,
                y: moved.y.checked_sub(MARGIN)?,
            })
        };
        for i in 0..rounds.max(0) {
            // BN writes the gibs here too, but tests for blood.
            if blood.is_some() {
                let n = range(1, i + 1, &mut rolls);
                splash.put(gib, around(&mut rolls), n);
            }
            if gib.is_some() {
                splash.put(gib, around(&mut rolls), 1);
            }
        }
        if torn {
            self.scatter_chunks(&mut splash, def, at, excess, max_hp, &mut rolls);
        }
        self.soil(splash);
    }

    /// Pieces of flesh and bone fly from a torn body.
    fn scatter_chunks(
        &mut self,
        splash: &mut Splash,
        def: &MonsterDefinition,
        at: Point,
        excess: u32,
        max_hp: u16,
        rolls: &mut Random,
    ) {
        let data = self.map.catalog();
        let distance = range(2, 4, rolls);
        let ratio = excess as f32 / f32::from(max_hp) + 1.;
        let species_g = u32::try_from(def.life.weight_mg / 1000).unwrap_or(u32::MAX);
        let zone = self.active_zone().to_owned();
        let (blood, gib) = (def.blood(), def.gibs());
        for entry in data.body_yields(def).unwrap_or_default() {
            if !matches!(entry.part, Part::Flesh | Part::Bone) {
                continue;
            }
            let Some(kind) = data.item_kind(&entry.drop) else {
                continue;
            };
            let Some(item) = data.definition_for_item(kind) else {
                continue;
            };
            let item_g = u32::try_from(item.weight_mg / 1000).unwrap_or(0);
            if item_g == 0 {
                continue;
            }
            let amount = amounts::chunks(entry, ratio, species_g, item_g);
            let amount = amount.min(u32::from(u16::MAX));
            if amount == 0 {
                continue;
            }
            let pile = amount.min((amount / (distance - 1) as u32).max(1));
            let keeps = data.spawn_enabled(SpawnKind::Item, &entry.drop)
                && !item.liquid
                && !item.flags.contains("NO_DROP");
            for _ in (0..amount).step_by(pile as usize) {
                let line = path(at, near(at, distance, rolls));
                let mut lands = line.last().copied().flatten();
                for (j, &square) in line.iter().enumerate() {
                    let open = square.filter(|&p| self.map.at(p).is_some());
                    if rolls.below(2) == 0 && blood.is_some() {
                        splash.put(blood, open, 1);
                    } else if gib.is_some() {
                        let n = range(1, j as i32 + 1, rolls);
                        splash.put(gib, open, n);
                    }
                    let blocked = |w: &Self, p| w.map.standing_cost(p).is_none();
                    if let Some(p) = open.filter(|&p| blocked(self, p)) {
                        // A square that cannot be hit simply stands.
                        let _ = self.bash_with_force(p, distance as u16);
                    }
                    if open.map_or(true, |p| blocked(self, p)) {
                        lands = j.checked_sub(1).and_then(|k| line[k]);
                        break;
                    }
                }
                let lands = lands.filter(|&p| self.map.at(p).is_some());
                if let (true, Some(square)) = (keeps, lands) {
                    self.place_remains(&zone, square, kind, pile as u16, 0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout, Action, BodyPart, Calendar, Cell, DamageType, Map, Outcome, Survivor,
        Wave,
    };

    const AT: Point = Point { x: 10, y: 10 };

    /// A 21 x 21 dirt yard with a ring of `wall` around [`AT`].
    fn yard(wall: Option<&str>) -> World<'static> {
        let data = checkout::data();
        let tile = |id: &str| Cell {
            terrain: data.terrain(id).unwrap(),
            furniture: None,
        };
        let mut cells = vec![tile("t_dirt"); 21 * 21];
        if let Some(wall) = wall {
            for (x, y) in (9..12).flat_map(|x| (9..12).map(move |y| (x, y))) {
                if (x, y) != (10, 10) {
                    cells[y * 21 + x] = tile(wall);
                }
            }
        }
        let map = Map::from_cells(data, 21, 21, cells);
        let mut w = World::new(map, Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_lifecycle(1).unwrap();
        w.enable_death_effects().unwrap();
        w.enable_environment(Calendar::default(), 9).unwrap();
        w
    }

    fn die(w: &mut World<'static>, slot: usize, excess: u32) {
        let def = checkout::data().monster_definition("mon_zombie").unwrap();
        let slain = Monster::from_definition(slot, AT, def);
        w.splatter_death(&slain, excess, false);
    }

    /// Mod data can ask for numbers far beyond BN's. A splash is never
    /// stronger than a field can be, so adding to a pool cannot overflow, and
    /// a huge entry of bone stays a number.
    #[test]
    fn extreme_amounts_stay_in_range() {
        let mut splash = Splash::default();
        splash.put(Some(FieldKind::Blood), Some(AT), 255);
        assert_eq!(splash.0[&FieldKind::Blood], [(AT, 3)]);
        let dressed = Condition {
            dressed: true,
            ..Condition::default()
        };
        let share = full_share(dressed, Part::Bone, i32::MAX, &mut Random(1));
        assert!(matches!(share, Share::Left(n) if n > i32::MAX / 2));
        let hands = Hands {
            survival: 0,
            quality: Some(i16::MAX),
            dexterity: 0,
        };
        assert!(hands.efficiency() > 98.);
    }

    /// BN's gib loop puts the gib kind also where it tests for blood, so a
    /// blow that does not tear the body leaves blood on its own square only.
    #[test]
    fn the_gib_rounds_write_no_blood() {
        for slot in 0..20 {
            let mut w = yard(None);
            die(&mut w, slot, 90);
            for (x, y) in (9..12).flat_map(|x| (9..12).map(move |y| (x, y))) {
                let p = Point { x, y };
                let blood = w.field_at(p, FieldKind::Blood) > 0;
                assert_eq!(blood, p == AT, "{slot} {p:?}");
            }
        }
    }

    /// A flying piece bashes the window that blocks it, as BN does. The force
    /// is the distance of 2 to 4, so some seeds break one.
    #[test]
    fn flying_pieces_bash_what_blocks_them() {
        let broken = |slot| {
            let mut w = yard(Some("t_window"));
            die(&mut w, slot, 200);
            (9..12)
                .flat_map(|x| (9..12).map(move |y| Point { x, y }))
                .any(|p| p != AT && w.map.at(p).unwrap().terrain.id != "t_window")
        };
        assert!((0..20).any(broken));
    }

    /// BN asks the damage after armor, not the lost hit points, whether a hit
    /// goes through a suit. A broken arm or leg has no hit points to lose.
    #[test]
    fn a_hit_on_a_broken_limb_goes_through_the_suit() {
        let data = checkout::data();
        let map = Map::from_cells(
            data,
            3,
            3,
            vec![
                Cell {
                    terrain: data.terrain("t_dirt").unwrap(),
                    furniture: None,
                };
                9
            ],
        );
        let mut w = World::new(map, Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.seed_combat(3);
        w.enable_combat().unwrap();
        w.enable_environment(Calendar::default(), 9).unwrap();
        w.enable_radiation(0).unwrap();
        let suit = w
            .give_starting_item(data.item_kind("hazmat_suit").unwrap())
            .unwrap();
        assert!(matches!(
            w.apply(Action::ToggleInstance(suit)),
            Outcome::Worn(_)
        ));
        w.spawn_monster(Point { x: 1, y: 1 }, "mon_zombie_radiation_1")
            .unwrap();
        let limbs = [
            BodyPart::ArmL,
            BodyPart::ArmR,
            BodyPart::LegL,
            BodyPart::LegR,
        ];
        for limb in limbs {
            w.receive_units(limb, [(DamageType::Bash, 1000)], false);
        }
        let mut dose = 0;
        for _ in 0..400 {
            let mut trial = w.clone();
            trial.combat = Random(w.combat.next());
            trial.hit_rolls = Random(w.combat.next());
            trial.last_hit = None;
            let before = trial.exposure().unwrap().radiation;
            trial.monster_strike(0, 0, None);
            if trial
                .last_hit
                .is_some_and(|(part, _)| limbs.contains(&part))
            {
                dose += u32::from(trial.exposure().unwrap().radiation - before);
            }
        }
        assert!(dose > 0);
    }
}
