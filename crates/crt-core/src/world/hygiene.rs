//! Personal hygiene jobs: shower, bath, shave and haircut.
//! Matches BN `data/json/lua/plumbing.lua` (`ACT_WASH_SELF`) and
//! `src/iuse.cpp` (`iuse::shavekit`, `iuse::hairkit`).
//!
//! Water, power for warm water, body cleanser and shaving/haircut charges are
//! paid once in `Job::start`, so saving, interrupting, resuming or cancelling a
//! job in progress never spends resources twice.

use anyhow::{bail, ensure, Result};
use serde_json::{json, Value};

use crate::{
    character::{MoraleGain, MoraleSubject},
    world::{
        gates,
        work::{Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker},
        World, MOVES_PER_TURN,
    },
    FieldKind, Item, Point,
};

const SECOND: u32 = MOVES_PER_TURN;
const MINUTE_MOVES: u32 = 60 * SECOND;
const WARM_THRESHOLD_C: f32 = 10.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WashMode {
    Shower,
    Bath,
}

impl WashMode {
    fn id(self) -> &'static str {
        match self {
            Self::Shower => "shower",
            Self::Bath => "bath",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        match id {
            "shower" => Some(Self::Shower),
            "bath" => Some(Self::Bath),
            _ => None,
        }
    }

    /// The words of BN `get_activity_label` and `get_fixture_label`.
    fn labels(self) -> [(&'static str, &'static str); 2] {
        match self {
            Self::Shower => [("샤워", "shower"), ("샤워기", "shower")],
            Self::Bath => [("목욕", "bath"), ("욕조", "bathtub")],
        }
    }

    /// The Korean name of the wash as an object.
    fn washed(self) -> &'static str {
        match self {
            Self::Shower => "샤워를",
            Self::Bath => "목욕을",
        }
    }

    fn duration_moves(self) -> u32 {
        match self {
            Self::Shower => 15 * MINUTE_MOVES,
            Self::Bath => 45 * MINUTE_MOVES,
        }
    }

    fn water_charges(self) -> u32 {
        match self {
            Self::Shower => 24,
            Self::Bath => 180,
        }
    }

    fn power_cost(self) -> u32 {
        match self {
            Self::Shower => 500,
            Self::Bath => 1500,
        }
    }

    fn morale_kind(self) -> &'static str {
        match self {
            Self::Shower => "morale_shower",
            Self::Bath => "morale_bath",
        }
    }

    fn morale_bonus(self) -> i32 {
        match self {
            Self::Shower => 6,
            Self::Bath => 14,
        }
    }

    fn hygiene_bonus(self) -> i32 {
        match self {
            Self::Shower => 4,
            Self::Bath => 8,
        }
    }

    fn morale_duration_s(self) -> i32 {
        match self {
            Self::Shower => 2 * 3600,
            Self::Bath => 5 * 3600,
        }
    }

    fn morale_decay_s(self) -> i32 {
        match self {
            Self::Shower => 30 * 60,
            Self::Bath => 45 * 60,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Source {
    Vehicle,
    Fixture,
}

fn fixture_at(world: &World<'_>, pos: Point) -> Option<(WashMode, Source)> {
    if let Some(vehicle) = world.vehicle_at(pos) {
        let has_shower = vehicle.parts.iter().any(|part| {
            part.hp > 0
                && vehicle.position(part.offset) == Some(pos)
                && world.vehicle_part_has_flag(&part.part, "SHOWER")
        });
        if has_shower {
            return Some((WashMode::Shower, Source::Vehicle));
        }
    }
    let furn = world.map().at(pos)?.furniture?;
    match furn.id.as_str() {
        "f_shower" => Some((WashMode::Shower, Source::Fixture)),
        "f_bathtub" => Some((WashMode::Bath, Source::Fixture)),
        _ => None,
    }
}

/// The stains that keep a survivor out of a washing place.
const BLOOD: [FieldKind; 8] = [
    FieldKind::Blood,
    FieldKind::GibsFlesh,
    FieldKind::BloodVeggy,
    FieldKind::GibsVeggy,
    FieldKind::BloodInsect,
    FieldKind::GibsInsect,
    FieldKind::BloodInvertebrate,
    FieldKind::GibsInvertebrate,
];

/// A shower or a bathtub as BN's menu sees it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WashPlace {
    pub bath: bool,
    /// The water is cold, and it can be warmed.
    pub cold: bool,
    /// How many of the nine squares are bloody.
    pub bloody: u32,
    /// The soap that a wash with a cleanser uses.
    pub soap: Option<Item>,
}

fn bloody_squares(world: &World<'_>, center: Point) -> Vec<Point> {
    let near = |n: u16| n.saturating_sub(1)..=n.saturating_add(1);
    near(center.y)
        .flat_map(|y| near(center.x).map(move |x| Point { x, y }))
        .filter(|&p| world.map.at(p).is_some())
        .filter(|&p| BLOOD.iter().any(|&kind| world.field_at(p, kind) > 0))
        .collect()
}

impl World<'_> {
    /// The shower or the bathtub on this square.
    pub fn wash_place(&self, at: Point) -> Option<WashPlace> {
        let (mode, _) = fixture_at(self, at)?;
        Some(WashPlace {
            bath: mode == WashMode::Bath,
            cold: is_cold_weather(self),
            bloody: bloody_squares(self, at).len() as u32,
            soap: find_cleanser(self, at)
                .and_then(|id| self.instance(id))
                .map(|it| it.kind),
        })
    }
}

