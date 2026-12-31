//! Nanofabricator, superalloy forge, cloning vat, genome workstation and
//! spider egg sacks (`src/iexamine.cpp`, `dna_editor_iuse`). Every rule needs
//! [`gates::W_MACHINES`].

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::{
    crafting::{Component, Requirements},
    fingerprint::Fingerprint,
    random::Random,
    world::{
        features::subsystem::Subsystem,
        gates,
        lifecycle::{dissection::FAULT_NONSTERILE, BirthCause, Side},
        work::{Ask, Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker},
        World,
    },
    Item, Point, MOVES_PER_TURN,
};

pub(in crate::world) mod sampler;

/// BN `turns_to_clone`: 12 hours for each size step.
const CLONE_SECONDS: u64 = 43_200;
/// BN `mod_moves( -250 )` when the vat is loaded.
const LOAD_MOVES: u32 = 250;
/// BN reads templates within `PICKUP_RANGE`.
const PICKUP_RANGE: u16 = 6;
const EDITOR_CHARGES: u32 = 5;
const BEEP_VOLUME: u8 = 50;
const VAT_IDLE: &str = "f_cloning_vat";
const VAT_ACTIVE: &str = "f_cloning_vat_active";
const WOMB: &str = "embryo_empty";
const SAMPLE: &str = "digital_genome_sample";
const SPECIES: &str = "specimen_sample";
const PROGRESS: &str = "specimen_sample_progress";
const NAME: &str = "specimen_name";
const TEMPLATE_PREFIX: &str = "nanofab_template_";
/// Failed incubations leave one of these.
const REMAINS: [&str; 3] = ["arm", "leg", "fetus"];

/// One incubation. BN keeps it on a hidden item inside the vat.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Vat {
    zone: String,
    at: Point,
    finishes_at: u64,
    species: String,
    name: String,
    /// The dice of the outcome, fixed when the vat is loaded.
    seed: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Vats {
    vats: Vec<Vat>,
}

impl Subsystem for Vats {
    fn wave() -> u16 {
        gates::W_MACHINES
    }

    fn pass(world: &mut World<'_>, _start: u64) {
        world.advance_vats();
    }

    fn due(&self) -> Option<u64> {
        self.vats.iter().map(|vat| vat.finishes_at).min()
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(!self.vats.is_empty(), "empty vat record");
        for (i, vat) in self.vats.iter().enumerate() {
            ensure!(
                vat.zone == world.active_zone() || world.zones.parked.contains_key(&vat.zone),
                "unknown vat zone"
            );
            ensure!(
                self.vats[..i]
                    .iter()
                    .all(|v| (&v.zone, v.at) != (&vat.zone, vat.at)),
                "two incubations in one vat"
            );
            ensure!(
                world
                    .map
                    .catalog()
                    .monster_definition(&vat.species)
                    .is_some(),
                "unknown specimen"
            );
            ensure!(
                vat.name.len() <= 1024 && !vat.name.chars().any(char::is_control),
                "invalid specimen name"
            );
        }
        Ok(())
    }
}

fn words(ko: impl Into<String>, en: impl Into<String>) -> Words {
    Words::new(ko, en)
}

fn done(said: Words) -> Result<Finish> {
    Ok(Finish {
        said: vec![said],
        next: None,
    })
}

/// The choice with the text in both languages. BN names are English.
fn choice(pick: impl Into<String>, ko: impl Into<String>, en: impl Into<String>) -> Choice {
    Choice {
        pick: pick.into(),
        label: Some(words(ko, en)),
        ..Choice::default()
    }
}

fn square(target: &Target) -> Option<Point> {
    match *target {
        Target::Square(at) => Some(at),
        _ => None,
    }
}

fn adjacent(a: Point, b: Point) -> bool {
    a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1
}

/// The square itself and its neighbours.
fn around(at: Point) -> impl Iterator<Item = Point> {
    std::iter::once(at).chain(
        crate::Direction::ALL
            .into_iter()
            .filter_map(move |d| at.neighbor(d)),
    )
}

/// The square of the survivor's order, if its furniture or its terrain has
/// this examine action and is in reach on foot.
fn panel(world: &World<'_>, worker: Worker, target: &Target, action: &str) -> Option<Point> {
    let at = square(target)?;
    (worker == Worker::Survivor
        && !world.is_riding()
        && adjacent(world.player, at)
        && world.examine_action(at) == Some(action))
    .then_some(at)
}

/// The furniture there with one of these examine actions.
fn furniture<'a>(
    world: &World<'a>,
    worker: Worker,
    target: &Target,
    actions: &[&str],
) -> Option<(Point, &'a crate::Definition)> {
    let at = square(target)?;
    let furn = world.map.at(at)?.furniture?;
    (worker == Worker::Survivor
        && !world.is_riding()
        && adjacent(world.player, at)
        && furn
            .site
            .examine
            .as_deref()
            .is_some_and(|a| actions.contains(&a)))
    .then_some((at, furn))
}

fn body(world: &World<'_>, panel: Point, flag: &str) -> Option<Point> {
    around(panel).find(|&p| {
        world.map.at(p).is_some_and(|c| {
            c.terrain.flags.contains(flag) || c.furniture.is_some_and(|f| f.flags.contains(flag))
        })
    })
}

impl<'a> World<'a> {
    fn name_of(&self, id: &str) -> String {
        let data = self.map.catalog();
        data.item_kind(id)
            .and_then(|kind| data.definition_for_item(kind))
            .map_or_else(|| id.to_owned(), |def| def.name.clone())
    }

    fn item_var(&self, id: u64, name: &str) -> Option<&str> {
        self.item_state(id)?.vars.get(name).map(String::as_str)
    }

