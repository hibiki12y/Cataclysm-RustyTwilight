//! BN's six ways to butcher a body as jobs: Quick butchery, Full butchery,
//! Field dress, Skin, Quarter and Dismember (`butcher_submenu`,
//! `consider_butchery` and `butcher_finish`). The amounts of the products are
//! those of [`super::yields`]; the arithmetic of the methods is in [`cuts`].

mod cuts;

pub use cuts::Carved;
use cuts::{possible_moves, raw_moves, share, Method, Tired, STAMINA};

use super::{yields::Hands, Corpse, World};
use crate::{
    gates,
    world::work::{
        Activity, Choice, Finish, Flow, Job, Order, Pace, Plan, Target, Words, Work, Worker,
    },
    MonsterDefinition, Part, Point,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How far BN looks for a rack, a tree and a table.
const RANGE: u16 = 6;
/// A deliberate order against human remains ends with this.
const DELIBERATE: char = '!';

pub(in crate::world) const QUICK: Job = job::<0>(
    "butcher_quick",
    ("빠른 도축", "Quick butchery"),
    &[activity("ACT_BUTCHER")],
);
pub(in crate::world) const FULL: Job = job::<1>(
    "butcher_full",
    ("완전한 도축", "Full butchery"),
    &[activity("ACT_BUTCHER_FULL")],
);
pub(in crate::world) const DRESS: Job = job::<2>(
    "field_dress",
    ("현장 손질", "Field dress"),
    &[activity("ACT_FIELD_DRESS")],
);
pub(in crate::world) const SKIN: Job = job::<3>(
    "skin_body",
    ("가죽 벗기기", "Skin"),
    &[activity("ACT_SKIN")],
);
pub(in crate::world) const QUARTER: Job = job::<4>(
    "quarter_body",
    ("4등분", "Quarter"),
    &[activity("ACT_QUARTER")],
);
pub(in crate::world) const DISMEMBER: Job = job::<5>(
    "dismember",
    ("절단", "Dismember"),
    &[activity("ACT_DISMEMBER")],
);

/// A body of a BN save is not an item here, so the importer of activities
/// builds the record with [`World::butchery_order`].
const fn activity(id: &'static str) -> Activity {
    Activity {
        id,
        read: |_, _, _| anyhow::bail!("the activity import reads the body"),
    }
}

const fn job<const M: usize>(
    id: &'static str,
    name: (&'static str, &'static str),
    activities: &'static [Activity],
) -> Job {
    Job {
        id,
        wave: gates::ITEMS_BUTCHERY_METHODS,
        name,
        activities,
        choices: |w, worker, target| w.butchery_choices(worker, target),
        plan: |w, order| w.plan_butchery(order, Method::ALL[M]),
        start: |w, work| w.start_butchery(work),
        ready: |w, work| w.butchery_ready(work, Method::ALL[M]),
        pace: |w, work| w.activity_pace(Method::ALL[M].activity(), work.order.worker),
        turn: |w, work| w.butchery_turn(work, Method::ALL[M]),
        finish: |w, work| w.finish_butchery(work, Method::ALL[M]),
        check: |w, work| w.check_butchery(work, Method::ALL[M]),
        ..Job::PLAIN
    }
}

/// What a job remembers.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Notes {
    species: String,
    /// [`Tired`].
    #[serde(default, skip_serializing_if = "none_yet")]
    tired: u32,
}

fn none_yet(n: &u32) -> bool {
    *n == 0
}

pub(super) fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

pub(super) fn gone() -> Words {
    words("도축할 시체가 없습니다!", "There's no corpse to butcher!")
}

/// The body and the deliberate mark that an order names.
pub(super) fn named(order: &Order) -> Option<(usize, u64, bool)> {
    let Target::Corpse(slot) = order.target else {
        return None;
    };
    let pick = order.pick.strip_suffix(DELIBERATE);
    let deliberate = pick.is_some();
    let pick = pick.unwrap_or(&order.pick);
    let died: u64 = pick.parse().ok()?;
    (died.to_string() == pick).then_some((slot, died, deliberate))
}