/// BN `clean_bloody_room`, which takes no time.
pub(in crate::world) const CLEAN: Job = Job {
    id: "wash_clean",
    wave: gates::SM_HYGIENE_BLOOD,
    name: ("피 씻어내기", "Clean the blood away"),
    choices: |world, worker, target| {
        let bloody = worker == Worker::Survivor
            && matches!(target, Target::Here)
            && world.wash_place(world.player).is_some_and(|w| w.bloody > 0);
        bloody.then(Choice::default).into_iter().collect()
    },
    plan: |world, _| match world.wash_place(world.player) {
        Some(place) if place.bloody > 0 => Ok(Plan::default()),
        _ => Err(Words::new("닦을 피가 없습니다.", "There is no blood here.")),
    },
    finish: |world, _| {
        let Some((mode, _)) = fixture_at(world, world.player) else {
            return Ok(Finish::default());
        };
        for p in bloody_squares(world, world.player) {
            for kind in BLOOD {
                world.remove_field(p, kind);
            }
        }
        let [_, (ko, en)] = mode.labels();
        Ok(Finish {
            said: vec![Words::new(
                format!("{ko}에서 피를 씻어냅니다."),
                format!("You clean the blood from the {en}."),
            )],
            ..Finish::default()
        })
    },
    ..Job::PLAIN
};

fn parse_pick(pick: &str) -> Option<(bool, bool)> {
    match pick {
        "" | "cold" => Some((false, false)),
        "cold_cleanse" => Some((false, true)),
        "warm" => Some((true, false)),
        "warm_cleanse" => Some((true, true)),
        _ => None,
    }
}

fn is_cold_weather(world: &World<'_>) -> bool {
    world
        .local_temperature_c()
        .is_some_and(|temp| temp < WARM_THRESHOLD_C)
}

fn available_liquid(world: &World<'_>, pos: Point, source: Source, liquid: &str) -> u32 {
    match source {
        Source::Vehicle => {
            let Some(vehicle) = world.vehicle_at(pos) else {
                return 0;
            };
            vehicle
                .parts
                .iter()
                .filter(|part| part.hp > 0 && part.fuel.as_deref() == Some(liquid))
                .fold(0u32, |sum, part| sum.saturating_add(part.charges))
        }
        Source::Fixture => world
            .items_in_reach(pos)
            .filter_map(|id| {
                let contents = world.contents(id)?;
                (world.item_id(contents.kind) == liquid).then_some(u32::from(contents.charges))
            })
            .fold(0u32, u32::saturating_add),
    }
}