    /// Carried items, and the items inside them.
    fn carried_things(&self) -> Vec<(u64, Item)> {
        let outer: Vec<_> = self
            .instances()
            .filter(|it| it.position.is_none())
            .map(|it| (it.id, it.kind))
            .collect();
        let inner: Vec<_> = outer
            .iter()
            .flat_map(|&(id, _)| self.nested(id).map(|n| (n.id, n.kind)))
            .collect();
        outer.into_iter().chain(inner).collect()
    }

    fn requirement(&self, id: &str) -> Option<Requirements> {
        let recipes = self.map.catalog().recipe_catalog().ok()?;
        recipes.requirements(id).cloned()
    }

    fn has_supplies(&self, needs: &Requirements, batch: u16) -> bool {
        self.map
            .catalog()
            .recipe_catalog()
            .is_ok_and(|r| self.check_requirements(r, needs, batch).is_ok())
    }

    fn spend_supplies(&mut self, needs: &Requirements, batch: u16) -> Result<()> {
        let recipes = self.map.catalog().recipe_catalog()?;
        self.consume_requirements(recipes, needs, batch)?;
        Ok(())
    }

    fn create_at(&mut self, at: Point, id: &str, count: u16) -> Result<u64> {
        let kind = self
            .map
            .catalog()
            .item_kind(id)
            .with_context(|| format!("unknown item {id}"))?;
        self.insert_items(kind, count, Some(at))
    }

    /// The charges of the one pack that BN `item::spawn` makes.
    fn full_charges(&self, id: &str) -> u32 {
        let data = self.map.catalog();
        data.item_kind(id)
            .and_then(|kind| data.definition_for_item(kind))
            .map_or(1, |def| {
                if def.count_by_charges {
                    def.default_charges.max(1).into()
                } else {
                    1
                }
            })
    }

    // --- Nanofabricator -------------------------------------------------

    fn templates(&self) -> Vec<u64> {
        let data = self.map.catalog();
        self.instances()
            .filter(|it| {
                it.position.map_or(true, |p| {
                    let far = self.player.x.abs_diff(p.x).max(self.player.y.abs_diff(p.y));
                    far <= PICKUP_RANGE
                })
            })
            .filter(|it| {
                self.item_var(it.id, "NANOFAB_GROUP_ID").is_some()
                    || self.item_var(it.id, "NANOFAB_ITEM_ID").is_some()
                    || data
                        .definition_for_item(it.kind)
                        .is_some_and(|d| d.flags.contains("NANOFAB_TEMPLATE"))
            })
            .map(|it| it.id)
            .collect()
    }

    /// The things that one template can make. BN draws the group when the
    /// template is created. Without the variables CRT draws it from the
    /// identity of the item, which gives the same answer every time.
    fn template_results(&self, template: u64) -> Vec<String> {
        let data = self.map.catalog();
        let group = self
            .item_var(template, "NANOFAB_GROUP_ID")
            .map(str::to_owned);
        if group.is_none() {
            if let Some(id) = self.item_var(template, "NANOFAB_ITEM_ID") {
                return vec![id.to_owned()];
            }
        }
        let group = group.or_else(|| {
            let groups = data.item_groups.names_starting(TEMPLATE_PREFIX);
            let mut hash = Fingerprint::new();
            hash.record(&(template, self.environment.as_ref().map(|e| e.seed)))
                .ok()?;
            let pick = Random(hash.finish()).below(groups.len().max(1) as u64);
            groups.get(pick as usize).map(|&g| g.to_owned())
        });
        group
            .and_then(|g| data.item_groups.members(&g))
            .unwrap_or_default()
            .into_iter()
            .filter(|id| data.item_kind(id).is_some())
            .collect()
    }

    /// Volume of `count` units in steps of 250 ml, at least one.
    fn nanofab_steps(&self, id: &str, count: u32) -> u16 {
        let data = self.map.catalog();
        let Some(def) = data
            .item_kind(id)
            .and_then(|kind| data.definition_for_item(kind))
        else {
            return 1;
        };
        let volume = def.volume_ml.max(0) as u64;
        let volume = if def.count_by_charges {
            volume * u64::from(count) / u64::from(def.stack_size.max(1))
        } else {
            volume
        };
        (volume / 250).clamp(1, u64::from(u16::MAX)) as u16
    }

    /// BN shows the cost of the volume of the item type, which is a whole
    /// stack of anything that has charges.
    fn nanofab_volume(&self, id: &str) -> u64 {
        let data = self.map.catalog();
        data.item_kind(id)
            .and_then(|kind| data.definition_for_item(kind))
            .map_or(0, |def| def.volume_ml.max(0) as u64 / 250)
    }

    fn dispenses_liquid(&self, id: &str) -> bool {
        let data = self.map.catalog();
        data.item_kind(id)
            .and_then(|kind| data.definition_for_item(kind))
            .is_some_and(|d| d.liquid && d.count_by_charges)
    }

    /// Containers in reach that can accept at least one unit of `liquid_id`,
    /// carried containers before adjacent ground vessels.
    pub fn nanofab_containers(&self, liquid_id: &str) -> Vec<u64> {
        let Some(kind) = self.map.catalog().item_kind(liquid_id) else {
            return Vec::new();
        };
        let load = self.load();
        let mut found: Vec<_> = self
            .instances()
            .filter(|it| {
                it.position.map_or(true, |at| self.can_access_items(at))
                    && !self.worn_armor_ids().any(|worn| worn == it.id)
                    && self.tank_vessel_room(*it, kind, load) > 0
            })
            .collect();
        found.sort_by_key(|it| (it.position.is_some(), it.id));
        found.into_iter().map(|it| it.id).collect()
    }

