//! BN's ACT_START_FIRE and finger lighter as jobs, what burns on a square and
//! `try_fuel_fire`, which feeds a fire from a firewood source during work.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use crate::{
    catalog::{after_turn, sun_power, turns, Fuel},
    world::{
        gates,
        items::has_flag,
        loot_zones::ZoneSearch,
        work::{
            Choice, Finish, Flow, Interruption, Job, Order, Pace, Plan, Target, Tool, Words, Work,
            WorkEnd, Worker,
        },
        World,
    },
    Cell, FieldKind, Firestarter, ItemDefinition, Point, UseRule, MOVES_PER_TURN,
};

/// BN `PICKUP_RANGE`.
const RANGE: i32 = 6;
const LIGHTER: &str = "bio_lighter";

/// BN ACT_START_FIRE, which is `no_resume`.
pub(in crate::world) const LIGHT: Job = Job {
    id: "start_fire",
    wave: gates::ITEMS_FIRESTARTING,
    name: ("불 피우기", "Light a fire"),
    tools: &[Tool::Action("firestarter")],
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let Some(p) = world.ignition_site(worker, target) else {
            return Vec::new();
        };
        let burns = world.fuel_at(p).is_some() || world.refuel_spot().is_some();
        if burns && p != world.player && world.firestarter_in_reach() {
            vec![Choice::default()]
        } else {
            Vec::new()
        }
    },
    plan: |world, order| Ok(world.ignition(order)?.plan(world)),
    start: |world, work| world.start_ignition(work),
    pace: |_, work| {
        if work.notes.is_null() {
            // BN pays a short ignition from the moves of the survivor.
            Pace::Worker(100)
        } else {
            Pace::Fixed(MOVES_PER_TURN)
        }
    },
    turn: |world, work| world.ignition_turn(work),
    finish: |world, work| world.finish_ignition(work),
    check: |world, work| world.check_ignition(work),
    ..Job::PLAIN
};

/// The active implant `bio_lighter`.
pub(in crate::world) const FINGER: Job = Job {
    id: "finger_fire",
    wave: gates::ITEMS_FIRESTARTING,
    name: (
        "손가락 라이터로 불 피우기",
        "Light a fire with the finger lighter",
    ),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| {
        let lights = world
            .ignition_site(worker, target)
            .is_some_and(|p| world.has_bionic(LIGHTER) && world.fuel_at(p).is_some());
        if lights {
            vec![Choice::default()]
        } else {
            Vec::new()
        }
    },
    plan: |world, order| {
        world.finger_refusal(order)?;
        Ok(Plan {
            moves: MOVES_PER_TURN,
            note: None,
        })
    },
    start: |world, work| world.light_finger(work),
    finish: |_, _| Ok(lit()),
    ..Job::PLAIN
};

/// [`Work::notes`] of a long ignition. A short one has none.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Notes {
    /// The practice at the end.
    gain: u32,
    /// BN `moves_left`, only for a tool that needs the sun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    left: Option<i32>,
}

/// What an order to light a fire comes to now.
struct Ignition {
    rule: Firestarter,
    tool: u64,
    target: Point,
    /// BN moves of the whole ignition.
    moves: u32,
    light: f32,
    /// BN lights at once below two turns, if something is there to burn. It
    /// then asks for no tinder and gives no practice.
    instant: bool,
}

impl Ignition {
    fn plan(&self, world: &World<'_>) -> Plan {
        let moves = if self.instant {
            self.moves
        } else if self.rule.need_sunlight {
            MOVES_PER_TURN.saturating_mul(turns(self.moves, self.light))
        } else {
            self.moves.div_ceil(MOVES_PER_TURN) * MOVES_PER_TURN
        };
        let mut note: Option<Words> = None;
        // BN tells the time from one minute on.
        if self.moves > 60 * MOVES_PER_TURN {
            let minutes = self.moves / (60 * MOVES_PER_TURN);
            note = Some(if self.rule.need_sunlight {
                Words::new(
                    format!("지금 날씨가 이어지면 불을 붙이는 데 약 {minutes}분 걸립니다."),
                    format!(
                        "If the current weather holds, it will take around {minutes} minutes to light a fire."
                    ),
                )
            } else {
                Words::new(
                    format!("지금 실력으로는 불을 붙이는 데 약 {minutes}분 걸립니다."),
                    format!("At your skill level, it will take around {minutes} minutes to light a fire."),
                )
            });
        }
        if world
            .instances()
            .any(|it| it.position == Some(self.target) && world.item_id(it.kind) == "brazier")
        {
            let brazier = Words::new(
                "설치하지 않은 화로가 있어 불이 번질 수 있습니다.",
                "The brazier here is not set up. The fire can spread.",
            );
            note = Some(match note {
                Some(time) => Words::new(
                    format!("{} {}", time.ko, brazier.ko),
                    format!("{} {}", time.en, brazier.en),
                ),
                None => brazier,
            });
        }
        Plan { moves, note }
    }
}