fn choose_water(
    world: &World<'_>,
    pos: Point,
    source: Source,
    needed: u32,
) -> Option<&'static str> {
    if source == Source::Fixture {
        if let Some(omt) = world.wash_network(pos) {
            return world.network_wash_liquid(omt, needed);
        }
    }
    if available_liquid(world, pos, source, "water_clean") >= needed {
        Some("water_clean")
    } else if available_liquid(world, pos, source, "water") >= needed {
        Some("water")
    } else {
        None
    }
}

fn drain_tank_part(part: &mut crate::world::vehicles::VehiclePart, amount: u32) -> u32 {
    let take = amount.min(part.charges);
    part.charges -= take;
    if part.charges == 0 {
        part.fuel = None;
        part.liquid = None;
    }
    take
}

fn drain_liquid(world: &mut World<'_>, pos: Point, source: Source, liquid: &str, mut amount: u32) {
    if source == Source::Fixture {
        if let Some(omt) = world.wash_network(pos) {
            return world.drain_wash_network(omt, liquid, amount);
        }
    }
    match source {
        Source::Vehicle => {
            let Some(vehicle_id) = world.vehicle_at(pos).map(|v| v.id) else {
                return;
            };
            let vehicle = world.vehicle_mut(vehicle_id);
            for part in &mut vehicle.parts {
                if amount == 0 {
                    break;
                }
                if part.hp > 0 && part.fuel.as_deref() == Some(liquid) && part.charges > 0 {
                    amount -= drain_tank_part(part, amount);
                }
            }
        }
        Source::Fixture => {
            let ids: Vec<u64> = world
                .items_in_reach(pos)
                .filter(|&id| {
                    world
                        .contents(id)
                        .is_some_and(|c| world.item_id(c.kind) == liquid && c.charges > 0)
                })
                .collect();
            for id in ids {
                if amount == 0 {
                    break;
                }
                let batch = world.items.isolate(id);
                let Some(mut stack) = batch.contents else {
                    continue;
                };
                let take = u16::try_from(amount.min(u32::from(stack.charges))).unwrap_or(u16::MAX);
                stack.charges -= take;
                amount -= u32::from(take);
                batch.contents = (stack.charges > 0).then_some(stack);
            }
        }
    }
}

fn available_power(world: &World<'_>, pos: Point, source: Source) -> u32 {
    if source == Source::Fixture && world.wash_network(pos).is_some() {
        return world.wash_grid_kj(pos);
    }
    match source {
        Source::Vehicle => {
            let Some(vehicle) = world.vehicle_at(pos) else {
                return 0;
            };
            vehicle
                .parts
                .iter()
                .filter(|part| part.hp > 0 && world.vehicle_part_has_flag(&part.part, "BATTERY"))
                .fold(0u32, |sum, part| sum.saturating_add(part.charges))
        }
        Source::Fixture => world
            .instances()
            .filter(|it| it.position.is_none())
            .filter_map(|it| world.battery(it.id).map(|b| b.charges))
            .fold(0u32, u32::saturating_add),
    }
}