    /// What the order makes: the item, its amount, material units, and target.
    fn nanofab_order(
        &self,
        order: &Order,
    ) -> Result<(Point, String, u16, u16, Option<u64>), Words> {
        let gone = || words("틀을 사용할 수 없습니다.", "The template is unavailable.");
        let at = panel(self, order.worker, &order.target, "nanofab").ok_or_else(gone)?;
        let spout = body(self, at, "NANOFAB_BODY")
            .ok_or_else(|| words("제작기 본체가 없습니다.", "There is no fabricator body."))?;
        let mut parts = order.pick.splitn(3, '/');
        let (Some(template), Some(result), vessel) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(gone());
        };
        let template: u64 = template.parse().map_err(|_| gone())?;
        if !self.templates().contains(&template)
            || !self.template_results(template).iter().any(|r| r == result)
        {
            return Err(gone());
        }
        let container = match vessel {
            None => None,
            Some(id) => {
                if !self.in_wave(gates::W_NANOFAB_LIQUID) || !self.dispenses_liquid(result) {
                    return Err(gone());
                }
                let id: u64 = id.parse().map_err(|_| gone())?;
                if !self.nanofab_containers(result).contains(&id) {
                    return Err(words(
                        "그 용기를 사용할 수 없습니다.",
                        "That container is unavailable.",
                    ));
                }
                Some(id)
            }
        };
        // A liquid comes in the units asked for, anything else as one pack.
        let (count, charges) = if self.dispenses_liquid(result) {
            let units = match order.answer {
                crate::work::Answer::Amount(n) => u16::try_from(n).unwrap_or(u16::MAX).max(1),
                _ => 1,
            };
            (units, units.into())
        } else {
            (1, self.full_charges(result))
        };
        let steps = self.nanofab_steps(result, charges);
        Ok((spout, result.to_owned(), count, steps, container))
    }

    fn nanofab_needs(&self, steps: u16) -> Result<Requirements, Words> {
        let lack = || {
            let n = 5 * u32::from(steps);
            words(
                format!("현재 없는 재료: {} ({n})", self.name_of("nanomaterial")),
                format!(
                    "These components are missing: {} ({n})",
                    self.name_of("nanomaterial")
                ),
            )
        };
        let needs = self.requirement("nanofabricator").ok_or_else(lack)?;
        if !self.has_supplies(&needs, steps) {
            return Err(lack());
        }
        Ok(needs)
    }

    fn nanoforge_order(
        &self,
        worker: Worker,
        target: &Target,
    ) -> Result<(Point, Requirements), Words> {
        let lack = || {
            words(
                "금속판 1개와 나노 소재 통 5개가 필요합니다.",
                "One sheet metal and 5 nanomaterial canisters are needed.",
            )
        };
        let at = panel(self, worker, target, "nanoforge")
            .and_then(|at| body(self, at, "NANOFORGE_BODY"))
            .ok_or_else(|| words("제련기 본체가 없습니다.", "There is no forge body."))?;
        let needs = self.requirement("superalloy_forge").ok_or_else(lack)?;
        if !self.has_supplies(&needs, 1) {
            return Err(lack());
        }
        Ok((at, needs))
    }

    // --- Cloning vat ----------------------------------------------------

    /// BN `specimen_required_sample_size`: the size class plus one.
    fn sample_size(&self, species: &str) -> u32 {
        self.map
            .catalog()
            .monster_definition(species)
            .map_or(0, |def| def.creature_size() as u32 + 1)
    }

    fn species_name(&self, species: &str, stored: &str) -> String {
        match self.map.catalog().monster_definition(species) {
            Some(def) if !stored.contains(": ") => def.name.clone(),
            _ => stored.to_owned(),
        }
    }

    /// A weighted draw from the `into_group` of the species, BN
    /// `mtype::upgrade_group`.
    fn upgraded(&self, species: &str, rolls: &mut Random) -> Option<String> {
        let data = self.map.catalog();
        let upgrade = data.monster_definition(species)?.life.upgrade.as_ref()?;
        if !upgrade.group {
            return None;
        }
        let members = data.groups.weighted(&upgrade.target);
        let total: u64 = members.iter().map(|&(_, n)| u64::from(n)).sum();
        if total == 0 {
            return None;
        }
        let mut roll = rolls.below(total);
        members
            .into_iter()
            .find(|&(_, n)| {
                let hit = roll < u64::from(n);
                roll = roll.saturating_sub(n.into());
                hit
            })
            .map(|(id, _)| id.to_owned())
    }

    /// A sterile womb without a radio mod, the one in hand first. BN asks
    /// for it in hand, and CRT cannot wield a thing that is no weapon.
    fn womb(&self) -> Option<u64> {
        let sterile = |id: &u64| {
            self.instance(*id)
                .is_some_and(|it| self.item_id(it.kind) == WOMB && it.position.is_none())
                && self.item_state(*id).map_or(true, |s| {
                    !s.faults.contains(FAULT_NONSTERILE) && s.radio_channel.is_none()
                })
        };
        let carried = self.instances().map(|it| it.id);
        self.weapon_instance()
            .into_iter()
            .chain(carried)
            .find(sterile)
    }

    /// DNA in the pack or on an adjacent square, where the genome workstation
    /// puts it.
    fn dna_samples(&self) -> Vec<(u64, String)> {
        self.instances()
            .filter(|it| self.usable_here(it.id, it.position))
            .filter(|it| self.item_id(it.kind) == "dna")
            .filter_map(|it| {
                let species = self.item_var(it.id, SPECIES)?;
                (self.sample_size(species) > 0).then(|| (it.id, species.to_owned()))
            })
            .collect()
    }

    fn vat_of(&self, at: Point) -> Option<&Vat> {
        let zone = self.active_zone();
        self.features
            .cloning_vats
            .as_deref()?
            .vats
            .iter()
            .find(|v| v.zone == zone && v.at == at)
    }

    fn vat_contents(&self, at: Point) -> Vec<u64> {
        self.instances()
            .filter(|it| it.position == Some(at))
            .map(|it| it.id)
            .collect()
    }

    fn set_vat_furniture(&mut self, at: Point, id: &str) -> Result<()> {
        let mut cell = self.map.at(at).context("vat out of bounds")?;
        cell.furniture = Some(
            self.map
                .catalog()
                .furniture(id)
                .context("no vat furniture")?,
        );
        self.edit_site(at, cell);
        Ok(())
    }

    fn remove_vat(&mut self, zone: &str, at: Point) {
        if let Some(state) = self.features.cloning_vats.as_mut() {
            state.vats.retain(|v| v.zone != zone || v.at != at);
            if state.vats.is_empty() {
                self.features.cloning_vats = None;
            }
        }
    }

    fn start_vat(&mut self, at: Point, dna: u64, rolls: &mut Random) -> Result<String> {
        let womb = self.womb().context("no sterile womb")?;
        let (_, species) = self
            .dna_samples()
            .into_iter()
            .find(|&(id, _)| id == dna)
            .context("the sample is gone")?;
        let stored = self.item_var(dna, NAME).unwrap_or_default().to_owned();
        // BN sizes the incubation by the sample, not by what it mutates into.
        let size = u64::from(self.sample_size(&species).max(1));
        let (mut grown, mut name) = (species.clone(), stored);
        if rolls.below(100) + 1 < 90 {
            if let Some(next) = self.upgraded(&species, rolls) {
                name = self.species_name(&next, &next);
                grown = next;
            }
        }
        self.dismiss_item(womb);
        self.consume_material(dna, 1);
        self.set_vat_furniture(at, VAT_ACTIVE)?;
        let finishes_at = self
            .elapsed_moves
            .saturating_add(CLONE_SECONDS * size * u64::from(MOVES_PER_TURN));
        let vat = Vat {
            zone: self.active_zone().to_owned(),
            at,
            finishes_at,
            species: grown,
            name: name.clone(),
            seed: rolls.next(),
        };
        let state = self
            .features
            .cloning_vats
            .get_or_insert_with(Default::default);
        state.vats.push(vat);
        state
            .vats
            .sort_by(|a, b| (&a.zone, a.at.y, a.at.x).cmp(&(&b.zone, b.at.y, b.at.x)));
        Ok(self.species_name(&species, &name))
    }

    /// Finish the vats of the loaded map. A vat whose furniture changed, for
    /// example by a power failure or a blow, has lost its contents.
    fn advance_vats(&mut self) {
        let Some(state) = self.features.cloning_vats.as_deref() else {
            return;
        };
        let zone = self.active_zone().to_owned();
        let now = self.elapsed_moves;
        let ended: Vec<(Vat, bool)> = state
            .vats
            .iter()
            .filter(|v| v.zone == zone)
            .filter_map(|v| {
                let active = self
                    .map
                    .at(v.at)
                    .and_then(|c| c.furniture)
                    .is_some_and(|f| f.id == VAT_ACTIVE);
                (!active || v.finishes_at <= now).then(|| (v.clone(), active))
            })
            .collect();
        for (vat, active) in ended {
            self.remove_vat(&zone, vat.at);
            if active {
                // A full item table leaves an empty vat.
                let _ = self.finish_vat(&vat);
            }
        }
    }

    fn finish_vat(&mut self, vat: &Vat) -> Result<()> {
        self.set_vat_furniture(vat.at, VAT_IDLE)?;
        let mut rolls = Random(vat.seed);
        if rolls.below(100) + 1 < 10 {
            self.spoil_vat(vat.at, &mut rolls)?;
        } else {
            let embryo = self.create_at(vat.at, "embryo", 1)?;
            let name = self.species_name(&vat.species, &vat.name);
            let species = vat.species.clone();
            self.update_item_state(embryo, |state| {
                state.vars.insert("place_monster_override".into(), species);
                state
                    .vars
                    .insert("place_monster_override_name".into(), name);
            })?;
        }
        self.noise(vat.at, BEEP_VOLUME, self.elapsed_moves);
        Ok(())
    }

    /// The remains of a lost incubation: a dirty womb and a part.
    fn spoil_vat(&mut self, at: Point, rolls: &mut Random) -> Result<()> {
        let womb = self.create_at(at, WOMB, 1)?;
        self.update_item_state(womb, |state| {
            state.faults.insert(FAULT_NONSTERILE.into());
        })?;
        self.create_at(at, REMAINS[rolls.below(3) as usize], 1)?;
        Ok(())
    }

    // --- Spider egg sacks -----------------------------------------------

    fn harvest_sack(&mut self, at: Point, species: &str, rolls: &mut Random) -> Result<usize> {
        let empty = self
            .map
            .catalog()
            .furniture("f_egg_sacke")
            .context("no ruptured sack")?;
        let mut cell = self.map.at(at).context("sack out of bounds")?;
        cell.furniture = Some(empty);
        self.edit_site(at, cell);
        let mut spiders = 0;
        if rolls.below(2) == 0 {
            for p in around(at) {
                if rolls.below(3) == 0 && self.release_wild(&HATCHED, p, species).is_ok() {
                    spiders += 1;
                }
            }
        }
        let egg = self
            .map
            .catalog()
            .item_kind("spider_egg")
            .context("no spider egg")?;
        for _ in 0..rolls.below(17) + 4 {
            let keep = spiders == 0 && self.can_store(egg, 1, false);
            self.insert_items(egg, 1, (!keep).then_some(self.player))?;
        }
        Ok(spiders)
    }

    // --- Genome workstation ---------------------------------------------

    /// The genome sample files on the survivor, with their species.
    fn genome_samples(&self) -> Vec<(u64, String)> {
        self.carried_things()
            .into_iter()
            .filter(|&(_, kind)| {
                self.item_definition(kind)
                    .is_some_and(|d| d.flags.contains("GENOME_DRIVE"))
            })
            .filter_map(|(id, _)| Some((id, self.item_var(id, SPECIES)?.to_owned())))
            .collect()
    }

    fn complete_samples(&self) -> Vec<(u64, String)> {
        self.genome_samples()
            .into_iter()
            .filter(|(id, species)| {
                let size = self.sample_size(species);
                let progress = self.item_var(*id, PROGRESS).and_then(|p| p.parse().ok());
                size > 0 && progress.unwrap_or(0) >= size
            })
            .collect()
    }

    /// BN `digital_genome_storage`: a drive or an unencrypted card.
    fn stores_samples(&self, kind: Item) -> bool {
        self.item_definition(kind).is_some_and(|d| {
            d.flags.contains("DIGITAL_STORAGE")
                && !d.flags.contains("DIGITAL_READER")
                && !d.flags.contains("MC_ENCRYPTED")
        })
    }

    /// Carried media that do not yet hold a copy of this sample.
    fn copy_targets(&self, sample: u64) -> Vec<u64> {
        let file = |id| (self.item_var(id, SPECIES), self.item_var(id, PROGRESS));
        self.carried_things()
            .into_iter()
            .filter(|&(id, kind)| {
                self.stores_samples(kind)
                    && id != sample
                    && self
                        .nested(id)
                        .all(|n| n.id != sample && file(n.id) != file(sample))
            })
            .map(|(id, _)| id)
            .collect()
    }

    /// The charges of the workstation, on furniture or in reach as an item.
    fn editor(&self, order: &Order) -> Result<(), Words> {
        let lack = || {
            words(
                "유전체 분석기의 충전량이 부족합니다.",
                "The genome workstation lacks charges.",
            )
        };
        match order.target {
            Target::Square(at) => {
                let tool = self
                    .furniture_tools_for(at, "dna_editor")
                    .into_iter()
                    .find(|_| adjacent(self.player, at))
                    .ok_or_else(lack)?;
                (tool.charges >= EDITOR_CHARGES)
                    .then_some(())
                    .ok_or_else(lack)
            }
            _ => self
                .has_supplies(&editor_charges(), 1)
                .then_some(())
                .ok_or_else(lack),
        }
    }

    fn pay_editor(&mut self, target: &Target) -> Result<()> {
        let Target::Square(at) = *target else {
            return self.spend_supplies(&editor_charges(), 1);
        };
        let tool = self
            .furniture_tools_for(at, "dna_editor")
            .pop()
            .context("the workstation is gone")?;
        let id = self.item_id(tool.item).to_owned();
        self.pay_furniture(at, &id, EDITOR_CHARGES)
    }

    fn instance_kind(&self, id: u64) -> Result<Item> {
        Ok(self.instance(id).context("missing tool")?.kind)
    }

    /// The order's sample and, for a copy, its destination.
    fn editor_order(&self, order: &Order) -> Result<(String, u64, String, u64), Words> {
        let gone = || {
            words(
                "완성된 유전체 표본이 없습니다.",
                "No complete genome sample.",
            )
        };
        let mut parts = order.pick.split('/');
        let action = parts.next().ok_or_else(gone)?;
        let sample: u64 = parts.next().and_then(|p| p.parse().ok()).ok_or_else(gone)?;
        let drive: u64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        let (_, species) = self
            .complete_samples()
            .into_iter()
            .find(|&(id, _)| id == sample)
            .ok_or_else(gone)?;
        self.editor(order)?;
        match action {
            "examine" => {}
            "research" => {
                let data = self.map.catalog();
                let mutates = data
                    .monster_definition(&species)
                    .and_then(|d| d.life.upgrade.as_ref())
                    .is_some_and(|u| u.group && !data.groups.weighted(&u.target).is_empty());
                if !mutates {
                    return Err(words(
                        "이 표본은 더 변이할 수 없습니다.",
                        "No further mutations are possible for this sample.",
                    ));
                }
                if !self.has_supplies(&units(&["mutagen", "biomaterial"]), 1) {
                    return Err(words(
                        "돌연변이원 1과 배양액 1이 필요합니다.",
                        "1 mutagen and 1 growth medium are needed.",
                    ));
                }
            }
            "copy" if self.copy_targets(sample).contains(&drive) => {}
            "dna" => {
                if !self.has_supplies(&units(&["biomaterial"]), 1) {
                    return Err(words(
                        "배양액 1이 필요합니다.",
                        "1 growth medium is needed.",
                    ));
                }
            }
            _ => return Err(gone()),
        }
        Ok((action.to_owned(), sample, species, drive))
    }

    fn edit_genome(&mut self, order: &Order, rolls: &mut Random) -> Result<Words> {
        let (action, sample, species, drive) = self.editor_order(order)?;
        let stored = self.item_var(sample, NAME).unwrap_or_default().to_owned();
        let name = self.species_name(&species, &stored);
        match action.as_str() {
            "examine" => {
                let size = self.sample_size(&species);
                let def = self
                    .map
                    .catalog()
                    .monster_definition(&species)
                    .context("unknown specimen")?;
                let (kg, litres) = (
                    (def.weight_mg as f64 / 1e6).round(),
                    (def.volume_ml as f64 / 1e3).round(),
                );
                let class = ["TINY", "SMALL", "MEDIUM", "LARGE", "HUGE"]
                    .get(size.saturating_sub(1) as usize)
                    .copied()
                    .unwrap_or("UNKNOWN");
                // BN charges nothing to look.
                Ok(words(
                    format!("표본: {name} · 크기 {class} · {kg:.0}kg · {litres:.0}L"),
                    format!("Sample: {name} · size {class} · {kg:.0}kg · {litres:.0}L"),
                ))
            }
            "research" => {
                let next = self
                    .upgraded(&species, rolls)
                    .context("no further mutations")?;
                self.spend_supplies(&units(&["mutagen", "biomaterial"]), 1)?;
                self.pay_editor(&order.target)?;
                if rolls.below(100) + 1 < 80 {
                    return Ok(words(
                        "연구 결과 아무 성과도 없었습니다.",
                        "The research produced no result.",
                    ));
                }
                let size = self.sample_size(&next).to_string();
                let found = self.species_name(&next, &next);
                let (id, label) = (next.clone(), found.clone());
                self.update_item_state(sample, |state| {
                    state.vars.insert(SPECIES.into(), id);
                    state.vars.insert(PROGRESS.into(), size);
                    state.vars.insert(NAME.into(), label);
                    state.vars.remove("DIGITAL_FILE_ID");
                })?;
                Ok(words(
                    format!("생존 가능한 {found} 표본을 만들었습니다!"),
                    format!("The research produced a viable {found} sample!"),
                ))
            }
            "copy" => {
                let vars: BTreeMap<String, String> = self
                    .item_state(sample)
                    .map(|s| s.vars.clone())
                    .unwrap_or_default();
                self.pay_editor(&order.target)?;
                let copy = self.create_at(self.player, SAMPLE, 1)?;
                self.update_item_state(copy, |state| state.vars = vars)?;
                self.nest(copy, drive);
                Ok(words(
                    "유전체 표본 파일을 복사했습니다.",
                    "You copy the genome sample file.",
                ))
            }
            _ => {
                self.spend_supplies(&units(&["biomaterial"]), 1)?;
                self.pay_editor(&order.target)?;
                let kind = self.map.catalog().item_kind("dna").context("no DNA")?;
                let dna = *self.place_loose_liquid(self.player, kind, 1, None)?.start();
                let label = stored.clone();
                self.update_item_state(dna, |state| {
                    state.vars.insert(SPECIES.into(), species);
                    state.vars.insert(NAME.into(), label);
                })?;
                Ok(words(
                    format!("{name} DNA를 만들었습니다."),
                    format!("You produce a unit of {name} DNA."),
                ))
            }
        }
    }
}

