//! Cutting metal on a neighbouring square: BN's `hacksaw_activity_actor`,
//! `boltcutting_activity_actor` and `oxytorch_activity_actor`.

use std::ops::RangeInclusive;

use anyhow::{ensure, Context, Result};

use super::index;
use crate::{
    catalog::cutting::{cut, Blade, Cut},
    character::StartingItem,
    gates,
    world::{
        items::ItemDrop,
        work::{
            Answer, Choice, Finish, Flow, Job, Order, Pace, Plan, Target, Tool, Words, Work, Worker,
        },
        World,
    },
    Point,
};

pub(in crate::world) const HACKSAW: Job = Job {
    id: "hacksaw",
    wave: gates::ITEMS_METAL_CUTTING,
    name: ("금속 절단", "Cut metal"),
    tools: &[Tool::Quality("SAW_M", 2), Tool::Action("HACKSAW")],
    choices: |w, worker, target| choices(w, worker, target, Blade::Hacksaw),
    plan: |w, order| plan(w, order, Blade::Hacksaw),
    ready: |w, work| ready(w, work, Blade::Hacksaw),
    pace: |w, work| w.activity_pace("ACT_HACKSAW", work.order.worker),
    turn: |w, work| turn(w, work, Blade::Hacksaw),
    finish: |w, work| finish(w, work, Blade::Hacksaw),
    check: |w, work| check(w, work, Blade::Hacksaw),
    ..Job::PLAIN
};

pub(in crate::world) const BOLT_CUTTERS: Job = Job {
    id: "bolt_cutters",
    wave: gates::ITEMS_METAL_CUTTING,
    name: ("볼트/철사 절단", "Cut bolts or wires"),
    tools: &[Tool::Action("BOLTCUTTERS")],
    choices: |w, worker, target| choices(w, worker, target, Blade::BoltCutters),
    plan: |w, order| plan(w, order, Blade::BoltCutters),
    ready: |w, work| ready(w, work, Blade::BoltCutters),
    pace: |w, work| w.activity_pace("ACT_BOLTCUTTING", work.order.worker),
    turn: |w, work| turn(w, work, Blade::BoltCutters),
    finish: |w, work| finish(w, work, Blade::BoltCutters),
    check: |w, work| check(w, work, Blade::BoltCutters),
    ..Job::PLAIN
};

pub(in crate::world) const TORCH: Job = Job {
    id: "cutting_torch",
    wave: gates::ITEMS_METAL_CUTTING,
    name: ("산소 절단", "Cut up metal"),
    tools: &[Tool::Action("OXYTORCH")],
    choices: |w, worker, target| choices(w, worker, target, Blade::Torch),
    plan: |w, order| plan(w, order, Blade::Torch),
    ready: |w, work| ready(w, work, Blade::Torch),
    // ACT_OXYTORCH has no `complex_moves`.
    pace: |_, _| Pace::Fixed(100),
    turn: |w, work| turn(w, work, Blade::Torch),
    finish: |w, work| finish(w, work, Blade::Torch),
    check: |w, work| check(w, work, Blade::Torch),
    ..Job::PLAIN
};

fn choices(world: &World<'_>, worker: Worker, target: &Target, blade: Blade) -> Vec<Choice> {
    let Target::Square(p) = *target else {
        return Vec::new();
    };
    // BN gives NPCs no way to start these.
    let offered = worker == Worker::Survivor
        && world.settlement_enabled()
        && p != world.player
        && world.map.at(p).is_some_and(|c| cut(c, blade).is_some());
    offered.then(Choice::default).into_iter().collect()
}

fn nothing_to_cut() -> Words {
    Words::new("그건 절단할 수 없습니다.", "You can't cut that.")
}

fn ran_out() -> Words {
    Words::new(
        "도구의 충전량이 바닥났습니다.",
        "The tool ran out of charges.",
    )
}

/// What the tool takes for a turn of work. No item means the saw of an
/// implant, which takes a kJ of bionic power.
fn per_turn(world: &World<'_>, tool: Option<u64>) -> u32 {
    let Some(id) = tool else {
        return world.implant_charges("SAW_M");
    };
    let kind = world.instance(id).map(|it| it.kind);
    let def = kind.and_then(|kind| world.item_definition(kind));
    def.map_or(0, |def| def.charges_per_use)
}