fn lit() -> Finish {
    Finish {
        said: vec![Words::new(
            "불을 붙였습니다.",
            "You successfully light a fire.",
        )],
        next: None,
    }
}

fn nothing_to_light() -> Words {
    Words::new(
        "불을 붙일 것이 없습니다.",
        "There's nothing to light there.",
    )
}

fn no_firestarter() -> Words {
    Words::new(
        "손 닿는 곳에 점화 도구가 없습니다.",
        "There is no firestarter in reach.",
    )
}

fn needs_tinder() -> Words {
    Words::new(
        "이 도구를 쓰려면 그 칸에 불쏘시개가 있어야 합니다.",
        "This item requires tinder to light.",
    )
}

fn square(order: &Order) -> Result<Point, Words> {
    match order.target {
        Target::Square(p) => Ok(p),
        _ => Err(nothing_to_light()),
    }
}

/// The squares within `PICKUP_RANGE` of `center` without it, nearest first.
fn around(center: Point) -> impl Iterator<Item = Point> {
    let mut steps: Vec<(i32, i32)> = (-RANGE..=RANGE)
        .flat_map(|dy| (-RANGE..=RANGE).map(move |dx| (dx, dy)))
        .filter(|&step| step != (0, 0))
        .collect();
    steps.sort_by_key(|&(dx, dy)| (dx.abs().max(dy.abs()), dy, dx));
    steps.into_iter().filter_map(move |(dx, dy)| {
        Some(Point {
            x: u16::try_from(i32::from(center.x) + dx).ok()?,
            y: u16::try_from(i32::from(center.y) + dy).ok()?,
        })
    })
}

fn flammable_site(cell: Cell<'_>) -> bool {
    // `map_data_common_t`: the member `flammable` wins over the flags.
    [Some(cell.terrain), cell.furniture]
        .into_iter()
        .flatten()
        .any(|def| {
            def.site.flammable.unwrap_or_else(|| {
                ["FLAMMABLE", "FLAMMABLE_ASH", "FLAMMABLE_HARD"]
                    .iter()
                    .any(|flag| def.flags.contains(*flag))
            })
        })
}

impl<'a> World<'a> {
    fn ignition_site(&self, worker: Worker, target: &Target) -> Option<Point> {
        match (worker, target) {
            (Worker::Survivor, &Target::Square(p))
                if self.map.at(p).is_some() && self.field_at(p, FieldKind::Fire) == 0 =>
            {
                Some(p)
            }
            // BN refuses a burning square for a firestarter, not for the
            // finger lighter.
            (Worker::Survivor, &Target::Square(p))
                if self.map.at(p).is_some() && self.has_bionic(LIGHTER) =>
            {
                Some(p)
            }
            _ => None,
        }
    }