fn units(ids: &[&str]) -> Requirements {
    Requirements {
        components: ids
            .iter()
            .map(|&id| {
                vec![Component {
                    id: id.to_owned(),
                    count: 1,
                    recoverable: false,
                }]
            })
            .collect(),
        ..Requirements::default()
    }
}

fn editor_charges() -> Requirements {
    Requirements {
        tools: vec![vec![Component {
            id: "dna_editor".to_owned(),
            count: EDITOR_CHARGES as i32,
            recoverable: false,
        }]],
        ..Requirements::default()
    }
}

pub(super) const NANOFAB: Job = Job {
    id: "nanofab",
    wave: gates::W_MACHINES,
    name: ("나노 제작기 가동", "Use the nanofabricator"),
    choices: |world, worker, target| {
        let Some(at) = panel(world, worker, target, "nanofab") else {
            return Vec::new();
        };
        if body(world, at, "NANOFAB_BODY").is_none() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for template in world.templates() {
            for result in world.template_results(template) {
                let name = world.name_of(&result);
                let cost = 5 * world
                    .nanofab_volume(&result)
                    .clamp(1, u64::from(u32::MAX) / 5);
                let text = format!("{name} [{cost}]");
                let liquid = world.dispenses_liquid(&result);
                let mut row = choice(format!("{template}/{result}"), text.clone(), text.clone());
                if liquid {
                    row.ask = Ask::Amount { most: 10_000 };
                }
                out.push(row);
                if liquid && world.in_wave(gates::W_NANOFAB_LIQUID) {
                    for container in world.nanofab_containers(&result) {
                        let mut into = choice(
                            format!("{template}/{result}/{container}"),
                            text.clone(),
                            text.clone(),
                        );
                        into.ask = Ask::Amount { most: 10_000 };
                        out.push(into);
                    }
                }
            }
        }
        out
    },
    plan: |world, order| {
        let (_, _, _, steps, _) = world.nanofab_order(order)?;
        world.nanofab_needs(steps)?;
        Ok(Plan::default())
    },
    finish: |world, work| {
        let (spout, result, count, steps, container) = world.nanofab_order(&work.order)?;
        let needs = world.nanofab_needs(steps)?;
        world.spend_supplies(&needs, steps)?;
        let mut spilled = 0u16;
        let mut poured = 0u16;
        let mut vessel_name = None;
        let made = if world.dispenses_liquid(&result) {
            let kind = world
                .map
                .catalog()
                .item_kind(&result)
                .context("unknown liquid")?;
            if let Some(id) = container {
                let host = world.instance(id).context("the container is gone")?;
                vessel_name = Some(world.name_of(world.item_id(host.kind)).to_owned());
                let room = world.tank_vessel_room(host, kind, world.load());
                poured = count.min(room);
                if poured > 0 {
                    world.add_liquid(id, kind, poured)?;
                }
                spilled = count - poured;
                if spilled > 0 {
                    world.place_loose_liquid(spout, kind, spilled, None)?;
                }
            } else {
                world.place_loose_liquid(spout, kind, count, None)?;
            }
            None
        } else {
            Some(world.create_at(spout, &result, count)?)
        };
        if let Some(id) = made {
            world.fit_new_garment(id);
        }
        world.refresh_senses();
        let name = world.name_of(&result);
        let msg = match (vessel_name, poured, spilled) {
            (Some(vessel), n, 0) => words(
                format!("{name} {n}개를 {vessel}에 담았습니다."),
                format!("The fabricator dispenses {n} {name} into {vessel}."),
            ),
            (Some(vessel), n, rest) if n > 0 => words(
                format!("{name} {n}개를 {vessel}에 담고 남은 {rest}개를 바닥에 쏟았습니다."),
                format!(
                    "The fabricator dispenses {n} {name} into {vessel} and spills {rest} on the floor."
                ),
            ),
            _ => words(
                format!("{name}이(가) 만들어졌습니다."),
                format!("The fabricator dispenses: {name}."),
            ),
        };
        done(msg)
    },
    ..Job::PLAIN
};