/// The seconds of work that the turn `number` covers, at the present pace.
/// BN counts charges and noise by its turns, not by its moves of work. A saw
/// does nothing in the last second.
fn seconds(world: &World<'_>, work: &Work, blade: Blade, number: u32) -> RangeInclusive<u64> {
    let job = match blade {
        Blade::Hacksaw => &HACKSAW,
        Blade::BoltCutters => &BOLT_CUTTERS,
        Blade::Torch => &TORCH,
    };
    let rate = u64::from(world.work_rate(job, work));
    let at = |n: u32| u64::from(n) * 100 / rate;
    let last = blade != Blade::Torch && number.saturating_mul(100) >= work.total;
    at(number - 1) + 1..=at(number).saturating_sub(u64::from(last))
}

/// A record of a cut that play can have written.
fn check(world: &World<'_>, work: &Work, blade: Blade) -> Result<()> {
    let order = &work.order;
    // A torch notes the tank that it burns.
    let notes = work.notes.is_null() || blade == Blade::Torch && work.notes.is_u64();
    ensure!(
        world.settlement_enabled()
            && matches!(order.target, Target::Square(_))
            && order.pick.is_empty()
            && order.answer == Answer::None
            && work.total > 0
            && work.total % 100 == 0
            && notes,
        "invalid cutting work"
    );
    Ok(())
}

/// The conditions to work on `p`, apart from the charges.
fn able<'a>(world: &World<'a>, p: Point, blade: Blade) -> Result<&'a Cut, Words> {
    if world.is_riding() {
        return Err(Words::new(
            "탑승 중에는 할 수 없습니다.",
            "You cannot do that while mounted.",
        ));
    }
    if blade == Blade::Torch && !world.shields_glare() {
        return Err(Words::new(
            "작업을 시작하려면 용접용 고글이 필요합니다.",
            "You need welding goggles to do that.",
        ));
    }
    let cell = world
        .work_square(p)
        .map_err(|_| Words::new("그 자리가 비어 있지 않습니다.", "Something is in the way."))?;
    cut(cell, blade).ok_or_else(nothing_to_cut)
}

fn square(order: &Order) -> Result<Point, Words> {
    match order.target {
        Target::Square(p) => Ok(p),
        _ => Err(nothing_to_cut()),
    }
}

fn plan(world: &World<'_>, order: &Order, blade: Blade) -> Result<Plan, Words> {
    let cut = able(world, square(order)?, blade)?;
    let total = cut.seconds.saturating_mul(100);
    let paused = world
        .current_work()
        .filter(|work| {
            let job = match blade {
                Blade::Hacksaw => HACKSAW.id,
                Blade::BoltCutters => BOLT_CUTTERS.id,
                Blade::Torch => TORCH.id,
            };
            work.zone == world.active_zone() && work.continues(job, order)
        })
        .map(|work| (work.total, work.worked));
    let moves = paused.map_or(total, |(total, worked)| total - worked);
    let each = per_turn(world, order.tool);
    // BN asks for the charges of the whole cut. A torch asks for those of the
    // turns that are left, so that a paused cut can be finished.
    let need = match blade {
        Blade::Torch => {
            let turns = paused.map_or(cut.seconds, |(total, worked)| total / 100 - worked / 100);
            each.saturating_mul(turns)
        }
        _ => each,
    };
    if need > 0 && !world.affords(order.tool, need) {
        return Err(Words::new(
            format!("충전량이 모자랍니다. {need} 필요."),
            format!("Not enough charges to cut this, {need} required."),
        ));
    }
    let note = (blade == Blade::Torch && need > 0)
        .then(|| Words::new(format!("충전 {need}"), format!("{need} charges")));
    Ok(Plan { moves, note })
}

fn ready(world: &World<'_>, work: &Work, blade: Blade) -> Result<(), Words> {
    able(world, square(&work.order)?, blade)?;
    if work.remaining() == 0 {
        return Ok(());
    }
    // A slow worker spends several seconds in one turn of the engine.
    let next = seconds(world, work, blade, work.worked / 100 + 1);
    let need = per_turn(world, work.order.tool).saturating_mul(next.count() as u32);
    if need > 0 && !world.affords(work.order.tool, need) {
        return Err(ran_out());
    }
    Ok(())
}

fn turn(world: &mut World<'_>, work: &mut Work, blade: Blade) -> Result<Flow> {
    let passed = seconds(world, work, blade, work.worked / 100);
    let each = per_turn(world, work.order.tool);
    let need = each.saturating_mul(passed.clone().count() as u32);
    if need > 0 && !world.pay_cut(work, need, each) {
        return Ok(Flow::Stop(ran_out()));
    }
    // BN goes by the calendar: once a minute and every second second.
    let volume = match blade {
        Blade::Hacksaw => passed.clone().any(|s| s % 60 == 1).then_some(80),
        Blade::BoltCutters => None,
        Blade::Torch => passed.clone().any(|s| s % 2 == 1).then_some(65),
    };
    if let (Some(volume), Target::Square(p)) = (volume, &work.order.target) {
        world.noise(*p, volume, world.elapsed_moves);
    }
    Ok(Flow::Go)
}