fn drain_power(world: &mut World<'_>, pos: Point, source: Source, mut amount: u32) {
    if source == Source::Fixture && world.wash_network(pos).is_some() {
        // `wash_start` has checked the energy.
        let _ = world.draw_wash_grid(pos, amount);
        return;
    }
    match source {
        Source::Vehicle => {
            let Some(vehicle_id) = world.vehicle_at(pos).map(|v| v.id) else {
                return;
            };
            let indices: Vec<usize> = world
                .vehicle_at(pos)
                .into_iter()
                .flat_map(|v| v.parts.iter().enumerate())
                .filter_map(|(i, part)| {
                    (part.hp > 0
                        && part.charges > 0
                        && world.vehicle_part_has_flag(&part.part, "BATTERY"))
                    .then_some(i)
                })
                .collect();
            let vehicle = world.vehicle_mut(vehicle_id);
            for i in indices {
                if amount == 0 {
                    break;
                }
                let take = amount.min(vehicle.parts[i].charges);
                vehicle.parts[i].charges -= take;
                amount -= take;
            }
        }
        Source::Fixture => {
            let cells: Vec<(u64, u32)> = world
                .instances()
                .filter(|it| it.position.is_none())
                .filter_map(|it| {
                    let level = world.battery(it.id)?.charges;
                    (level > 0).then_some((it.id, level))
                })
                .collect();
            for (cell, level) in cells {
                if amount == 0 {
                    break;
                }
                let take = amount.min(level);
                world.drain(cell, take);
                amount -= take;
            }
        }
    }
}

fn find_cleanser(world: &World<'_>, pos: Point) -> Option<u64> {
    world.items_in_reach(pos).find(|&id| {
        world
            .instance(id)
            .and_then(|it| world.item_definition(it.kind))
            .is_some_and(|def| def.flags.contains("BODY_CLEANSER"))
    })
}

fn consume_cleanser(world: &mut World<'_>, id: u64) {
    if world.tool_charges(id).is_some_and(|n| n > 0) {
        world.spend_tool_charges(id, 1);
    } else {
        world.dismiss_item(id);
    }
}

/// Dry the survivor with a towel in reach. `None` if there is no dry one.
fn wet_towel(world: &mut World<'_>, pos: Point) -> Option<()> {
    let towel = world.items_in_reach(pos).find(|&id| {
        world
            .instance(id)
            .is_some_and(|it| world.item_id(it.kind) == "towel")
    })?;
    let wet = world.map().catalog().item_kind("towel_wet")?;
    let position = world.instance(towel)?.position;
    let inserted = world
        .insert_items(wet, 1, position)
        .or_else(|_| world.insert_items(wet, 1, Some(pos)));
    if inserted.is_ok() {
        world.dismiss_item(towel);
    }
    Some(())
}

impl World<'_> {
    fn items_in_reach(&self, center: Point) -> impl Iterator<Item = u64> + '_ {
        self.instances()
            .filter(move |it| match it.position {
                None => true,
                Some(p) => p.x.abs_diff(center.x) <= 1 && p.y.abs_diff(center.y) <= 1,
            })
            .map(|it| it.id)
    }
}

pub(in crate::world) const WASH: Job = Job {
    id: "wash_self",
    wave: gates::SM_HYGIENE,
    name: ("씻기", "Wash"),
    choices: wash_choices,
    plan: wash_plan,
    start: wash_start,
    ready: wash_ready,
    pace: |world, work| world.activity_pace("ACT_WASH_SELF", work.order.worker),
    finish: wash_finish,
    check: wash_check,
    ..Job::PLAIN
};

fn wash_choices(world: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    if worker != Worker::Survivor || !matches!(target, Target::Here) {
        return Vec::new();
    }
    if fixture_at(world, world.player).is_none() {
        return Vec::new();
    }
    let mut choices = vec![
        Choice {
            pick: "cold".to_owned(),
            label: Some(Words::new("찬물/일반", "Cold/regular")),
            ..Choice::default()
        },
        Choice {
            pick: "cold_cleanse".to_owned(),
            label: Some(Words::new("찬물/일반 + 세정제", "Cold/regular + cleanser")),
            ..Choice::default()
        },
    ];
    if is_cold_weather(world) {
        choices.push(Choice {
            pick: "warm".to_owned(),
            label: Some(Words::new("온수", "Warm")),
            ..Choice::default()
        });
        choices.push(Choice {
            pick: "warm_cleanse".to_owned(),
            label: Some(Words::new("온수 + 세정제", "Warm + cleanser")),
            ..Choice::default()
        });
    }
    choices
}