pub(super) const NANOFORGE: Job = Job {
    id: "nanoforge",
    wave: gates::W_MACHINES,
    name: ("초합금 제련기 가동", "Use the superalloy forge"),
    choices: |world, worker, target| {
        super::pry::only(
            panel(world, worker, target, "nanoforge")
                .is_some_and(|at| body(world, at, "NANOFORGE_BODY").is_some()),
        )
    },
    plan: |world, order| {
        world.nanoforge_order(order.worker, &order.target)?;
        Ok(Plan::default())
    },
    finish: |world, work| {
        let (spout, needs) = world.nanoforge_order(work.order.worker, &work.order.target)?;
        world.spend_supplies(&needs, 1)?;
        world.create_at(spout, "alloy_sheet", 1)?;
        world.refresh_senses();
        done(words(
            "초합금 판이 만들어졌습니다.",
            "The forge produces a superalloy sheet.",
        ))
    },
    ..Job::PLAIN
};

const VAT_EXAMINE: &[&str] = &["cloning_vat_examine"];

pub(super) const VAT_START: Job = Job {
    id: "cloning_vat_start",
    wave: gates::W_MACHINES,
    name: ("배양 시작", "Begin incubation"),
    choices: |world, worker, target| {
        let Some((at, furn)) = furniture(world, worker, target, VAT_EXAMINE) else {
            return Vec::new();
        };
        if furn.id != VAT_IDLE || !world.vat_contents(at).is_empty() {
            return Vec::new();
        }
        let samples = world.dna_samples();
        if samples.is_empty() {
            return vec![Choice::default()];
        }
        samples
            .into_iter()
            .map(|(id, species)| {
                let stored = world.item_var(id, NAME).unwrap_or_default();
                let name = world.species_name(&species, stored);
                let hours = 12 * world.sample_size(&species);
                choice(
                    id.to_string(),
                    format!("{name} [{hours}시간]"),
                    format!("{name} [{hours} hours]"),
                )
            })
            .collect()
    },
    plan: |world, order| {
        let ready = order
            .pick
            .parse::<u64>()
            .ok()
            .is_some_and(|dna| world.dna_samples().iter().any(|&(id, _)| id == dna));
        if !ready || world.womb().is_none() {
            return Err(words(
                "살균된 인공 자궁과 DNA가 있어야 합니다.",
                "You need a sterilized artificial womb and DNA.",
            ));
        }
        Ok(Plan {
            moves: LOAD_MOVES,
            note: None,
        })
    },
    check: |_, _| Ok(()),
    finish: |world, work: &mut Work| {
        let (at, furn) = furniture(world, work.order.worker, &work.order.target, VAT_EXAMINE)
            .context("the vat is gone")?;
        ensure!(furn.id == VAT_IDLE, "the vat is busy");
        let dna = work.order.pick.parse().context("invalid sample")?;
        let name = world.start_vat(at, dna, &mut work.rolls)?;
        done(words(
            format!("{name}의 급속 배양이 시작됩니다."),
            format!("The vat begins its rapid incubation: {name}."),
        ))
    },
    ..Job::PLAIN
};