impl World<'_> {
    /// The kJ that a turn takes of an implant tool with `quality` 2, which
    /// BN's fake items with `USES_BIONIC_POWER` draw from the bionic power.
    pub(in crate::world) fn implant_charges(&self, quality: &str) -> u32 {
        let Ok(recipes) = self.map.catalog().recipe_catalog() else {
            return 0;
        };
        self.installed_bionics()
            .filter(|(b, _)| !b.flags.contains("BIONIC_TOGGLED") || self.bionic_active(&b.id))
            .filter_map(|(b, _)| b.fake_item.as_deref())
            .filter(|id| recipes.quality(id, quality).is_some_and(|n| n >= 2))
            .filter_map(|id| self.map.catalog().item_definition(id))
            .find(|def| def.flags.contains("USES_BIONIC_POWER"))
            .map_or(0, |def| def.charges_per_use)
    }

    /// Whether `need` charges are there for `tool`, or without an item as kJ
    /// of bionic power.
    pub(in crate::world) fn affords(&self, tool: Option<u64>, need: u32) -> bool {
        match tool {
            Some(id) => self.fuel(id, need).is_some_and(|(_, level)| level >= need),
            None => self.bionic_power_j() / 1000 >= u64::from(need),
        }
    }

    /// Take `need` charges for a turn of a cut. A torch burns one tank while
    /// that holds the rest of the cut, as BN has one tank in the torch.
    fn pay_cut(&mut self, work: &mut Work, need: u32, each: u32) -> bool {
        let Some(tool) = work.order.tool else {
            if !self.affords(None, need) {
                return false;
            }
            self.change_implant_power(-i64::from(need) * 1000);
            return true;
        };
        let turns = (work.total - work.worked) / 100 + 1;
        let rest = need.max(each.saturating_mul(turns));
        let kept = work.notes.as_u64().filter(|&id| {
            self.instance(id).is_some_and(|it| it.position.is_none())
                && self.gas_level(id).is_some_and(|level| level >= rest)
        });
        let holder = kept.or_else(|| self.fuel(tool, rest).map(|(id, _)| id));
        let Some(holder) = holder else {
            return false;
        };
        if self.gas_level(holder).is_some() {
            work.notes = holder.into();
        }
        self.drain(holder, need)
    }

    /// BN `has_quality( GLARE, 2 )`: carried or worn goggles, or an implant.
    fn shields_glare(&self) -> bool {
        let Ok(recipes) = self.map.catalog().recipe_catalog() else {
            return false;
        };
        let shields = |id: &str| recipes.quality(id, "GLARE").is_some_and(|n| n >= 2);
        let carried = self
            .items
            .batches()
            .any(|(_, b)| b.position.is_none() && shields(self.item_id(b.kind)));
        carried
            || self.installed_bionics().any(|(b, _)| {
                (!b.flags.contains("BIONIC_TOGGLED") || self.bionic_active(&b.id))
                    && b.fake_item.as_deref().is_some_and(shields)
            })
    }

    /// The holder of at least `need` charges for `tool` and its level: the
    /// tool itself, a battery, or of the carried welding tanks the one with
    /// the least gas that will do. BN keeps one tank in the torch, so the gas
    /// of several is not added, and a tank inside goes first. Else the fullest.
    fn fuel(&self, tool: u64, need: u32) -> Option<(u64, u32)> {
        let kind = self.instance(tool)?.kind;
        let def = self.item_definition(kind)?;
        if def.tool_capacity > 0 || !def.tool_cells.is_empty() {
            return self.power(tool);
        }
        let tanks = self.items.batches().filter_map(|(id, b)| {
            let fits = b.position.is_none() && def.gas_cells.contains(self.item_id(b.kind));
            fits.then(|| Some((id, self.gas_level(id)?)))?
        });
        tanks
            .chain(self.inner_cells(tool))
            .min_by_key(|&(id, level)| {
                let short = level < need;
                let order = if short { u32::MAX - level } else { level };
                (short, !short && !self.is_nested(id), order, id)
            })
    }

    /// BN's `flammable_items_at`: whether something on `p` can take fire.
    fn burnable_goods(&self, p: Point) -> bool {
        let Some(cell) = self.map.at(p) else {
            return false;
        };
        let has = |flag: &str| {
            let furniture = cell.furniture.is_some_and(|f| f.flags.contains(flag));
            furniture || cell.terrain.flags.contains(flag)
        };
        if has("SEALED") && !has("ALLOW_FIELD_EFFECT") {
            return false;
        }
        let data = self.map.catalog();
        self.items.batches().any(|(_, b)| {
            let def = data.definition_for_item(b.kind);
            b.position == Some(p) && def.is_some_and(|d| data.flammable(d, 0))
        })
    }

    /// Lay one by-product stack or item. BN loses what fits nowhere, but a
    /// torch drops it at the worker's feet.
    fn drop_by_product(&mut self, p: Point, item: &str, count: u32, torch: bool) -> Result<()> {
        let data = self.map.catalog();
        let stack = data
            .item_definition(item)
            .context("unknown by-product")?
            .count_by_charges;
        let (copies, charges) = if stack {
            (1, Some(count))
        } else {
            (count, None)
        };
        for _ in 0..copies {
            let one = StartingItem {
                id: item.to_owned(),
                count: 1,
                charges,
                ..StartingItem::default()
            };
            let drops = self.place_overflowing(p, std::slice::from_ref(&one), false)?;
            if torch && drops.contains(&ItemDrop::Refused) {
                self.place_bn_stack(self.player, &[one])?;
            }
        }
        Ok(())
    }
}