    /// BN `map::is_flammable`, with the class of fuel that
    /// `moves_cost_by_fuel` takes. None if nothing burns.
    pub(in crate::world) fn fuel_at(&self, p: Point) -> Option<Fuel> {
        let cell = self.map.at(p)?;
        let data = self.map.catalog();
        let sealed = has_flag(cell, "SEALED") && !has_flag(cell, "ALLOW_FIELD_EFFECT");
        let mut best = None;
        if !sealed {
            for item in self.instances().filter(|it| it.position == Some(p)) {
                let Some(def) = self.item_definition(item.kind) else {
                    continue;
                };
                if data.flammable(def, 0) {
                    let class = if data.flammable(def, 100) {
                        Fuel::Fast
                    } else if data.flammable(def, 10) {
                        Fuel::Middle
                    } else {
                        Fuel::Slow
                    };
                    best = best.max(Some(class));
                }
            }
            let body_burns = self.corpses().any(|body| {
                body.position == p
                    && data
                        .monster_definition(&body.monster)
                        .is_some_and(|m| data.materials_burn(m.combat.materials.iter()))
            });
            if body_burns {
                best = best.max(Some(Fuel::Slow));
            }
        }
        let field = self
            .fields_at(p)
            .any(|(kind, _)| kind == FieldKind::Web || data.climate.fields[&kind].nature.flammable);
        if field || flammable_site(cell) {
            best = best.max(Some(Fuel::Slow));
        }
        best
    }

    /// BN `map::tinder_at`.
    fn tinder_at(&self, p: Point) -> bool {
        self.instances()
            .any(|it| it.position == Some(p) && self.tinder(it.kind))
    }

    fn tinder(&self, kind: crate::Item) -> bool {
        self.item_definition(kind)
            .is_some_and(|def| def.flags.contains("TINDER"))
    }

    fn firestarter(&self, id: u64) -> Option<(&'a ItemDefinition, Firestarter)> {
        let kind = self.instance(id)?.kind;
        let def = self.map.catalog().definition_for_item(kind)?;
        let rule = def.uses.values().find_map(|used| match used.rule {
            UseRule::Firestarter(rule) => Some(rule),
            _ => None,
        })?;
        Some((def, rule))
    }

    fn firestarter_in_reach(&self) -> bool {
        self.instances()
            .filter(|it| it.position.map_or(true, |p| self.can_access_items(p)))
            .any(|it| self.firestarter(it.id).is_some())
    }

    /// BN `light_mod` of a tool with `need_sunlight`, at the survivor. BN asks
    /// for `is_sheltered`: a lens works only under a roof or in a closed
    /// vehicle.
    pub(in crate::world) fn lens_light(&self) -> f32 {
        let sunny = self
            .weather()
            .map_or(true, |w| self.map.catalog().sunny_weather(&w.id));
        let sheltered = !self.map.outdoors(self.player) || self.inside_vehicle();
        if !sunny || !sheltered || self.elevation() < 0 {
            return 0.;
        }
        sun_power(self.sky_light())
    }

    /// Whether the tool has what one ignition takes: loaded rounds for a gun,
    /// charges for a tool.
    fn has_charges_to_light(&self, id: u64, def: &ItemDefinition) -> bool {
        let kind = self.instance(id).expect("checked tool").kind;
        if let Some(gun) = self.map.catalog().gun_stats(kind) {
            let loaded = self.items.ammo.loads.get(&id);
            return loaded.map_or(0, |load| load.rounds) >= gun.ammo_to_fire;
        }
        def.charges_per_use == 0
            || self
                .power(id)
                .is_some_and(|(_, level)| level >= def.charges_per_use)
    }

    /// BN spends `charges_to_use` of a tool. A gun only has to be loaded.
    fn spend_ignition(&mut self, id: u64) {
        let Some((def, _)) = self.firestarter(id) else {
            return;
        };
        let kind = self.instance(id).expect("checked tool").kind;
        if self.map.catalog().gun_stats(kind).is_some() {
        } else if def.count_by_charges {
            self.consume_material(id, 1);
        } else if def.charges_per_use > 0 {
            if let Some((holder, _)) = self.power(id) {
                self.drain(holder, def.charges_per_use);
            }
        }
    }

    /// BN `can_use` without the tool's place.
    fn check_firestarter(
        &self,
        id: u64,
        def: &ItemDefinition,
        rule: Firestarter,
    ) -> Result<(), Words> {
        if self.oxygen().is_some() {
            return Err(Words::new(
                "물속에서는 할 수 없습니다.",
                "You can't do that while underwater.",
            ));
        }
        if !self.has_charges_to_light(id, def) {
            return Err(Words::new(
                "도구에 남은 연료나 전력이 모자랍니다.",
                "This tool doesn't have enough charges.",
            ));
        }
        if rule.need_sunlight && self.lens_light() <= 0. {
            return Err(Words::new(
                "햇빛이 바로 드는 곳이어야 합니다.",
                "You need direct sunlight to light a fire with this.",
            ));
        }
        Ok(())
    }