pub(super) const VAT_CANCEL: Job = Job {
    id: "cloning_vat_cancel",
    wave: gates::W_MACHINES,
    name: (
        "배양 취소 (표본이 죽습니다)",
        "Cancel incubation (kills the specimen)",
    ),
    choices: |world, worker, target| {
        let Some(vat) =
            furniture(world, worker, target, VAT_EXAMINE).and_then(|(at, _)| world.vat_of(at))
        else {
            return Vec::new();
        };
        let left = vat.finishes_at.saturating_sub(world.elapsed_moves) / u64::from(MOVES_PER_TURN);
        let (h, m) = (left / 3600, left % 3600 / 60);
        vec![choice(
            "",
            format!("남은 시간 {h}시간 {m}분"),
            format!("{h}h {m}m left"),
        )]
    },
    finish: |world, work: &mut Work| {
        let at = square(&work.order.target).context("the vat is a square")?;
        ensure!(world.vat_of(at).is_some(), "the vat is not active");
        let zone = world.active_zone().to_owned();
        world.remove_vat(&zone, at);
        world.set_vat_furniture(at, VAT_IDLE)?;
        world.spoil_vat(at, &mut work.rolls)?;
        world.noise(at, BEEP_VOLUME, world.elapsed_moves);
        done(words("배양을 중단했습니다.", "You cancel the incubation."))
    },
    ..Job::PLAIN
};

