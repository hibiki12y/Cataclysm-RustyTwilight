//! Earth work, BN `iuse::dig`, `dig_channel`, `fill_pit`, `clear_rubble`,
//! `pickaxe`, `jackhammer` and `iexamine::pit`, `pit_covered`: dig a pit or a
//! channel, fill or cover it, clear rubble and break down what can be mined.
//!
//! The tile under the survivor is dug, and as in BN the player says where the
//! spoil goes. Changed terrain is in the site changes, and a job in progress
//! is the work record, so there is no state of its own.

#[cfg(test)]
mod tests;

use anyhow::{ensure, Context, Result};

use crate::{
    character::{MoraleGain, MoraleSubject, StartingItem},
    crafting::{Component, Requirements},
    gates,
    mapgen::ItemSource,
    random::Random,
    world::{
        items::has_flag,
        lifecycle::{BirthCause, Side},
        settlement::smash::Layer,
        statistics::Happening,
        work::{
            Activity, Answer, Ask, Choice, Finish, Flow, Job, Order, Pace, Plan, Resumed,
            SavedActivity, Target, Tool, Words, Work, Worker,
        },
        World,
    },
    Point,
};

const DIG_VOLUME: u8 = 60;
const CHANNEL_VOLUME: u8 = 70;
const FILL_VOLUME: u8 = 60;
const PICK_VOLUME: u8 = 90;
const HAMMER_VOLUME: u8 = 130;
/// BN moves of one minute and of one second.
const MINUTE: u32 = 6_000;
const SECOND: u32 = 100;
/// The blows of BN `map::destroy`.
const BLOWS: u8 = 26;
const PLANK: &str = "2x4";

const UNDEAD: [&str; 5] = [
    "mon_zombie",
    "mon_zombie_fat",
    "mon_zombie_rot",
    "mon_skeleton",
    "mon_zombie_crawler",
];

/// A creature that crawls out of an opened coffin.
pub(in crate::world) static EXHUMED: BirthCause = BirthCause {
    name: "exhumed",
    wave: gates::W_DIG,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none() && birth.side == Side::Wild && UNDEAD.contains(&birth.kind.as_str())
    },
    shape: |_, _| {},
};

/// The places for the spoil, answered as 1 to 8 clockwise from north. The
/// ninth is the pit itself, which BN also allows.
const SPOTS: [[i32; 2]; 9] = [
    [0, -1],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, 1],
    [-1, 1],
    [-1, 0],
    [-1, -1],
    [0, 0],
];

/// The moves of work that cost one kilocalorie, thirst, fatigue and stamina.
const SPADE: [u32; 4] = [8_000, 72_000, 36_000, 1_000];
const FILLING: [u32; 4] = [2_000, 18_000, 9_000, 1_500];
const MINING: [u32; 4] = [4_500, 36_000, 18_000, 500];

fn square(target: &Target) -> Option<Point> {
    match *target {
        Target::Square(p) => Some(p),
        _ => None,
    }
}

fn spot(world: &World<'_>, from: Point, way: [i32; 2]) -> Option<Point> {
    let p = Point {
        x: u16::try_from(i32::from(from.x) + way[0]).ok()?,
        y: u16::try_from(i32::from(from.y) + way[1]).ok()?,
    };
    world.map.at(p).map(|_| p)
}