    /// Whether a carried or reachable firestarter works without a fire square,
    /// as BN's `Character::has_fire` asks.
    pub(in crate::world) fn fire_tool_ready(&self, id: u64) -> bool {
        self.firestarter(id)
            .is_some_and(|(def, rule)| self.check_firestarter(id, def, rule).is_ok())
    }

    fn ignition(&self, order: &Order) -> Result<Ignition, Words> {
        let p = square(order)?;
        let Some((tool, (def, rule))) = order.tool.and_then(|id| Some((id, self.firestarter(id)?)))
        else {
            return Err(no_firestarter());
        };
        self.check_firestarter(tool, def, rule)?;
        if p == self.player {
            return Err(Words::new(
                "자기 몸에 불을 붙이게 됩니다.",
                "You would set yourself on fire.",
            ));
        }
        if self.field_at(p, FieldKind::Fire) > 0 {
            return Err(Words::new(
                "이미 불이 있습니다.",
                "There is already a fire.",
            ));
        }
        let light = if rule.need_sunlight {
            self.lens_light()
        } else {
            1.
        };
        let fuel = self.fuel_at(p);
        let moves = rule.use_moves(fuel.unwrap_or(Fuel::Slow), self.skill("survival"), light);
        let instant = moves < 2 * MOVES_PER_TURN && fuel.is_some();
        if !instant {
            let tinder = def.flags.contains("REQUIRES_TINDER");
            let missing = tinder && !self.tinder_at(p);
            if (fuel.is_none() || missing) && !self.can_bring_fuel(p, tinder) {
                return Err(if fuel.is_none() {
                    nothing_to_light()
                } else {
                    needs_tinder()
                });
            }
        }
        Ok(Ignition {
            rule,
            tool,
            target: p,
            moves,
            light,
            instant,
        })
    }

    fn start_ignition(&mut self, work: &mut Work) -> Result<()> {
        let ignition = self.ignition(&work.order)?;
        if ignition.instant {
            // BN lights first and pays the moves afterwards.
            self.spend_ignition(ignition.tool);
            self.light_fire(ignition.target);
        } else {
            let left = ignition
                .rule
                .need_sunlight
                .then(|| i32::try_from(ignition.moves).unwrap_or(i32::MAX));
            work.notes = serde_json::to_value(Notes {
                gain: ignition.rule.gain(self.skill("survival")),
                left,
            })?;
        }
        Ok(())
    }

    /// BN `start_fire_do_turn`.
    fn ignition_turn(&mut self, work: &mut Work) -> Result<Flow> {
        if work.notes.is_null() {
            return Ok(Flow::Go);
        }
        let mut notes: Notes = serde_json::from_value(work.notes.clone())?;
        let p = square(&work.order)?;
        let tinder = work
            .order
            .tool
            .and_then(|id| self.firestarter(id))
            .is_some_and(|(def, _)| def.flags.contains("REQUIRES_TINDER"));
        if self.fuel_at(p).is_none() || tinder && !self.tinder_at(p) {
            self.try_fuel_fire(Some((p, tinder)));
            if self.fuel_at(p).is_none() {
                return Ok(Flow::Stop(nothing_to_light()));
            }
        }
        if tinder && !self.tinder_at(p) {
            return Ok(Flow::Stop(needs_tinder()));
        }
        let Some(left) = notes.left else {
            return Ok(Flow::Go);
        };
        let light = self.lens_light();
        if light < 0.1 {
            return Ok(Flow::Stop(Words::new(
                "햇빛이 모자라 불 피우기를 그만둡니다.",
                "There is not enough sunlight to start a fire now. You stop trying.",
            )));
        }
        let left = after_turn(left, light);
        if left <= 0 {
            return Ok(Flow::Done);
        }
        notes.left = Some(left);
        work.notes = serde_json::to_value(notes)?;
        let rest = MOVES_PER_TURN.saturating_mul(turns(left.unsigned_abs(), light));
        work.total = work.worked.saturating_add(rest);
        Ok(Flow::Go)
    }

