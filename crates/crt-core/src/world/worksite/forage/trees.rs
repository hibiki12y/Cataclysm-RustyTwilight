//! The hickory root, the maple tap and fertilizer.

use anyhow::{ensure, Context, Result};

use super::{action, line, square_of, tally, words, Found};
use crate::{
    world::{
        gates,
        work::{Choice, Finish, Interruption, Job, Order, Plan, Words, Work},
        CropStage, World,
    },
    Outcome, Point, MOVES_PER_TURN,
};

const HICKORIES: [&str; 1] = ["tree_hickory"];
const MAPLES: [&str; 1] = ["tree_maple"];
const TAPPED: [&str; 1] = ["tree_maple_tapped"];
/// BN takes 20 seconds to drive a spile in or out.
const TAP_MOVES: u32 = 20 * MOVES_PER_TURN;

pub(in crate::world::worksite) const HICKORY_ROOT: Job = Job {
    id: "forage_hickory_root",
    wave: gates::W_FORAGE,
    name: ("히코리 뿌리 캐기", "Dig up the hickory"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| match world.flora_target(worker, target) {
        Some((_, cell)) if HICKORIES.contains(&action(cell)) => line(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        world.diggable_hickory(order)?;
        Ok(Plan {
            moves: TAP_MOVES / (world.survival() + 1) + MOVES_PER_TURN,
            note: Some(words("나무가 죽습니다.", "This kills the tree.")),
        })
    },
    ready: |world, work| world.diggable_hickory(&work.order),
    finish: |world, work| world.dig_hickory(work),
    ..Job::PLAIN
};

pub(in crate::world::worksite) const TAP: Job = Job {
    id: "maple_tap",
    wave: gates::W_FORAGE,
    name: ("수액 꼭지 박기", "Tap the maple"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| match world.flora_target(worker, target) {
        Some((_, cell)) if MAPLES.contains(&action(cell)) => line(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        world.spile_for(order)?;
        Ok(Plan {
            moves: TAP_MOVES,
            note: None,
        })
    },
    ready: |world, work| world.spile_for(&work.order).map(drop),
    finish: |world, work| {
        let spile = world.spile_for(&work.order)?;
        world.spend_carried(spile, 1);
        world.set_maple(work, "t_tree_maple_tapped")?;
        Ok(Finish {
            said: vec![words(
                "수액 꼭지를 박았습니다.",
                "You drive the spile into the maple.",
            )],
            next: None,
        })
    },
    ..Job::PLAIN
};

pub(in crate::world::worksite) const VESSEL: Job = Job {
    id: "maple_vessel",
    wave: gates::W_FORAGE,
    name: ("수액 통 놓기", "Place a vessel"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| {
        let Some((at, cell)) = world.flora_target(worker, target) else {
            return Vec::new();
        };
        if !TAPPED.contains(&action(cell)) {
            return Vec::new();
        }
        let choices: Vec<_> = world
            .sap_vessels(at)
            .into_iter()
            .map(|(id, name)| Choice {
                pick: id.to_string(),
                label: Some(Words::new(name.clone(), name)),
                ..Choice::default()
            })
            .collect();
        if choices.is_empty() {
            line()
        } else {
            choices
        }
    },
    plan: |world, order| {
        world.vessel_for(order)?;
        Ok(Plan::default())
    },
    ready: |world, work| world.vessel_for(&work.order).map(drop),
    finish: |world, work| {
        let (at, vessel) = world.vessel_for(&work.order)?;
        world.move_item(vessel, at)?;
        Ok(Finish {
            said: vec![words("수액 통을 놓았습니다.", "You place the vessel.")],
            next: None,
        })
    },
    check: |_, work| {
        ensure!(
            work.notes.is_null()
                && (work.order.pick.is_empty() || work.order.pick.parse::<u64>().is_ok()),
            "invalid vessel of a maple"
        );
        Ok(())
    },
    ..Job::PLAIN
};

pub(in crate::world::worksite) const VESSEL_TAKE: Job = Job {
    id: "maple_vessel_take",
    wave: gates::W_FORAGE,
    name: ("수액 통 회수", "Take the vessel"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| match world.flora_target(worker, target) {
        Some((at, cell)) if TAPPED.contains(&action(cell)) && !world.lying_on(at).is_empty() => {
            line()
        }
        _ => Vec::new(),
    },
    plan: |world, order| {
        let at = world.vessel_to_take(order)?;
        let moves = world
            .lying_on(at)
            .into_iter()
            .map(|item| world.handling_moves(item))
            .sum();
        Ok(Plan { moves, note: None })
    },
    ready: |world, work| world.vessel_to_take(&work.order).map(drop),
    finish: |world, work| {
        let at = world.vessel_to_take(&work.order)?;
        let mut found = Found::default();
        for item in world.lying_on(at) {
            let name = world.kind_name(world.item_id(item.kind));
            world.move_item(item.id, world.player)?;
            let taken = matches!(world.pickup_preview(item.id), Outcome::PickedUp(_));
            if taken {
                world.pickup(item.id);
            }
            let list = if taken {
                &mut found.taken
            } else {
                &mut found.feet
            };
            tally(list, &name, 1);
        }
        Ok(Finish {
            said: found.said("회수함", "Taken"),
            next: None,
        })
    },
    ..Job::PLAIN
};

pub(in crate::world::worksite) const UNTAP: Job = Job {
    id: "maple_untap",
    wave: gates::W_FORAGE,
    name: ("수액 꼭지 뽑기", "Remove the tap"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| match world.flora_target(worker, target) {
        Some((_, cell)) if TAPPED.contains(&action(cell)) => line(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        world.removable_tap(order)?;
        Ok(Plan {
            moves: TAP_MOVES,
            note: None,
        })
    },
    ready: |world, work| world.removable_tap(&work.order).map(drop),
    finish: |world, work| {
        let at = world.removable_tap(&work.order)?;
        for item in world.lying_on(at) {
            world.move_item(item.id, world.player)?;
        }
        if world.map.catalog().item_kind("tree_spile").is_some() {
            let mut made = Vec::new();
            world.make_product("tree_spile", 1, world.player, None, &mut made)?;
        }
        world.set_maple(work, "t_tree_maple")?;
        Ok(Finish {
            said: vec![words("수액 꼭지를 뽑았습니다.", "You remove the spile.")],
            next: None,
        })
    },
    ..Job::PLAIN
};

pub(in crate::world::worksite) const FERTILIZE: Job = Job {
    id: "crop_fertilize",
    wave: gates::W_FORAGE,
    name: ("비료 주기", "Fertilize"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| {
        let growing = world.flora_target(worker, target).is_some_and(|(at, _)| {
            world
                .crop_at(at)
                .is_some_and(|c| c.stage != CropStage::Harvest)
        });
        if !growing {
            return Vec::new();
        }
        let choices: Vec<_> = world
            .fertilizers()
            .into_iter()
            .map(|source| {
                let name = world.kind_name(&source.kind);
                Choice {
                    pick: source.kind,
                    label: Some(Words::new(name.clone(), name)),
                    ..Choice::default()
                }
            })
            .collect();
        if choices.is_empty() {
            line()
        } else {
            choices
        }
    },
    plan: |world, order| {
        world.fertilizer_for(order)?;
        Ok(Plan {
            moves: 10 * MOVES_PER_TURN,
            note: None,
        })
    },
    ready: |world, work| world.fertilizer_for(&work.order).map(drop),
    finish: |world, work| {
        let (at, source) = world.fertilizer_for(&work.order)?;
        if source.liquid {
            world.remove_liquid_portions(source.id, 1);
        } else {
            world.spend_carried(source.id, 1);
        }
        world.fertilize_crop(at)?;
        Ok(Finish {
            said: vec![words(
                "작물에 비료를 주었습니다.",
                "You fertilize the plant.",
            )],
            next: None,
        })
    },
    check: |world, work| {
        let pick = &work.order.pick;
        ensure!(
            work.notes.is_null() && (pick.is_empty() || world.is_fertilizer(pick)),
            "invalid fertilizer"
        );
        Ok(())
    },
    ..Job::PLAIN
};

/// A carried pack of fertilizer, or a carried vessel with the liquid one.
struct Source {
    kind: String,
    id: u64,
    liquid: bool,
}

impl World<'_> {
    fn diggable_hickory(&self, order: &Order) -> Result<(), Words> {
        self.flora_square(order, &HICKORIES)?;
        if !self.carried_quality("DIG") {
            return Err(words(
                "땅을 파는데 쓸 도구가 없습니다.",
                "You have no tool to dig with…",
            ));
        }
        if self.map.catalog().terrain("t_tree_hickory_dead").is_none() {
            return Err(words(
                "뿌리를 캘 수 없습니다.",
                "Its root cannot be dug up.",
            ));
        }
        Ok(())
    }

    /// BN `tree_hickory` after the nuts.
    fn dig_hickory(&mut self, work: &mut Work) -> Result<Finish> {
        let at = square_of(&work.order).context("no square")?;
        let mut cell = self.map.at(at).context("outside the map")?;
        cell.terrain = self
            .map
            .catalog()
            .terrain("t_tree_hickory_dead")
            .context("missing dead hickory")?;
        let roots = 1 + work.rolls.below(3 + u64::from(self.survival()));
        let mut found = Found::default();
        for _ in 0..roots {
            self.gather("hickory_root", true, &mut found)?;
        }
        self.edit_site(at, cell);
        Ok(Finish {
            said: found.said("캠", "Dug up"),
            next: None,
        })
    }

    /// The spile that taps the maple, after BN's checks in BN's order. A
    /// carried one serves before one that lies in reach.
    fn spile_for(&self, order: &Order) -> Result<u64, Words> {
        self.flora_square(order, &MAPLES)?;
        if !self.carried_quality("DRILL") {
            return Err(words(
                "단풍나무에 삽관하려면 껍질을 뚫을 도구가 필요합니다.",
                "You need a tool to drill the crust to tap this maple tree.",
            ));
        }
        if !self.carried_quality("HAMMER") {
            return Err(words(
                "단풍나무에 삽관하려면 관을 때려박을 도구가 필요합니다.",
                "You need a tool to hammer the spile into the crust to tap this maple tree.",
            ));
        }
        if self.map.catalog().terrain("t_tree_maple_tapped").is_none() {
            return Err(words("꼭지를 박을 수 없습니다.", "This cannot be tapped."));
        }
        self.instances()
            .filter(|i| self.item_id(i.kind) == "tree_spile" && self.usable_here(i.id, i.position))
            .min_by_key(|i| (i.position.is_some(), i.id))
            .map(|i| i.id)
            .ok_or_else(|| {
                words(
                    "단풍나무에 삽관하려면 수액 꼭지가 필요합니다.",
                    "You need a tree spile to tap this maple tree.",
                )
            })
    }

    fn set_maple(&mut self, work: &Work, terrain: &str) -> Result<()> {
        let at = square_of(&work.order).context("no square")?;
        let mut cell = self.map.at(at).context("outside the map")?;
        cell.terrain = self
            .map
            .catalog()
            .terrain(terrain)
            .context("missing maple")?;
        self.edit_site(at, cell);
        Ok(())
    }

    /// Carried or reachable vessels with room for sap, one for each kind and
    /// filling.
    fn sap_vessels(&self, tree: Point) -> Vec<(u64, String)> {
        let Some(sap) = self.map.catalog().item_kind("maple_sap") else {
            return Vec::new();
        };
        let mut found: Vec<_> = self
            .instances()
            .filter(|i| {
                i.position != Some(tree)
                    && self.usable_here(i.id, i.position)
                    && !self.worn_armor_ids().any(|worn| worn == i.id)
                    && self.room_when_set_down(i.id, sap) > 0
            })
            .collect();
        found.sort_by_key(|i| (i.position.is_some(), i.id));
        let mut seen = Vec::new();
        found.retain(|i| {
            let like = (i.kind, self.contents(i.id).map(|s| s.charges));
            let new = !seen.contains(&like);
            seen.push(like);
            new
        });
        found
            .into_iter()
            .map(|i| (i.id, self.kind_name(self.item_id(i.kind))))
            .collect()
    }

    fn vessel_for(&self, order: &Order) -> Result<(Point, u64), Words> {
        let (at, _) = self.flora_square(order, &TAPPED)?;
        if !self.lying_on(at).is_empty() {
            return Err(words(
                "이미 통이 놓여 있습니다.",
                "There is already a vessel here.",
            ));
        }
        let none = || {
            words(
                "수액을 받을 통이 없습니다.",
                "You have no vessel for the sap.",
            )
        };
        let id = order.pick.parse().map_err(|_| none())?;
        let sap = self.map.catalog().item_kind("maple_sap").ok_or_else(none)?;
        let usable = self
            .instance(id)
            .is_some_and(|i| i.position.map_or(true, |p| self.can_access_items(p)))
            && self.room_when_set_down(id, sap) > 0;
        usable.then_some((at, id)).ok_or_else(none)
    }

    fn vessel_to_take(&self, order: &Order) -> Result<Point, Words> {
        let (at, _) = self.flora_square(order, &TAPPED)?;
        if self.lying_on(at).is_empty() {
            return Err(words("놓인 통이 없습니다.", "There is no vessel here."));
        }
        Ok(at)
    }

    fn removable_tap(&self, order: &Order) -> Result<Point, Words> {
        let (at, _) = self.flora_square(order, &TAPPED)?;
        if !self.carried_quality("HAMMER") {
            return Err(words(
                "꼭지를 뽑을 망치가 없습니다.",
                "You need a tool to hammer the spile out.",
            ));
        }
        if self.map.catalog().terrain("t_tree_maple").is_none() {
            return Err(words("꼭지를 뽑을 수 없습니다.", "The spile is stuck."));
        }
        Ok(at)
    }

    /// Put one item on a square, from the pack or from another square. A tapped
    /// tree is sealed, so no ordinary command does this.
    fn move_item(&mut self, id: u64, to: Point) -> Result<()> {
        let item = self.instance(id).context("missing item")?;
        if item.position == Some(to) {
            return Ok(());
        }
        if item.position.is_some() {
            self.collect(item);
        }
        let count = self.instance(id).context("missing item")?.count;
        let outcome = self.place_carried_and_leave(id, count, to);
        ensure!(
            matches!(outcome, Outcome::Dropped(..)),
            "cannot move the item: {outcome:?}"
        );
        Ok(())
    }

    fn is_fertilizer(&self, id: &str) -> bool {
        self.map
            .catalog()
            .item_definition(id)
            .is_some_and(|d| d.flags.contains("FERTILIZER"))
    }

    /// One source for each kind of fertilizer that the survivor carries.
    fn fertilizers(&self) -> Vec<Source> {
        let mut found: Vec<_> = self
            .instances()
            .filter(|i| i.position.is_none())
            .filter_map(|i| {
                let liquid = self.contents(i.id).map(|stack| stack.kind);
                let kind = self.item_id(liquid.unwrap_or(i.kind));
                self.is_fertilizer(kind).then(|| Source {
                    kind: kind.to_owned(),
                    id: i.id,
                    liquid: liquid.is_some(),
                })
            })
            .collect();
        found.sort_by(|a, b| (&a.kind, a.id).cmp(&(&b.kind, b.id)));
        found.dedup_by(|a, b| a.kind == b.kind);
        found
    }

    fn fertilizer_for(&self, order: &Order) -> Result<(Point, Source), Words> {
        self.on_foot()?;
        let at = square_of(order)
            .filter(|&p| self.plant_site(p).is_some())
            .filter(|&p| {
                self.crop_at(p)
                    .is_some_and(|c| c.stage != CropStage::Harvest)
            })
            .ok_or_else(|| words("자라는 작물이 없습니다.", "There is no growing plant."))?;
        if self.crop_at(at).is_some_and(|c| c.fertilizer.is_some()) {
            return Err(words(
                "이미 비료를 준 작물입니다.",
                "This plant has already been fertilized.",
            ));
        }
        let source = self
            .fertilizers()
            .into_iter()
            .find(|source| source.kind == order.pick)
            .ok_or_else(|| words("비료가 없습니다.", "You have no fertilizer."))?;
        Ok((at, source))
    }
}