/// One line for a square that `shown` accepts.
fn offered(
    world: &World<'_>,
    worker: Worker,
    target: &Target,
    ask: Ask,
    shown: impl FnOnce(&World<'_>, Point) -> bool,
) -> Vec<Choice> {
    let here = worker == Worker::Survivor
        && world.settlement_enabled()
        && square(target).is_some_and(|p| shown(world, p));
    here.then(|| Choice {
        ask,
        ..Choice::default()
    })
    .into_iter()
    .collect()
}

fn under_feet(world: &World<'_>, p: Point) -> bool {
    p == world.player && world.map.at(p).is_some_and(|c| c.terrain.diggable)
}

fn beside(world: &World<'_>, p: Point) -> bool {
    p != world.player
}

/// What every job of this file refuses.
fn fit(world: &World<'_>) -> Result<(), Words> {
    if world.is_riding() {
        return Err(Words::new(
            "탑승 중에는 할 수 없습니다.",
            "You cannot do that while mounted.",
        ));
    }
    Ok(())
}

fn dry(world: &World<'_>) -> Result<(), Words> {
    fit(world)?;
    if world.oxygen().is_some() {
        return Err(Words::new(
            "수중에서는 할 수 없습니다.",
            "You can't do that while underwater.",
        ));
    }
    Ok(())
}

/// The DIG level of the tool of the order, or the best reachable tool when
/// an imported BN activity or `BURROW` rubble clear did not record a tool id.
fn dig_level(world: &World<'_>, order: &Order) -> Option<i16> {
    let recipes = world.map.catalog().recipe_catalog().ok()?;
    if let Some(id) = order.tool {
        let item = world.instance(id).or_else(|| world.cargo_item(id))?;
        return recipes.quality(world.item_id(item.kind), "DIG");
    }
    world
        .instances()
        .filter(|it| it.position.map_or(true, |p| world.can_access_items(p)))
        .map(|it| world.item_id(it.kind))
        .chain(world.mutation_fake_items())
        .filter_map(|id| recipes.quality(id, "DIG"))
        .max()
}

fn strength(world: &World<'_>) -> u32 {
    world.spell_survivor().map_or(8, |s| u32::from(s.strength))
}

/// BN takes a tenth off for each of at most three helpers.
fn helped(world: &World<'_>, moves: u32) -> u32 {
    let helpers = u64::try_from(world.work_helpers(3).len()).unwrap_or(0);
    (u64::from(moves) * (10 - helpers.min(3)) / 10) as u32
}

/// BN `dig_pit_moves_and_byproducts`: the minutes of the tile, divided by
/// strength over ten and by the tool, at least ten minutes, in whole seconds.
fn dig_moves(minutes: u32, strength: u32, quality: i16) -> u32 {
    let seconds = (f64::from(minutes) * (10.0 / f64::from(strength.max(1))) * 60.0) as u32;
    let seconds = seconds / u32::from(quality.max(1).unsigned_abs());
    seconds.max(600).saturating_mul(SECOND)
}

fn needs_way() -> Words {
    Words::new(
        "흙을 둘 곳: 1북 2북동 3동 4남동 5남 6남서 7서 8북서 9제자리",
        "Spoil: 1 N 2 NE 3 E 4 SE 5 S 6 SW 7 W 8 NW 9 here",
    )
}

/// The square that the answer names, which must be passable.
fn deposit(world: &World<'_>, from: Point, answer: &Answer) -> Result<Option<Point>, Words> {
    let Answer::Amount(n) = *answer else {
        return Ok(None);
    };
    usize::try_from(n)
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| SPOTS.get(i))
        .and_then(|&way| spot(world, from, way))
        .filter(|&p| world.map.at(p).is_some_and(|c| c.move_cost().is_some()))
        .map(Some)
        .ok_or_else(|| {
            Words::new(
                "통과할 수 없는 지점에 파낸 것들을 놓을 수 없습니다.",
                "You can't deposit the excavated materials onto an impassable location.",
            )
        })
}

/// Clear diggable ground, BN `can_dig_here`.
fn clear_ground(world: &World<'_>, at: Point) -> bool {
    world.map.at(at).is_some_and(|c| {
        c.terrain.diggable
            && c.furniture.is_none()
            && (c.terrain.id == "t_grave_new"
                || !world
                    .instances()
                    .any(|i| i.position == Some(at) && !i.equipped))
    }) && world.traps_on(at).next().is_none()
        && world.vehicle_at(at).is_none()
}

fn flowing_beside(world: &World<'_>, at: Point) -> bool {
    [[0, -1], [0, 1], [-1, 0], [1, 0]].into_iter().any(|way| {
        spot(world, at, way)
            .and_then(|p| world.map.at(p))
            .is_some_and(|c| has_flag(c, "CURRENT"))
    })
}

/// The time of a pit or a channel, or why it cannot be dug.
fn plan_dig(world: &World<'_>, order: &Order, channel: bool) -> Result<Plan, Words> {
    fit(world)?;
    let at = square(&order.target)
        .filter(|&p| p == world.player)
        .ok_or_else(|| {
            Words::new(
                "팔 자리에 서 있어야 합니다.",
                "Stand where you want to dig.",
            )
        })?;
    if !clear_ground(world, at) || (channel && !flowing_beside(world, at)) {
        return Err(if channel {
            Words::new(
                "수로를 팔 수 없습니다. 흐르는 물 옆의 비어 있는 파낼 수 있는 땅이어야 합니다.",
                "You can't dig a channel here. It must be clear diggable ground next to flowing water.",
            )
        } else {
            Words::new(
                "구덩이를 팔 수 없습니다. 비어 있는 파낼 수 있는 땅이어야 합니다.",
                "You can't dig a pit here. It must be clear diggable ground.",
            )
        });
    }
    let terrain = world.map.at(at).map(|c| c.terrain);
    let Some(terrain) = terrain else {
        bail_words()?
    };
    let Some(dig) = terrain.site.earth.dig.as_ref() else {
        bail_words()?
    };
    let quality = dig_level(world, order).unwrap_or(0);
    let grave = !channel && terrain.id == "t_grave";
    if quality < if channel { 1 } else { dig.min.max(1) } {
        return Err(if grave {
            Words::new(
                "이 무덤을 파헤치려면 더 나은 땅파기 도구가 필요합니다.",
                "You can't exhume a grave without a better digging tool.",
            )
        } else {
            Words::new(
                "이곳을 파헤칠만한 성능의 땅파기 도구가 없습니다!",
                "You don't have a good enough digging tool to dig there!",
            )
        });
    }
    deposit(world, at, &order.answer)?;
    let minutes = if channel { 60 } else { dig.minutes };
    let note = if grave && world.has_mutation("SPIRITUAL") && !world.has_mutation("PSYCHOPATH") {
        Words::new(
            "정말로 죽은 자의 신성한 안식처에 손을 대시겠습니까? 흙을 둘 곳: 1북 2북동 3동 4남동 5남 6남서 7서 8북서",
            "Would you really touch the sacred resting place of the dead? Spoil: 1 N 2 NE 3 E 4 SE 5 S 6 SW 7 W 8 NW",
        )
    } else {
        needs_way()
    };
    Ok(Plan {
        moves: helped(world, dig_moves(minutes, strength(world), quality)),
        note: Some(note),
    })
}