    /// BN `start_fire_finish`.
    fn finish_ignition(&mut self, work: &mut Work) -> Result<Finish> {
        if !work.notes.is_null() {
            let notes: Notes = serde_json::from_value(work.notes.clone())?;
            if let Some(tool) = work.order.tool {
                self.spend_ignition(tool);
            }
            self.practice("survival", notes.gain, 5);
            self.light_fire(square(&work.order)?);
        }
        Ok(lit())
    }

    fn check_ignition(&self, work: &Work) -> Result<()> {
        ensure!(
            matches!(work.order.target, Target::Square(_)) && work.order.tool.is_some(),
            "a fire is lit on a square with a tool"
        );
        if work.notes.is_null() {
            ensure!(
                work.total < 2 * MOVES_PER_TURN,
                "a long ignition without its notes"
            );
            return Ok(());
        }
        let notes: Notes = serde_json::from_value(work.notes.clone())?;
        ensure!(
            i32::try_from(notes.gain).is_ok_and(|n| n > 0)
                && notes.left.map_or(true, |left| left > 0),
            "impossible ignition"
        );
        Ok(())
    }

    fn finger_refusal(&self, order: &Order) -> Result<Point, Words> {
        let p = square(order)?;
        let cost = self.map.catalog().bionic(LIGHTER).map(|b| b.activation_j);
        if !cost.is_some_and(|j| self.has_bionic(LIGHTER) && self.bionic_power_j() >= u64::from(j))
        {
            return Err(Words::new(
                "생체 전력이 모자랍니다.",
                "Not enough bionic power.",
            ));
        }
        if self.fuel_at(p).is_none() {
            return Err(nothing_to_light());
        }
        Ok(p)
    }

    /// BN `activate_bionic`: a fire of intensity one and age zero, which adds
    /// its life to a fire that burns there.
    fn light_finger(&mut self, work: &mut Work) -> Result<()> {
        let p = self.finger_refusal(&work.order)?;
        let cost = self.map.catalog().bionic(LIGHTER).map(|b| b.activation_j);
        self.change_implant_power(-i64::from(cost.unwrap_or(0)));
        self.add_field(p, FieldKind::Fire, 1)
    }

    /// Whether new fires are lit by a job in this game, not by
    /// [`World::ignite_at`].
    pub fn lights_by_job(&self) -> bool {
        self.in_wave(gates::ITEMS_FIRESTARTING) && self.jobs_enabled()
    }

    /// The fastest way to light `p`: a tool, else the finger lighter. The
    /// first reason to refuse if neither works.
    fn quickest_fire(&self, p: Point) -> Result<(&'static str, Order, Plan), Words> {
        let mut offers = self.work_offers(Worker::Survivor, &Target::Square(p));
        offers.retain(|offer| [LIGHT.id, FINGER.id].contains(&offer.job.id));
        let best = offers
            .iter()
            .filter_map(|offer| Some((offer, offer.plan.as_ref().ok()?)))
            .min_by_key(|&(offer, plan)| (offer.job.id == FINGER.id, plan.moves, offer.order.tool));
        if let Some((offer, plan)) = best {
            return Ok((offer.job.id, offer.order.clone(), plan.clone()));
        }
        Err(offers
            .into_iter()
            .find_map(|offer| offer.plan.err())
            .unwrap_or_else(|| {
                if self.fuel_at(p).is_none() {
                    nothing_to_light()
                } else {
                    no_firestarter()
                }
            }))
    }

    /// What BN would say before lighting `p`: the time or a warning, or why
    /// it refuses.
    pub fn fire_advice(&self, p: Point) -> Result<Option<Words>, Words> {
        Ok(self.quickest_fire(p)?.2.note)
    }

    /// Light `p` in the fastest way and work until the fire burns or
    /// something stops the work. Whether it burns.
    /// `budget` limits the world moves; [`World::continue_work`] goes on.
    pub fn light_by_job(&mut self, p: Point, budget: u32) -> anyhow::Result<bool> {
        let (job, order, _) = self.quickest_fire(p)?;
        Ok(self.start_work(job, order, budget)?.end == WorkEnd::Finished)
    }