fn wash_plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    if !world.in_wave(gates::SM_HYGIENE) {
        return Err(Words::new(
            "씻기 규칙이 꺼져 있습니다.",
            "Washing requires a newer rule wave.",
        ));
    }
    if !matches!(order.target, Target::Here) {
        return Err(Words::new(
            "샤워 부스나 욕조 위에서 씻어야 합니다.",
            "Stand on a shower or bathtub.",
        ));
    }
    let Some((mode, source)) = fixture_at(world, world.player) else {
        return Err(Words::new(
            "샤워 부스나 욕조가 없습니다.",
            "No shower or bathtub here.",
        ));
    };
    let Some((warm, cleanse)) = parse_pick(&order.pick) else {
        return Err(Words::new(
            "잘못된 씻기 선택입니다.",
            "Invalid wash option.",
        ));
    };
    if warm && !is_cold_weather(world) {
        return Err(Words::new(
            "날씨가 따뜻해 온수가 필요 없습니다.",
            "Warm water is only needed in cold weather.",
        ));
    }
    let bloody = bloody_squares(world, world.player).len();
    if bloody > 0 && world.in_wave(gates::SM_HYGIENE_BLOOD) {
        let [_, (ko, en)] = mode.labels();
        return Err(Words::new(
            format!("{ko}이(가) 너무 피투성이라 이대로는 쓸 수 없습니다. 피가 {bloody} 타일에 덮여있으니 먼저 닦으세요."),
            format!("This {en} is too bloody to use.  Blood covers {bloody} tile(s).  Clean it first."),
        ));
    }
    if choose_water(world, world.player, source, mode.water_charges()).is_none() {
        return Err(water_shortage(world, mode, source));
    }
    if warm && available_power(world, world.player, source) < mode.power_cost() {
        return Err(power_shortage(world, mode, source));
    }
    if cleanse && find_cleanser(world, world.player).is_none() {
        return Err(Words::new(
            "인근에 있거나 소지 중인 바디워시 1개가 있어야 깨끗하게 씻을 수 있습니다.",
            "Need 1 body cleanser nearby or in inventory to cleanse yourself.",
        ));
    }
    Ok(Plan {
        moves: mode.duration_moves(),
        ..Plan::default()
    })
}

/// BN `build_water_failure_message`. A charge is a quarter litre.
fn water_shortage(world: &World<'_>, mode: WashMode, source: Source) -> Words {
    let pos = world.player;
    let (clean, regular) = world
        .wash_network(pos)
        .filter(|_| source == Source::Fixture)
        .map_or_else(
            || {
                let at = |liquid| available_liquid(world, pos, source, liquid);
                (at("water_clean"), at("water"))
            },
            |omt| world.network_water(omt),
        );
    let [need, clean, regular] = [mode.water_charges(), clean, regular].map(|n| f64::from(n) / 4.0);
    let [(_, en), _] = mode.labels();
    Words::new(
        format!(
            "{need:.1} L의 물이 있어야 {} 시도할 수 있습니다. 잔량: 깨끗한 물 {clean:.1} L / 일반 물 {regular:.1} L.",
            mode.washed()
        ),
        format!("Need {need:.1} L of water for a {en}, currently: {clean:.1} L clean / {regular:.1} L regular."),
    )
}

/// The refusals of BN for a warm wash.
fn power_shortage(world: &World<'_>, mode: WashMode, source: Source) -> Words {
    let pos = world.player;
    let need = mode.power_cost();
    let have = available_power(world, pos, source);
    let [(ko, en), _] = mode.labels();
    let grid = source == Source::Fixture && world.wash_network(pos).is_some();
    if grid && world.grid_at(pos).is_none() {
        return Words::new(
            format!("전력 {need}이(가) 충전된 전력망이 있어야 {ko} 물을 데울 수 있습니다. 현재 전력망이 없습니다."),
            format!("Need an electric grid with {need} power for a warm {en}, currently: no grid."),
        );
    }
    Words::new(
        format!("전력 {need}이(가) 있어야 {ko} 물을 데울 수 있습니다. 현재 전력은 {have}입니다."),
        format!("Need {need} power for a warm {en}, currently: {have}."),
    )
}