fn bail_words<T>() -> Result<T, Words> {
    Err(Words::new("여기는 팔 수 없습니다.", "You can't dig here."))
}

/// BN `sounds::sound` once in each minute of the calendar while the work goes
/// on.
fn sound(world: &mut World<'_>, work: &mut Work, activity: &str, volume: u8) -> Result<Flow> {
    let now = world.taste_minutes(world.elapsed_moves);
    let last = work
        .notes
        .as_u64()
        .unwrap_or_else(|| world.taste_minutes(work.started));
    let (Pace::Fixed(rate) | Pace::Worker(rate)) = world.activity_pace(activity, work.order.worker);
    let span = 10_000_u32.div_ceil(rate.max(1));
    let before = world.elapsed_moves.saturating_sub(span.into());
    if now > world.taste_minutes(before) && now > last {
        let at = square(&work.order.target).unwrap_or(world.player);
        world.noise(at, volume, world.elapsed_moves);
        work.notes = now.into();
    }
    Ok(Flow::Go)
}

/// What the work takes out of the body, BN's integer divisions.
fn exert(world: &mut World<'_>, rolls: &mut Random, moves: u32, per: [u32; 4]) {
    if world.hp == 0 {
        return;
    }
    let [kcal, thirst, fatigue, stamina] = per.map(|one| (moves / one).max(1));
    let signed = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    if let Some(needs) = &mut world.needs {
        needs.charge_needs(signed(kcal), signed(thirst), signed(fatigue));
        if needs.death.is_some() {
            world.die_from_needs();
            return;
        }
    }
    let Some(left) = world.survivor.map(|s| s.stamina).filter(|&s| s > 0) else {
        return;
    };
    let lost = stamina.min(left);
    let extra = rolls.uniform() < f64::from(lost % 500) / 500.;
    world.practice("swimming", lost / 500 + u32::from(extra), 10);
    let eased = ((30.0_f32 - f32::from(world.skill("swimming"))) / 30.0).max(0.667);
    if let Some(survivor) = &mut world.survivor {
        survivor.stamina = survivor
            .stamina
            .saturating_sub((stamina as f32 * eased) as u32);
    }
}

/// The items of one draw of a group, as BN `item_group::items_from`.
fn drawn(
    world: &World<'_>,
    group: &serde_json::Value,
    rolls: &mut Random,
) -> Result<Vec<StartingItem>> {
    let catalog = world.map.catalog();
    Ok(ItemSource::try_from(group.clone())?
        .pieces(catalog, rolls, usize::MAX)?
        .into_iter()
        .map(|piece| {
            // Only a stack takes the charges. Without any it is full.
            let stack = catalog
                .item_definition(&piece.id)
                .is_some_and(|d| d.count_by_charges);
            StartingItem {
                charges: piece.charges.filter(|_| stack).map(|n| n.max(1)),
                count: 1,
                id: piece.id,
                ..Default::default()
            }
        })
        .collect())
}

/// Roll BN's wear even for clothing whose damage this world cannot store.
/// Skipping that draw would change the next grave goods and the effort roll.
fn grave_wear(world: &World<'_>, id: &str, rolls: &mut Random) -> Option<u32> {
    let data = world.map.catalog();
    let def = data.item_definition(id)?;
    if !matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR") || def.max_damage <= 1 {
        return None;
    }
    let damage = 1 + rolls.below(u64::from(def.max_damage - 1)) as u32;
    let stack = def.stackable && world.in_wave(gates::ITEMS_GUN_UPKEEP_WEAPONS);
    let limit = world.damage_limit(data.item_kind(id)?);
    (limit > 0 && (!def.count_by_charges || stack)).then_some(damage.min(limit))
}

