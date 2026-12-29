//! Cutting a barrel or a stock short: BN's `saw_barrel_actor` and
//! `saw_stock_actor`.

use anyhow::{ensure, Context, Result};

use crate::{
    catalog::{GunStats, ItemDefinition},
    gates,
    world::{
        work::{Answer, Choice, Finish, Job, Order, Plan, Target, Tool, Words, Work, Worker},
        World,
    },
};

pub(in crate::world) const BARREL: Job = Job {
    id: "saw_barrel",
    wave: gates::ITEMS_METAL_CUTTING,
    name: ("총열 절단", "Saw down barrel"),
    tools: &[Tool::Quality("SAW_M", 2)],
    choices: |w, worker, target| choices(w, worker, target, Part::Barrel),
    plan: |w, order| plan(w, order, Part::Barrel),
    finish: |w, work| finish(w, work, Part::Barrel),
    check: check_record,
    ..Job::PLAIN
};

pub(in crate::world) const STOCK: Job = Job {
    id: "saw_stock",
    wave: gates::ITEMS_METAL_CUTTING,
    name: ("개머리판 절단", "Saw down stock"),
    tools: &[Tool::Quality("SAW_W", 2)],
    choices: |w, worker, target| choices(w, worker, target, Part::Stock),
    plan: |w, order| plan(w, order, Part::Stock),
    finish: |w, work| finish(w, work, Part::Stock),
    check: check_record,
    ..Job::PLAIN
};

