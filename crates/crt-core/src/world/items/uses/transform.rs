//! iuse_transform: the item becomes another type and stays the same object.
//!
//! Its id, damage, contents, attachments, fit, history and `NativeItemState`
//! remain. Items that burn or count down after the change need rules of their
//! own, so the menu does not offer those transformations. The same holds for a
//! type that only time brings further, like a lit kiln.
use super::{UseDenial, UseReport, Used, World};
use crate::{
    crafting::{Quality, Requirements},
    world::items::active::{is_tool, ToolEffect},
    world::items::{ammunition::Load, Item},
    SetTransform, SetTransformed, Transform, UseRule,
};

impl<'a> World<'a> {
    /// The new type, unless this transformation needs a rule that CRT does
    /// not have. That depends on the two types alone, not on the situation.
    pub(super) fn transform_target(&self, from: Item, rule: &Transform) -> Option<Item> {
        let data = self.map.catalog();
        let to = data.item_kind(&rule.target)?;
        let (old, new) = (self.item_definition(from)?, self.item_definition(to)?);
        let running = rule.active || rule.set_timer || rule.countdown > 0;
        let running = running && !self.active_tools_enabled();
        let counted = [(from, old), (to, new)].into_iter().any(|(kind, def)| {
            def.count_by_charges || def.battery.is_some() || data.food_stats(kind).is_some()
        });
        // The charges of a bomb are its fuse, however many the type can hold.
        let bomb = self.arms(to);
        // BN puts these charges into the gun, together with its usual parts.
        let loaded = match (&rule.target_ammo, rule.target_charges) {
            (Some(ammo), Some(_)) => {
                self.ranged_enabled()
                    && data.item_kind(ammo).is_some()
                    && data.gun_stats(from).is_none()
                    && data.gun_stats(to).is_some_and(|gun| gun.integral())
            }
            (None, Some(_)) if bomb => true,
            (None, Some(n)) => data.gun_stats(to).is_none() && n <= new.tool_capacity,
            (_, None) => true,
        };
        let known = rule.container.is_none() && (bomb || rule.random_charges.is_empty());
        let stuck = new
            .uses
            .values()
            .any(|next| next.action == "delayed_transform" && self.use_rule(next).is_none());
        (!running && !counted && loaded && known && !stuck).then_some(to)
    }

    /// Why the new type cannot be left running, if the use would do that.
    pub(super) fn refused_effect(&self, to: Item, rule: &Transform) -> Option<ToolEffect> {
        if !self.active_tools_enabled() {
            return None;
        }
        if rule.active && self.arms(to) {
            return None;
        }
        if rule.set_timer || rule.countdown > 0 {
            return Some(ToolEffect::Timer);
        }
        if rule.active {
            let data = self.map.catalog();
            if data.thrown_tool(to).is_some() {
                return (!self.incendiaries_enabled()).then_some(ToolEffect::Fire);
            }
        }
        let def = self.item_definition(to).filter(|_| rule.active)?;
        if !is_tool(def) || self.externally_powered(to) {
            return None;
        }
        self.refused_run(def)
    }

    /// The main piece changes, and then every worn part that waits for it.
    pub(super) fn set_transform(
        &self,
        id: u64,
        rule: &SetTransform,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        let from = self.items.batch(id)?.1.kind;
        self.transform_target(from, &rule.change)?;
        let level = self
            .armor_power(from)
            .unwrap_or_else(|| self.power(id).map_or(0, |(_, level)| level));
        if rule.set_charges > 0 && level < rule.set_charges {
            return Some(Err(UseDenial::Empty));
        }
        let mut used = match self.transform(id, &rule.change, None)? {
            Ok(used) => used,
            denied => return Some(denied),
        };
        let parts: Vec<_> = used.world.worn_armor_ids().collect();
        for part in parts.into_iter().filter(|&part| part != id) {
            if used.world.tool_running(part) != rule.turn_off {
                continue;
            }
            let Some(change) = used.world.part_change(part, Some(&rule.flag)) else {
                continue;
            };
            if let Some(next) = used.world.linked(part, &change.change) {
                used.world = next;
                used.report.moves += change.change.moves;
            }
        }
        Some(Ok(used))
    }

    pub(super) fn set_transformed(
        &self,
        id: u64,
        rule: &SetTransformed,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        let from = self.items.batch(id)?.1.kind;
        self.transform_target(from, &rule.change)?;
        if rule.restricted {
            return Some(Err(UseDenial::MainPiece));
        }
        self.transform(id, &rule.change, None)
    }

    /// The set_transformed action of an item, if it is a part with `flag`.
    fn part_change(&self, id: u64, flag: Option<&str>) -> Option<SetTransformed> {
        let kind = self.items.batch(id)?.1.kind;
        let def = self.item_definition(kind)?;
        if flag.is_some_and(|flag| !def.flags.contains(flag)) {
            return None;
        }
        def.uses.values().find_map(|a| match &a.rule {
            UseRule::SetTransformed(rule) => Some((**rule).clone()),
            _ => None,
        })
    }