/// The morale and stomach shock of exhuming a grave (BN `iuse::dig`).
fn exhume_reaction(world: &mut World<'_>, rolls: &mut Random, said: &mut Vec<Words>) {
    let morale = |w: &mut World<'_>, bonus, max, lasts, fades| {
        if w.elapsed_moves > 0 {
            let _ = w.add_morale(&MoraleGain {
                kind: "morale_gravedigger",
                subject: MoraleSubject::None,
                bonus,
                max,
                lasts,
                fades,
                capped: false,
            });
        }
    };
    if world.has_mutation("SPIRITUAL") && !world.has_mutation("PSYCHOPATH") {
        said.push(Words::new(
            "묘지를 도굴하는건 정말로 당신의 신앙에 어긋나는 짓입니다.",
            "Exhuming a grave is really against your beliefs.",
        ));
        morale(world, -50, -100, 48 * 3600, 12 * 3600);
        if rolls.below(3) == 0 {
            if let Some(needs) = world.needs.as_mut() {
                needs.vomit();
            }
        }
    } else if world.has_mutation("PSYCHOPATH") {
        said.push(Words::new(
            "묘지를 도굴하는건 재미있네요. 방해하는 사람이 없기도 하고요.",
            "Exhuming a grave is fun now, where there is no one to object.",
        ));
        morale(world, 25, 50, 2 * 3600, 3600);
    } else if !world.has_mutation("EATDEAD") && !world.has_mutation("SAPROVORE") {
        said.push(Words::new(
            "묘지를 도굴하는건 진짜로 구역질나는 짓입니다!",
            "Exhuming this grave is utterly disgusting!",
        ));
        morale(world, -25, -50, 2 * 3600, 3600);
        if rolls.below(5) == 0 {
            if let Some(needs) = world.needs.as_mut() {
                needs.vomit();
            }
        }
    }
}

/// BN `dig_activity_actor::finish` and the channel's: new terrain, the spoil
/// and the effort.
fn dug(world: &mut World<'_>, work: &mut Work, channel: bool) -> Result<Finish> {
    let at = square(&work.order.target).context("a pit is on a square")?;
    let terrain = world.map.at(at).context("outside the map")?.terrain;
    let grave = !channel && terrain.id == "t_grave";
    let dig = terrain.site.earth.dig.clone().context("not diggable")?;
    let spoil = deposit(world, at, &work.order.answer)?.context("no place for the spoil")?;
    let mut rolls = work.rolls;
    let mut said = Vec::new();
    let items = drawn(world, &dig.items, &mut rolls)?;
    if grave {
        exhume_reaction(world, &mut rolls, &mut said);
        let coffin = if rolls.below(10) == 0 {
            let kind = UNDEAD[rolls.below(UNDEAD.len() as u64) as usize];
            let _ = world.release_wild(&EXHUMED, spoil, kind);
            said.push(Words::new(
                "관에서 무언가가 기어나옵니다!",
                "Something crawls out of the coffin!",
            ));
            "f_coffin_o"
        } else {
            let bones = 5 + rolls.below(11);
            world.place_overflowing(
                at,
                &[StartingItem {
                    id: "bone_human".into(),
                    count: bones as u32,
                    ..Default::default()
                }],
                true,
            )?;
            "f_coffin_c"
        };
        let mut cell = world.map.at(at).context("outside the map")?;
        cell.furniture = world.map.catalog().furniture(coffin);
        world.edit_site(at, cell);
        let mut grave_loot = Vec::new();
        for (group, chance, damage_armor) in [
            ("allclothes", 50_u64, true),
            ("grave", 25_u64, false),
            ("jewelry_front", 20_u64, false),
        ] {
            if rolls.below(100) < chance {
                let mut batch = drawn(world, &serde_json::json!(group), &mut rolls)?;
                if damage_armor {
                    for item in &mut batch {
                        item.damage = grave_wear(world, &item.id, &mut rolls);
                    }
                }
                grave_loot.extend(batch);
            }
        }
        if !grave_loot.is_empty() {
            world.place_overflowing(at, &grave_loot, true)?;
        }
        world.happened(Happening::ExhumesGrave);
    }
    let result = if channel {
        "t_water_moving_sh"
    } else {
        dig.result.as_str()
    };
    world.lay_terrain(at, result)?;
    world.refresh_senses();
    world.place_overflowing(spoil, &items, true)?;
    exert(world, &mut rolls, work.total, SPADE);
    work.rolls = rolls;
    said.push(if channel {
        Words::new("수로를 다 팠습니다.", "You finish digging the channel.")
    } else if grave {
        Words::new("무덤 도굴을 마쳤습니다.", "You finish exhuming a grave.")
    } else {
        Words::new("구덩이를 다 팠습니다.", "You finish digging the pit.")
    });
    Ok(Finish { said, next: None })
}