pub(super) const VAT_TAKE: Job =
    Job {
        id: "cloning_vat_take",
        wave: gates::W_MACHINES,
        name: ("내용물 꺼내기", "Get contents"),
        choices: |world, worker, target| {
            super::pry::only(furniture(world, worker, target, VAT_EXAMINE).is_some_and(
                |(at, furn)| furn.id == VAT_IDLE && !world.vat_contents(at).is_empty(),
            ))
        },
        finish: |world, work| {
            let (at, _) = furniture(world, work.order.worker, &work.order.target, VAT_EXAMINE)
                .context("the vat is gone")?;
            let to = world.player;
            for id in world.vat_contents(at) {
                world.move_blast_item(id, to);
            }
            world.refresh_senses();
            done(words(
                "배양 탱크의 내용물을 꺼냈습니다.",
                "You take the contents out of the vat.",
            ))
        },
        ..Job::PLAIN
    };

const SACKS: &[&str] = &["egg_sackbw", "egg_sackcs", "egg_sackws"];

/// A spiderling released when the survivor harvests an egg sack.
pub(in crate::world) static HATCHED: BirthCause = BirthCause {
    name: "spider_egg_sack",
    wave: gates::W_MACHINES,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none()
            && birth.side == Side::Wild
            && SACKS.iter().any(|sack| spider(sack) == birth.kind)
    },
    shape: |_, _| {},
};