    /// BN bypass: the change of a part without the checks of the menu. None
    /// if the part refuses, which leaves it as it was.
    fn linked(&self, id: u64, rule: &Transform) -> Option<World<'a>> {
        let from = self.items.batch(id)?.1.kind;
        let to = self.transform_target(from, rule)?;
        if self.refused_effect(to, rule).is_some() {
            return None;
        }
        self.transformed(id, to, rule, true, None).ok()
    }

    /// item::on_wear: a restricted part that is put on follows its main piece.
    pub(in crate::world) fn put_on(&mut self, id: u64) {
        if !self.active_tools_enabled() {
            return;
        }
        let Some(rule) = self.part_change(id, None).filter(|r| r.restricted) else {
            return;
        };
        let running = self.tool_running(id);
        let differs = self.worn_armor_ids().any(|other| {
            let def = self
                .items
                .batch(other)
                .and_then(|(_, b)| self.item_definition(b.kind));
            def.is_some_and(|d| d.flags.contains(&rule.dependencies))
                && self.tool_running(other) != running
        });
        if let Some(next) = differs.then(|| self.linked(id, &rule.change)).flatten() {
            *self = next;
        }
    }

    /// item::on_takeoff: a running part switches off.
    pub(in crate::world) fn took_off(&mut self, id: u64) {
        if !self.active_tools_enabled() || !self.tool_running(id) {
            return;
        }
        let rule = self.part_change(id, None);
        if let Some(next) = rule.and_then(|r| self.linked(id, &r.change)) {
            *self = next;
        }
    }

    pub(super) fn transform(
        &self,
        id: u64,
        rule: &Transform,
        timer: Option<u16>,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        let from = self.items.batch(id)?.1.kind;
        let to = self.transform_target(from, rule)?;
        self.transform_into(id, to, rule, timer)
    }

    /// Apply a validated target, including the normal use costs and checks.
    pub(super) fn transform_into(
        &self,
        id: u64,
        to: Item,
        rule: &Transform,
        timer: Option<u16>,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        let from = self.items.batch(id)?.1.kind;
        if let Some(effect) = self.refused_effect(to, rule) {
            return Some(Err(UseDenial::Unsupported(effect)));
        }
        Some(
            self.transformed(id, to, rule, false, timer)
                .map(|world| Used {
                    world,
                    report: UseReport {
                        care: None,
                        before: from,
                        after: to,
                        moves: rule.moves,
                    },
                }),
        )
    }

    /// The checks of Character::invoke_item and iuse_transform in the order
    /// of BN, then the change itself. A `linked` change of a set part skips
    /// what only the menu asks.
    pub(super) fn transformed(
        &self,
        id: u64,
        to: Item,
        rule: &Transform,
        linked: bool,
        timer: Option<u16>,
    ) -> Result<World<'a>, UseDenial> {
        let from = self.items.batch(id).expect("carried item").1.kind;
        let def = self.item_definition(from).expect("item with actions");
        let power = self.power(id);
        let level = power.map_or(0, |(_, level)| level);
        let powered = self.tool_capacity(id) > 0
            || self.tool_cells(id).is_some_and(|cells| !cells.is_empty());
        if !linked && powered && level < def.charges_per_use {
            return Err(UseDenial::NeedsCharges(def.charges_per_use));
        }
        let underwater = self.oxygen().is_some();
        if !linked && rule.need_dry && underwater {
            return Err(UseDenial::Underwater);
        }
        let missing = self.missing_tools(rule);
        if !linked && !missing.is_empty() {
            return Err(UseDenial::Tools(missing));
        }
        let worn = self.worn_armor_ids().any(|it| it == id);
        let wielded = self.weapon_instance() == Some(id);
        if rule.need_worn && !worn {
            return Err(UseDenial::NotWorn);
        }
        if rule.need_wielding && !wielded {
            return Err(UseDenial::NotWielded);
        }
        if level < rule.need_charges.max(rule.transform_charges) {
            return Err(UseDenial::Empty);
        }
        if self.conjured_seconds(id).is_some() {
            return Err(UseDenial::Conjured);
        }
        let mut next = self.clone();
        if rule.need_fire > 0 {
            // BN asks for the fire first and loses its charge under water.
            if underwater {
                return Err(UseDenial::Underwater);
            }
            if !next.take_fire(rule.need_fire) {
                return Err(UseDenial::NoFire);
            }
        }
        if rule.transform_charges > 0 {
            let holder = power.ok_or(UseDenial::Empty)?.0;
            if !next.drain(holder, rule.transform_charges) {
                return Err(UseDenial::Empty);
            }
        }
        let was = self.items.native.get(id).and_then(|s| s.running);
        let was = was.map(|used| (used, def.power_draw));
        next.convert(id, to, rule).ok_or(UseDenial::KeepsState)?;
        let lit_fuse = self
            .incendiaries_enabled()
            .then(|| {
                self.map
                    .catalog()
                    .lit_preview(to)
                    .and(self.map.catalog().fresh_fuse(to))
            })
            .flatten();
        let bomb = rule.active && self.arms(to);
        if let Some(fuse) = lit_fuse {
            next.arm_item_fuse(id, fuse);
        } else if bomb {
            let fuse = next.bomb_fuse(to, rule, timer);
            next.arm_item_fuse(id, fuse);
        } else if next.active_tools_enabled() {
            let holder = power.map(|(holder, _)| holder);
            next.switch_tool(id, rule.active, holder, was)
                .ok_or(UseDenial::Empty)?;
        }
        self.finish_change(next, id, to, rule.active || was.is_none(), bomb)
    }

    fn finish_change(
        &self,
        mut next: World<'a>,
        id: u64,
        to: Item,
        check_room: bool,
        allow_unwield: bool,
    ) -> Result<World<'a>, UseDenial> {
        let worn = self.worn_armor_ids().any(|it| it == id);
        let wielded = self.weapon_instance() == Some(id);
        if worn {
            next.dress_again().ok_or(UseDenial::Equipped)?;
        }
        if wielded {
            if next.weapon_stats(to).is_none() {
                if allow_unwield {
                    next.items.weapon = None;
                    next.items.attack = None;
                } else {
                    return Err(UseDenial::Equipped);
                }
            } else {
                let selected = next.items.attack.as_deref();
                if selected.is_some_and(|key| !next.weapon_attacks().any(|a| a.id == key)) {
                    next.items.attack = None;
                }
            }
        }
        next.check_item(id).map_err(|_| UseDenial::KeepsState)?;
        let (before, after) = (self.load(), next.load());
        // BN drops things until the rest fits. Here the player decides.
        // Switching a running tool off must always work.
        if self.limited_inventory()
            && check_room
            && after.volume_ml > after.storage_ml
            && after.volume_ml - after.storage_ml
                > before.volume_ml.saturating_sub(before.storage_ml)
        {
            return Err(UseDenial::NoRoom);
        }
        Ok(next)
    }

    fn arm_item_fuse(&mut self, id: u64, fuse: u16) {
        if let Some(batch) = self.items.batches.get_mut(&id) {
            batch.stored_charges = None;
        }
        let mut state = self.item_state(id).cloned().unwrap_or_default();
        state.running = None;
        state.fuse = Some(fuse);
        self.items.native.insert(id, state);
        self.tend_fuses();
    }

    pub(super) fn light_firecracker(
        &self,
        id: u64,
        lit: Item,
        spend_fire: bool,
    ) -> Result<World<'a>, UseDenial> {
        if self.oxygen().is_some() {
            return Err(UseDenial::Underwater);
        }
        if self.conjured_seconds(id).is_some() {
            return Err(UseDenial::Conjured);
        }
        let mut next = self.clone();
        if spend_fire {
            if !next.take_fire(1) {
                return Err(UseDenial::NoFire);
            }
        } else if !self.clone().take_fire(1) {
            return Err(UseDenial::NoFire);
        }
        let fuse = self
            .map
            .catalog()
            .fresh_fuse(lit)
            .ok_or(UseDenial::KeepsState)?;
        next.convert_type(id, lit, None, None)
            .ok_or(UseDenial::KeepsState)?;
        next.arm_item_fuse(id, fuse);
        self.finish_change(next, id, lit, true, true)
    }

    pub(super) fn smash_molotov(&self, id: u64) -> World<'a> {
        let mut next = self.clone();
        next.dismiss_item(id);
        let at = next.player;
        let now = next.elapsed_moves;
        next.set_off(crate::catalog::ThrownTool::Molotov, at, now);
        next
    }

    /// iuse_transform::can_use: every quality must be on the survivor or
    /// within one square.
    fn missing_tools(&self, rule: &Transform) -> Vec<(String, i16)> {
        let recipes = self.map.catalog().recipe_catalog();
        let near = |id: &String, level| {
            let quality = Quality {
                id: id.clone(),
                level,
                amount: 1,
            };
            let needs = Requirements {
                qualities: vec![vec![quality]],
                ..Default::default()
            };
            recipes
                .as_ref()
                .is_ok_and(|all| self.check_requirements(all, &needs, 1).is_ok())
        };
        let needed = rule.qualities.iter();
        needed
            .filter(|&(id, &level)| !near(id, level))
            .map(|(id, &level)| (id.clone(), level))
            .collect()
    }

    /// item::convert. Everything else of the item belongs to its id.
    /// None if the world has no room for one more item of the type.
    fn convert(&mut self, id: u64, to: Item, rule: &Transform) -> Option<()> {
        if rule.container.is_none() {
            return self.convert_type(id, to, rule.target_ammo.as_deref(), rule.target_charges);
        }
        self.convert_type(id, to, None, None)?;
        let mut food = Vec::new();
        self.make_product(
            &rule.target,
            rule.target_charges?,
            self.player,
            None,
            &mut food,
        )
        .ok()?;
        // BN creates the full yield inside the vessel, even when it exceeds
        // the capacity for manual insertion (20 portions on a 16-portion tray).
        for item in food {
            self.nest(item, id);
        }
        Some(())
    }

    /// Change the type of `id` in place (works for carried and ground items).
    fn convert_type(
        &mut self,
        id: u64,
        to: Item,
        target_ammo: Option<&str>,
        target_charges: Option<u32>,
    ) -> Option<()> {
        let data = self.map.catalog();
        let level = self.tool_charges(id).unwrap_or(0);
        let fitted = self.fitted_kind(to, self.toolmods(id));
        let capacity = fitted.map_or(0, |tool| tool.capacity);
        let ammo = target_ammo.and_then(|a| data.item_kind(a));
        let finished_wait = self.tracks_transform_age(self.items.batch(id)?.1.kind)
            && !self.tracks_transform_age(to);
        let batch = self.items.isolate(id);
        let carried = batch.position.is_none();
        let from = std::mem::replace(&mut batch.kind, to);
        if finished_wait {
            batch.born_at = 0;
        }
        batch.stored_charges = match (ammo, target_charges) {
            (None, Some(charges)) => Some(charges),
            _ => Some(level.min(capacity)),
        }
        .filter(|_| capacity > 0);
        if let (Some(ammo), Some(rounds)) = (ammo, target_charges) {
            // A count above the capacity fails the check of the finished item.
            let rounds = u16::try_from(rounds).unwrap_or(u16::MAX);
            self.items.ammo.loads.remove(&id);
            if rounds > 0 {
                self.items.ammo.loads.insert(id, Load { ammo, rounds });
            }
            if self.gun_mods_enabled {
                self.issue_gun_mods(id, to, 1).ok()?;
            }
        }
        let limit = self.quantity_limit();
        let old = self.items.quantities.get_mut(&from).expect("live item");
        old.total -= 1;
        if carried {
            old.carried -= 1;
        }
        self.items.add_total(to, 1, limit)?;
        if carried {
            self.items
                .quantities
                .get_mut(&to)
                .expect("reserved kind")
                .carried += 1;
        }
        // A half finished repair was work on the old type.
        if let Some(workshop) = &mut self.items.workshop {
            workshop.forget(id);
        }
        Some(())
    }

    /// Put the clothes on again in their order after one of them changed. None
    /// if the new type cannot be worn or covers what another garment covers.
    pub(in crate::world) fn dress_again(&mut self) -> Option<()> {
        let ids: Vec<_> = self.worn_armor_ids().collect();
        let shield = self.shield_instance().zip(self.shield_side());
        let splints = self.items.worn.take_splints();
        self.items.worn = Default::default();
        for id in ids {
            let kind = self.items.batch(id)?.1.kind;
            let stats = self.armor_stats(kind)?;
            if !self.free_armor_slot(kind, stats) {
                return None;
            }
            self.items.worn = self.wearing(id, stats);
        }
        if let Some((id, side)) = shield.filter(|&(id, _)| self.shield_instance() == Some(id)) {
            self.set_shield_side(id, side);
        }
        self.items.worn.set_splints(splints);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        character::StartingItem, crafting::Alterations, world::items::crafting::History,
        ArmorDamage, Catalog, CombatReport, MapSpec, Outcome, Point, Survivor, UseRule, Wave,
    };
    use serde_json::{json, Value};
    use std::{collections::BTreeMap, path::Path, sync::OnceLock};

    const HERE: Point = Point { x: 1, y: 0 };
    const THERE: Point = Point { x: 2, y: 0 };

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    /// Small items for conditions that no transformation of BN has.
    fn invented() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let tool = |id: &str, more: Value| {
                let mut row = json!({"type": "TOOL", "id": id, "name": id, "weight": "100 g",
                    "volume": "100 ml", "bashing": 3, "material": "steel", "symbol": "/"});
                row.as_object_mut()
                    .unwrap()
                    .extend(more.as_object().unwrap().clone());
                row
            };
            let to = |target: &str, more: Value| {
                let mut action = json!({"type": "transform", "target": target});
                action
                    .as_object_mut()
                    .unwrap()
                    .extend(more.as_object().unwrap().clone());
                json!({ "use_action": action })
            };
            let mut rows = vec![
                json!({"type": "terrain", "id": "t_floor", "name": "floor", "move_cost": 2,
                    "symbol": ".", "flags": "TRANSPARENT"}),
                tool("plain", json!({"type": "GENERIC"})),
                tool("half", json!({"max_charges": 4, "initial_charges": 1})),
                tool("big", json!({"volume": "90 L"})),
                tool(
                    "lighter",
                    json!({"max_charges": 9, "charges_per_use": 1, "flags": ["FIRESTARTER"]}),
                ),
            ];
            for (id, target, more) in [
                (
                    "paid",
                    "half",
                    json!({"transform_charges": 3, "need_charges": 5}),
                ),
                ("kept", "half", json!({})),
                ("filled", "half", json!({"target_charges": 2})),
                ("emptied", "plain", json!({})),
            ] {
                let mut row = tool(id, to(target, more));
                row["max_charges"] = json!(10);
                row["initial_charges"] = json!(6);
                rows.push(row);
            }
            for (id, target, more) in [
                ("held", "plain", json!({"need_wielding": true})),
                ("dry", "plain", json!({"need_dry": true})),
                ("fuel", "plain", json!({"need_fire": 1})),
                ("swollen", "big", json!({})),
            ] {
                let mut row = tool(id, to(target, more));
                if id == "held" {
                    row["type"] = json!("GENERIC");
                }
                rows.push(row);
            }
            Catalog::from_json(&json!(rows).to_string()).unwrap()
        })
    }

    fn world(data: &'static Catalog, wave: Wave) -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w
    }

    /// Most equipment rules of a campaign: masks, shoes and every weapon.
    fn game() -> World<'static> {
        let mut w = world(data(), Wave::CURRENT);
        w.prepare_gun_mods().unwrap();
        w.enable_ranged().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_environment(Default::default(), 1).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_repair_outcomes(1).unwrap();
        w.enable_tailoring_adjustments().unwrap();
        w
    }

    fn give(w: &mut World<'_>, id: &str) -> u64 {
        let row = StartingItem {
            id: id.into(),
            count: 1,
            ..Default::default()
        };
        let ids = w.place_bn_stack(HERE, &[row]).unwrap();
        assert!(matches!(w.pickup(ids[0]), Outcome::PickedUp(_)), "{id}");
        ids[0]
    }

    fn slot(w: &World<'_>, id: u64, key: &str) -> usize {
        let kind = w.instance(id).unwrap().kind;
        let uses = &w.item_definition(kind).unwrap().uses;
        uses.keys().position(|k| k == key).unwrap()
    }

    fn denial(w: &World<'_>, id: u64) -> Option<UseDenial> {
        let uses = w.item_uses();
        uses.into_iter().find(|it| it.item == id).unwrap().denial
    }

    fn name<'a>(w: &'a World<'_>, id: u64) -> &'a str {
        w.item_id(w.instance(id).unwrap().kind)
    }

    /// Save, load into the same new game and save again. Both must agree.
    fn reload(w: &World<'static>, mut fresh: World<'static>) -> World<'static> {
        let saved = w.snapshot().unwrap();
        fresh
            .restore_snapshot(&saved, |_| unreachable!("one zone"))
            .unwrap();
        let text = |s| serde_json::to_string(s).unwrap();
        assert_eq!(text(&fresh.snapshot().unwrap()), text(&saved));
        fresh
    }

    /// The numbers and targets are those of the BN files. A use without moves
    /// takes no time, and every step can be taken back or continued.
    #[test]
    fn times_and_targets_are_those_of_bn() {
        for (from, key, to, moves) in [
            ("baton", "transform", "baton-extended", 0),
            ("baton-extended", "transform", "baton", 0),
            ("roller_shoes_off", "transform", "roller_shoes_on", 500),
            ("roller_shoes_on", "transform", "roller_shoes_off", 500),
            ("atomic_lamp", "transform", "atomic_lamp_off", 0),
        ] {
            let mut w = game();
            let id = give(&mut w, from);
            let start = w.elapsed_moves();
            let report = w.use_item(id, slot(&w, id, key)).unwrap();
            assert_eq!(name(&w, id), to);
            assert_eq!(report.moves, moves, "{from}");
            assert_eq!(w.item_id(report.before), from);
            assert_eq!(w.elapsed_moves() - start, u64::from(moves), "{from}");
        }
    }

    /// Try every transformation of the BN data that the menu can offer, with
    /// the item in the bag and then worn or held. It must give the target of
    /// the data on the same object, and the game must load again. A refusal
    /// must name one of the known reasons and change nothing.
    #[test]
    fn every_offered_transformation_of_bn_can_be_saved() {
        let fresh = game();
        let (mut done, mut refused) = (0, BTreeMap::<_, Vec<String>>::new());
        for from in data().item_ids() {
            let def = data().item_definition(from).unwrap();
            let kind = data().item_kind(from).unwrap();
            for (slot, action) in def.uses.values().enumerate() {
                let UseRule::Transform(rule) = &action.rule else {
                    continue;
                };
                if fresh.transform_target(kind, rule).is_none() {
                    continue;
                }
                for equip in [false, true] {
                    let mut w = fresh.clone();
                    let id = give(&mut w, from);
                    if equip && !w.instance(id).unwrap().equipped {
                        let outcome = w.toggle_instance(id);
                        if !matches!(outcome, Outcome::Wielded(_) | Outcome::Worn(_)) {
                            continue;
                        }
                    }
                    let equipped = w.instance(id).unwrap().equipped;
                    let before = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
                    let known = w.item_uses();
                    let listed = known.iter().find(|u| (u.item, u.slot) == (id, slot));
                    let listed = listed.unwrap().denial.clone();
                    let result = w.use_item(id, slot);
                    assert_eq!(result.is_ok(), listed.is_none(), "{from}: {listed:?}");
                    if let Some(denial) = listed {
                        let after = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
                        assert_eq!(before, after, "{from}");
                        let place = if equip { " equipped" } else { "" };
                        let why = format!("{denial:?}");
                        refused
                            .entry(why)
                            .or_default()
                            .push(format!("{from}{place}"));
                        continue;
                    }
                    assert_eq!(name(&w, id), rule.target);
                    assert_eq!(w.instance(id).unwrap().equipped, equipped, "{from}");
                    reload(&w, fresh.clone());
                    done += 1;
                }
            }
        }
        assert!(done > 150, "{done}\n{refused:#?}");
    }

    /// Charges stay in the item up to the capacity of the new type, a price is
    /// paid from them, and a fixed number replaces them. The tools are made up,
    /// because BN has no such transformation without a running tool. A new
    /// tool of the target type would have one charge.
    #[test]
    fn charges_pay_for_the_change_and_stay_in_the_item() {
        for (from, given, left) in [
            ("paid", 6, Some(3)),
            ("paid", 5, Some(2)),
            ("kept", 6, Some(4)),
            ("kept", 0, Some(0)),
            ("filled", 6, Some(2)),
            ("emptied", 6, None),
        ] {
            let fresh = world(invented(), Wave::CURRENT);
            let mut w = fresh.clone();
            let id = give(&mut w, from);
            w.set_initial_charge(id, given).unwrap();
            w.use_item(id, 0).unwrap();
            assert_eq!(w.tool_charges(id), left, "{from} {given}");
            assert_eq!(reload(&w, fresh).tool_charges(id), left);
        }
        let mut w = world(invented(), Wave::CURRENT);
        let id = give(&mut w, "paid");
        w.set_initial_charge(id, 4).unwrap();
        assert_eq!(denial(&w, id), Some(UseDenial::Empty));
        assert!(w.use_item(id, 0).is_err());
        assert_eq!((name(&w, id), w.tool_charges(id)), ("paid", Some(4)));
    }

    /// Each condition of the data refuses the use with its own reason until it
    /// is met. A refused use takes no time.
    #[test]
    fn every_condition_has_its_own_reason() {
        let mut w = world(invented(), Wave::CURRENT);
        let held = give(&mut w, "held");
        if w.weapon_instance() == Some(held) {
            w.toggle_instance(held);
        }
        assert_eq!(denial(&w, held), Some(UseDenial::NotWielded));
        assert!(w.use_item(held, 0).is_err());
        assert_eq!(w.elapsed_moves(), 0);
        assert!(matches!(w.toggle_instance(held), Outcome::Wielded(_)));
        assert_eq!(denial(&w, held), None);

        let swollen = give(&mut w, "swollen");
        assert_eq!(denial(&w, swollen), None);
        w.manual_pickup = true;
        assert_eq!(denial(&w, swollen), Some(UseDenial::NoRoom));

        let mut w = game();
        let plugs = give(&mut w, "attached_ear_plugs_on");
        if w.instance(plugs).unwrap().equipped {
            w.toggle_instance(plugs);
        }
        assert_eq!(denial(&w, plugs), Some(UseDenial::NotWorn));

        let bow = give(&mut w, "compbow");
        let missing = vec![("SCREW_FINE".to_owned(), 1)];
        assert_eq!(denial(&w, bow), Some(UseDenial::Tools(missing)));
        let driver = give(&mut w, "screwdriver_set");
        assert_eq!(denial(&w, bow), None);
        w.drop_item(driver, 1, THERE);
        assert_eq!(denial(&w, bow), None, "one step away is near enough");

        let pump = give(&mut w, "vac_pump_on");
        assert_eq!(denial(&w, pump), Some(UseDenial::NeedsCharges(1)));
        let kind = w.instance(pump).unwrap().kind;
        let fits = w.item_definition(kind).unwrap().tool_cells.iter().next();
        let fits = fits.unwrap().clone();
        let cell = give(&mut w, &fits);
        w.set_initial_charge(cell, 1).unwrap();
        w.use_item(pump, slot(&w, pump, "transform")).unwrap();
        assert_eq!(name(&w, pump), "vac_pump");
        assert_eq!(w.battery(cell).unwrap().charges, 1, "a need is no price");
    }

    /// Only a carried lighter with fuel gives fire, and it burns one charge for
    /// that. Under water neither the fire nor a tool that must stay dry works,
    /// and the lighter keeps its fuel. The items are made up, because in BN
    /// everything that needs fire goes on burning. BN's own lighter must give
    /// fire in the same way.
    #[test]
    fn a_fire_comes_from_a_carried_lighter() {
        let fresh = world(invented(), Wave::CURRENT);
        let mut w = fresh.clone();
        let fuel = give(&mut w, "fuel");
        assert_eq!(denial(&w, fuel), Some(UseDenial::NoFire));
        let lighter = give(&mut w, "lighter");
        w.set_initial_charge(lighter, 0).unwrap();
        assert_eq!(denial(&w, fuel), Some(UseDenial::NoFire));
        w.set_initial_charge(lighter, 2).unwrap();
        assert_eq!(denial(&w, fuel), None);
        assert_eq!(w.tool_charges(lighter), Some(2), "looking is free");
        w.use_item(fuel, 0).unwrap();
        assert_eq!(name(&w, fuel), "plain");
        assert_eq!(w.tool_charges(lighter), Some(1));
        reload(&w, fresh);

        // The snapshot format is the way to a diver without a lake.
        let under = |w: &mut World<'static>| {
            w.enable_mobility(0).unwrap();
            let mut diver = serde_json::to_value(w.mobility.as_ref().unwrap()).unwrap();
            diver["oxygen"] = json!(9);
            w.mobility = Some(serde_json::from_value(diver).unwrap());
        };
        let mut w = world(invented(), Wave::CURRENT);
        let fuel = give(&mut w, "fuel");
        let dry = give(&mut w, "dry");
        let lighter = give(&mut w, "lighter");
        w.set_initial_charge(lighter, 2).unwrap();
        assert_eq!(denial(&w, dry), None);
        under(&mut w);
        assert_eq!(denial(&w, fuel), Some(UseDenial::Underwater));
        assert!(w.use_item(fuel, 0).is_err());
        assert_eq!(w.tool_charges(lighter), Some(2));
        assert_eq!(denial(&w, dry), Some(UseDenial::Underwater));

        let mut w = game();
        assert!(!w.take_fire(1));
        let lighter = give(&mut w, "lighter");
        for (level, left) in [(2, Some(1)), (1, Some(0)), (0, Some(0))] {
            w.set_initial_charge(lighter, level).unwrap();
            assert_eq!(w.take_fire(1), level > 0);
            assert_eq!(w.tool_charges(lighter), left);
        }
    }

    /// Only time turns a lit kiln into charcoal. Before `items-furnaces-kilns`,
    /// lighting a kiln is refused so it cannot be lost.
    #[test]
    fn a_kiln_is_not_lit_without_a_way_to_finish_it() {
        let mut w = game();
        let kiln = give(&mut w, "kiln_full");
        let lighter = give(&mut w, "lighter");
        w.set_initial_charge(lighter, 2).unwrap();
        if w.in_wave(crate::gates::ITEMS_FURNACES_KILNS) {
            assert!(w.item_uses().iter().any(|it| it.item == kiln));
            return;
        }
        assert!(w.item_uses().iter().all(|it| it.item != kiln));
        assert!(w.use_item(kiln, 0).is_err());
        assert_eq!(name(&w, kiln), "kiln_full");
        assert_eq!(w.tool_charges(lighter), Some(2));
    }

    /// The save compares the report of the last fight with the worn items. Hit
    /// a scarf, then change it without spending time. The old report would
    /// name the old type, so the game must still load.
    #[test]
    fn a_report_of_the_last_fight_does_not_block_the_save() {
        let mut fresh = game();
        fresh.enable_martial_arts(0, &[]).unwrap();
        fresh.enable_martial_techniques().unwrap();
        fresh.enable_martial_selection().unwrap();
        fresh.enable_equipment_blocks().unwrap();
        let mut w = fresh.clone();
        let id = give(&mut w, "scarf");
        if !w.instance(id).unwrap().equipped {
            assert!(matches!(w.toggle_instance(id), Outcome::Worn(_)));
        }
        let item = w.instance(id).unwrap().kind;
        w.set_armor_damage(id, 1);
        w.combat_rules.as_mut().unwrap().report = Some(CombatReport {
            attacks: Vec::new(),
            armor_damage: vec![ArmorDamage {
                id,
                item,
                item_id: "scarf".into(),
                damage: 1,
                destroyed: false,
            }],
        });
        let mut w = reload(&w, fresh.clone());
        assert!(w.combat_report().is_some());
        let report = w.use_item(id, slot(&w, id, "transform")).unwrap();
        assert_eq!(report.moves, 0);
        assert_ne!(report.after, item);
        reload(&w, fresh);
    }

    /// BN readies the M72 LAW with its rocket and the parts of a new one. Those
    /// of them that CRT knows must be on it, as on a LAW that was found.
    #[test]
    fn a_launcher_unfolds_with_its_rocket() {
        let fresh = game();
        let mut w = fresh.clone();
        let id = give(&mut w, "LAW_Packed");
        w.use_item(id, 0).unwrap();
        assert_eq!(name(&w, id), "LAW");
        let gun = w.ranged_weapon(id).unwrap();
        assert_eq!(gun.ammo.map(|it| w.item_id(it)), Some("66mm_HEAT"));
        assert_eq!(gun.rounds, 1);
        let found = give(&mut w, "LAW");
        assert_eq!(w.mod_kinds(id), w.mod_kinds(found));
        reload(&w, fresh);
    }

    /// The label, the damage and the id belong to one of three equal batons.
    /// Change it, drop it, pick it up, stow it as cargo, take it out, go to
    /// another zone and back, load the game, and change it back.
    #[test]
    fn the_state_stays_with_the_changed_item() {
        let fresh = game();
        let mut w = fresh.clone();
        let kind = data().item_kind("baton").unwrap();
        w.place_item(THERE, kind, 3).unwrap();
        for id in 1..=3 {
            w.pickup(id);
        }
        if let Some(held) = w.weapon_instance() {
            w.toggle_instance(held);
        }
        w.update_item_state(2, |state| {
            state.vars.insert("item_label".into(), "Ada".into());
        })
        .unwrap();
        w.items.isolate(2).damage = 1;
        w.use_item(2, 0).unwrap();
        let check = |w: &World<'_>, id, kind: &str| {
            assert_eq!(name(w, id), kind);
            assert_eq!(w.item_state(id).unwrap().vars["item_label"], "Ada");
            assert_eq!(w.items.batch(id).unwrap().1.damage, 1);
            for other in [1, 3] {
                assert_eq!(name(w, other), "baton");
                assert!(w.item_state(other).is_none());
            }
        };
        check(&w, 2, "baton-extended");
        assert_eq!(w.count(kind), 2);
        assert!(matches!(w.drop_item(2, 1, THERE), Outcome::Dropped(_)));
        check(&w, 2, "baton-extended");
        assert!(w.use_item(2, 0).is_err(), "it is not carried");
        assert!(matches!(w.pickup(2), Outcome::PickedUp(_)));
        w.store_cargo(2).unwrap();
        assert!(w.use_item(2, 0).is_err(), "it is in a vehicle");
        w.retrieve_cargo(2).unwrap();
        check(&w, 2, "baton-extended");
        let other = world(data(), Wave::CURRENT);
        w.enter_zone("lab", Some(other)).unwrap();
        check(&w, 2, "baton-extended");
        w.use_item(2, 0).unwrap();
        w.use_item(2, 0).unwrap();
        w.enter_zone("valley", None).unwrap();
        check(&w, 2, "baton-extended");
        let mut w = {
            let saved = w.snapshot().unwrap();
            let mut fresh = fresh;
            fresh
                .restore_snapshot(&saved, |_| Ok(world(data(), Wave::CURRENT)))
                .unwrap();
            fresh
        };
        check(&w, 2, "baton-extended");
        w.use_item(2, 0).unwrap();
        check(&w, 2, "baton");
        assert_eq!(w.count(kind), 3);
    }

    /// Fitted shoes stay fitted, and a hand-made bandana keeps the
    /// rags it can be taken apart into, although no recipe makes a bandana
    /// for the head. The save must accept both.
    #[test]
    fn tailoring_and_the_parts_of_a_craft_survive() {
        let fresh = game();
        let mut w = fresh.clone();
        let shoes = give(&mut w, "roller_shoes_off");
        let fit = Alterations {
            fitted: true,
            reinforced: false,
            size: None,
        };
        w.items.isolate(shoes);
        w.items.alterations.insert(shoes, fit);
        w.use_item(shoes, 0).unwrap();
        assert_eq!(w.items.alterations[&shoes], fit);

        let bandana = give(&mut w, "bandana");
        let recipes = data().recipe_catalog().unwrap();
        let recipe = recipes.get("bandana").unwrap();
        let part = |c: &crate::crafting::Component| {
            let counted = data().item_definition(&c.id).unwrap().count_by_charges;
            let (rows, count) = if counted { (1, c.count) } else { (c.count, 1) };
            let row = json!({"kind": c.id, "count": count, "recoverable": c.recoverable,
                "damage": 0, "charges": null});
            vec![row; usize::try_from(rows).unwrap()]
        };
        let groups = recipe.requirements.components.iter();
        let parts: Vec<_> = groups.map(|options| part(&options[0])).collect();
        let parts: History =
            serde_json::from_value(json!({"recipe": "bandana", "parts": parts})).unwrap();
        w.items.isolate(bandana);
        w.items.provenance.insert(bandana, parts);
        w.use_item(bandana, 0).unwrap();
        assert_eq!(name(&w, bandana), "bandana_head");
        let mut w = reload(&w, fresh);
        assert_eq!(w.crafted_from(bandana), Some("bandana"));
        assert_eq!(w.items.alterations[&shoes], fit);
        w.use_item(bandana, 0).unwrap();
        assert_eq!(name(&w, bandana), "bandana");

        // The same history on a type that no use can reach is still a lie.
        let hammer = give(&mut w, "hammer");
        let parts = w.items.provenance[&bandana].clone();
        w.items.provenance.insert(hammer, parts);
        let saved = w.snapshot().unwrap();
        let load = game().restore_snapshot(&saved, |_| unreachable!("one zone"));
        assert!(load.is_err());
    }

    /// Clothes keep their order, and the scarf stays where it was worn.
    #[test]
    fn a_worn_item_changes_in_its_place() {
        let fresh = game();
        let mut w = fresh.clone();
        for id in ["boots", "scarf", "helmet_bike"] {
            let id = give(&mut w, id);
            if !w.instance(id).unwrap().equipped {
                assert!(matches!(w.toggle_instance(id), Outcome::Worn(_)));
            }
        }
        let order: Vec<_> = w.worn_armor_ids().collect();
        assert_eq!(order.len(), 3);
        w.use_item(order[1], 0).unwrap();
        assert_eq!(name(&w, order[1]), "scarf_loose");
        assert!(w.worn_armor_ids().eq(order.iter().copied()));
        reload(&w, fresh);
    }

    /// A campaign from before this wave has no uses, and its save has the same
    /// rules as before. The new rules are part of the new saves.
    #[test]
    fn an_earlier_campaign_does_not_change() {
        let older = Wave::of_release("0.208.0").unwrap();
        let mut w = world(data(), older);
        let id = give(&mut w, "baton");
        assert!(w.item_uses().is_empty());
        assert!(w.use_item(id, 0).is_err());
        assert_eq!(name(&w, id), "baton");
        let kind = data().item_kind("baton").unwrap();
        let rules = |games: &[&World<'_>]| {
            let mut hash = crate::fingerprint::Fingerprint::new();
            for game in games {
                game.record_uses(kind, &mut hash).unwrap();
            }
            hash.finish()
        };
        let newer = world(data(), Wave::CURRENT);
        assert_eq!(rules(&[&w]), rules(&[]));
        assert_ne!(rules(&[&newer]), rules(&[]));
    }
}