    /// BN `find_refuel_spot_zone`, then `find_refuel_spot_trap`: items that
    /// the survivor sees and can take, in a firewood zone or on a firewood
    /// source.
    fn refuel_spot(&self) -> Option<Point> {
        let usable = |&q: &Point| {
            !self.items_at(q).is_empty()
                && self.map.at(q).is_some_and(|c| !has_flag(c, "SEALED"))
                && self.sees(self.player, q)
        };
        let zoned = |q: &Point| {
            self.zone_square(*q).is_some_and(|square| {
                let faction = ZoneSearch::new(&square).faction;
                self.has_loot_zone("SOURCE_FIREWOOD", &square, faction)
            })
        };
        std::iter::once(self.player)
            .chain(around(self.player))
            .filter(usable)
            .find(zoned)
            .or_else(|| {
                around(self.player).filter(usable).find(|&q| {
                    self.known_trap(q)
                        .is_some_and(|trap| trap.id == "tr_firewood_source")
                })
            })
    }

    /// The fuel that `item` would give a fire in one turn.
    fn fuel_of(&self, id: u64, contained: bool) -> f32 {
        let data = self.map.catalog();
        let Some(def) = self
            .instance(id)
            .and_then(|it| data.definition_for_item(it.kind))
        else {
            return 0.;
        };
        let heat = data.scorch(def, 1, contained);
        heat.smothers.map_or(heat.fuel, |[low, high]| {
            (heat.fuel - (low + high) as f32 / 2.) * heat.stack
        })
    }

    /// `map::free_volume`.
    fn free_volume(&self, p: Point) -> u64 {
        let Some(cell) = self.map.at(p) else {
            return 0;
        };
        let max = cell.furniture.unwrap_or(cell.terrain).max_volume_ml;
        let stored: u64 = self
            .instances()
            .filter(|it| it.position == Some(p))
            .map(|it| self.dimensions(it).1)
            .sum();
        max.unwrap_or(0).saturating_sub(stored)
    }

    /// `item::charges_per_volume`.
    fn units_in(&self, id: u64, room: u64) -> u64 {
        let Some(item) = self.instance(id) else {
            return 0;
        };
        match self.item_definition(item.kind) {
            Some(def) if def.count_by_charges => {
                room.saturating_mul(u64::from(def.stack_size))
                    / u64::try_from(def.volume_ml).unwrap_or(0).max(1)
            }
            _ => room / self.dimensions(item).1.max(1),
        }
    }

    fn liquid_fuel(&self, id: u64) -> bool {
        self.instance(id)
            .and_then(|it| self.item_definition(it.kind))
            .is_some_and(|def| def.liquid)
    }

    /// Move `quantity` charges of the item `id`, or all of it, to `to`.
    fn shift_fuel(&mut self, id: u64, quantity: u64, to: Point) {
        let Some(from) = self.instance(id).and_then(|it| it.position) else {
            return;
        };
        let pack = self.pack_charges(id);
        let part = u16::try_from(quantity).ok().filter(|&n| n > 0);
        let split = pack.zip(part).filter(|&(all, n)| {
            n < all && self.items.last_id < u64::MAX && !self.items.provenance.contains_key(&id)
        });
        let mut batch = *self.items.isolate(id);
        batch.position = Some(to);
        if let Some((all, n)) = split {
            let new_id = self.items.last_id + 1;
            let Some(quantities) = self.items.quantities.get_mut(&batch.kind) else {
                return;
            };
            let Some(total) = quantities.total.checked_add(1) else {
                return;
            };
            quantities.total = total;
            self.items.portions.insert(id, all - n);
            self.items.portions.insert(new_id, n);
            self.items.last_id = new_id;
            self.items.native.divide(id, new_id);
            self.items.batches.insert(new_id, batch);
        } else {
            self.items.remove_ground(from, batch.kind, 1);
            self.items.batches.insert(id, batch);
        }
        self.items.add_ground(to, batch.kind, 1);
        self.invalidate_visibility();
    }