/// Read an in-progress BN `ACT_DIG` or `ACT_DIG_CHANNEL` activity.
fn read_dig(world: &World<'_>, worker: Worker, saved: &SavedActivity<'_>) -> Result<Resumed> {
    let data = &saved.row["actor"]["actor_data"];
    let at = (saved.bubble)(&data["location"]).context("missing dig location")?;
    let spoil =
        (saved.bubble)(&data["byproducts_location"]).context("missing dig spoil location")?;
    let way = SPOTS
        .iter()
        .position(|&step| spot(world, at, step) == Some(spoil))
        .context("invalid dig spoil direction")? as u64
        + 1;
    Ok(Resumed {
        order: Order {
            worker,
            target: Target::Square(at),
            pick: String::new(),
            tool: None,
            answer: Answer::Amount(way),
        },
        notes: serde_json::Value::Null,
    })
}

fn check(work: &Work, ways: bool) -> Result<()> {
    let order = &work.order;
    let answered = match order.answer {
        Answer::None => true,
        Answer::Amount(n) => ways && (1..=SPOTS.len() as u64).contains(&n),
        Answer::Text(_) => false,
    };
    ensure!(
        answered && order.pick.is_empty() && matches!(order.target, Target::Square(_)),
        "impossible order of {}",
        work.job
    );
    ensure!(
        work.notes.is_null() || work.notes.is_u64(),
        "impossible sound of {}",
        work.job
    );
    Ok(())
}

/// The plan again, before each stretch.
fn still(world: &World<'_>, work: &Work, job: &Job) -> Result<(), Words> {
    (job.plan)(world, &work.order).map(|_| ())
}

fn spade_start(world: &mut World<'_>, work: &mut Work) -> Result<()> {
    ensure!(matches!(work.order.answer, Answer::Amount(_)), needs_way());
    pay(world, &work.order)
}

fn per_use(world: &World<'_>, order: &Order) -> u32 {
    order
        .tool
        .and_then(|id| world.instance(id).or_else(|| world.cargo_item(id)))
        .and_then(|item| world.item_definition(item.kind))
        .map_or(0, |item| item.charges_per_use)
}

fn charged(world: &World<'_>, order: &Order) -> bool {
    let need = per_use(world, order);
    need == 0
        || order
            .tool
            .and_then(|id| world.power(id))
            .is_some_and(|(_, left)| left >= need)
}

fn no_charges() -> Words {
    Words::new(
        "도구의 충전량이 부족합니다.",
        "The tool does not have enough charges.",
    )
}

/// The charges of one use. BN's `consume_charges` takes what there is.
fn pay(world: &mut World<'_>, order: &Order) -> Result<()> {
    let need = per_use(world, order);
    if need == 0 {
        return Ok(());
    }
    if let Some((holder, left)) = order.tool.and_then(|id| world.power(id)) {
        ensure!(world.drain(holder, need.min(left)), no_charges());
    }
    Ok(())
}

pub(super) const DIG_PIT: Job = Job {
    id: "dig_pit",
    wave: gates::W_DIG,
    name: ("구덩이 파기", "Dig a pit"),
    activities: &[Activity {
        id: "ACT_DIG",
        read: read_dig,
    }],
    tools: &[Tool::Quality("DIG", 1)],
    choices: |world, worker, target| {
        offered(
            world,
            worker,
            target,
            Ask::Amount {
                most: SPOTS.len() as u64,
            },
            under_feet,
        )
    },
    plan: |world, order| plan_dig(world, order, false),
    start: spade_start,
    ready: |world, work| still(world, work, &DIG_PIT),
    pace: |world, work| world.activity_pace("ACT_DIG", work.order.worker),
    turn: |world, work| sound(world, work, "ACT_DIG", DIG_VOLUME),
    finish: |world, work| dug(world, work, false),
    check: |_, work| check(work, true),
    ..Job::PLAIN
};

pub(super) const DIG_CHANNEL: Job = Job {
    id: "dig_channel",
    wave: gates::W_DIG,
    name: ("수로 파기", "Dig a channel"),
    activities: &[Activity {
        id: "ACT_DIG_CHANNEL",
        read: read_dig,
    }],
    tools: &[Tool::Quality("DIG", 1)],
    choices: |world, worker, target| {
        offered(
            world,
            worker,
            target,
            Ask::Amount {
                most: SPOTS.len() as u64,
            },
            under_feet,
        )
    },
    plan: |world, order| plan_dig(world, order, true),
    start: spade_start,
    ready: |world, work| still(world, work, &DIG_CHANNEL),
    pace: |world, work| world.activity_pace("ACT_DIG_CHANNEL", work.order.worker),
    turn: |world, work| sound(world, work, "ACT_DIG_CHANNEL", CHANNEL_VOLUME),
    finish: |world, work| dug(world, work, true),
    check: |_, work| check(work, true),
    ..Job::PLAIN
};

