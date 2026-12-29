//! Reversible crafts keep the actual inputs of each physical copy. A
//! charge-counted output may merge with another stack, so BN skips it.
use super::{own_state::OwnState, World};
use crate::{
    character::StartingItem,
    crafting::{Consumption, Recipe, RecipeCatalog, Usage},
    world::{gates, Marks},
    Catalog, Item, Point,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::items) struct History {
    recipe: String,
    parts: Vec<Vec<Part>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Part {
    pub(super) kind: String,
    pub(super) count: u32,
    pub(super) recoverable: bool,
    damage: u32,
    charges: Option<u32>,
    /// BN freezes each component's rot while it belongs to the result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) age_seconds: Option<i128>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prior: Option<History>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) alterations: Option<crate::crafting::Alterations>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    own: Option<Box<OwnState>>,
}

impl Part {
    /// The poison and flags that this ingredient can hand to a product. BN
    /// asks its own flags and those of its type.
    pub(super) fn taint(&self, data: &Catalog) -> (i32, Marks) {
        let (poison, mut marks) = self
            .own
            .as_ref()
            .map_or_else(Default::default, |own| own.taint());
        if let Some(def) = data.item_definition(&self.kind) {
            marks.hidden_poison |= def.flags.contains("HIDDEN_POISON");
            marks.hidden_hallu |= def.flags.contains("HIDDEN_HALLU");
        }
        (poison, marks)
    }

    pub(super) fn plain(kind: String, count: u32) -> Self {
        Self {
            kind,
            count,
            recoverable: true,
            damage: 0,
            charges: None,
            age_seconds: None,
            prior: None,
            alterations: None,
            own: None,
        }
    }
    /// Whether the records that this part and its own parts name are kept.
    pub(super) fn sound_media(&self, w: &World) -> bool {
        let own = self.own.as_ref().and_then(|own| own.medium_origin());
        let mut prior = self.prior.iter().flat_map(|h| h.parts.iter().flatten());
        own.map_or(true, |origin| w.keeps_records(origin)) && prior.all(|p| p.sound_media(w))
    }

    /// Take `count` charges of this stack as a part of their own.
    pub(super) fn split(&mut self, count: u32) -> Self {
        self.count -= count;
        Self {
            count,
            ..self.clone()
        }
    }
    /// The parts that one row of an unfinished item stands for. None when a
    /// job cannot hold the row: it has something inside it, or a state that
    /// an ingredient may not have.
    pub(super) fn from_gear(world: &World<'_>, gear: &StartingItem) -> Option<Vec<Self>> {
        let empty = gear.container.is_none()
            && gear.contents.is_empty()
            && gear.ammo.is_none()
            && gear.magazine.is_none()
            && gear.gun_mods.is_empty()
            && gear.mission_uid.is_none();
        let plain_state = gear.native.as_ref().map_or(true, |s| {
            s.conjured.is_none()
                && s.fuse.is_none()
                && s.magazine.is_none()
                && s.corpse.is_none()
                && s.craft.is_none()
                && s.running.is_none()
        });
        if !empty || !plain_state || gear.count == 0 {
            return None;
        }
        let data = world.map().catalog();
        let kind = data.item_kind(&gear.id)?;
        let def = data.definition_for_item(kind)?;
        let spoils = data.food_stats(kind).is_some_and(|s| s.spoils_seconds > 0);
        let mut part = Self::plain(gear.id.clone(), 1);
        part.age_seconds = (spoils && world.ingredient_age_enabled())
            .then(|| i128::from(gear.rot_seconds.unwrap_or(0)));
        part.own = OwnState::of_gear(gear);
        if !def.count_by_charges {
            part.damage = gear.damage.unwrap_or(0).min(world.damage_limit(kind));
            part.charges = gear.charges.and_then(|n| match def.battery {
                Some(cell) => Some(n.min(cell.capacity)),
                None => (def.tool_capacity > 0).then(|| n.min(def.tool_capacity)),
            });
            part.alterations = gear
                .alterations
                .filter(|&a| world.valid_alterations(kind, part.damage, a));
        }
        // Before the copies, so that a refused state is not copied first.
        if let Some(own) = &part.own {
            own.validate(world, kind, part.charges).ok()?;
        }
        let mut parts = Vec::new();
        if def.count_by_charges {
            let each = gear
                .charges
                .unwrap_or(u32::from(def.default_charges.max(1)));
            let mut left = gear.count.checked_mul(each).filter(|&n| n > 0)?;
            while left > 0 {
                let count = left.min(u32::from(u16::MAX));
                parts.push(Self {
                    count,
                    ..part.clone()
                });
                left -= count;
            }
        } else {
            let copies = u16::try_from(gear.count).ok()?;
            parts.resize(usize::from(copies), part);
        }
        Some(parts)
    }

    pub(super) fn drop_part(self, world: &mut World, pos: Point, ids: &mut Vec<u64>) -> Result<()> {
        let start = ids.len();
        world.make_aged_product(
            &self.kind,
            self.count,
            pos,
            None,
            self.age_seconds.unwrap_or_default(),
            ids,
        )?;
        if self.charges.is_some()
            || self.damage != 0
            || self.prior.is_some()
            || self.alterations.is_some()
        {
            ensure!(ids.len() == start + 1, "unexpected component split");
            let id = ids[start];
            let item = world.items.isolate(id);
            item.damage = self.damage;
            if let Some(n) = self.charges {
                item.stored_charges = Some(n);
            }
            if let Some(altered) = self.alterations {
                world.items.alterations.insert(id, altered);
            }
            if let Some(entry) = self.prior {
                world.items.provenance.insert(id, entry);
            }
        }
        if let Some(own) = &self.own {
            world.return_own_state(&ids[start..], own);
        }
        Ok(())
    }

    /// Check the parts of one component group, which all have one kind.
    /// `depth` counts the crafts around the histories of these parts.
    pub(super) fn validate_group(
        group: &[Self],
        w: &World,
        recipes: &RecipeCatalog,
        depth: u8,
    ) -> Result<()> {
        let first = group.first().context("missing crafted ingredient")?;
        let data = w.map().catalog();
        let kind = data
            .item_kind(&first.kind)
            .context("missing saved component")?;
        let def = data
            .definition_for_item(kind)
            .context("invalid saved component")?;
        // Before wave 2 a part with other wear cannot enter a reversible craft.
        let max_damage = if w.in_wave(2) {
            w.damage_limit(kind)
        } else {
            w.repair_limit(kind)
        };
        let lifetime = data
            .food_stats(kind)
            .map(|s| s.spoils_seconds)
            .filter(|&seconds| seconds > 0 && w.ingredient_age_enabled())
            // An unfinished item of BN can hold rotten food. A clamp would
            // make it fresh again when it comes back.
            .map(|seconds| {
                if w.in_wave(gates::B_CRAFT_IN_PROGRESS_RESUME) {
                    i32::MAX as u64
                } else {
                    seconds
                }
            });
        for part in group {
            ensure!(
                match (lifetime, part.age_seconds) {
                    (Some(limit), Some(age)) => {
                        (w.minimum_food_rot()..=i128::from(limit)).contains(&age)
                    }
                    (None, None) => true,
                    _ => false,
                },
                "invalid crafted component age"
            );
            ensure!(
                part.kind == first.kind
                    && part.recoverable == first.recoverable
                    && part.count > 0
                    && if def.count_by_charges
                        && !(def.stackable
                            && part.count == 1
                            && w.in_wave(crate::world::gates::ITEMS_GUN_UPKEEP_WEAPONS))
                    {
                        part.count <= u32::from(u16::MAX)
                            && part.damage == 0
                            && part.charges.is_none()
                            && part.prior.is_none()
                    } else {
                        part.count == 1
                            && part.damage <= max_damage
                            && match (part.charges, def.battery) {
                                (Some(n), Some(b)) => n <= b.capacity,
                                (Some(n), None) => def.tool_capacity > 0 && n <= def.tool_capacity,
                                (None, None) => true,
                                _ => false,
                            }
                    },
                "invalid crafted component state"
            );
            if let Some(altered) = part.alterations {
                ensure!(
                    w.valid_alterations(kind, part.damage, altered),
                    "invalid altered component"
                );
            }
            if let Some(own) = &part.own {
                own.validate(w, kind, part.charges)?;
            }
            if let Some(prior) = &part.prior {
                prior.validate(w, recipes, &part.kind, depth)?;
            }
        }
        Ok(())
    }
}

impl History {
    pub(in crate::world::items) fn validate(
        &self,
        w: &World,
        recipes: &RecipeCatalog,
        name: &str,
        depth: u8,
    ) -> Result<()> {
        let recipe = recipes
            .get(&self.recipe)
            .context("missing original recipe")?;
        let data = w.map().catalog();
        let kinds = data.item_kind(&recipe.result).zip(data.item_kind(name));
        let same =
            recipe.result == name || kinds.is_some_and(|(made, now)| w.can_become(made, now));
        ensure!(
            depth < 12
                && same
                && w.keeps_components(recipes, recipe)
                && self.parts.len() == recipe.requirements.components.len(),
            "invalid recipe history"
        );
        for (group, options) in self.parts.iter().zip(&recipe.requirements.components) {
            let first = group.first().context("missing crafted ingredient")?;
            let qty = group
                .iter()
                .try_fold(0u32, |n, p| n.checked_add(p.count))
                .context("component overflow")?;
            ensure!(
                options.iter().any(|o| o.id == first.kind
                    && o.count > 0
                    && o.count as u32 == qty
                    && o.recoverable == first.recoverable),
                "invalid crafted quantity or alternative"
            );
            Part::validate_group(group, w, recipes, depth + 1)?;
        }
        Ok(())
    }

    /// The inputs as BN stores them: a whole object, or one stack for all
    /// charges of a component group. `UNRECOVERABLE` inputs are included.
    pub(super) fn pieces(&self, w: &World) -> Vec<Vec<Part>> {
        let mut pieces = Vec::new();
        for group in &self.parts {
            let stacked = group.first().is_some_and(|p| {
                w.map()
                    .catalog()
                    .item_definition(&p.kind)
                    .is_some_and(|d| d.count_by_charges)
            });
            if stacked {
                pieces.push(group.clone());
            } else {
                pieces.extend(group.iter().map(|p| vec![p.clone()]));
            }
        }
        pieces
    }

    /// Every input kind of this craft and of the crafts inside it.
    pub(super) fn kinds<'a>(&'a self, names: &mut Vec<&'a str>) {
        for part in self.parts.iter().flatten() {
            names.push(&part.kind);
            if let Some(prior) = &part.prior {
                prior.kinds(names);
            }
        }
    }

    pub(super) fn recoverable(&self, w: &World) -> Vec<Part> {
        self.parts
            .iter()
            .flatten()
            .filter(|p| {
                p.recoverable
                    && w.map()
                        .catalog()
                        .item_definition(&p.kind)
                        .is_some_and(|d| !d.flags.contains("UNRECOVERABLE"))
            })
            .cloned()
            .collect()
    }
}