fn spider(examine: &str) -> &'static str {
    match examine {
        "egg_sackbw" => "mon_spider_widow_giant_s",
        "egg_sackcs" => "mon_spider_cellar_giant_s",
        _ => "mon_spider_web_s",
    }
}

pub(super) const EGG_SACK: Job = Job {
    id: "egg_sack",
    wave: gates::W_MACHINES,
    name: ("알주머니 거두기", "Harvest the egg sack"),
    choices: |world, worker, target| {
        super::pry::only(furniture(world, worker, target, SACKS).is_some())
    },
    finish: |world, work: &mut Work| {
        let (at, furn) = furniture(world, work.order.worker, &work.order.target, SACKS)
            .context("the sack is gone")?;
        let examine = furn.site.examine.as_deref().unwrap_or_default();
        let spiders = world.harvest_sack(at, spider(examine), &mut work.rolls)?;
        world.refresh_senses();
        done(if spiders == 0 {
            words("거미알을 거뒀습니다.", "You harvest the spider eggs.")
        } else {
            words(
                "알주머니에서 새끼 거미가 튀어나옵니다!",
                "Spiderlings burst from the egg sack!",
            )
        })
    },
    ..Job::PLAIN
};

pub(super) const GENOME: Job = Job {
    id: "dna_editor",
    wave: gates::W_MACHINES,
    name: ("게놈 샘플 분석", "Inspect genome samples"),
    choices: |world, worker, target| {
        if worker != Worker::Survivor {
            return Vec::new();
        }
        let is_editor = match *target {
            Target::Square(at) => {
                adjacent(world.player, at)
                    && !world.is_riding()
                    && !world.furniture_tools_for(at, "dna_editor").is_empty()
            }
            Target::Item(id) => world.instance(id).is_some_and(|it| {
                world.item_definition(it.kind).is_some_and(|d| {
                    d.use_actions.contains("dna_editor")
                        || d.uses.values().any(|u| u.action == "dna_editor")
                })
            }),
            _ => false,
        };
        if !is_editor {
            return Vec::new();
        }
        let samples = world.complete_samples();
        if samples.is_empty() {
            return vec![Choice::default()];
        }
        let mut out = Vec::new();
        for (id, species) in samples {
            let stored = world.item_var(id, NAME).unwrap_or_default();
            let name = world.species_name(&species, stored);
            for (action, ko, en) in [
                ("examine", "조사", "examine"),
                ("research", "변이 연구", "research upgrade"),
                ("dna", "DNA 만들기", "produce DNA"),
            ] {
                out.push(choice(
                    format!("{action}/{id}"),
                    format!("{name} · {ko}"),
                    format!("{name} · {en}"),
                ));
            }
            for drive in world.copy_targets(id) {
                let to = world
                    .instance_kind(drive)
                    .map_or_else(|_| String::new(), |k| world.name_of(world.item_id(k)));
                out.push(choice(
                    format!("copy/{id}/{drive}"),
                    format!("{name} · {to}에 복사"),
                    format!("{name} · copy to {to}"),
                ));
            }
        }
        out
    },
    plan: |world, order| {
        world.editor_order(order)?;
        Ok(Plan::default())
    },
    finish: |world, work: &mut Work| {
        let said = world.edit_genome(&work.order, &mut work.rolls)?;
        world.refresh_senses();
        done(said)
    },
    ..Job::PLAIN
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Wave};
    use serde_json::json;

    /// What: `copy_targets` excludes `MC_ENCRYPTED` storage devices while
    /// offering unencrypted ones. Why: BN `digital_genome_storage` forbids
    /// copying genome samples onto encrypted drives. How: load a synthetic
    /// catalog with one plain and one `MC_ENCRYPTED` `DIGITAL_STORAGE` drive.
    #[test]
    fn copy_targets_excludes_encrypted_drives() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"GENERIC","id":"digital_genome_sample","name":"sample","volume":"1 ml","weight":"1 g","symbol":"*","flags":["GENOME_DRIVE"]},
                {"type":"GENERIC","id":"plain_drive","name":"plain","volume":"10 ml","weight":"10 g","symbol":"*","flags":["DIGITAL_STORAGE"]},
                {"type":"GENERIC","id":"locked_drive","name":"locked","volume":"10 ml","weight":"10 g","symbol":"*","flags":["DIGITAL_STORAGE","MC_ENCRYPTED"]},
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let sample = w
            .give_starting_item(data.item_kind("digital_genome_sample").unwrap())
            .unwrap();
        let plain = w
            .give_starting_item(data.item_kind("plain_drive").unwrap())
            .unwrap();
        let locked = w
            .give_starting_item(data.item_kind("locked_drive").unwrap())
            .unwrap();
        let targets = w.copy_targets(sample);
        assert!(targets.contains(&plain));
        assert!(!targets.contains(&locked));
    }
}
