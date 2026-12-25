//! A maintenance activity never rolls a repair outcome, consumes a round,
//! changes damage or creates a replacement gun. The kit repair of
//! `iuse::gun_repair` is no activity: it acts at once and costs its time.
//!
//! From the wave of `items-gun-upkeep-repair` faults are a set of ids for
//! every physical gun or gunmod: the fields of `GunCondition` hold what they
//! can and `NativeItemState::faults` the rest.
use super::{Consumption, ItemWork, Plan, RecipeCatalog, Task, Workshop, World};
use crate::{
    character::NativeItemState,
    crafting::{
        mend, GunMaintenance, GunRepairDenial, GunRepairPreview, GunRepairResult, GunRepairStep,
        GunService, Usage, WorkReport,
    },
    world::{gates, items::DUSTY},
    GunCondition, Item,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

const DIRT: &str = "fault_gun_dirt";
const BLACKPOWDER: &str = "fault_gun_blackpowder";
const UNLUBRICATED: &str = "fault_gun_unlubricated";
const SPENT: &str = "fault_gun_chamber_spent";
/// More ids on one item than any data can give it.
const MOST_FAULTS: usize = 64;

impl Workshop {
    pub(in crate::world::items) fn interrupt_maintenance(&mut self, id: u64) {
        if self
            .job
            .as_ref()
            .is_some_and(|j| j.item == id && matches!(j.action, ItemWork::Maintain(_)))
        {
            self.job = None;
        }
    }
}

impl World<'_> {
    pub fn prepare_gun_maintenance(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.gun_reliability && !self.gun_maintenance_enabled(),
            "maintenance requires a new gun reliability campaign"
        );
        let rules = self.map.catalog().recipe_catalog()?.maintenance_rules;
        self.items
            .workshop
            .as_mut()
            .context("missing workshop")?
            .maintenance = Some(rules);
        Ok(())
    }

    pub fn gun_maintenance_enabled(&self) -> bool {
        self.items
            .workshop
            .as_ref()
            .and_then(|w| w.maintenance)
            .is_some()
    }

    /// Whether this campaign has the gun repair and the faults from data.
    pub fn gun_upkeep(&self) -> bool {
        self.in_wave(gates::ITEMS_GUN_UPKEEP_REPAIR)
    }

    /// BN `item::is_firearm`: a gun that is not a bow or a sling.
    pub fn firearm(&self, id: u64) -> bool {
        self.instance(id)
            .and_then(|it| self.item_definition(it.kind))
            .is_some_and(|def| def.kind == "GUN" && !def.flags.contains("PRIMITIVE_RANGED_WEAPON"))
    }

    /// Damage of a gun in whole steps, also of one that CRT cannot fire.
    pub fn gun_damage(&self, id: u64) -> Option<u32> {
        self.items.batch(id).map(|(_, batch)| batch.damage)
    }

    /// Whether this gun has the fine adjustment of `gun_repair`.
    pub fn gun_accurized(&self, id: u64) -> bool {
        self.gun_upkeep()
            && self.garment_reinforced(id)
            && self
                .instance(id)
                .and_then(|it| self.item_definition(it.kind))
                .is_some_and(|def| def.kind == "GUN")
    }

    /// Whether the carried item opens the list of gun faults.
    pub fn gun_cleaner(&self, id: u64) -> bool {
        self.gun_upkeep()
            && self.instance(id).is_some_and(|it| {
                it.position.is_none()
                    && self
                        .map
                        .catalog()
                        .recipe_catalog()
                        .is_ok_and(|r| r.gun_cleaner(self.item_id(it.kind)))
            })
    }

    /// The condition as it is kept, also for a gun in vehicle cargo or on a
    /// parked map, which `gun_condition` does not see.
    fn kept_condition(&self, id: u64) -> Option<GunCondition> {
        let kept = self.items.ammo.condition.get(&id).copied();
        kept.filter(|_| self.gun_reliability_enabled())
    }

    fn gun_dirt(&self, id: u64) -> u16 {
        self.kept_condition(id).map_or_else(
            || {
                let vars = self.item_state(id).map(|s| &s.vars);
                let text = vars.and_then(|v| v.get("dirt"));
                text.and_then(|d| d.parse().ok()).unwrap_or(0)
            },
            |c| c.dirt,
        )
    }

    /// BN puts "faulty" in front of the name of an item with faults, unless
    /// one of them is silent.
    pub fn gun_faulty(&self, id: u64) -> bool {
        if !self.gun_upkeep() {
            return false;
        }
        let faults = self.faults_of(id);
        let Ok(recipes) = self.map.catalog().recipe_catalog() else {
            return false;
        };
        !faults.is_empty()
            && !faults
                .iter()
                .any(|f| recipes.fault(f).is_some_and(|f| f.silent))
    }

    /// Whether the gun, or a part fitted to it, is "Dusty". BN's fault is
    /// SILENT, so the name of the item stays and the client adds the word.
    pub fn dusty(&self, id: u64) -> bool {
        self.in_wave(gates::ITEMS_GUN_UPKEEP_CLOG) && self.faults_with_parts(id).contains(DUSTY)
    }

    /// A type that fits on a gun, also one of another kind with `gunmod_data`.
    fn mod_type(&self, kind: Item) -> bool {
        self.map.catalog().gun_mod_stats(kind).is_some()
            || self
                .item_definition(kind)
                .is_some_and(|d| d.kind == "GUNMOD")
    }

    /// BN `avatar_action::mend` takes any carried item with a fault, so a
    /// dusty gun mod is also wiped while it is on no gun.
    pub fn wipes_loose_mod(&self, id: u64, fault: &str) -> bool {
        self.instance(id)
            .is_some_and(|it| self.wipes_mod_type(it.kind, fault))
    }

    /// The same for a saved job, which names the type of its item.
    pub(super) fn wipes_mod_type(&self, kind: Item, fault: &str) -> bool {
        self.in_wave(gates::ITEMS_GUN_UPKEEP_CLOG) && fault == DUSTY && self.mod_type(kind)
    }

    /// The most damage that a gun of this type survives, in whole steps.
    pub fn gun_damage_limit(&self, kind: Item) -> Option<u32> {
        let def = self.item_definition(kind)?;
        def.gun_durability.map(|d| d.max_damage)
    }

    /// The own faults of one physical gun or gunmod.
    pub fn faults_of(&self, id: u64) -> BTreeSet<String> {
        let mut faults = self
            .item_state(id)
            .map(|s| s.faults.clone())
            .unwrap_or_default();
        if let Some(c) = self.kept_condition(id) {
            let fields = [
                (c.blackpowder, BLACKPOWDER),
                (c.unlubricated, UNLUBRICATED),
                (c.spent, SPENT),
                (c.dirt > 0 && !c.blackpowder, DIRT),
            ];
            faults.extend(fields.iter().filter(|f| f.0).map(|f| f.1.to_owned()));
        }
        faults
    }

    /// The faults of a gun and of every part that is fitted to it.
    fn faults_with_parts(&self, id: u64) -> BTreeSet<String> {
        let mut faults = self.faults_of(id);
        for (part, _) in self.gun_mods(id) {
            faults.extend(self.faults_of(part));
        }
        faults
    }

    /// Write a fault set and an amount of dirt back to one item.
    fn set_faults(&mut self, id: u64, mut faults: BTreeSet<String>, dirt: u16) -> Result<()> {
        let counted = self.gun_condition(id).is_some();
        if counted {
            let condition = GunCondition {
                dirt,
                blackpowder: faults.remove(BLACKPOWDER),
                unlubricated: faults.remove(UNLUBRICATED),
                spent: faults.remove(SPENT),
            };
            if dirt > 0 && !condition.blackpowder {
                faults.remove(DIRT);
            }
            self.set_gun_condition(id, condition);
        }
        let old = self.item_state(id).cloned().unwrap_or_default();
        let clear = !counted && dirt == 0 && old.vars.contains_key("dirt");
        if old.faults != faults || clear {
            self.update_item_state(id, |state| {
                state.faults = faults;
                if clear {
                    state.vars.remove("dirt");
                }
            })?;
        }
        Ok(())
    }

    /// Keep unavailable methods visible so a player can inspect requirements.
    pub fn gun_maintenance_options(&self, id: u64) -> Vec<(GunMaintenance, &GunService)> {
        if !self.gun_maintenance_enabled() {
            return Vec::new();
        }
        let recipes = self
            .map
            .catalog()
            .recipe_catalog()
            .expect("workshop catalog");
        if !self.gun_upkeep() {
            let Some(state) = self.gun_condition(id) else {
                return Vec::new();
            };
            return recipes
                .gun_methods
                .iter()
                .filter(|(method, _)| method.applies(state))
                .map(|(method, service)| (method.clone(), service))
                .collect();
        }
        let gun = self.firearm(id);
        let mut options: Vec<_> = self
            .faults_with_parts(id)
            .iter()
            .filter(|fault| gun || self.wipes_loose_mod(id, fault))
            .filter_map(|fault| Some((fault, recipes.fault(fault)?)))
            .flat_map(|(fault, record)| {
                record
                    .methods
                    .iter()
                    .map(|(method, m)| (GunMaintenance::of(fault, method), &m.service))
            })
            .collect();
        options.sort_by(|a, b| a.0.cmp(&b.0));
        options
    }

    pub fn gun_maintenance_preview(&self, id: u64, method: GunMaintenance) -> Result<Consumption> {
        let plan = self.maintenance_plan(self.map.catalog().recipe_catalog()?, id, &method)?;
        Ok(plan.use_items)
    }

    pub(super) fn maintenance_plan(
        &self,
        recipes: &RecipeCatalog,
        id: u64,
        method: &GunMaintenance,
    ) -> Result<Plan> {
        ensure!(
            self.items.workshop.as_ref().and_then(|w| w.maintenance)
                == Some(recipes.maintenance_rules),
            "gun maintenance is unavailable or rules changed"
        );
        let target = self.instance(id).context("missing maintenance target")?;
        ensure!(
            target.position.map_or(true, |p| self.can_access_items(p)),
            "work item is out of reach"
        );
        if let Some(job) = self
            .items
            .workshop
            .as_ref()
            .and_then(|w| w.job.as_ref())
            .filter(|j| j.item == id && j.action == ItemWork::Maintain(method.clone()))
        {
            ensure!(
                job.origin == self.player && job.zone == self.active_zone(),
                "return to the item work site"
            );
        }
        let upkeep = self.gun_upkeep();
        let mut after = None;
        let service = if upkeep {
            ensure!(
                self.firearm(id) || self.wipes_loose_mod(id, method.fault()),
                "select a gun"
            );
            ensure!(
                self.faults_with_parts(id).contains(method.fault()),
                "gun does not have this fault"
            );
            &recipes
                .fault_method(method)
                .context("unknown maintenance method")?
                .service
        } else {
            let state = self.gun_condition(id).context("select a gun")?;
            ensure!(method.applies(state), "gun does not have this fault");
            after = Some(state);
            recipes
                .gun_service(method)
                .context("unknown maintenance method")?
        };
        ensure!(
            service
                .skills
                .iter()
                .all(|(skill, &level)| self.skill(skill) >= level),
            "insufficient maintenance skill"
        );
        let use_items = self.check_requirements(recipes, &service.requirements, 1)?;
        ensure!(
            use_items.components.iter().all(|part| part.id != id),
            "cannot consume the gun being maintained"
        );
        if let Some(after) = &mut after {
            match method {
                GunMaintenance::Eject => after.spent = false,
                GunMaintenance::Lubricate => after.unlubricated = false,
                _ => {
                    after.dirt = 0;
                    after.blackpowder = false;
                }
            }
            if service.turns_unlubricated
                && !self
                    .item_definition(target.kind)
                    .expect("known gun")
                    .flags
                    .contains("NEEDS_NO_LUBE")
            {
                after.unlubricated = true;
            }
            if service.also_lubricates {
                after.unlubricated = false;
            }
        }
        Ok(Plan {
            total: service.moves,
            skill: None,
            use_items,
            task: Task::Maintain(after),
        })
    }

    /// BN `mend_item` copies the faults of the parts into the gun. CRT does
    /// it when the mending starts, so that a look at the list changes nothing.
    pub(super) fn copy_part_faults(&mut self, id: u64) -> Result<()> {
        let faults = self.faults_with_parts(id);
        if faults != self.faults_of(id) {
            let dirt = self.gun_dirt(id);
            self.set_faults(id, faults, dirt)?;
        }
        Ok(())
    }

    /// BN `mend_item_finish` on the gun and on each part that has the fault.
    pub(super) fn finish_mending(
        &mut self,
        recipes: &RecipeCatalog,
        id: u64,
        method: &GunMaintenance,
    ) -> Result<()> {
        let data = recipes
            .fault_method(method)
            .context("unknown maintenance method")?;
        let fault = method.fault();
        let parts = self.gun_mods(id).map(|(part, _)| part);
        let targets: Vec<u64> = std::iter::once(id)
            .chain(parts.filter(|&part| self.faults_of(part).contains(fault)))
            .collect();
        for target in targets {
            let kind = self.kind_of(target).context("missing mended item")?;
            let needs_no_lube = self
                .item_definition(kind)
                .is_some_and(|d| d.flags.contains("NEEDS_NO_LUBE"));
            let mut faults = self.faults_of(target);
            let mut dirt = self.gun_dirt(target);
            mend(
                fault,
                data.turns_into.as_deref(),
                data.also_mends.as_deref(),
                needs_no_lube,
                &mut faults,
                &mut dirt,
            );
            self.set_faults(target, faults, dirt)?;
        }
        Ok(())
    }

    /// The type of an item or of a part that is fitted to one.
    fn kind_of(&self, id: u64) -> Option<Item> {
        self.instance(id).map(|it| it.kind).or_else(|| {
            let mut parts = self.items.ammo.mods.values().flatten();
            parts.find(|part| part.id == id).map(|part| part.batch.kind)
        })
    }

    /// One validator for imported and restored `NativeItemState::faults`.
    pub(in crate::world) fn valid_faults(&self, kind: Item, state: &NativeItemState) -> bool {
        if state.faults.is_empty() {
            return true;
        }
        let Ok(recipes) = self.map.catalog().recipe_catalog() else {
            return false;
        };
        let type_of = self.item_definition(kind).map(|d| d.kind.as_str());
        // A bayonet is no GUNMOD by its kind. BN keeps its dust all the same.
        let dusty_mod = self.in_wave(gates::ITEMS_GUN_UPKEEP_CLOG)
            && self.mod_type(kind)
            && state.faults.iter().all(|fault| fault == DUSTY);
        let bionic_faults = self.in_wave(gates::ITEMS_DISSECTION)
            && type_of == Some("BIONIC_ITEM")
            && state.faults.iter().all(|fault| {
                matches!(
                    fault.as_str(),
                    "fault_bionic_nonsterile" | "fault_bionic_salvaged"
                )
            });
        let dirty_womb = self.in_wave(gates::W_MACHINES)
            && self.item_id(kind) == "embryo_empty"
            && state.faults.iter().all(|f| f == "fault_bionic_nonsterile");
        // These are fields of the condition of a gun that can fire.
        let counted =
            self.map.catalog().gun_stats(kind).is_some() && self.gun_reliability_enabled();
        bionic_faults
            || dirty_womb
            || self.gun_upkeep()
                && (matches!(type_of, Some("GUN" | "GUNMOD")) || dusty_mod)
                && state.faults.len() <= MOST_FAULTS
                && state.faults.iter().all(|fault| {
                    recipes.fault(fault).is_some()
                        && !(counted
                            && matches!(fault.as_str(), BLACKPOWDER | UNLUBRICATED | SPENT))
                })
    }

    /// The gun that a tool with `GUN_CLEAN` opens: the wielded one if it has
    /// something to mend, else the first carried one that does.
    pub fn gun_to_clean(&self, tool: u64) -> Option<u64> {
        if !self.gun_cleaner(tool) {
            return None;
        }
        // BN `GUN_CLEAN` takes a firearm, never a loose gun mod.
        let dirty = |id: &u64| self.firearm(*id) && !self.gun_maintenance_options(*id).is_empty();
        let mut carried: Vec<u64> = self
            .instances()
            .filter(|it| it.position.is_none())
            .map(|it| it.id)
            .collect();
        carried.sort_unstable();
        self.weapon_instance()
            .into_iter()
            .chain(carried)
            .find(dirty)
    }

    /// What `gun_repair` checks about the gun, in the order of BN. Returns
    /// the damage in BN thousandths.
    fn gun_repair_target(&self, id: u64) -> Result<i32, GunRepairDenial> {
        use GunRepairDenial as Denial;
        if self.oxygen().is_some() {
            return Err(Denial::Underwater);
        }
        if self.is_riding() {
            return Err(Denial::Mounted);
        }
        let mechanics = self.skill("mechanics");
        if mechanics < 2 {
            return Err(Denial::Skill(2));
        }
        let gun = self
            .instance(id)
            .filter(|it| it.position.is_none())
            .ok_or(Denial::NotCarried)?;
        if !self.firearm(id) {
            return Err(Denial::NotFirearm);
        }
        let def = self.item_definition(gun.kind).ok_or(Denial::NotFirearm)?;
        if def.flags.contains("NO_REPAIR") {
            return Err(Denial::NoRepair);
        }
        // A gun whose damage cannot go below 0 is at its best when whole.
        let whole = self.items.batch(id).map_or(true, |(_, b)| b.damage == 0);
        if self.garment_reinforced(id) || whole && def.unimprovable {
            return Err(Denial::Best);
        }
        let damage = self.items.batch(id).map_or(0, |(_, b)| b.damage);
        if damage == 0 && mechanics < 8 {
            return Err(Denial::Skill(8));
        }
        Ok(i32::try_from(damage).unwrap_or(i32::MAX / 1000) * 1000)
    }

    /// Refuse in the order of BN. `energy` is what the source can give in
    /// charges, so that grid tools of furniture can use this too.
    pub(in crate::world) fn gun_repair_plan(
        &self,
        id: u64,
        kit: &str,
        energy: u32,
    ) -> Result<GunRepairPreview, GunRepairDenial> {
        let before = self.gun_repair_target(id)?;
        let charges = self
            .map
            .catalog()
            .recipe_catalog()
            .ok()
            .and_then(|r| r.gun_kit_charges(kit))
            .ok_or(GunRepairDenial::NoKit)?;
        if energy < charges {
            return Err(GunRepairDenial::NoPower {
                kit: kit.to_owned(),
                charges,
            });
        }
        let step = GunRepairStep::choose(before);
        Ok(GunRepairPreview {
            kit: kit.to_owned(),
            charges,
            step,
            moves: step.moves(self.fine_vision()),
            before,
            after: step.after(before),
        })
    }

    /// The plan with the best carried kit: the lowest cost that has enough
    /// power, then the lowest item id. Also the kit and the power holder.
    fn gun_repair_choice(&self, id: u64) -> Result<(GunRepairPreview, u64, u64), GunRepairDenial> {
        self.gun_repair_target(id)?;
        let recipes = self
            .map
            .catalog()
            .recipe_catalog()
            .map_err(|_| GunRepairDenial::NoKit)?;
        let mut kits: Vec<_> = recipes.gun_kits().collect();
        kits.sort_by_key(|&(name, cost)| (cost, name));
        let mut short = None;
        for (name, cost) in kits {
            let Some(cells) = recipes.gun_kit_cells(name) else {
                continue;
            };
            let mut copies: Vec<u64> = self
                .instances()
                .filter(|it| it.position.is_none() && self.item_id(it.kind) == name)
                .map(|it| it.id)
                .collect();
            copies.sort_unstable();
            for copy in copies {
                // An adaptor in this copy changes what it takes.
                let fitted = self.tool_cells(copy).filter(|_| self.toolmods_enabled());
                let power = self.power_from(copy, fitted.unwrap_or(cells));
                if let Some((holder, level)) = power.filter(|p| p.1 >= cost) {
                    return Ok((self.gun_repair_plan(id, name, level)?, copy, holder));
                }
                short.get_or_insert(GunRepairDenial::NoPower {
                    kit: name.to_owned(),
                    charges: cost,
                });
            }
        }
        Err(short.unwrap_or(GunRepairDenial::NoKit))
    }

    /// The plan with the best carried kit.
    pub fn gun_repair_preview(&self, id: u64) -> Result<GunRepairPreview, GunRepairDenial> {
        if !self.gun_upkeep() {
            return Err(GunRepairDenial::NoKit);
        }
        self.gun_repair_choice(id).map(|c| c.0)
    }

    /// The dispersion of the unloaded gun now and after it is accurized.
    pub fn accurize_dispersion(&self, id: u64) -> Option<[u16; 2]> {
        let mut gun = self.fitted_gun_stats(id)?.into_owned();
        let now = gun.gun_dispersion(None);
        gun.wear_level = -1;
        Some([now, gun.gun_dispersion(None)])
    }

    /// Noise, practice and the new damage. Neither pays nor spends time.
    pub(in crate::world) fn finish_gun_repair(
        &mut self,
        id: u64,
        plan: &GunRepairPreview,
        report: &mut WorkReport,
    ) {
        self.noise(self.player, plan.step.volume(), self.elapsed_moves);
        report.skill = Some("mechanics".into());
        report.practice = self.practice("mechanics", 10, 10);
        match plan.step {
            GunRepairStep::Accurize => {
                self.items.isolate(id);
                self.items.alterations.entry(id).or_default().reinforced = true;
            }
            GunRepairStep::OneStep => {
                let damage = self.items.isolate(id).damage;
                self.set_wear_units(id, damage.saturating_sub(1));
            }
            GunRepairStep::Complete => {
                // BN tells the durability hook only about a complete repair.
                #[cfg(feature = "lua")]
                if let Some((_, batch)) = self.items.batch(id) {
                    let (kind, old) = (batch.kind, batch.damage);
                    self.lua_durability(id, kind, old, 0);
                }
                self.set_wear_units(id, 0);
            }
        }
    }

    /// Repair a firearm at once with a carried kit, then pay its time.
    pub(in crate::world::items) fn repair_gun(&mut self, report: &mut WorkReport) -> Result<()> {
        let id = report.item;
        let (plan, kit, holder) = self.gun_repair_choice(id)?;
        self.finish_gun_repair(id, &plan, report);
        let kind = self.instance(holder).context("missing power holder")?.kind;
        let usage = Consumption {
            tools: vec![Usage {
                id: holder,
                kind: self.item_id(kind).to_owned(),
                count: plan.charges,
                holder: None,
                recoverable: false,
            }],
            reusable: [kit].into(),
            ..Consumption::default()
        };
        self.apply_consumption(&usage);
        report.consumption = usage;
        report.gun_repair = Some(GunRepairResult {
            kit: plan.kit,
            step: plan.step,
            before: plan.before,
            after: plan.after,
        });
        report.completed = true;
        self.work(self.elapsed_cost(plan.moves))
    }
}