impl World<'_> {
    pub fn crafted_from(&self, id: u64) -> Option<&str> {
        self.items.provenance.get(&id).map(|h| h.recipe.as_str())
    }
    pub(in crate::world) fn repair_limit(&self, kind: Item) -> u32 {
        self.wreck_limit(kind).unwrap_or_else(|| {
            self.weapon_durability(kind)
                .map_or(0, |d| d.max_damage)
                .max(self.armor_profile(kind).map_or(0, |a| a.max_damage))
        })
    }
    pub(super) fn keeps_components(&self, recipes: &RecipeCatalog, recipe: &Recipe) -> bool {
        recipes.reversible.contains(&recipe.id)
            && !recipe.flags.contains("NUTRIENT_OVERRIDE")
            && !recipe.requirements.components.is_empty()
            && recipe.output(self.map().catalog(), 1).is_ok_and(|n| n == 1)
            && self
                .map()
                .catalog()
                .item_definition(&recipe.result)
                .is_some_and(|d| !d.count_by_charges)
    }

    /// The history of each product, when BN keeps one for this recipe.
    pub(super) fn component_history(
        &self,
        recipes: &RecipeCatalog,
        recipe: &Recipe,
        batch: u16,
        usage: &Consumption,
    ) -> Result<Option<Vec<History>>> {
        if self.items.workshop.is_none() || !self.keeps_components(recipes, recipe) {
            return Ok(None);
        }
        let groups: Vec<_> = self
            .chosen_parts(recipe, batch, usage)?
            .into_iter()
            .map(|(_, parts)| parts)
            .collect();
        self.divide_parts(recipes, recipe, batch, &groups)
    }

    /// The physical inputs of each component group and the number of the
    /// alternative that the planner chose. Read them before they are spent.
    pub(super) fn chosen_parts(
        &self,
        recipe: &Recipe,
        batch: u16,
        usage: &Consumption,
    ) -> Result<Vec<(usize, Vec<Part>)>> {
        let mut inputs = usage.components.iter().peekable();
        let mut groups = Vec::new();
        for options in &recipe.requirements.components {
            let next = inputs.peek().context("missing craft input")?;
            let choice = options
                .iter()
                .position(|x| x.id == next.kind && x.recoverable == next.recoverable)
                .context("unknown selected component")?;
            let mut left = u32::try_from(options[choice].count)?
                .checked_mul(u32::from(batch))
                .context("component count overflow")?;
            let mut parts = Vec::new();
            while left > 0 {
                let used = inputs.next().context("missing physical component")?;
                left = left
                    .checked_sub(used.count)
                    .context("excess physical component")?;
                parts.push(self.spent_part(used)?);
            }
            groups.push((choice, parts));
        }
        ensure!(inputs.next().is_none(), "unexpected additional input");
        Ok(groups)
    }

    pub(super) fn spent_part(&self, used: &Usage) -> Result<Part> {
        let def = self
            .map()
            .catalog()
            .item_definition(&used.kind)
            .context("missing component definition")?;
        let mut part = Part::plain(used.kind.clone(), used.count);
        part.recoverable = used.recoverable;
        part.age_seconds = self.ingredient_rot(used).map(|rot| rot.seconds);
        // Liquids never come back.
        part.own = if def.liquid {
            // Only the hidden flags of a liquid pass on.
            OwnState::of_taint(self.taint_of(used.id))
                .filter(|_| self.in_wave(crate::world::gates::B_TAINTED_FOOD))
        } else {
            self.own_state(used.id)
        };
        // BN keeps the wear of a stack that stays one object, such as a stick.
        let worn_stack = def.stackable
            && used.count == 1
            && self.in_wave(crate::world::gates::ITEMS_GUN_UPKEEP_WEAPONS);
        if worn_stack {
            let (_, source) = self
                .items
                .batch(used.id)
                .context("missing physical input")?;
            part.damage = source.damage;
            part.alterations = self.items.alterations.get(&used.id).copied();
        }
        if !def.count_by_charges {
            let (_, source) = self
                .items
                .batch(used.id)
                .context("missing physical input")?;
            part.damage = source.damage;
            part.charges = source.stored_charges;
            part.prior = self.items.provenance.get(&used.id).cloned();
            part.alterations = self.items.alterations.get(&used.id).copied();
        }
        Ok(part)
    }

    /// Match set_components. Whole objects go to successive results in
    /// reverse order. Charge remainders rotate through the batch.
    pub(super) fn divide_parts(
        &self,
        recipes: &RecipeCatalog,
        recipe: &Recipe,
        batch: u16,
        groups: &[Vec<Part>],
    ) -> Result<Option<Vec<History>>> {
        if self.items.workshop.is_none() || !self.keeps_components(recipes, recipe) {
            return Ok(None);
        }
        let size = usize::from(batch);
        let mut outputs = vec![
            History {
                recipe: recipe.id.clone(),
                parts: Vec::new()
            };
            size
        ];
        let (mut offset, mut remainder) = (0usize, 0usize);
        for parts in groups {
            for entry in &mut outputs {
                entry.parts.push(Vec::new());
            }
            for part in parts {
                let def = self
                    .map()
                    .catalog()
                    .item_definition(&part.kind)
                    .context("missing component definition")?;
                if def.count_by_charges {
                    let div = part.count / u32::from(batch);
                    let rem = (part.count % u32::from(batch)) as usize;
                    for (i, output) in outputs.iter_mut().enumerate() {
                        let n = div + u32::from((i + size - remainder) % size < rem);
                        if n > 0 {
                            output.parts.last_mut().unwrap().push(Part {
                                count: n,
                                ..part.clone()
                            });
                        }
                    }
                    remainder = (remainder + rem) % size;
                } else {
                    outputs[offset].parts.last_mut().unwrap().push(part.clone());
                    offset = (offset + size - 1) % size;
                }
            }
        }
        for h in &outputs {
            h.validate(self, recipes, &recipe.result, 0)?;
        }
        Ok(Some(outputs))
    }
}