fn wash_start(world: &mut World<'_>, work: &mut Work) -> Result<()> {
    let pos = world.player;
    let Some((mode, source)) = fixture_at(world, pos) else {
        bail!("no shower or bathtub here");
    };
    let (warm, cleanse) =
        parse_pick(&work.order.pick).ok_or_else(|| anyhow::anyhow!("invalid wash option"))?;
    let water = choose_water(world, pos, source, mode.water_charges())
        .ok_or_else(|| anyhow::anyhow!("not enough water"))?;
    let clean_water = water == "water_clean";
    let cold_wash = is_cold_weather(world) && !warm;
    if warm {
        ensure!(
            available_power(world, pos, source) >= mode.power_cost(),
            "not enough power for warm water"
        );
        drain_power(world, pos, source, mode.power_cost());
    }
    let mut soap = None;
    if cleanse {
        let cleanser =
            find_cleanser(world, pos).ok_or_else(|| anyhow::anyhow!("missing body cleanser"))?;
        soap = world
            .instance(cleanser)
            .map(|it| world.item_id(it.kind).to_owned());
        consume_cleanser(world, cleanser);
    }
    drain_liquid(world, pos, source, water, mode.water_charges());
    work.notes = json!({
        "mode": mode.id(),
        "warm": warm,
        "cold_wash": cold_wash,
        "clean_water": clean_water,
        "cleansed": cleanse,
    });
    if let Some(soap) = soap {
        work.notes["soap"] = soap.into();
    }
    Ok(())
}

fn wash_ready(world: &World<'_>, _work: &Work) -> Result<(), Words> {
    if !world.in_wave(gates::SM_HYGIENE) {
        return Err(Words::new(
            "씻기 규칙이 꺼져 있습니다.",
            "Washing requires a newer rule wave.",
        ));
    }
    Ok(())
}

fn wash_finish(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let mode = work
        .notes
        .get("mode")
        .and_then(Value::as_str)
        .and_then(WashMode::from_id)
        .unwrap_or(WashMode::Shower);
    let cleansed = work.notes.get("cleansed").and_then(Value::as_bool) == Some(true);
    let bonus = mode.morale_bonus();
    let lasts = mode.morale_duration_s();
    let fades = mode.morale_decay_s();
    let _ = world.add_morale(&MoraleGain {
        kind: mode.morale_kind(),
        subject: MoraleSubject::None,
        bonus,
        max: bonus,
        lasts,
        fades,
        capped: false,
    });
    if cleansed {
        let hygiene_bonus = mode.hygiene_bonus();
        let _ = world.add_morale(&MoraleGain {
            kind: "morale_cleansed_self",
            subject: MoraleSubject::None,
            bonus: hygiene_bonus,
            max: hygiene_bonus,
            lasts,
            fades,
            capped: false,
        });
    }
    if world.in_wave(gates::W_WASH_HEAT) {
        let noted = |key: &str| work.notes.get(key).and_then(Value::as_bool) == Some(true);
        if noted("warm") || noted("cold_wash") {
            world.wash_temperature(noted("warm"));
        }
    }
    let dried = wet_towel(world, world.player).is_some();
    if !dried && world.in_wave(gates::SM_HYGIENE_BLOOD) {
        world.drench();
    }
    let soap = work.notes.get("soap").and_then(Value::as_str);
    let soap = soap
        .and_then(|id| world.map().catalog().item_definition(id))
        .map(|def| def.name.as_str());
    Ok(Finish {
        said: vec![refreshed(mode, &work.notes, cleansed, soap, dried)],
        ..Finish::default()
    })
}