/// A record of a cut that play can have written.
fn check_record(world: &World<'_>, work: &Work) -> Result<()> {
    let order = &work.order;
    ensure!(
        world.gun_mods_enabled()
            && matches!(order.target, Target::Item(_))
            && order.pick.is_empty()
            && order.answer == Answer::None
            && work.notes.is_null(),
        "invalid sawing work"
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Part {
    Barrel,
    Stock,
}

impl Part {
    fn id(self) -> &'static str {
        match self {
            Self::Barrel => "barrel_small",
            Self::Stock => "stock_small",
        }
    }

    fn quality(self) -> &'static str {
        match self {
            Self::Barrel => "SAW_M",
            Self::Stock => "SAW_W",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Refusal {
    NoBarrel,
    BarrelSawn,
    BarrelModified,
    StockSawn,
    StockMount,
    StockModified,
    NoStock,
    NotWood,
}

impl Refusal {
    /// The type alone refuses, so no copy of it can ever be cut.
    fn forever(self) -> bool {
        matches!(self, Self::NoBarrel | Self::NoStock | Self::NotWood)
    }

    fn words(self) -> Words {
        let (ko, en) = match self {
            Self::NoBarrel => ("총열이 너무 짧습니다.", "The barrel is too short."),
            Self::BarrelSawn => (
                "총열을 이미 잘라냈습니다.",
                "The barrel is already sawn-off.",
            ),
            Self::BarrelModified => (
                "개조된 총열은 잘라낼 수 없습니다.",
                "Can't saw off modified barrels.",
            ),
            Self::StockSawn => (
                "개머리판을 이미 잘라냈습니다.",
                "The stock is already sawn-off.",
            ),
            Self::StockMount => (
                "이 총기에서 잘라낼 수 있는 부분이 없습니다.",
                "You can't saw anything off this.",
            ),
            Self::StockModified => (
                "개조된 개머리판은 잘라낼 수 없습니다.",
                "Can't cut off modified stocks.",
            ),
            Self::NoStock => (
                "이 총기에는 개머리판이 없습니다.",
                "This doesn't have a stock.",
            ),
            Self::NotWood => (
                "나무 재질이 아닌 개머리판은 잘라낼 수 없습니다.",
                "Can't cut off non-wooden stocks.",
            ),
        };
        Words::new(ko, en)
    }
}

/// The checks of `can_use_on` in BN's order. `fitted` are all parts, factory
/// ones included, as id and mount. `free_stock` counts the open stock mounts.
fn check(
    def: &ItemDefinition,
    gun: &GunStats,
    fitted: &[(&str, &str)],
    free_stock: u16,
    part: Part,
) -> Result<(), Refusal> {
    use Refusal::*;
    let has = |id: &str| fitted.iter().any(|&(own, _)| own == id);
    let at = |mount: &str| fitted.iter().any(|&(_, own)| own == mount);
    let refusal = match part {
        Part::Barrel if gun.mounts.barrel() == 0 => Some(NoBarrel),
        Part::Barrel if has(part.id()) => Some(BarrelSawn),
        Part::Barrel if at("barrel") => Some(BarrelModified),
        Part::Stock if has(part.id()) => Some(StockSawn),
        Part::Stock if at("stock mount") => Some(StockMount),
        Part::Stock if at("stock") => Some(StockModified),
        Part::Stock if free_stock == 0 || gun.skill == "pistol" => Some(NoStock),
        Part::Stock if !def.materials.iter().any(|m| m == "wood") => Some(NotWood),
        _ => None,
    };
    refusal.map_or(Ok(()), Err)
}

impl World<'_> {
    /// None if `id` is not a gun.
    fn sawable(&self, id: u64, part: Part) -> Option<Result<(), Refusal>> {
        let kind = self.instance(id)?.kind;
        let data = self.map.catalog();
        let gun = data.gun_stats(kind)?;
        let def = self.item_definition(kind)?;
        let fitted: Vec<_> = data
            .integral_mods(kind)
            .chain(self.mod_kinds(id))
            .filter_map(|k| {
                let mount = data.gun_mod_stats(k)?.location.as_str();
                Some((self.item_id(k), mount))
            })
            .collect();
        let stats = self.fitted_gun_stats(id)?;
        let free = stats.mounts.slots.get("stock").copied().unwrap_or(0);
        Some(check(def, gun, &fitted, free, part))
    }

    /// BN opens the menu of guns from the saw.
    fn saw_in_reach(&self, part: Part) -> bool {
        let Ok(recipes) = self.map.catalog().recipe_catalog() else {
            return false;
        };
        let saws = |id: &str| recipes.quality(id, part.quality()).is_some_and(|n| n >= 2);
        let held = self.instances().any(|it| {
            let near = it.position.map_or(true, |p| self.can_access_items(p));
            near && saws(self.item_id(it.kind))
        });
        held || self.installed_bionics().any(|(b, _)| {
            (!b.flags.contains("BIONIC_TOGGLED") || self.bionic_active(&b.id))
                && b.fake_item.as_deref().is_some_and(saws)
        })
    }

    /// BN moves of `item::obtain`, which takes the gun in hand to saw it.
    fn saw_cost(&self, id: u64) -> Option<u32> {
        let item = self.instance(id)?;
        let (weight, volume) = self.dimensions(item);
        // The cost in the pack without its base and its part for the volume.
        let hands = self.handling_cost_for_size(item, weight, 0) - 100;
        let bulk = (volume / 20).min(200) as u32;
        Some(match item.position {
            Some(p) => {
                let far = self.player.x.abs_diff(p.x).max(self.player.y.abs_diff(p.y));
                (80 + bulk + hands).min(400) + 100 * u32::from(far)
            }
            None if self.weapon_instance() == Some(id) => hands,
            None if item.equipped => (50 + hands).min(400),
            None => self.handling_moves(item),
        })
    }
}

fn gun(order: &Order) -> Option<u64> {
    match order.target {
        Target::Item(id) => Some(id),
        _ => None,
    }
}

fn not_a_gun() -> Words {
    Words::new("그건 총이 아닙니다.", "It's not a gun.")
}

fn choices(world: &World<'_>, worker: Worker, target: &Target, part: Part) -> Vec<Choice> {
    let Target::Item(id) = *target else {
        return Vec::new();
    };
    let offered = worker == Worker::Survivor
        && world.gun_mods_enabled()
        && world
            .sawable(id, part)
            .is_some_and(|r| !r.is_err_and(Refusal::forever))
        && world.saw_in_reach(part);
    offered.then(Choice::default).into_iter().collect()
}

fn plan(world: &World<'_>, order: &Order, part: Part) -> Result<Plan, Words> {
    let id = gun(order).ok_or_else(not_a_gun)?;
    world
        .sawable(id, part)
        .ok_or_else(not_a_gun)?
        .map_err(Refusal::words)?;
    let need = match order.tool {
        Some(tool) => world
            .instance(tool)
            .and_then(|it| world.item_definition(it.kind))
            .map_or(0, |def| def.charges_per_use),
        // BN asks a toolset for its power and takes none for this.
        None => world.implant_charges(part.quality()),
    };
    let powered = match order.tool {
        Some(tool) => world.power(tool).is_some_and(|(_, level)| level >= need),
        None => world.affords(None, need),
    };
    if need > 0 && !powered {
        return Err(Words::new(
            format!("충전량이 모자랍니다. {need} 필요."),
            format!("Not enough charges, {need} required."),
        ));
    }
    let moves = world.saw_cost(id).ok_or_else(not_a_gun)?;
    Ok(Plan { moves, note: None })
}

fn finish(world: &mut World<'_>, work: &mut Work, part: Part) -> Result<Finish> {
    let id = gun(&work.order).context("no gun to saw")?;
    // The gun may have changed while the work was paused.
    if let Err(refusal) = world.sawable(id, part).context("no gun to saw")? {
        return Ok(Finish {
            said: vec![refusal.words()],
            next: None,
        });
    }
    let data = world.map.catalog();
    let kind = data.item_kind(part.id()).context("missing sawn part")?;
    ensure!(data.gun_mod_stats(kind).is_some(), "not a gun part");
    // Of two equal guns only this one is cut.
    world.items.isolate(id);
    let fitted = world.insert_raw_items(kind, 1, None)?;
    world.install_mod(id, fitted);
    if world.instance(id).is_some_and(|it| it.position.is_some()) {
        world.invalidate_visibility();
    }
    let (ko, en) = match part {
        Part::Barrel => ("총열을 잘라냈습니다.", "You saw down the barrel."),
        Part::Stock => ("개머리판을 잘라냈습니다.", "You saw down the stock."),
    };
    Ok(Finish {
        said: vec![Words::new(ko, en)],
        next: None,
    })
}