/// The minutes that the tile takes to fill, if it can be filled.
fn filling(world: &World<'_>, at: Point) -> Option<u32> {
    let earth = &world.map.at(at)?.terrain.site.earth;
    earth.fill.as_ref().map(|_| earth.fill_minutes())
}

pub(super) const FILL_PIT: Job = Job {
    id: "fill_pit",
    wave: gates::W_DIG,
    name: ("구덩이 메우기", "Fill a pit or mound"),
    tools: &[Tool::Quality("DIG", 1)],
    choices: |world, worker, target| {
        offered(world, worker, target, Ask::Nothing, |world, p| {
            beside(world, p) && filling(world, p).is_some()
        })
    },
    plan: |world, order| {
        fit(world)?;
        let at = square(&order.target).filter(|&p| beside(world, p));
        let minutes = at
            .and_then(|p| filling(world, p))
            .ok_or_else(|| Words::new("채울 것이 없습니다.", "There is nothing to fill."))?;
        Ok(Plan {
            moves: helped(world, minutes.saturating_mul(MINUTE)),
            note: None,
        })
    },
    start: |world, work| pay(world, &work.order),
    ready: |world, work| still(world, work, &FILL_PIT),
    pace: |world, work| world.activity_pace("ACT_FILL_PIT", work.order.worker),
    turn: |world, work| sound(world, work, "ACT_FILL_PIT", FILL_VOLUME),
    finish: |world, work| {
        let at = square(&work.order.target).context("a pit is on a square")?;
        let earth = world
            .map
            .at(at)
            .context("outside the map")?
            .terrain
            .site
            .earth
            .clone();
        let into = earth.fill.clone().context("nothing to fill")?;
        world.lay_terrain(at, &into)?;
        world.refresh_senses();
        let moves = helped(world, earth.fill_minutes().saturating_mul(MINUTE));
        let mut rolls = work.rolls;
        exert(world, &mut rolls, moves, FILLING);
        work.rolls = rolls;
        Ok(Finish {
            said: vec![Words::new("다 메웠습니다.", "You finish filling it up.")],
            next: None,
        })
    },
    check: |_, work| check(work, false),
    ..Job::PLAIN
};

/// Whether the terrain has this BN `examine_action`.
fn examines(world: &World<'_>, at: Point, action: &str) -> bool {
    world
        .map
        .at(at)
        .is_some_and(|c| c.terrain.site.examine.as_deref() == Some(action))
}

fn one_plank() -> Requirements {
    Requirements {
        components: vec![vec![Component {
            id: PLANK.into(),
            count: 1,
            recoverable: true,
        }]],
        ..Requirements::default()
    }
}

fn has_plank(world: &World<'_>) -> bool {
    world
        .map
        .catalog()
        .recipe_catalog()
        .is_ok_and(|recipes| world.check_requirements(recipes, &one_plank(), 1).is_ok())
}

pub(super) const COVER_PIT: Job = Job {
    id: "cover_pit",
    wave: gates::W_DIG,
    name: ("구덩이 덮기", "Cover the pit"),
    choices: |world, worker, target| {
        offered(world, worker, target, Ask::Nothing, |world, p| {
            examines(world, p, "pit")
        })
    },
    plan: |world, order| {
        fit(world)?;
        if !square(&order.target).is_some_and(|p| examines(world, p, "pit")) {
            return Err(Words::new(
                "덮을 구덩이가 없습니다.",
                "There is no pit to cover.",
            ));
        }
        if !has_plank(world) {
            return Err(Words::new(
                "판자가 하나 필요합니다.",
                "You need a plank to cover the pit.",
            ));
        }
        Ok(Plan::default())
    },
    finish: |world, work| {
        let at = square(&work.order.target).context("a pit is on a square")?;
        let data = world.map.catalog();
        let recipes = data.recipe_catalog()?;
        let id = &world.map.at(at).context("outside the map")?.terrain.id;
        let covered = format!("{id}_covered");
        ensure!(data.terrain(&covered).is_some(), "{id} has no cover");
        world.consume_requirements(recipes, &one_plank(), 1)?;
        world.lay_terrain(at, &covered)?;
        world.refresh_senses();
        Ok(Finish {
            said: vec![Words::new(
                "구덩이에 나무판을 올렸습니다.",
                "You place a plank of wood over the pit.",
            )],
            next: None,
        })
    },
    check: |_, work| check(work, false),
    ..Job::PLAIN
};