fn finish(world: &mut World<'_>, work: &mut Work, blade: Blade) -> Result<Finish> {
    let p = square(&work.order).map_err(anyhow::Error::new)?;
    // The tile as it is now.
    let mut cell = world.map.at(p).context("outside the map")?;
    let cut = cut(cell, blade).context("nothing to cut")?;
    let data = world.map.catalog();
    if cell.furniture.is_some() {
        cell.furniture = match cut.result.as_deref() {
            Some(id) => Some(data.furniture(id).context("unknown furniture")?),
            None => None,
        };
    } else {
        cell.terrain = match cut.result.as_deref() {
            Some("t_null") => world.floor_over(world.active_zone(), p)?,
            Some(id) => data.terrain(id).context("unknown terrain")?,
            None => cell.terrain,
        };
    }
    world.edit_site(p, cell);
    let at = index(&world.map, p);
    world.site_mut().crops.remove(&at);
    if blade == Blade::BoltCutters {
        world.noise(p, 60, world.elapsed_moves);
    }
    let torch = blade == Blade::Torch;
    for y in &cut.yields {
        let count = y.roll(&mut work.rolls);
        if count > 0 {
            world.drop_by_product(p, &y.item, count, torch)?;
        }
    }
    // BN throws the die before it looks for goods that burn.
    if torch && work.rolls.below(2) == 0 && world.burnable_goods(p) {
        world.torch_fire(p);
    }
    Ok(Finish {
        said: vec![Words::new(
            "금속 절단을 마쳤다.",
            "You finish cutting the metal.",
        )],
        next: None,
    })
}

#[cfg(test)]
mod tests {
    use crate::{world::World, MapSpec, Point, Survivor, Wave};

    /// The volume of a fitted part of 0 ml differs from that of one of 1 ml,
    /// although both types show 1 ml. A save must tell the two apart.
    #[test]
    fn a_save_binds_the_bare_volume_of_a_part() {
        let catalog = |volume: &str| {
            let data = serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                {"type":"GUNMOD","id":"stub","name":{"str":"stub"},"description":"x",
                 "symbol":":","color":"white","volume":volume,"weight":"1 g",
                 "location":"barrel","mod_targets":["rifle"],"material":["steel"]},
            ]);
            crate::Catalog::from_json(&data.to_string()).unwrap()
        };
        let (bare, full) = (catalog("0 ml"), catalog("1 ml"));
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_floor"}))
                .unwrap();
        let here = Point { x: 0, y: 0 };
        let game = |data| {
            let mut w = World::new(spec.build(data).unwrap(), here).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.prepare_gun_mods().unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_ranged().unwrap();
            w
        };
        let kind = bare.item_kind("stub").unwrap();
        assert!(bare.gun_mod_stats(kind).is_some(), "not a part");
        assert!(game(&bare).gun_mods_enabled());
        let mut w = game(&bare);
        w.place_item(Point { x: 1, y: 0 }, kind, 1).unwrap();
        let save = w.snapshot().unwrap();
        let load = |data| game(data).restore_snapshot(&save, |_| anyhow::bail!("one zone"));
        load(&bare).unwrap();
        assert!(load(&full).is_err());
    }
}