/// What BN says at the end. Work of an older save does not know its soap.
fn refreshed(
    mode: WashMode,
    notes: &Value,
    cleansed: bool,
    soap: Option<&str>,
    dried: bool,
) -> Words {
    let set = |key: &str| notes.get(key).and_then(Value::as_bool) == Some(true);
    let (warm_ko, warm_en) = match (set("warm"), set("cold_wash")) {
        (true, _) => ("따뜻한 ", "warm "),
        (_, true) => ("차가운 ", "cold "),
        _ => ("", ""),
    };
    let [(ko, en), _] = mode.labels();
    let mut words = (
        format!("{warm_ko}{ko}을(를) 마치자 몸에 활기가 돌아옵니다."),
        format!("You finish your {warm_en}{en} feeling refreshed."),
    );
    if cleansed {
        words.0 += &soap.map_or_else(
            || " 바디워시를 이용해 몸을 깨끗하게 씻었습니다.".to_owned(),
            |soap| format!(" {soap}(을)를 이용해 몸을 깨끗하게 씻었습니다."),
        );
        words.1 += &soap.map_or_else(
            || "  You cleansed yourself.".to_owned(),
            |soap| format!("  You cleansed yourself with {soap}."),
        );
    }
    let (ko, en) = if dried {
        (" 수건으로 몸을 닦았습니다.", "  You dry off with towel.")
    } else {
        (
            " 마른 수건이 없어 몸이 축축하게 젖은 상태입니다.",
            "  Without a dry towel, you are soaked.",
        )
    };
    words.0 += ko;
    words.1 += en;
    Words::new(words.0, words.1)
}

fn wash_check(world: &World<'_>, work: &Work) -> Result<()> {
    let Some(obj) = work.notes.as_object() else {
        bail!("wash_self notes must be an object");
    };
    let soap = obj.get("soap");
    ensure!(
        obj.len() == 5 + usize::from(soap.is_some()),
        "unexpected wash_self notes"
    );
    ensure!(
        soap.map_or(true, |id| {
            obj.get("cleansed").and_then(Value::as_bool) == Some(true)
                && id
                    .as_str()
                    .is_some_and(|id| world.map().catalog().item_definition(id).is_some())
        }),
        "invalid soap"
    );
    let mode = obj.get("mode").and_then(Value::as_str);
    ensure!(
        mode.and_then(WashMode::from_id).is_some(),
        "invalid wash mode"
    );
    for key in ["warm", "cold_wash", "clean_water", "cleansed"] {
        ensure!(
            obj.get(key).is_some_and(Value::is_boolean),
            "invalid wash note {key}"
        );
    }
    let warm = obj["warm"].as_bool().unwrap_or(false);
    let cold_wash = obj["cold_wash"].as_bool().unwrap_or(false);
    ensure!(!(warm && cold_wash), "wash cannot be both warm and cold");
    Ok(())
}

fn item_has_action(world: &World<'_>, id: u64, action: &str) -> bool {
    world
        .instance(id)
        .filter(|it| it.position.is_none())
        .and_then(|it| world.item_definition(it.kind))
        .is_some_and(|def| def.uses.values().any(|u| u.action == action))
}

fn kit_charges(world: &World<'_>, id: u64) -> u32 {
    world
        .instance(id)
        .and_then(|it| world.item_definition(it.kind))
        .map_or(0, |def| def.charges_per_use)
}

fn kit_plan(
    world: &World<'_>,
    order: &Order,
    action: &str,
    duration_moves: u32,
) -> Result<Plan, Words> {
    if !world.in_wave(gates::SM_HYGIENE) {
        return Err(Words::new(
            "정비 규칙이 꺼져 있습니다.",
            "Grooming requires a newer rule wave.",
        ));
    }
    if world.ridden_animal().is_some() {
        return Err(Words::new(
            "탑승 중에는 할 수 없습니다.",
            "You cannot do that while mounted.",
        ));
    }
    let Target::Item(id) = order.target else {
        return Err(Words::new("도구가 필요합니다.", "Need a grooming kit."));
    };
    if !item_has_action(world, id, action) {
        return Err(Words::new("맞지 않는 도구입니다.", "Wrong grooming kit."));
    }
    let cost = kit_charges(world, id);
    if cost > 0 && world.power(id).map_or(0, |(_, level)| level) < cost {
        return Err(Words::new(
            "충전량이나 비누가 부족합니다.",
            "Not enough charges to use this kit.",
        ));
    }
    Ok(Plan {
        moves: duration_moves,
        ..Plan::default()
    })
}