pub(super) const UNCOVER_PIT: Job = Job {
    id: "uncover_pit",
    wave: gates::W_DIG,
    name: ("덮개 걷기", "Remove the cover"),
    choices: |world, worker, target| {
        offered(world, worker, target, Ask::Nothing, |world, p| {
            examines(world, p, "pit_covered")
        })
    },
    plan: |world, order| {
        fit(world)?;
        if !square(&order.target).is_some_and(|p| examines(world, p, "pit_covered")) {
            return Err(Words::new(
                "걷을 덮개가 없습니다.",
                "There is no cover here.",
            ));
        }
        Ok(Plan::default())
    },
    finish: |world, work| {
        let at = square(&work.order.target).context("a pit is on a square")?;
        let id = &world.map.at(at).context("outside the map")?.terrain.id;
        let open = id
            .strip_suffix("_covered")
            .with_context(|| format!("{id} has no open form"))?
            .to_owned();
        world.lay_terrain(at, &open)?;
        world.refresh_senses();
        let plank = StartingItem {
            id: PLANK.into(),
            count: 1,
            ..StartingItem::default()
        };
        world.place_overflowing(world.player, &[plank], true)?;
        Ok(Finish {
            said: vec![Words::new("나무판을 치웠습니다.", "You remove the plank.")],
            next: None,
        })
    },
    check: |_, work| check(work, false),
    ..Job::PLAIN
};

fn rubble(world: &World<'_>, at: Point) -> bool {
    world
        .map
        .at(at)
        .is_some_and(|c| c.furniture.is_some_and(|f| f.flags.contains("RUBBLE")))
}

pub(super) const CLEAR_RUBBLE: Job = Job {
    id: "clear_rubble",
    wave: gates::W_DIG,
    name: ("돌무더기 정리", "Clear rubble"),
    activities: &[Activity {
        id: "ACT_CLEAR_RUBBLE",
        read: |_, worker, saved| {
            let at = (saved.absolute)(&saved.row["placement"]).context("missing rubble tile")?;
            Ok(Resumed {
                order: Order {
                    worker,
                    target: Target::Square(at),
                    pick: String::new(),
                    tool: None,
                    answer: Answer::None,
                },
                notes: serde_json::Value::Null,
            })
        },
    }],
    // Leave `tools` empty so `BURROW` can clear rubble without a shovel;
    // `plan` enforces either `BURROW` or a reachable `DIG >= 2` tool.
    tools: &[],
    choices: |world, worker, target| offered(world, worker, target, Ask::Nothing, rubble),
    plan: |world, order| {
        fit(world)?;
        if !square(&order.target).is_some_and(|p| rubble(world, p)) {
            return Err(Words::new(
                "치울만한 돌무더기가 없습니다.",
                "There's no rubble to clear.",
            ));
        }
        let mut quality = dig_level(world, order).unwrap_or(0);
        if world.has_mutation("BURROW") {
            quality = quality.max(3);
        }
        if quality < 2 {
            return Err(Words::new(
                "삽이 있었더라면...",
                "If only you had a shovel…",
            ));
        }
        let bonus = u32::from((quality - 1).max(1).unsigned_abs());
        Ok(Plan {
            moves: helped(world, 30 * SECOND) / bonus,
            note: None,
        })
    },
    start: |world, work| pay(world, &work.order),
    ready: |world, work| still(world, work, &CLEAR_RUBBLE),
    pace: |world, work| world.activity_pace("ACT_CLEAR_RUBBLE", work.order.worker),
    finish: |world, work| {
        let at = square(&work.order.target).context("rubble is on a square")?;
        let mut cell = world.map.at(at).context("outside the map")?;
        let furniture = cell.furniture.take().context("no rubble")?;
        let mut rolls = work.rolls;
        let items = match &furniture.site.whole.drops {
            Some(group) => drawn(world, group, &mut rolls)?,
            None => Vec::new(),
        };
        work.rolls = rolls;
        world.edit_site(at, cell);
        world.place_overflowing(at, &items, true)?;
        Ok(Finish {
            said: vec![Words::new("잔해를 치웠습니다.", "You clear up the rubble.")],
            next: None,
        })
    },
    check: |_, work| check(work, false),
    ..Job::PLAIN
};

fn mineable(world: &World<'_>, at: Point) -> bool {
    world.map.at(at).is_some_and(|c| has_flag(c, "MINEABLE"))
}

