//! Cutting items into their materials: BN's `salvage.cpp` as two jobs.
//! `cut_up` takes one item and `cut_up_all` what lies on the own square.
//! Both are lost when something interrupts them, as `no_resume` of
//! ACT_LONGSALVAGE says, and the items stay whole.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{Item, World};
use crate::{
    catalog::Named,
    crafting::salvage::{loss, SalvageCatalog, Scrap},
    gates,
    work::{Choice, Finish, Flow, Interruption, Job, Pace, Plan, Target, Words, Work, Worker},
    Direction, Point,
};

const ACTIVITY: &str = "ACT_LONGSALVAGE";
/// The longest list of one job.
const MOST_QUEUE: usize = 4096;

/// What `cut_up_all` remembers: the items that are left, the first in work.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Queue {
    queue: Vec<u64>,
}

/// One item, from the salvage menu of BN.
pub(in crate::world) const CUT_UP: Job = Job {
    id: "cut_up",
    wave: gates::ITEMS_SALVAGE,
    name: ("해체", "Salvage"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| match (worker, target) {
        (Worker::Survivor, &Target::Item(id)) => world.salvage_line(id).into_iter().collect(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        let Target::Item(id) = order.target else {
            return Err(missing());
        };
        let tools = world.salvage_tools();
        world.salvage_check(id, &tools)?;
        let mut preview = Preview::default();
        world.preview_salvage(&mut preview, id, &tools);
        Ok(Plan {
            moves: world.salvage_moves(id),
            note: Some(world.salvage_note(preview, Some(id))),
        })
    },
    start: |world, work| {
        if let Target::Item(id) = work.order.target {
            world.items.isolate(id);
        }
        Ok(())
    },
    ready: |world, work| match work.order.target {
        Target::Item(id) => world.salvage_check(id, &world.salvage_tools()),
        _ => Err(missing()),
    },
    pace: |world, work| {
        let item = match work.order.target {
            Target::Item(id) => Some(id),
            _ => None,
        };
        world.salvage_pace(item, work.order.worker)
    },
    finish: |world, work| {
        let Target::Item(id) = work.order.target else {
            anyhow::bail!("only an item can be cut up");
        };
        let mut said = world.cut_up(id, work)?;
        said.push(done());
        Ok(Finish { said, next: None })
    },
    ..Job::PLAIN
};

/// "Salvage everything" of BN's butcher menu: its own square alone.
pub(in crate::world) const CUT_UP_ALL: Job = Job {
    id: "cut_up_all",
    wave: gates::ITEMS_SALVAGE,
    name: ("전체 해체", "Salvage everything"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        if worker != Worker::Survivor || *target != Target::Square(world.player) {
            return Vec::new();
        }
        world.salvage_batch_choice().into_iter().collect()
    },
    plan: |world, order| {
        if order.target != Target::Square(world.player) {
            return Err(missing());
        }
        if let Some(work) = world.paused_salvage() {
            world.salvage_ready(work)?;
            let mut pending = Queue::deserialize(&work.notes)
                .map_err(|_| missing())?
                .queue;
            let mut preview = Preview::default();
            world.retain_salvage(&mut pending, Some(&mut preview));
            return Ok(Plan {
                moves: work.remaining(),
                note: Some(world.salvage_note(preview, None)),
            });
        }
        // BN's butcher menu, the only way to this, refuses a closed shell.
        if world.mutation_powered("SHELL2") {
            return Err(Words::new(
                "껍질 안에 있는 동안엔 도축할 수 없습니다.",
                "You can't butcher while you're in your shell.",
            ));
        }
        if let Some(why) = world.salvage_seat() {
            return Err(why);
        }
        if world.training().is_some_and(|t| t.effective_morale() < -50) {
            return Err(Words::new(
                "기분도 좋지 않고, 앞으로 해야할 일들을 생각하자 작업이 손에 잡히지 않습니다.",
                "You are not in the mood and the prospect of work stops you before you begin.",
            ));
        }
        let mut preview = Preview::default();
        let queue = world.salvage_queue(world.player, Some(&mut preview));
        let Some(&first) = queue.first() else {
            return Err(Words::new(
                "해체할 수 있는 물품이 없습니다.",
                "You have nothing to salvage.",
            ));
        };
        if queue.len() == 1 {
            return Ok(Plan {
                moves: world.salvage_moves(first),
                note: Some(world.salvage_note(preview, Some(first))),
            });
        }
        let n = queue.len();
        let note = world.salvage_note(preview, None);
        Ok(Plan {
            moves: world.salvage_moves(first),
            note: Some(Words::new(
                format!("물품 {n}개를 차례로 자릅니다. {}", note.ko),
                format!("Salvages {n} items in turn. {}", note.en),
            )),
        })
    },
    start: |world, work| {
        let queue = world.salvage_queue(world.player, None);
        for &id in &queue {
            world.items.isolate(id);
        }
        work.notes = serde_json::to_value(Queue { queue })?;
        Ok(())
    },
    ready: |world, work| world.salvage_ready(work),
    pace: |world, work| world.salvage_pace(current(work), work.order.worker),
    turn: |world, work| {
        // Losing the last tool pauses the job at its actual progress in
        // `ready`. Only a lost or invalid target ends this cut early.
        let gone = current(work).map_or(true, |id| world.salvage_fault(id).is_some());
        Ok(if gone { Flow::Done } else { Flow::Go })
    },
    finish: |world, work| {
        let mut queue = serde_json::from_value::<Queue>(work.notes.take())?.queue;
        ensure!(!queue.is_empty(), "an empty list of items");
        let id = queue.remove(0);
        let mut said = if world.salvage_check(id, &world.salvage_tools()).is_ok() {
            world.cut_up(id, work)?
        } else {
            Vec::new()
        };
        world.retain_salvage(&mut queue, None);
        let next = queue.first().map(|&id| world.salvage_moves(id));
        if next.is_none() {
            said.push(done());
        }
        work.notes = serde_json::to_value(Queue { queue })?;
        Ok(Finish { said, next })
    },
    check: |world, work| {
        ensure!(
            matches!(work.order.target, Target::Square(_)) && work.order.pick.is_empty(),
            "salvage of a whole square"
        );
        let queue = Queue::deserialize(&work.notes)?.queue;
        ensure!(
            (1..=MOST_QUEUE).contains(&queue.len()) && queue.windows(2).all(|w| w[0] < w[1]),
            "invalid list of items to cut"
        );
        ensure!(
            queue[0] > 0 && queue[queue.len() - 1] <= world.items.last_id,
            "unknown item in the list"
        );
        Ok(())
    },
    ..Job::PLAIN
};

fn current(work: &Work) -> Option<u64> {
    work.notes["queue"][0].as_u64()
}

fn missing() -> Words {
    Words::new(
        "그런 물품은 가지고 있지 않습니다.",
        "You do not have that item.",
    )
}

fn done() -> Words {
    Words::new("수거를 마칩니다.", "You finish salvaging.")
}

/// Tools in reach and on the body, by kind.
struct Tools(BTreeMap<Item, u32>);

/// What the cuts give before losses, and the materials without a tool. A
/// batch rounds each item's yield down before summing it. A fraction of a
/// plastic chunk from one cut cannot carry over to the next.
#[derive(Default)]
struct Preview {
    products: BTreeMap<String, u64>,
    without_tool: BTreeSet<String>,
}

impl World<'_> {
    fn salvage_rules(&self) -> Option<&SalvageCatalog> {
        self.map.catalog().salvage_catalog().ok()
    }

    /// Whether the item can be cut at all: BN's `item::is_salvageable`.
    fn salvageable(&self, id: u64, kind: Item) -> bool {
        let Some((rules, def)) = self.salvage_rules().zip(self.item_definition(kind)) else {
            return false;
        };
        def.materials.iter().any(|m| rules.cuttable(m).is_some())
            && !def.flags.contains("NO_SALVAGE")
            && self.conjured_seconds(id).is_none()
    }

    fn salvage_weight(&self, id: u64) -> u64 {
        self.instance(id).map_or(0, |it| self.dimensions(it).0)
    }

    fn unit_weight(&self) -> impl Fn(&str) -> Option<u64> + '_ {
        let data = self.map.catalog();
        move |name| {
            let def = data.item_definition(name)?;
            u64::try_from(def.weight_mg).ok()
        }
    }

    /// The exact yield of the item as it is now.
    fn salvage_yields(&self, id: u64) -> BTreeMap<String, f32> {
        let Some(it) = self.instance(id) else {
            return BTreeMap::new();
        };
        let Some((rules, def)) = self.salvage_rules().zip(self.item_definition(it.kind)) else {
            return BTreeMap::new();
        };
        let materials = def.materials.iter().map(String::as_str);
        rules.yields(materials, self.dimensions(it).0, self.unit_weight())
    }

    /// Add one cut to what the menu shows. BN warns of a material without a
    /// tool, and here the item itself counts as one. A material that another
    /// tool could cut comes out all the same, so no text may call it lost.
    fn preview_salvage(&self, preview: &mut Preview, id: u64, tools: &Tools) {
        for (name, amount) in self.salvage_yields(id) {
            *preview.products.entry(name).or_default() += amount.floor() as u64;
        }
        let def = self
            .instance(id)
            .and_then(|it| self.item_definition(it.kind));
        let Some((rules, def)) = self.salvage_rules().zip(def) else {
            return;
        };
        let without_tool = rules.without_tool(
            def.materials.iter().map(String::as_str),
            self.salvage_weight(id),
            self.unit_weight(),
            |scrap| self.can_cut_material(scrap, tools, None),
        );
        let data = self.map.catalog();
        preview
            .without_tool
            .extend(without_tool.into_iter().map(|material| {
                data.display_name_entry(Named::Material, material)
                    .map_or(material, |(name, _)| name)
                    .to_owned()
            }));
    }

    fn salvage_moves(&self, id: u64) -> u32 {
        let moves = || {
            let it = self.instance(id)?;
            let def = self.item_definition(it.kind)?;
            let materials = def.materials.iter().map(String::as_str);
            Some(
                self.salvage_rules()?
                    .moves(materials, self.salvage_weight(id)),
            )
        };
        moves().unwrap_or(0).max(1)
    }

    fn salvage_pace(&self, item: Option<u64>, worker: Worker) -> Pace {
        let bulk = item
            .and_then(|id| self.instance(id))
            .map(|it| self.dimensions(it));
        self.benched_pace(ACTIVITY, worker, bulk)
    }

    /// BN refuses the driver and the rider.
    fn salvage_seat(&self) -> Option<Words> {
        if self.is_riding() {
            return Some(Words::new(
                "조종 중에는 해체할 수 없습니다.",
                "You can't salvage items while you're riding.",
            ));
        }
        self.boarded_vehicle()
            .is_some_and(|v| v.speed != 0)
            .then(|| {
                Words::new(
                    "운전 중에는 해체할 수 없습니다.",
                    "You can't salvage items while driving.",
                )
            })
    }

    /// The reasons to skip an item independently of the tools in reach.
    fn salvage_fault(&self, id: u64) -> Option<Words> {
        if let Some(why) = self.salvage_seat() {
            return Some(why);
        }
        let held = self
            .instance(id)
            .filter(|it| it.position.map_or(true, |p| self.can_access_items(p)));
        let Some(it) = held else {
            return Some(missing());
        };
        if !self.salvageable(id, it.kind) {
            return Some(Words::new(
                "그 물품에서는 아무 재료도 나오지 않습니다.",
                "Can't salvage anything from that.",
            ));
        }
        if self.salvage_filled(id, it.kind) {
            return Some(Words::new(
                "먼저 속을 비우세요.",
                "Please empty it before salvaging it.",
            ));
        }
        let def = self.item_definition(it.kind)?;
        let least = self
            .salvage_rules()?
            .least_weight(def.materials.iter().map(String::as_str), self.unit_weight());
        if least.is_some_and(|least| self.dimensions(it).0 < least) {
            return Some(Words::new(
                "너무 작아서 재료가 나오지 않습니다.",
                "It is too small to salvage any material from.",
            ));
        }
        self.salvage_room(id)
    }

    /// What BN counts as content: things, liquid and a magazine. Rounds in a
    /// gun are charges to BN and come back. CRT cannot hold the loose
    /// ammunition of a tool, so that must be used up first. A tool without a
    /// type of ammunition is cut with its charges, as BN drops nothing.
    fn salvage_filled(&self, id: u64, kind: Item) -> bool {
        let data = self.map.catalog();
        let Some(def) = self.item_definition(kind) else {
            return false;
        };
        self.holds_items(id)
            || self.holds_animal(id)
            || self.items.ammo.installed.contains_key(&id)
            || self.items.ammo.loads.contains_key(&id) && data.magazine_stats(kind).is_some()
            || self.battery(id).is_some_and(|b| b.charges > 0)
            || !def.tool_ammo.is_empty()
                && !def.flags.contains("NO_UNLOAD")
                && self.tool_charges(id).is_some_and(|n| n > 0)
    }

    /// Whether the products can be made.
    fn salvage_room(&self, id: u64) -> Option<Words> {
        if self.salvage_square().is_none() {
            return Some(Words::new(
                "재료를 놓을 자리가 없습니다.",
                "There is no space for the materials.",
            ));
        }
        let data = self.map.catalog();
        let too_many = self.salvage_yields(id).iter().any(|(name, amount)| {
            let held = data
                .item_kind(name)
                .and_then(|kind| self.items.quantities.get(&kind))
                .map_or(0, |q| q.total);
            let made = f64::from(amount.floor());
            made > f64::from(u16::MAX) || f64::from(held) + made > f64::from(self.quantity_limit())
        });
        too_many.then(|| {
            Words::new(
                "재료가 너무 많이 나와 자를 수 없습니다.",
                "That would give too many materials.",
            )
        })
    }

    fn salvage_square(&self) -> Option<Point> {
        std::iter::once(self.player)
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| self.player.neighbor(d)),
            )
            .find(|&p| self.can_drop_at(p))
    }

    fn salvage_tools(&self) -> Tools {
        let mut tools = BTreeMap::new();
        for it in self.accessible_instances(true) {
            if self.usable_here(it.id, it.position) {
                *tools.entry(it.kind).or_default() += 1;
            }
        }
        Tools(tools)
    }

    /// Any listed quality suffices, also of a suitable implant. One copy of
    /// the kind in `except` does not count.
    fn can_cut_material(&self, scrap: &Scrap, tools: &Tools, except: Option<Item>) -> bool {
        let recipes = self.map.catalog().recipe_catalog().ok();
        scrap.qualities.iter().any(|quality| {
            self.implant_quality(Worker::Survivor, quality).is_some()
                || recipes.is_some_and(|recipes| {
                    tools.0.iter().any(|(&tool, &count)| {
                        count > u32::from(except == Some(tool))
                            && recipes.quality(self.item_id(tool), quality).is_some()
                    })
                })
        })
    }

    /// BN's `try_salvage`.
    fn salvage_check(&self, id: u64, tools: &Tools) -> Result<(), Words> {
        self.salvage_fault(id)
            .or_else(|| self.salvage_tool_denial(id, tools))
            .map_or(Ok(()), Err)
    }

    /// One material with a tool is enough, and the item is no tool for itself.
    fn salvage_tool_denial(&self, id: u64, tools: &Tools) -> Option<Words> {
        let it = self.instance(id)?;
        let def = self.item_definition(it.kind)?;
        let rules = self.salvage_rules()?;
        let itself = self.usable_here(id, it.position).then_some(it.kind);
        let any = def
            .materials
            .iter()
            .filter_map(|m| rules.cuttable(m))
            .any(|scrap| self.can_cut_material(scrap, tools, itself));
        (!any).then(|| {
            Words::new(
                "이 재료를 자를 도구가 없습니다.",
                "You lack proper tools to salvage any material from it.",
            )
        })
    }

    fn salvage_line(&self, id: u64) -> Option<Choice> {
        let it = self.instance(id)?;
        if !self.salvageable(id, it.kind) {
            return None;
        }
        let name = &self.item_definition(it.kind)?.name;
        let (ko, en) = if !it.equipped {
            ("", "")
        } else if self.weapon_instance() == Some(id) {
            (" (들고 있음)", " (wielded)")
        } else {
            (" (입고 있음)", " (worn)")
        };
        Some(Choice {
            label: Some(Words::new(format!("{name}{ko}"), format!("{name}{en}"))),
            ..Choice::default()
        })
    }

    /// What BN asks before it starts: the yield, and that the item is worn,
    /// wielded or could be disassembled. Ordering the line is the yes.
    fn salvage_note(&self, preview: Preview, single: Option<u64>) -> Words {
        let data = self.map.catalog();
        let parts: Vec<String> = preview
            .products
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .filter_map(|(name, n)| {
                let def = data.item_definition(&name)?;
                Some(format!("{n} {}", def.name))
            })
            .collect();
        let list = parts.join(", ");
        let mut note = if list.is_empty() {
            Words::new("남는 재료가 없습니다.", "Yields nothing.")
        } else {
            Words::new(format!("재료: {list}."), format!("Yields up to {list}."))
        };
        let mut add = |ko: &str, en: &str| {
            note.ko = format!("{} {ko}", note.ko);
            note.en = format!("{} {en}", note.en);
        };
        if !preview.without_tool.is_empty() {
            let without_tool: Vec<_> = preview.without_tool.into_iter().collect();
            let list = without_tool.join(", ");
            add(
                &format!("{list}(을)를 해체하는데 필요한 적절한 도구가 없습니다."),
                &format!("You lack proper tools to salvage {list}."),
            );
        }
        if let Some(it) = single.and_then(|id| self.instance(id)) {
            if self.weapon_instance() == Some(it.id) {
                add("들고 있는 물품입니다.", "You are wielding that.");
            } else if it.equipped {
                add("입고 있는 물품입니다.", "You're wearing that.");
            }
            let taken_apart = data
                .recipe_catalog()
                .is_ok_and(|r| r.disassembly(self.item_id(it.kind)).is_some());
            if taken_apart {
                add("분해할 수도 있습니다.", "It could be disassembled instead.");
            }
        }
        note
    }

    /// Check the current cut before spending time, including on a restored
    /// job. A vanished target is skipped by the turn and finish callbacks.
    fn salvage_ready(&self, work: &Work) -> Result<(), Words> {
        let why = self.salvage_seat().or_else(|| {
            current(work).and_then(|id| self.salvage_tool_denial(id, &self.salvage_tools()))
        });
        why.map_or(Ok(()), Err)
    }

    fn paused_salvage(&self) -> Option<&Work> {
        self.current_work().filter(|work| {
            work.job == CUT_UP_ALL.id
                && work.zone == self.active_zone()
                && work.order.target == Target::Square(self.player)
        })
    }

    /// Estimate the accepted cuts, without changing the first stretch the
    /// engine actually runs. Only an active cut has fractional progress or a
    /// saved pace. Each new item gets its own bench and rounding.
    pub(in crate::world) fn salvage_batch_time(&self, work: &Work) -> u32 {
        let saved = if work.notes.is_null() {
            self.paused_salvage()
        } else {
            Some(work)
        };
        let queue = if let Some(saved) = saved {
            // A blocked target must remain first until the tool returns.
            if self.salvage_ready(saved).is_err() {
                return self.stretch_time(&CUT_UP_ALL, saved);
            }
            let Ok(mut pending) = Queue::deserialize(&saved.notes) else {
                return self.stretch_time(&CUT_UP_ALL, saved);
            };
            self.retain_salvage(&mut pending.queue, None);
            pending.queue
        } else {
            self.salvage_queue(self.player, None)
        };
        let mut cut = Work::new(self, &CUT_UP, work.order.clone(), &Plan::default());
        queue.into_iter().fold(0_u32, |total, id| {
            let moves = if let Some(active) = saved.filter(|active| current(active) == Some(id)) {
                self.stretch_time(&CUT_UP_ALL, active)
            } else {
                cut.order.target = Target::Item(id);
                cut.total = self.salvage_moves(id);
                self.stretch_time(&CUT_UP, &cut)
            };
            total.saturating_add(moves)
        })
    }

    /// A paused job can have just one item left. New batches need two.
    fn salvage_batch_choice(&self) -> Option<Choice> {
        let n = if let Some(work) = self.paused_salvage() {
            let mut pending = Queue::deserialize(&work.notes).ok()?.queue;
            // An older queue may still include targets that lost their tool.
            // A blocked current item keeps its row so it can be resumed.
            if self.salvage_ready(work).is_ok() {
                self.retain_salvage(&mut pending, None);
            }
            pending.len()
        } else {
            let queue = self.salvage_queue(self.player, None);
            if let [only] = queue[..] {
                // Recordings made before tools were removed in order may
                // name this batch. Keep its row without a menu label only
                // if another target qualified with the original tools.
                let tools = self.salvage_tools();
                return self
                    .ground_instances_at(self.player)
                    .any(|it| it.id != only && self.salvage_check(it.id, &tools).is_ok())
                    .then(Choice::default);
            }
            queue.len()
        };
        let en = if n == 1 {
            "1 item".into()
        } else {
            format!("{n} items")
        };
        (n > 0).then(|| Choice {
            label: Some(Words::new(format!("물품 {n}개"), en)),
            ..Choice::default()
        })
    }

    /// Plan in the same physical id order in which the cuts will be made.
    fn salvage_queue(&self, at: Point, preview: Option<&mut Preview>) -> Vec<u64> {
        let mut queue: Vec<_> = self
            .ground_instances_at(at)
            .filter(|it| self.salvageable(it.id, it.kind))
            .map(|it| it.id)
            .collect();
        self.retain_salvage(&mut queue, preview);
        queue
    }

    /// Only an accepted cut consumes a tool. Use the same rule for the
    /// initial preview and for the remaining ids of an older saved queue.
    fn retain_salvage(&self, queue: &mut Vec<u64>, mut preview: Option<&mut Preview>) {
        if queue.is_empty() {
            return;
        }
        let mut tools = self.salvage_tools();
        let mut left = MOST_QUEUE;
        queue.retain(|&id| {
            if left == 0 {
                return false;
            }
            if self.salvage_check(id, &tools).is_err() {
                return false;
            }
            left -= 1;
            if let Some(preview) = &mut preview {
                self.preview_salvage(preview, id, &tools);
            }
            if let Some(it) = self
                .instance(id)
                .filter(|it| self.usable_here(id, it.position))
            {
                *tools.0.get_mut(&it.kind).expect("counted item") -= 1;
            }
            true
        });
    }

    /// BN's `remove_ammo`: parts of a gun or tool that come off and rounds go
    /// back to the survivor, or to the floor if he cannot carry them.
    fn salvage_unload(&mut self, id: u64, square: Point) -> Result<()> {
        let kind = self.instance(id).context("missing item")?.kind;
        let removable: Vec<u64> = self
            .items
            .ammo
            .mods
            .get(&id)
            .into_iter()
            .flatten()
            .filter(|part| {
                !self
                    .item_definition(part.batch.kind)
                    .is_some_and(|d| d.flags.contains("IRREMOVABLE"))
            })
            .map(|part| part.id)
            .collect();
        for part_id in removable {
            let parts = self.items.ammo.mods.get_mut(&id).context("fitted parts")?;
            let index = parts.iter().position(|p| p.id == part_id);
            let mut part = parts.remove(index.context("fitted part")?);
            if parts.is_empty() {
                self.items.ammo.mods.remove(&id);
            }
            let def = self.item_definition(part.batch.kind).context("gun part")?;
            let position = self
                .return_location(def.weight_for(1), def.volume_for(1))
                .unwrap_or(Some(square));
            let part_kind = part.batch.kind;
            part.batch.position = position;
            self.items.insert_batch(part_id, part.batch);
            if position.is_none() {
                self.items
                    .quantities
                    .get_mut(&part_kind)
                    .context("fitted part")?
                    .carried += 1;
            }
        }
        self.unload_toolmods(id, square)?;
        let def = self.item_definition(kind).context("missing item")?;
        if def.flags.contains("NO_UNLOAD") {
            return Ok(());
        }
        if let Some(load) = self.items.ammo.loads.remove(&id) {
            let round = self.item_definition(load.ammo).context("round")?;
            let position = self
                .return_location(round.weight_for(load.rounds), round.volume_for(load.rounds))
                .unwrap_or(Some(square));
            let pack = self.insert_items(load.ammo, 1, position)?;
            self.items.portions.insert(pack, load.rounds);
        }
        Ok(())
    }

    /// Take the item out of the world, worn or wielded too.
    fn salvage_remove(&mut self, id: u64) {
        let Some(it) = self.instance(id) else {
            return;
        };
        if it.kind == Item::Bandage {
            self.consume_material(id, it.count);
            self.invalidate_visibility();
        } else {
            self.dismiss_item(id);
        }
    }

    /// BN's `complete_salvage`.
    fn cut_up(&mut self, id: u64, work: &mut Work) -> Result<Vec<Words>> {
        let (_, batch) = self.items.batch(id).context("missing item")?;
        let (kind, damage) = (batch.kind, batch.damage);
        let name = self.item_definition(kind).context("item")?.name.clone();
        let level = crate::catalog::damage_level(damage, self.repair_limit(kind));
        let skill = self.skill("fabrication");
        let dexterity = self.spell_survivor().map_or(8, |s| s.dexterity);
        let lost = loss(skill, dexterity, level, &mut work.rolls);
        self.practice("fabrication", lost.practice, 1);
        let mut said = Vec::new();
        let now = self.skill("fabrication");
        if now > skill {
            said.push(Words::new(
                format!("제작 기술이 {now}(으)로 올랐습니다."),
                format!("Your skill in fabrication has increased to {now}!"),
            ));
        }
        let square = self.salvage_square().context("no space for materials")?;
        self.salvage_unload(id, square)?;
        let yields = self.salvage_yields(id);
        self.salvage_remove(id);
        for (product, amount) in yields {
            let def = self.map.catalog().item_definition(&product);
            let made = def.context("unknown product")?.name.clone();
            let n = (lost.factor * amount).floor() as u32;
            if n > 0 {
                self.make_aged_product(&product, n, square, None, 0, &mut Vec::new())?;
                said.push(Words::new(
                    format!("{name}: {made} {n}개를 건졌습니다."),
                    format!("Salvaged {n} {made} from the {name}."),
                ));
            } else {
                said.push(Words::new(
                    format!("{name}: {made}은(는) 건지지 못했습니다."),
                    format!("Could not salvage a {made}."),
                ));
            }
        }
        Ok(said)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Survivor, Wave};

    use super::super::super::ammunition::Load;

    const HOME: Point = Point { x: 0, y: 0 };

    /// Dexterity 12 and no skill: each yield loses exactly 5 percent.
    fn game() -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(serde_json::json!(
            {"rows":["..."],"fill_ter":"t_floor"}
        ))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HOME).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.prepare_gun_mods().unwrap();
        let survivor = Survivor {
            dexterity: 12,
            ..Survivor::new(data)
        };
        w.set_survivor(survivor).unwrap();
        w
    }

    fn give(w: &mut World<'_>, id: &str) -> u64 {
        let kind = w.map.catalog().item_kind(id).unwrap();
        w.give_starting_item(kind).unwrap()
    }

    fn charges(w: &World<'_>, id: &str) -> u32 {
        w.instances()
            .filter(|it| w.item_id(it.kind) == id)
            .map(|it| u32::from(w.pack_charges(it.id).unwrap_or(1)))
            .sum()
    }

    fn cut(w: &mut World<'_>, id: u64) -> Work {
        let order = crate::work::Order {
            worker: Worker::Survivor,
            target: Target::Item(id),
            pick: String::new(),
            tool: None,
            answer: crate::work::Answer::None,
        };
        let plan = (CUT_UP.plan)(w, &order).unwrap();
        let mut work = Work::new(w, &CUT_UP, order, &plan);
        (CUT_UP.finish)(w, &mut work).unwrap();
        work
    }

    /// Why: a saved order does not guarantee that the tool is still there.
    /// How: take the knife away after 100 moves, then replace it and resume.
    #[test]
    fn losing_the_only_tool_stops_before_another_move() {
        for (job, batch) in [("cut_up", false), ("cut_up_all", true)] {
            let mut w = game();
            let knife = give(&mut w, "pockknife");
            let catalog = w.map.catalog();
            let sheet = w
                .insert_items(catalog.item_kind("sheet").unwrap(), 1, Some(HOME))
                .unwrap();
            w.insert_items(catalog.item_kind("jeans").unwrap(), 1, Some(HOME))
                .unwrap();
            let order = crate::work::Order {
                worker: Worker::Survivor,
                target: if batch {
                    Target::Square(HOME)
                } else {
                    Target::Item(sheet)
                },
                pick: String::new(),
                tool: None,
                answer: crate::work::Answer::None,
            };
            let started = w.start_work(job, order, 100).unwrap();
            assert_eq!(started.end, crate::work::WorkEnd::Spent);
            let work = w.current_work().unwrap().clone();
            w.dismiss_item(knife);
            if batch {
                // A loss during the clock step reaches the turn callback
                // before the next readiness check. Done would fill the bar.
                assert_eq!(
                    (CUT_UP_ALL.turn)(&mut w, &mut work.clone()).unwrap(),
                    Flow::Go
                );
            }
            let stopped = w.continue_work(9000).unwrap();
            assert_eq!(stopped.moves, 0);
            assert!(
                matches!(stopped.end, crate::work::WorkEnd::Stopped(reason) if reason.en.contains("proper tools"))
            );
            assert_eq!(w.current_work(), Some(&work));
            assert!(w.instance(sheet).is_some());
            assert_eq!(charges(&w, "rag"), 0);
            w.insert_items(catalog.item_kind("knife_butcher").unwrap(), 1, Some(HOME))
                .unwrap();
            let finished = w.continue_work(9000).unwrap();
            assert_eq!(finished.end, crate::work::WorkEnd::Finished);
            assert_eq!(
                finished.moves,
                work.remaining() + if batch { 180 } else { 0 }
            );
            assert!(w.instance(sheet).is_none());
        }
    }

    /// What: a paused cut goes on with the tool that is left and gives every
    /// material. Why: BN asks for the tools before the cut, not at its end.
    /// How: remove only the saw and finish a dryer with the knife.
    #[test]
    fn losing_one_tool_loses_no_material() {
        let mut w = game();
        give(&mut w, "pockknife");
        let saw = give(&mut w, "hacksaw");
        let dryer = give(&mut w, "hair_dryer");
        let order = crate::work::Order {
            worker: Worker::Survivor,
            target: Target::Item(dryer),
            pick: String::new(),
            tool: None,
            answer: crate::work::Answer::None,
        };
        w.start_work("cut_up", order, 100).unwrap();
        w.dismiss_item(saw);
        let finished = w.continue_work(9000).unwrap();
        assert_eq!(finished.end, crate::work::WorkEnd::Finished);
        assert_eq!(finished.moves, 1192);
        assert_eq!(charges(&w, "plastic_chunk"), 6);
        assert_eq!(charges(&w, "scrap"), 6);
    }

    /// Why: acceptance line 5, a gun with parts and rounds can be cut. The
    /// parts that come off and the rounds come back, the built-in part is lost
    /// and counts in the weight, as in BN's `remove_ammo`. How: a shotgun with
    /// a bipod, a tuned mechanism and three shells.
    #[test]
    fn a_cut_gun_gives_back_what_comes_off() {
        let mut w = game();
        give(&mut w, "hacksaw");
        let gun = give(&mut w, "remington_870");
        let bipod = give(&mut w, "bipod");
        let tuned = give(&mut w, "tuned_mechanism");
        w.install_mod(gun, bipod);
        w.install_mod(gun, tuned);
        let shell = w.map.catalog().item_kind("shot_00").unwrap();
        w.items.ammo.loads.insert(
            gun,
            Load {
                ammo: shell,
                rounds: 3,
            },
        );
        // The same gun as BN leaves it: the built-in part alone.
        let mut bare = game();
        let twin = give(&mut bare, "remington_870");
        let part = give(&mut bare, "tuned_mechanism");
        bare.install_mod(twin, part);
        let left = bare.dimensions(bare.instance(twin).unwrap()).0;
        cut(&mut w, gun);
        assert!(w.instance(gun).is_none() && w.instance(tuned).is_none());
        assert!(w.instance(bipod).is_some());
        assert_eq!(charges(&w, "shot_00"), 3);
        let scrap = (0.95 * (left as f32 * 0.5 / 50_000.0)).floor() as u32;
        assert_eq!(charges(&w, "scrap"), scrap);
    }

    /// Why: CRT has no loose tool ammunition to give back, so a tool that
    /// still has some is refused like a full vessel, unless it cannot be
    /// unloaded. Charges of a tool without ammunition are not content in BN.
    /// How: electric shears with 100 charges, UPS with `NO_UNLOAD`, and a
    /// guitar and a torch, which have charges but no ammunition.
    #[test]
    fn a_charged_tool_must_be_emptied() {
        let mut w = game();
        let shears = give(&mut w, "elec_shears");
        let ups = give(&mut w, "adv_UPS_off");
        assert_eq!(w.tool_charges(shears), Some(100));
        assert!(w.salvage_fault(shears).unwrap().en.contains("empty"));
        assert_eq!(w.salvage_fault(ups), None);
        give(&mut w, "knife_butcher");
        for id in ["acoustic_guitar", "torch"] {
            let tool = give(&mut w, id);
            assert!(w.tool_charges(tool).is_some_and(|n| n > 0), "{id}");
            assert_eq!(w.salvage_fault(tool), None, "{id}");
            cut(&mut w, tool);
            assert!(w.instance(tool).is_none(), "{id}");
        }
        assert!(charges(&w, "splinter") > 0);
    }

    /// Why: the games of this wave count one kind of item past 16 bits, so a
    /// pile of products must not stop the work. How: cut jeans with 65535 rags
    /// already in the world.
    #[test]
    fn many_products_in_the_world_do_not_refuse_the_cut() {
        let mut w = game();
        let rag = w.map.catalog().item_kind("rag").unwrap();
        w.insert_items(rag, u16::MAX, Some(Point { x: 2, y: 0 }))
            .unwrap();
        give(&mut w, "knife_butcher");
        let jeans = give(&mut w, "jeans");
        assert_eq!(w.salvage_fault(jeans), None);
        cut(&mut w, jeans);
        assert_eq!(charges(&w, "rag"), u32::from(u16::MAX) + 7);
    }
}