fn kit_start(world: &mut World<'_>, work: &mut Work, action: &str) -> Result<()> {
    let Target::Item(id) = work.order.target else {
        bail!("expected grooming kit item");
    };
    ensure!(item_has_action(world, id, action), "wrong grooming kit");
    let cost = kit_charges(world, id);
    if cost > 0 {
        let Some((holder, level)) = world.power(id) else {
            bail!("not enough charges");
        };
        ensure!(level >= cost, "not enough charges");
        ensure!(world.drain(holder, cost), "failed to spend charges");
    }
    Ok(())
}

pub(in crate::world) const SHAVE: Job = Job {
    id: "shave",
    wave: gates::SM_HYGIENE,
    name: ("면도", "Shave"),
    choices: |world, worker, target| {
        if worker != Worker::Survivor {
            return Vec::new();
        }
        let Target::Item(id) = *target else {
            return Vec::new();
        };
        if item_has_action(world, id, "SHAVEKIT") {
            vec![Choice::default()]
        } else {
            Vec::new()
        }
    },
    plan: |world, order| kit_plan(world, order, "SHAVEKIT", 5 * MINUTE_MOVES),
    start: |world, work| kit_start(world, work, "SHAVEKIT"),
    finish: |world, _work| {
        let _ = world.add_morale(&MoraleGain {
            kind: "morale_shave",
            subject: MoraleSubject::None,
            bonus: 8,
            max: 8,
            lasts: 240 * 60,
            fades: 3 * 60,
            capped: false,
        });
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

pub(in crate::world) const HAIRCUT: Job = Job {
    id: "haircut",
    wave: gates::SM_HYGIENE,
    name: ("이발", "Haircut"),
    choices: |world, worker, target| {
        if worker != Worker::Survivor {
            return Vec::new();
        }
        let Target::Item(id) = *target else {
            return Vec::new();
        };
        if item_has_action(world, id, "HAIRKIT") {
            vec![Choice::default()]
        } else {
            Vec::new()
        }
    },
    plan: |world, order| kit_plan(world, order, "HAIRKIT", 30 * MINUTE_MOVES),
    start: |world, work| kit_start(world, work, "HAIRKIT"),
    finish: |world, _work| {
        let _ = world.add_morale(&MoraleGain {
            kind: "morale_haircut",
            subject: MoraleSubject::None,
            bonus: 3,
            max: 3,
            lasts: 480 * 60,
            fades: 3 * 60,
            capped: false,
        });
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Draining a vehicle water tank to zero clears both `part.fuel` and
    /// `part.liquid` (matching `vehicles/place/condition.rs`).
    #[test]
    fn drain_vehicle_water_clears_fuel_and_liquid() {
        let mut tank = crate::world::vehicles::VehiclePart {
            part: "tank_medium".to_owned(),
            part_id: Default::default(),
            offset: [0, 0],
            hp: 100,
            fuel: Some("water_clean".to_owned()),
            charges: 24,
            liquid: Some(crate::world::vehicles::TankLiquid {
                rot_seconds: 12,
                last_rot_check: 0,
                poison: 0,
                marks: Default::default(),
            }),
            systems: Default::default(),
            contents: Vec::new(),
        };
        assert_eq!(drain_tank_part(&mut tank, 24), 24);
        assert_eq!(tank.charges, 0);
        assert!(tank.fuel.is_none());
        assert!(tank.liquid.is_none());
    }
}