/// BN's time to mine at strength 24 and each missing point, halved on a flat
/// surface such as pavement.
fn plan_mining(world: &World<'_>, order: &Order, base: u32, per_point: u32) -> Result<Plan, Words> {
    dry(world)?;
    let at = square(&order.target)
        .filter(|&p| beside(world, p) && mineable(world, p))
        .ok_or_else(|| Words::new("해당 지점을 파낼 수 없습니다.", "You can't mine there."))?;
    if world.vehicle_at(at).is_some() {
        return Err(Words::new(
            "경로에 차량이 있습니다!",
            "There's a vehicle in the way!",
        ));
    }
    let mut moves = base + (24 - strength(world).min(24)) * per_point;
    if world.map.at(at).is_some_and(|c| c.move_cost() == Some(2)) {
        moves /= 2;
    }
    Ok(Plan {
        moves: helped(world, moves),
        note: None,
    })
}

/// BN `map::destroy_furn` of mineable furniture, else `map::destroy`: blows
/// until the square is open. A floor is not dug up.
fn demolish(world: &mut World<'_>, at: Point, rolls: &mut Random) -> Result<()> {
    let furniture_only = world
        .map
        .at(at)
        .and_then(|c| c.furniture)
        .is_some_and(|f| f.flags.contains("MINEABLE"));
    let mut broken = false;
    for _ in 0..BLOWS {
        let cell = world.map.at(at).context("outside the map")?;
        let layer = if cell.furniture.is_some_and(|f| f.site.bash.is_some()) {
            Layer::Furniture
        } else if furniture_only
            || cell.terrain.site.bash.as_ref().map_or(true, |b| b.below)
            || broken && cell.move_cost().is_some() && !has_flag(cell, "MINEABLE")
        {
            break;
        } else {
            Layer::Terrain
        };
        if !world.shatter_layer(at, layer, rolls)? {
            break;
        }
        broken = true;
    }
    ensure!(
        broken,
        Words::new("부술 수 없습니다.", "It cannot be broken.")
    );
    Ok(())
}

/// BN `pickaxe_finish` and `jackhammer_finish`.
fn mined(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let at = square(&work.order.target).context("a wall is on a square")?;
    let mut rolls = work.rolls;
    demolish(world, at, &mut rolls)?;
    let mut exertion = work.total;
    if world.has_mutation("STOCKY_TROGLO") {
        exertion /= 2;
    }
    exert(world, &mut rolls, exertion, MINING);
    work.rolls = rolls;
    pay(world, &work.order)?;
    Ok(Finish {
        said: vec![Words::new("굴착을 마쳤습니다.", "You finish digging.")],
        next: None,
    })
}

pub(super) const PICKAXE: Job = Job {
    id: "pickaxe",
    wave: gates::W_DIG,
    name: ("곡괭이질", "Mine with a pickaxe"),
    tools: &[Tool::Action("PICKAXE")],
    choices: |world, worker, target| {
        offered(world, worker, target, Ask::Nothing, |world, p| {
            beside(world, p) && mineable(world, p)
        })
    },
    plan: |world, order| plan_mining(world, order, 30 * MINUTE, 225 * SECOND),
    ready: |world, work| still(world, work, &PICKAXE),
    pace: |world, work| world.activity_pace("ACT_PICKAXE", work.order.worker),
    turn: |world, work| sound(world, work, "ACT_PICKAXE", PICK_VOLUME),
    finish: mined,
    check: |_, work| check(work, false),
    ..Job::PLAIN
};

pub(super) const JACKHAMMER: Job = Job {
    id: "jackhammer",
    wave: gates::W_DIG,
    name: ("착암기로 뚫기", "Drill with a jackhammer"),
    tools: &[Tool::Action("JACKHAMMER")],
    choices: |world, worker, target| {
        offered(world, worker, target, Ask::Nothing, |world, p| {
            beside(world, p) && mineable(world, p)
        })
    },
    plan: |world, order| {
        let plan = plan_mining(world, order, 10 * MINUTE, 75 * SECOND)?;
        // Charges are asked at the start, BN `has_enough_charges`.
        let started = world
            .current_work()
            .is_some_and(|w| w.job == JACKHAMMER.id && w.order.target == order.target);
        if !started && !charged(world, order) {
            return Err(no_charges());
        }
        Ok(plan)
    },
    // BN charges a jackhammer when it starts and again when it is through.
    start: |world, work| pay(world, &work.order),
    ready: |world, work| plan_mining(world, &work.order, MINUTE, 0).map(|_| ()),
    pace: |world, work| world.activity_pace("ACT_JACKHAMMER", work.order.worker),
    turn: |world, work| sound(world, work, "ACT_JACKHAMMER", HAMMER_VOLUME),
    finish: mined,
    check: |_, work| check(work, false),
    ..Job::PLAIN
};