    /// The fire that BN refuels during an activity: a weak one in reach with
    /// the most fuel, or one in a container.
    fn weakest_fire(&self) -> Option<Point> {
        let mut best: Option<(i64, Point)> = None;
        for p in around(self.player) {
            if self.field_at(p, FieldKind::Fire) != 1 || !self.sees(self.player, p) {
                continue;
            }
            if self
                .map
                .at(p)
                .is_some_and(|c| has_flag(c, "FIRE_CONTAINER"))
            {
                return Some(p);
            }
            let age = self.signed_field_age_at(p, FieldKind::Fire).unwrap_or(0);
            if age < best.map_or(86_400, |(least, _)| least) {
                best = Some((age, p));
            }
        }
        best.map(|(_, p)| p)
    }

    /// What BN's `try_fuel_fire` would take from `spot` to the fire.
    fn next_fuel(&self, spot: Point, fire: Point, starting: Option<bool>) -> Option<(u64, u64)> {
        let free = self.free_volume(fire);
        let mut tinder = None;
        let mut found = None;
        for item in self.instances().filter(|it| it.position == Some(spot)) {
            if self.liquid_fuel(item.id) || self.units_in(item.id, free) == 0 {
                continue;
            }
            match starting {
                Some(true) => {
                    if self.tinder(item.kind) {
                        return Some((item.id, 1));
                    }
                    continue;
                }
                None if self.tinder(item.kind) => {
                    tinder = Some(item.id);
                    continue;
                }
                _ => {}
            }
            let contained = self
                .map
                .at(fire)
                .is_some_and(|c| has_flag(c, "FIRE_CONTAINER"));
            if self.fuel_of(item.id, contained) > 0. {
                found = Some(item.id);
                break;
            }
        }
        let id = found.or(tinder)?;
        let charges = u64::from(self.pack_charges(id).unwrap_or(0));
        Some((id, charges.min(self.units_in(id, free.min(250))).max(1)))
    }

    fn can_bring_fuel(&self, p: Point, tinder: bool) -> bool {
        self.map.at(p).is_some_and(|c| !has_flag(c, "SEALED"))
            && self
                .refuel_spot()
                .is_some_and(|spot| self.next_fuel(spot, p, Some(tinder)).is_some())
    }

    /// BN `try_fuel_fire`. `starting` is the square that is being lit and
    /// whether the tool needs tinder.
    fn try_fuel_fire(&mut self, starting: Option<(Point, bool)>) {
        let Some(fire) = starting.map(|(p, _)| p).or_else(|| self.weakest_fire()) else {
            return;
        };
        let Some(cell) = self.map.at(fire).filter(|c| !has_flag(*c, "SEALED")) else {
            return;
        };
        let Some(spot) = self.refuel_spot() else {
            return;
        };
        let contained = has_flag(cell, "FIRE_CONTAINER");
        let age = self.signed_field_age_at(fire, FieldKind::Fire).unwrap_or(0);
        let mut burning = 0.;
        let on_fire: Vec<u64> = self
            .instances()
            .filter(|it| it.position == Some(fire))
            .map(|it| it.id)
            .collect();
        for id in on_fire {
            burning += self.fuel_of(id, contained);
            // Too much: take fuel back before it becomes a firestorm.
            if !contained && age < -2400 && burning > 1. && !self.liquid_fuel(id) {
                self.shift_fuel(id, 0, spot);
                return;
            }
        }
        if starting.is_none() && (burning >= 1. || age < 600) {
            return;
        }
        if let Some((id, quantity)) = self.next_fuel(spot, fire, starting.map(|(_, t)| t)) {
            self.shift_fuel(id, quantity, fire);
        }
    }

    /// BN refuels before each turn of an activity with `refuel_fires`. While
    /// a fire and a source are in reach, time passes a second at a time.
    pub(in crate::world) fn until_refuel(&mut self, tends: bool, slice: u32) -> u32 {
        let near_fire = tends
            && self.in_wave(gates::ITEMS_FIRESTARTING)
            && around(self.player).any(|p| self.field_at(p, FieldKind::Fire) > 0)
            && self.refuel_spot().is_some();
        if !near_fire {
            return slice;
        }
        let turn = u64::from(MOVES_PER_TURN);
        let slice = slice.min(MOVES_PER_TURN - (self.elapsed_moves % turn) as u32);
        if (self.elapsed_moves + u64::from(slice)) / turn > self.elapsed_moves / turn {
            self.try_fuel_fire(None);
        }
        slice
    }
}