impl World<'_> {
    /// Whether bodies are butchered in BN's six ways here.
    pub fn butchery_methods_enabled(&self) -> bool {
        self.yields_enabled() && self.butchery_data()
    }

    /// The release and the data have the methods. A new population asks
    /// this before its lifecycle exists.
    pub(super) fn butchery_data(&self) -> bool {
        self.in_wave(gates::ITEMS_BUTCHERY_METHODS)
            // Without the activity of BN there is no speed for the work.
            && self
                .map
                .catalog()
                .activity_rule(Method::Full.activity())
                .is_some()
    }

    /// The body that an order or a record names.
    pub(super) fn ordered_body(&self, order: &Order) -> Option<&Corpse> {
        let (slot, died, _) = named(order)?;
        self.reachable_body(slot).ok().filter(|c| c.died_at == died)
    }

    pub(super) fn species(&self, body: &Corpse) -> Option<&MonsterDefinition> {
        self.map.catalog().monster_definition(&body.monster)
    }

    fn butchery_choices(&self, worker: Worker, target: &Target) -> Vec<Choice> {
        let (Worker::Survivor, &Target::Corpse(slot)) = (worker, target) else {
            return Vec::new();
        };
        let Some(body) = self
            .butchery_methods_enabled()
            .then(|| self.corpses().find(|c| c.slot == slot))
            .flatten()
        else {
            return Vec::new();
        };
        let mut choices = vec![Choice {
            pick: body.died_at.to_string(),
            ..Choice::default()
        }];
        if self.dreads_butchering(slot) {
            choices.push(Choice {
                pick: format!("{}{DELIBERATE}", body.died_at),
                label: Some(words("그래도 해체", "Do it anyway")),
                ..Choice::default()
            });
        }
        choices
    }

    /// Any level of BUTCHER or CUT_FINE that the survivor carries, has as an
    /// implant or has grown.
    pub fn has_cutting_tool(&self) -> bool {
        if self.mutation_modifiers().butchering_quality > 0 {
            return true;
        }
        let Ok(recipes) = self.map.catalog().recipe_catalog() else {
            return false;
        };
        let carried = self
            .instances()
            .filter(|it| it.position.is_none())
            .map(|it| self.item_id(it.kind));
        let implants = self
            .installed_bionics()
            .filter_map(|(b, _)| b.fake_item.as_deref());
        carried.chain(implants).any(|id| {
            ["BUTCHER", "CUT_FINE"]
                .iter()
                .any(|q| recipes.quality(id, q).is_some())
        })
    }

    pub(super) fn has_butcher_level(&self) -> bool {
        self.map
            .catalog()
            .recipe_catalog()
            .is_ok_and(|r| self.butcher_level(r).is_ok())
    }

    /// An item with this flag that is carried or in reach.
    fn item_flag_in_reach(&self, flag: &str) -> bool {
        self.instances()
            .filter(|it| self.usable_here(it.id, it.position))
            .any(|it| {
                self.item_definition(it.kind)
                    .is_some_and(|d| d.flags.contains(flag))
            })
    }

    /// The squares within [`RANGE`], without a look at walls, as BN.
    fn workshop(at: Point) -> impl Iterator<Item = Point> {
        let around = |n: u16| n.saturating_sub(RANGE)..=n.saturating_add(RANGE);
        around(at.x).flat_map(move |x| around(at.y).map(move |y| Point { x, y }))
    }

    /// A place to hang a large body and a flat surface for its parts.
    pub(super) fn can_hang_and_lay(&self) -> Result<(), Words> {
        let held = |flag: &str| self.item_flag_in_reach(flag);
        self.hang_and_lay_at(self.player, &held)
    }

    /// The same as [`World::can_hang_and_lay`] around `at`, where `held` tells
    /// whether the butcher has an item with a flag.
    fn hang_and_lay_at(&self, at: Point, held: &dyn Fn(&str) -> bool) -> Result<(), Words> {
        let terrain_or_furniture = |flag: &str| {
            Self::workshop(at).any(|p| {
                self.map
                    .at(p)
                    .is_some_and(|c| crate::world::items::has_flag(c, flag))
            })
        };
        let rack = Self::workshop(at).any(|p| {
            self.map
                .at(p)
                .is_some_and(|c| c.furniture.is_some_and(|f| f.flags.contains("BUTCHER_EQ")))
                || self.vehicle_mount_flag(p, "BUTCHER_EQ")
        }) || held("BUTCHER_RACK");
        let rope = held("BUTCHERY_ROPE");
        if !(rack || rope && terrain_or_furniture("TREE")) {
            return Err(if rope {
                words(
                    "밧줄은 있지만 매달 나무가 근처에 없습니다.",
                    "You have a rope, but there is no tree nearby to hang the corpse from.",
                )
            } else {
                words(
                    "해체 걸이나, 긴 밧줄과 근처의 나무가 필요합니다.",
                    "You need a butchering rack, or a long rope and a nearby tree.",
                )
            });
        }
        // BN asks only the vehicle under the survivor, anywhere in it.
        if terrain_or_furniture("FLAT_SURF")
            || self.vehicle_flag(at, "FLAT_SURF")
            || held("FLAT_SURFACE")
        {
            Ok(())
        } else {
            Err(words(
                "근처에 탁자나 평평한 깔개가 필요합니다.",
                "You need a table or a flat surface nearby.",
            ))
        }
    }

    /// The quality of a resident's best butchering tool, BN `has_quality`.
    fn resident_quality(&self, npc: u32, quality: &str) -> Option<i16> {
        let recipes = self.map.catalog().recipe_catalog().ok()?;
        self.carried_by(Worker::Resident(npc))
            .into_iter()
            .filter_map(|(_, kind)| recipes.quality(self.item_id(kind), quality))
            .max()
            .filter(|&level| level >= 1)
    }

    fn resident_pace_moves(&self, npc: u32, activity: &str, raw: u32) -> u32 {
        let rate = match self.activity_pace(activity, Worker::Resident(npc)) {
            crate::world::work::Pace::Fixed(r) | crate::world::work::Pace::Worker(r) => {
                u64::from(r.max(1))
            }
        };
        (u64::from(raw) * 100).div_ceil(rate) as u32
    }

    /// The moves of BN's full butchery by a resident beside the body, the
    /// only way a resident butchers. None without a tool or the place a big
    /// body needs.
    pub(in crate::world) fn resident_cut_moves(&self, npc: u32, slot: usize) -> Option<u32> {
        if !self.butchery_methods_enabled() {
            return None;
        }
        self.resident_quality(npc, "BUTCHER")?;
        let at = self.npc(npc)?.position;
        let body = self.corpses().find(|c| c.slot == slot)?;
        if at
            .x
            .abs_diff(body.position.x)
            .max(at.y.abs_diff(body.position.y))
            > 1
        {
            return None;
        }
        let def = self.species(body)?;
        if def.size_rank() >= 2 {
            let held = |flag: &str| {
                self.carried_by(Worker::Resident(npc))
                    .into_iter()
                    .any(|(_, kind)| {
                        self.item_definition(kind)
                            .is_some_and(|d| d.flags.contains(flag))
                    })
            };
            self.hang_and_lay_at(at, &held).ok()?;
        }
        let raw = raw_moves(def.size_rank(), Method::Full, &body.carved);
        Some(self.resident_pace_moves(npc, "ACT_BUTCHER_FULL", raw))
    }

    /// BN's `butcher_finish` for a resident, placing drops at the corpse.
    pub(in crate::world) fn resident_cut(&mut self, npc: u32, slot: usize) -> Result<()> {
        let body = self
            .corpses()
            .find(|c| c.slot == slot)
            .context("no body")?
            .clone();
        let def = self
            .map
            .catalog()
            .monster_definition(&body.monster)
            .context("unknown species")?;
        let mut hands = Hands {
            survival: self.resident_skill(npc, "survival"),
            quality: self.resident_quality(npc, "BUTCHER"),
            dexterity: 8,
        };
        let mut rolls = self.lifecycle_rolls(slot, body.died_at, b"butchery");
        if hands.care(&mut rolls) <= -15 && rolls.below(2) == 0 {
            self.mess(body.position, def, &mut rolls);
            return self.use_up(slot);
        }
        let carved = body.carved.clone();
        let size = def.size_rank();
        let mut cut = |part, n, rolls: &mut _| share(Method::Full, size, &carved, part, n, rolls);
        self.take_products_at(body.position, &body, &mut hands, &mut cut, &mut rolls)?;
        self.use_up(slot)
    }

    /// The moves of BN's dissection by a resident beside the body.
    pub(in crate::world) fn resident_dissect_moves(&self, npc: u32, slot: usize) -> Option<u32> {
        const DISSECT_BASE: [u32; 5] = [15_000, 30_000, 45_000, 60_000, 180_000];
        if !self.butchery_methods_enabled() || !self.in_wave(gates::ITEMS_DISSECTION) {
            return None;
        }
        self.resident_quality(npc, "CUT_FINE")?;
        let at = self.npc(npc)?.position;
        let body = self.corpses().find(|c| c.slot == slot)?;
        if at
            .x
            .abs_diff(body.position.x)
            .max(at.y.abs_diff(body.position.y))
            > 1
        {
            return None;
        }
        let def = self.species(body)?;
        if def.size_rank() >= 2 {
            let held = |flag: &str| {
                self.carried_by(Worker::Resident(npc))
                    .into_iter()
                    .any(|(_, kind)| {
                        self.item_definition(kind)
                            .is_some_and(|d| d.flags.contains(flag))
                    })
            };
            self.hang_and_lay_at(at, &held).ok()?;
        }
        let raw = DISSECT_BASE[usize::from(def.size_rank().min(4))];
        Some(self.resident_pace_moves(npc, "ACT_DISSECT", raw))
    }

    /// Finish BN's dissection for a resident, placing bionics at the corpse.
    pub(in crate::world) fn resident_dissect(&mut self, npc: u32, slot: usize) -> Result<()> {
        let body = self
            .corpses()
            .find(|c| c.slot == slot)
            .context("no body")?
            .clone();
        let fine = i32::from(self.resident_quality(npc, "CUT_FINE").unwrap_or(0));
        let firstaid = i32::from(self.resident_skill(npc, "firstaid"));
        let electronics = i32::from(self.resident_skill(npc, "electronics"));
        let raw_roll = fine + (firstaid + electronics) / 2;
        let dmg = i32::from(super::yields::damage_level(body.damage.into()));
        let roll = (raw_roll - dmg).max(1);
        let mut rolls = self.lifecycle_rolls(slot, body.died_at, b"dissection");
        self.take_bionics_at(body.position, &body, roll, &mut rolls)?;
        self.use_up(slot)
    }

    /// Whether the body itself still allows the method.
    fn may_cut(&self, body: &Corpse, method: Method) -> Result<(), Words> {
        let def = self.species(body).ok_or_else(gone)?;
        let data = self.map.catalog();
        let carved = &body.carved;
        let quartered = words(
            "이건 이미 4등분 낸 조각입니다.",
            "This is already quartered.",
        );
        match method {
            Method::Dress if !data.has_part(def, Part::Offal) => {
                Err(words("장기가 없는 시체입니다.", "This body has no organs."))
            }
            Method::Skin if !data.has_part(def, Part::Skin) => {
                Err(words("가죽이 없는 시체입니다.", "This body has no skin."))
            }
            Method::Dress if carved.is_dressed() => Err(words(
                "이 시체는 이미 내장이 제거되었습니다.",
                "This corpse is already field dressed.",
            )),
            Method::Dress if carved.is_quartered() => Err(quartered),
            Method::Skin if carved.part_skinned() => Err(words(
                "이 시체는 이미 가죽이 벗겨져있습니다.",
                "This corpse is already skinned.",
            )),
            Method::Quarter if def.size_rank() == 0 => Err(words(
                "이 시체는 4등분하기에 너무 작습니다.",
                "This corpse is too small to quarter without damaging.",
            )),
            Method::Quarter if carved.is_quartered() => Err(quartered),
            Method::Quarter if !carved.is_dressed() && data.has_part(def, Part::Offal) => {
                Err(words(
                    "4등분하려면 먼저 내장을 제거해야 합니다.",
                    "You need to perform field dressing before quartering.",
                ))
            }
            _ => Ok(()),
        }
    }

    /// BN's checks in the order of the menu and of `consider_butchery`.
    fn plan_butchery(&self, order: &Order, method: Method) -> Result<Plan, Words> {
        let body = self.ordered_body(order).ok_or_else(gone)?;
        let (slot, _, deliberate) = named(order).ok_or_else(gone)?;
        if self.mutation_powered("SHELL2") {
            return Err(words(
                "껍질 안에 있는 동안엔 도축할 수 없습니다.",
                "You can't butcher while you're in your shell.",
            ));
        }
        if self.is_riding() {
            return Err(words(
                "타고 있는 동안엔 도축할 수 없습니다.",
                "You can't butcher while you're riding.",
            ));
        }
        if self.boarded_vehicle().is_some() && !self.passenger_only() {
            return Err(words(
                "운전 중에는 도축할 수 없습니다!",
                "You can't butcher while driving!",
            ));
        }
        if !self.has_cutting_tool() {
            return Err(words(
                "도축에 쓸 도구가 없습니다.",
                "You don't have a butchering tool.",
            ));
        }
        if self.training().is_some_and(|t| t.effective_morale() < -50) {
            return Err(words(
                "이 일을 할 기분이 아닙니다.",
                "Your morale is too low for this.",
            ));
        }
        if method != Method::Dismember && self.fine_vision() > 4. {
            return Err(words(
                "너무 어두워 해체할 수 없습니다.",
                "It is too dark to butcher.",
            ));
        }
        let data = self.map.catalog();
        let def = self.species(body).ok_or_else(gone)?;
        // A missing part is told before the tool, the state of the body after.
        let may = self.may_cut(body, method);
        let lacks = matches!(method, Method::Dress) && !data.has_part(def, Part::Offal)
            || matches!(method, Method::Skin) && !data.has_part(def, Part::Skin);
        if lacks {
            may.clone()?;
        }
        if !self.has_butcher_level() {
            return Err(words(
                "소지 중인 절단 도구 중 도축에 적절한 것이 없습니다.",
                "None of your cutting tools are suitable for butchering.",
            ));
        }
        if method == Method::Full && def.size_rank() >= 2 {
            self.can_hang_and_lay()?;
        }
        may?;
        if !deliberate && self.dreads_butchering(slot) {
            return Err(words(
                "우리와 동족인, 조금 전까지 살아있었던 인간의 남아있는 유해를 감히 가르겠습니까?",
                "Would you dare desecrate the mortal remains of a fellow human being?",
            ));
        }
        Ok(Plan {
            moves: raw_moves(def.size_rank(), method, &body.carved),
            note: deliberate
                .then(|| words("사기가 50 떨어집니다.", "This will cost you 50 morale.")),
        })
    }

    /// What a job remembers at its start.
    pub(in crate::world) fn butchery_notes(&self, slot: usize) -> Result<Value> {
        let species = self.reachable_body(slot)?.monster.clone();
        Ok(serde_json::to_value(Notes { species, tired: 0 })?)
    }

    /// The order for the body in `slot`, deliberate where the survivor would
    /// be asked. For the import of a running activity.
    #[allow(dead_code)] // The activity import is a later package.
    pub(in crate::world) fn butchery_order(&self, slot: usize) -> Result<Order> {
        let died = self.reachable_body(slot)?.died_at;
        let mark = if self.dreads_butchering(slot) {
            "!"
        } else {
            ""
        };
        Ok(Order {
            worker: Worker::Survivor,
            target: Target::Corpse(slot),
            pick: format!("{died}{mark}"),
            tool: None,
            answer: Default::default(),
        })
    }

    /// BN's raw moves for `job` on the body as it lies there, without any
    /// refusal. For the import of a running activity.
    #[allow(dead_code)] // The activity import is a later package.
    pub(in crate::world) fn planned_moves(&self, slot: usize, job: &Job) -> Result<u32> {
        let method = Method::ALL
            .into_iter()
            .find(|m| job.activities.iter().any(|a| a.id == m.activity()))
            .context("not a way to butcher")?;
        let body = self.reachable_body(slot)?;
        let def = self.species(body).context("unknown species")?;
        Ok(raw_moves(def.size_rank(), method, &body.carved))
    }

    fn start_butchery(&mut self, work: &mut Work) -> Result<()> {
        let (slot, _, deliberate) = named(&work.order).context("no body")?;
        work.notes = self.butchery_notes(slot)?;
        if deliberate {
            let body = self.reachable_body(slot)?.clone();
            self.mourn_remains(&body)?;
        }
        Ok(())
    }

    fn butchery_ready(&self, work: &Work, method: Method) -> Result<(), Words> {
        let body = self.ordered_body(&work.order).ok_or_else(gone)?;
        if !self.has_butcher_level() {
            return Err(words(
                "소지 중인 절단 도구 중 도축에 적절한 것이 없습니다.",
                "None of your cutting tools are suitable for butchering.",
            ));
        }
        self.may_cut(body, method)
    }

    /// Stamina for `moves` of work at the pace of now. `last` also pays the
    /// turn that was only partly used.
    fn tire(&mut self, work: &mut Work, method: Method, moves: u32, last: bool) -> Result<()> {
        let mut notes: Notes = serde_json::from_value(work.notes.clone())?;
        let rate = match self.activity_pace(method.activity(), work.order.worker) {
            Pace::Fixed(rate) => rate,
            Pace::Worker(percent) => self.speed() * percent / 100,
        };
        let mut tired = Tired(notes.tired);
        let mut turns = tired.add(moves, rate);
        if last && tired.0 > 0 {
            turns += 1;
            tired = Tired::default();
        }
        notes.tired = tired.0;
        work.notes = serde_json::to_value(notes)?;
        if self.survivor().is_some() {
            let cost = i32::try_from(turns).unwrap_or(i32::MAX);
            self.change_stamina(cost.saturating_mul(-STAMINA));
        }
        Ok(())
    }

    fn butchery_turn(&mut self, work: &mut Work, method: Method) -> Result<Flow> {
        self.tire(work, method, 100, false)?;
        Ok(Flow::Go)
    }

    /// One unit of the body is used up: a quarter, or the whole of it.
    pub(super) fn use_up(&mut self, slot: usize) -> Result<()> {
        let body = self.body_mut(slot)?;
        if !body.as_mut().context("no body")?.carved.use_quarter() {
            *body = None;
        }
        Ok(())
    }

    /// The one way to change what a body remembers. A cut body never rises.
    pub(super) fn carve(&mut self, slot: usize, change: impl FnOnce(&mut Corpse)) -> Result<()> {
        let body = self.body_mut(slot)?.as_mut().context("no body")?;
        change(body);
        body.revive_at = None;
        // A body that has rotted away without its wait for a revival goes now.
        let zone = self.active_zone().to_owned();
        let seed = self.lifecycle.as_ref().context("no bodies")?.seed;
        let mut remains = self.body_mut(slot)?.take();
        self.clear_rotted(seed, &zone, &mut remains);
        *self.body_mut(slot)? = remains;
        Ok(())
    }

    /// BN's `butcher_finish`, with all dice from the job.
    fn finish_butchery(&mut self, work: &mut Work, method: Method) -> Result<Finish> {
        self.tire(work, method, work.total % 100, true)?;
        let (slot, ..) = named(&work.order).context("no body")?;
        let body = self.ordered_body(&work.order).context("no body")?.clone();
        let data = self.map.catalog();
        let def = data
            .monster_definition(&body.monster)
            .context("unknown species")?;
        let done = |ko: &str, en: &str| Finish {
            said: vec![words(ko, en)],
            next: None,
        };
        if method == Method::Quarter {
            self.carve(slot, |c| c.carved.quarter())?;
            return Ok(done(
                "시체를 네 조각으로 나누었습니다.",
                "You slice the corpse into four parts.",
            ));
        }
        let recipes = data.recipe_catalog()?;
        let mut hands = Hands {
            survival: self.skill("survival"),
            quality: self.butcher_level(recipes)?,
            dexterity: self.spell_survivor().map_or(8, |s| s.dexterity),
        };
        let mut rolls = work.rolls;
        if method == Method::Dismember {
            self.gib_blot(self.player, def, &mut rolls);
        }
        if hands.care(&mut rolls) <= -15 && rolls.below(2) == 0 {
            self.use_up(slot)?;
            self.mess(self.player, def, &mut rolls);
            work.rolls = rolls;
            return Ok(done(
                "서투른 솜씨로 시체를 못 쓰게 만들었습니다.",
                "You leave nothing but a bloody mess.",
            ));
        }
        let carved = body.carved.clone();
        let size = def.size_rank();
        let mut cut = |part, n, rolls: &mut _| share(method, size, &carved, part, n, rolls);
        let taken = self.take_products(&body, &mut hands, &mut cut, &mut rolls)?;
        self.practise_butchery(def, &taken);
        let mut said = vec![match method {
            Method::Quick => words(
                "서둘러 해체하고 나머지는 버렸습니다.",
                "You make a few quick cuts and leave the rest for scavengers.",
            ),
            Method::Full => words(
                "시체를 모두 해체했습니다.",
                "You finish butchering the corpse.",
            ),
            Method::Dress => {
                let clean = hands.care(&mut rolls) >= 0;
                let now = self.elapsed_moves;
                self.carve(slot, |c| c.dress(now, clean))?;
                self.mess(self.player, def, &mut rolls);
                if clean {
                    words(
                        "내장을 제거했습니다. 더 천천히 썩습니다.",
                        "You field dress the corpse. It will rot more slowly.",
                    )
                } else {
                    words(
                        "손질하다 시체를 망쳤습니다.",
                        "You hack the corpse badly while dressing it.",
                    )
                }
            }
            Method::Skin => {
                self.carve(slot, |c| c.carved.skin())?;
                words("가죽을 벗겼습니다.", "You skin the corpse.")
            }
            Method::Dismember | Method::Quarter => {
                words("시체를 토막 냈습니다.", "You hack the corpse apart.")
            }
        }];
        if matches!(method, Method::Quick | Method::Full | Method::Dismember) {
            self.use_up(slot)?;
        }
        work.rolls = rolls;
        if !taken.failed.is_empty() {
            let names = |id: &String| {
                data.item_definition(id)
                    .map_or_else(|| id.clone(), |d| d.name.clone())
            };
            let list = taken
                .failed
                .iter()
                .map(names)
                .collect::<Vec<_>>()
                .join(", ");
            said.push(words(
                &format!("건지지 못한 부위: {list}"),
                &format!("You fail to harvest: {list}"),
            ));
        }
        let left = self
            .corpses()
            .find(|c| c.slot == slot)
            .and_then(|c| c.carved.quarters_left());
        if let Some(left) = left {
            said.push(words(
                &format!("남은 조각 {left}"),
                &format!("{left} quarters left"),
            ));
        }
        Ok(Finish { said, next: None })
    }

    /// Refuse a record that play cannot have written.
    fn check_butchery(&self, work: &Work, method: Method) -> Result<()> {
        ensure!(
            self.butchery_methods_enabled()
                && work.order.worker == Worker::Survivor
                && work.order.answer == Default::default(),
            "unexpected butchery"
        );
        let (slot, died, deliberate) = named(&work.order).context("butchery without a body")?;
        let notes: Notes = serde_json::from_value(work.notes.clone())?;
        let def = self
            .map
            .catalog()
            .monster_definition(&notes.species)
            .context("unknown species")?;
        ensure!(
            !deliberate || def.human_remains(),
            "a deliberate order for no person"
        );
        ensure!(
            died <= work.started
                && self.corpse_history(&work.zone, slot, (died, work.started), &notes.species),
            "no such body"
        );
        ensure!(
            notes.tired < cuts::TURN && (work.worked >= 100 || notes.tired == 0),
            "impossible effort"
        );
        let size = def.size_rank();
        ensure!(
            possible_moves(size, method).any(|n| n == work.total),
            "impossible time of butchery"
        );
        // Only this very work could change the time of a body that is there.
        let lies = self
            .corpses_of(&work.zone)
            .find(|c| c.slot == slot && c.died_at == died && c.monster == notes.species);
        ensure!(
            lies.map_or(true, |c| raw_moves(size, method, &c.carved) == work.total),
            "the time does not fit the body"
        );
        Ok(())
    }
}
