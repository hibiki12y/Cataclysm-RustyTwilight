//! Prying a closed square open with a PRY tool (BN `iuse::crowbar`) and
//! pulling the nails of boards (BN `iuse::hammer`, `pry_nails_finish`), and
//! what these jobs share with those of `locks.rs`.

use anyhow::{Context, Result};

use crate::{
    catalog::{Loot, Pry},
    character::StartingItem,
    gates,
    random::Random,
    world::{
        work::{
            Activity, Choice, Finish, Interruption, Job, Order, Plan, Resumed, Target, Tool, Words,
            Work, Worker,
        },
        TimedEventKind, World,
    },
    Cell, Point,
};

/// BN `sounds::sound` drops a quieter sound.
const AUDIBLE: u8 = 16;
/// One charge of the toolset of `bio_tools` is a kilojoule.
const TOOLSET_J: u64 = 1000;

/// BN dice: the sum of `n` draws `rng(1, sides)`. A die with fewer than one
/// side runs from that number to 1.
pub(super) fn dice(rolls: &mut Random, n: u32, sides: i32) -> i32 {
    let (low, high) = (sides.min(1), sides.max(1));
    (0..n)
        .map(|_| {
            if low == high {
                low
            } else {
                low + rolls.below((i64::from(high) - i64::from(low) + 1) as u64) as i32
            }
        })
        .fold(0, i32::saturating_add)
}

/// The difficulty that is left with a tool of this PRY level.
pub(super) fn difficulty(rule: &Pry, level: i16) -> i32 {
    let surplus = i32::from(level) - i32::from(rule.quality);
    rule.difficulty
        .saturating_sub(surplus.saturating_mul(rule.bonus))
}

/// Moves of one attempt.
pub(super) fn pry_moves(difficulty: i32, strength: i32) -> u32 {
    difficulty
        .saturating_mul(50)
        .saturating_sub(strength.saturating_mul(10))
        .max(20) as u32
}

/// What one attempt does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Pried {
    Open,
    Broken,
    Held,
}

pub(super) fn pry(
    rolls: &mut Random,
    rule: &Pry,
    level: i16,
    strength: i32,
    mechanics: i32,
) -> Pried {
    let left = difficulty(rule, level);
    if dice(rolls, 4, left) < dice(rolls, 4, strength) {
        return Pried::Open;
    }
    if rule.broken.is_some() {
        let force = dice(rolls, 4, left);
        let care = dice(rolls, 2, mechanics).saturating_add(dice(rolls, 2, strength));
        if force > care.saturating_mul(level.into()) {
            return Pried::Broken;
        }
    }
    Pried::Held
}

/// One roll of each row, as BN `item_group::items_from` on a collection.
pub(super) fn loot(rows: &[Loot], rolls: &mut Random) -> Vec<StartingItem> {
    let pick = |rolls: &mut Random, [min, max]: [u16; 2]| {
        if min < max {
            min + rolls.below(u64::from(max - min) + 1) as u16
        } else {
            min
        }
    };
    let mut items = Vec::new();
    for row in rows {
        if rolls.below(100) >= u64::from(row.probability) {
            continue;
        }
        let count = pick(rolls, row.count);
        // A row with charges gives a pack of at least one.
        let count = match row.charges {
            Some(charges) => pick(rolls, charges).max(1),
            None => count,
        };
        if count > 0 {
            items.push(StartingItem {
                id: row.item.clone(),
                count: count.into(),
                ..StartingItem::default()
            });
        }
    }
    items
}

/// The Korean text of a BN message of these jobs.
pub(super) fn korean(english: &str) -> Option<&'static str> {
    Some(match english {
        "You pry open the door." => "문을 지레로 열었습니다.",
        "You pry, but cannot pry open the door." => "지레질했지만 문이 열리지 않습니다.",
        "You damage the door!" => "문이 부서졌습니다!",
        "You pry open the window." => "창문을 지레로 열었습니다.",
        "You pry, but cannot pry open the window." => "지레질했지만 창문이 열리지 않습니다.",
        "You break the glass." => "유리가 깨졌습니다.",
        "You lift the manhole cover." => "맨홀 뚜껑을 들어 올렸습니다.",
        "You pry, but cannot lift the manhole cover." => {
            "지레질했지만 맨홀 뚜껑이 들리지 않습니다."
        }
        "You pry open the gate." => "철문을 지레로 열었습니다.",
        "You pry, but cannot pry open the gate." => "지레질했지만 철문이 열리지 않습니다.",
        "You wedge open the coffin." => "관 뚜껑을 비집어 열었습니다.",
        "You pry, but the coffin remains closed." => "지레질했지만 관이 열리지 않습니다.",
        "You pop open the crate." => "나무 상자를 열었습니다.",
        "You pry, but cannot pop open the crate." => "지레질했지만 나무 상자가 열리지 않습니다.",
        "You pry open the safe." => "금고를 지레로 열었습니다.",
        "You pry, but cannot pry open the safe." => "지레질했지만 금고가 열리지 않습니다.",
        "Your clumsy attempt jams the safe!" => "서툰 지레질에 금고가 고장 났습니다!",
        "You pry open the display case." => "진열장을 지레로 열었습니다.",
        "You pry, but cannot pry open the display." => "지레질했지만 진열장이 열리지 않습니다.",
        "With a satisfying click, the lock on the gate opens." => {
            "딸깍 소리와 함께 철문의 자물쇠가 열렸습니다."
        }
        "With a satisfying click, the lock on the gun safe door opens." => {
            "딸깍 소리와 함께 총기 금고의 자물쇠가 열렸습니다."
        }
        "With a satisfying click, the display case slides open." => {
            "딸깍 소리와 함께 진열장이 열렸습니다."
        }
        "With a satisfying click, the lock on the door opens." => {
            "딸깍 소리와 함께 문의 자물쇠가 열렸습니다."
        }
        "The door swings open…" => "문이 활짝 열립니다…",
        "The lock opens…" => "자물쇠가 열립니다…",
        _ => return None,
    })
}

/// A message of the data, or `fallback` when the rule has none.
pub(super) fn message(english: &str, fallback: (&str, &str)) -> Words {
    if english.is_empty() {
        return Words::new(fallback.0, fallback.1);
    }
    Words::new(korean(english).unwrap_or(fallback.0), english)
}

pub(super) fn riding_refusal() -> Words {
    Words::new(
        "탈것을 탄 채로는 할 수 없습니다.",
        "You cannot do that while mounted.",
    )
}

pub(super) fn blocked_refusal() -> Words {
    Words::new("그 자리가 비어 있지 않습니다.", "Something is in the way.")
}

fn weak_tool(quality: i16) -> Words {
    Words::new(
        format!("이 도구로는 힘이 모자랍니다. PRY {quality}이 필요합니다."),
        format!("Not enough leverage: PRY {quality} is needed."),
    )
}

/// The neighbouring square that a job of the survivor may look at.
pub(super) fn square<'a>(
    world: &World<'a>,
    worker: Worker,
    target: &Target,
) -> Option<(Point, Cell<'a>)> {
    let Target::Square(at) = *target else {
        return None;
    };
    (worker == Worker::Survivor && world.settlement_enabled() && at != world.player)
        .then(|| world.map.at(at))
        .flatten()
        .map(|cell| (at, cell))
}

pub(super) fn only(offered: bool) -> Vec<Choice> {
    offered.then(Choice::default).into_iter().collect()
}

/// An order without tool and answer, as BN saves an activity.
pub(super) fn bare_order(worker: Worker, at: Point) -> Order {
    Order {
        worker,
        target: Target::Square(at),
        pick: String::new(),
        tool: None,
        answer: Default::default(),
    }
}

/// The record of a job whose BN activity saves only its square.
pub(super) fn placed(
    worker: Worker,
    saved: &crate::world::work::SavedActivity<'_>,
) -> Result<Resumed> {
    let at = (saved.absolute)(&saved.row["placement"]).context("the target is out of reach")?;
    Ok(Resumed {
        order: bare_order(worker, at),
        notes: serde_json::Value::Null,
    })
}

/// The check of a saved record of these jobs: a square and a possible time.
pub(super) fn check_work(work: &Work, least: u32, most: u32) -> Result<()> {
    anyhow::ensure!(
        matches!(work.order.target, Target::Square(_))
            && work.notes.is_null()
            && (least..=most).contains(&work.total),
        "invalid work {}",
        work.job
    );
    Ok(())
}

impl<'a> World<'a> {
    /// The terrain or furniture whose rule applies: furniture comes first.
    pub(super) fn pry_rule(cell: Cell<'a>) -> Option<(bool, &'a Pry)> {
        match cell.furniture.and_then(|f| f.site.lock.pry.as_ref()) {
            Some(rule) => Some((true, rule)),
            None => cell.terrain.site.lock.pry.as_ref().map(|rule| (false, rule)),
        }
    }

    /// Whether the catalogue has the tile that a job makes.
    pub(super) fn has_tile(&self, furniture: bool, id: &str) -> bool {
        let data = self.map.catalog();
        if furniture {
            data.furniture(id).is_some()
        } else {
            data.terrain(id).is_some()
        }
    }

    /// The new terrain or furniture of a square, by its id.
    pub(super) fn reshape(&mut self, at: Point, furniture: bool, id: &str) -> Result<()> {
        let data = self.map.catalog();
        let mut cell = self.map.at(at).context("outside the map")?;
        if furniture {
            cell.furniture = Some(data.furniture(id).context("unknown furniture")?);
        } else {
            cell.terrain = data.terrain(id).context("unknown terrain")?;
        }
        self.edit_site(at, cell);
        Ok(())
    }

    /// Charges per use of a tool, as BN takes them after `iuse` returns.
    pub(super) fn tool_pays(&self, tool: Option<u64>) -> Result<(), Words> {
        let Some((id, charges)) = tool.and_then(|id| Some((id, self.use_charges(id)?))) else {
            return Ok(());
        };
        if self.power(id).is_some_and(|(_, level)| level >= charges) {
            Ok(())
        } else {
            Err(Words::new(
                "도구의 전력이 모자랍니다.",
                "The tool lacks charges.",
            ))
        }
    }

    fn use_charges(&self, id: u64) -> Option<u32> {
        let def = self.item_definition(self.instance(id)?.kind)?;
        (def.tool_capacity > 0 && def.charges_per_use > 0).then_some(def.charges_per_use)
    }

    pub(super) fn pay_tool(&mut self, tool: Option<u64>) -> Result<()> {
        let Some((id, charges)) = tool.and_then(|id| Some((id, self.use_charges(id)?))) else {
            return Ok(());
        };
        let (holder, _) = self.power(id).context("the tool has no power")?;
        anyhow::ensure!(self.drain(holder, charges), "the tool lacks charges");
        Ok(())
    }

    /// The PRY level of the tool, or of the running toolset of `bio_tools`.
    fn pry_level(&self, tool: Option<u64>) -> Option<i16> {
        let item = match tool {
            Some(id) => self.item_id(self.instance(id)?.kind),
            None if self.bionic_active("bio_tools") => "toolset",
            None => return None,
        };
        self.map.catalog().recipe_catalog().ok()?.quality(item, "PRY")
    }

    /// The loot of a broken or opened square.
    fn pry_loot(&mut self, at: Point, rows: &[Loot], rolls: &mut Random) -> Result<()> {
        let items = loot(rows, rolls);
        self.place_overflowing(at, &items, false)?;
        Ok(())
    }

    /// A burglar alarm: a noise at the survivor, and the police in 30 minutes
    /// unless they are on their way.
    pub(super) fn trip_alarm(&mut self, volume: u8, said: &mut Vec<Words>) {
        self.noise(self.player, volume, self.elapsed_moves);
        said.push(Words::new("경보가 울립니다!", "An alarm sounds!"));
        if !self.event_queued(TimedEventKind::Wanted) {
            // A world that cannot play the police, or has too many events,
            // only hears the alarm.
            let _ = self.schedule_event(TimedEventKind::Wanted, 1800);
        }
    }
}

fn pry_target<'a>(world: &World<'a>, worker: Worker, target: &Target) -> Option<(Point, Cell<'a>)> {
    let (at, cell) = square(world, worker, target)?;
    let (furniture, rule) = World::pry_rule(cell)?;
    let known = world.has_tile(furniture, &rule.opened)
        && rule
            .broken
            .as_ref()
            .map_or(true, |id| world.has_tile(furniture, id));
    known.then_some((at, cell))
}

fn plan_pry(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    if world.is_riding() {
        return Err(riding_refusal());
    }
    let (_, cell) = pry_target(world, order.worker, &order.target)
        .filter(|&(at, _)| world.work_square(at).is_ok())
        .ok_or_else(blocked_refusal)?;
    let (_, rule) = World::pry_rule(cell).ok_or_else(blocked_refusal)?;
    let level = world
        .pry_level(order.tool)
        .ok_or_else(|| weak_tool(rule.quality))?;
    if level < rule.quality {
        return Err(weak_tool(rule.quality));
    }
    if order.tool.is_none() && world.bionic_power_j() < TOOLSET_J {
        return Err(Words::new(
            "생체 전력이 모자랍니다.",
            "Not enough bionic power.",
        ));
    }
    world.tool_pays(order.tool)?;
    let strength = world.spell_survivor().map_or(8, |s| i32::from(s.strength));
    Ok(Plan {
        moves: pry_moves(difficulty(rule, level), strength),
        note: rule
            .broken
            .is_some()
            .then(|| Words::new("부서질 수 있음", "may break")),
    })
}

fn finish_pry(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let mut said = Vec::new();
    // The square may have changed while the time passed.
    let Some((at, cell)) = pry_target(world, work.order.worker, &work.order.target) else {
        return Ok(Finish::default());
    };
    let (Some((furniture, rule)), Some(level)) =
        (World::pry_rule(cell), world.pry_level(work.order.tool))
    else {
        return Ok(Finish::default());
    };
    if level < rule.quality {
        return Ok(Finish::default());
    }
    let strength = world.spell_survivor().map_or(8, |s| i32::from(s.strength));
    let mechanics = world.skill("mechanics").into();
    match pry(&mut work.rolls, rule, level, strength, mechanics) {
        Pried::Open => {
            said.push(message(&rule.success, ("열었습니다.", "It is open.")));
            world.reshape(at, furniture, &rule.opened)?;
            if rule.noise >= AUDIBLE {
                world.noise(at, rule.noise, world.elapsed_moves);
            }
            world.pry_loot(at, &rule.found, &mut work.rolls)?;
            if rule.alarm {
                world.trip_alarm(100, &mut said);
            }
        }
        Pried::Broken => {
            said.push(message(&rule.damage, ("부서졌습니다.", "It breaks.")));
            if rule.break_noise >= AUDIBLE {
                world.noise(at, rule.break_noise, world.elapsed_moves);
            }
            let broken = rule.broken.as_deref().context("nothing breaks")?;
            world.reshape(at, furniture, broken)?;
            world.pry_loot(at, &rule.debris, &mut work.rolls)?;
            if rule.alarm {
                world.trip_alarm(100, &mut said);
            }
        }
        Pried::Held => said.push(message(
            &rule.failure,
            ("열리지 않습니다.", "It does not open."),
        )),
    }
    Ok(Finish {
        said,
        ..Finish::default()
    })
}

pub(super) const PRY: Job = Job {
    id: "pry",
    wave: gates::W_LOCKS,
    name: ("지레로 열기", "Pry open"),
    tools: &[Tool::Quality("PRY", 1)],
    interruption: Interruption::Ignore,
    choices: |world, worker, target| only(pry_target(world, worker, target).is_some()),
    plan: plan_pry,
    start: |world, work| {
        if work.order.tool.is_none() {
            world.change_implant_power(-(TOOLSET_J as i64));
            return Ok(());
        }
        world.pay_tool(work.order.tool)
    },
    ready: |world, work| {
        let target = pry_target(world, work.order.worker, &work.order.target);
        match target {
            Some((at, _)) if world.work_square(at).is_ok() => Ok(()),
            _ => Err(blocked_refusal()),
        }
    },
    finish: finish_pry,
    check: |_, work| check_work(work, 20, 1_000_000),
    ..Job::PLAIN
};

fn nail_target<'a>(world: &World<'a>, worker: Worker, target: &Target) -> Option<(Point, Cell<'a>)> {
    let (at, cell) = square(world, worker, target)?;
    let next = cell.terrain.site.lock.unnailed.as_deref()?;
    world.has_tile(false, next).then_some((at, cell))
}

fn finish_nails(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let Some((at, cell)) = nail_target(world, work.order.worker, &work.order.target) else {
        return Ok(Finish::default());
    };
    let lock = &cell.terrain.site.lock;
    let next = lock.unnailed.as_deref().context("no nails")?;
    world.practice("fabrication", 1, 1);
    let drops: Vec<_> = [("nail", lock.nails[0]), ("2x4", lock.nails[1])]
        .into_iter()
        .filter(|&(_, count)| count > 0)
        .map(|(id, count)| StartingItem {
            id: id.into(),
            count: count.into(),
            ..StartingItem::default()
        })
        .collect();
    world.place_overflowing(world.player, &drops, false)?;
    world.reshape(at, false, next)?;
    Ok(Finish {
        said: vec![Words::new(
            "못을 뽑았습니다.",
            "You pry out the nails from the terrain.",
        )],
        ..Finish::default()
    })
}

pub(super) const NAILS: Job = Job {
    id: "pull_nails",
    wave: gates::W_LOCKS,
    name: ("못 뽑기", "Pull out nails"),
    activities: &[Activity {
        id: "ACT_PRY_NAILS",
        read: |_, worker, saved| placed(worker, saved),
    }],
    tools: &[Tool::Action("HAMMER")],
    choices: |world, worker, target| only(nail_target(world, worker, target).is_some()),
    plan: |world, order| {
        if world.is_riding() {
            return Err(riding_refusal());
        }
        let (_, cell) = nail_target(world, order.worker, &order.target)
            .filter(|&(at, _)| world.work_square(at).is_ok())
            .ok_or_else(blocked_refusal)?;
        world.tool_pays(order.tool)?;
        let [nails, planks] = cell.terrain.site.lock.nails;
        Ok(Plan {
            moves: 3000,
            note: Some(Words::new(
                format!("못 {nails}, 판자 {planks}"),
                format!("{nails} nails, {planks} planks"),
            )),
        })
    },
    start: |world, work| world.pay_tool(work.order.tool),
    ready: |world, work| match nail_target(world, work.order.worker, &work.order.target) {
        Some((at, _)) if world.work_square(at).is_ok() => Ok(()),
        _ => Err(blocked_refusal()),
    },
    pace: |world, work| world.activity_pace("ACT_PRY_NAILS", work.order.worker),
    finish: finish_nails,
    check: |_, work| check_work(work, 1, 3000),
    ..Job::PLAIN
};

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(quality: i16, bonus: i32, difficulty: i32, breakable: bool) -> Pry {
        Pry {
            quality,
            bonus,
            difficulty,
            noise: 12,
            break_noise: 10,
            alarm: false,
            opened: "open".into(),
            broken: breakable.then(|| "broken".into()),
            found: Vec::new(),
            debris: Vec::new(),
            success: String::new(),
            failure: String::new(),
            damage: String::new(),
        }
    }

    /// BN `dice` with a die of zero or negative sides, which mechanics 0 and a
    /// strong tool give. Draws many single dice and looks at the values seen.
    #[test]
    fn dice_run_between_the_bound_and_one() {
        let mut rolls = Random(7);
        for (sides, low, high) in [(0, 0, 1), (-1, -1, 1), (6, 1, 6), (1, 1, 1)] {
            let seen: std::collections::BTreeSet<_> =
                (0..2000).map(|_| dice(&mut rolls, 1, sides)).collect();
            assert_eq!(seen, (low..=high).collect(), "{sides}");
        }
        assert!((0..500).all(|_| (4..=24).contains(&dice(&mut rolls, 4, 6))));
    }

    /// The difficulty and the moves of BN for the wooden door (PRY 1, bonus 3,
    /// difficulty 11) and the gun safe (PRY 4, difficulty 12).
    #[test]
    fn difficulty_and_time_follow_bn() {
        let door = rule(1, 3, 11, true);
        let found: Vec<_> = (1..=5)
            .map(|level| {
                let left = difficulty(&door, level);
                (left, pry_moves(left, 8))
            })
            .collect();
        assert_eq!(found, [(11, 470), (8, 320), (5, 170), (2, 20), (-1, 20)]);
        let safe = rule(4, 1, 12, true);
        assert_eq!(pry_moves(difficulty(&safe, 4), 12), 480);
    }

    /// The chances of one attempt against the exact numbers that the dice of
    /// BN give. Plays many attempts and compares the share of each result.
    #[test]
    fn attempts_open_break_and_hold_as_often_as_in_bn() {
        let door = rule(1, 3, 11, true);
        let safe = rule(4, 1, 12, true);
        let solid = rule(4, 1, 12, false);
        let mut rolls = Random(1);
        let mut shares = |rule: &Pry, level, strength, mechanics| {
            let mut found = [0u32; 3];
            for _ in 0..100_000 {
                found[pry(&mut rolls, rule, level, strength, mechanics) as usize] += 1;
            }
            found.map(|n| f64::from(n) / 100_000.)
        };
        for (rule, level, strength, mechanics, expected) in [
            (&door, 1, 8, 0, [0.2064, 0.7709, 0.0226]),
            (&door, 2, 8, 0, [0.4698, 0.2028, 0.3273]),
            (&door, 3, 12, 2, [0.9653, 0.0001, 0.0346]),
            (&safe, 4, 8, 0, [0.1560, 0.1479, 0.6961]),
            (&solid, 4, 8, 0, [0.1560, 0., 0.8440]),
        ] {
            let found = shares(rule, level, strength, mechanics);
            for (a, b) in found.iter().zip(expected) {
                assert!((a - b).abs() < 0.006, "{found:?} {expected:?}");
            }
        }
    }

    /// The item rows of a broken wooden door. BN tries each row once, and a
    /// row with charges never gives an empty pack. Counts many results.
    #[test]
    fn debris_of_a_door_follows_the_item_rows() {
        let row = |item: &str, count, charges, probability| Loot {
            item: item.into(),
            count,
            charges,
            probability,
        };
        let rows = [
            row("2x4", [1, 1], None, 25),
            row("wood_panel", [1, 1], None, 10),
            row("splinter", [1, 2], None, 100),
            row("nail", [1, 1], Some([0, 2]), 100),
        ];
        let mut rolls = Random(3);
        let mut seen = std::collections::BTreeMap::new();
        for _ in 0..30_000 {
            for item in loot(&rows, &mut rolls) {
                *seen.entry((item.id, item.count)).or_insert(0u32) += 1;
            }
        }
        let share = |id: &str, count| {
            f64::from(*seen.get(&(id.into(), count)).unwrap_or(&0)) / 30_000.
        };
        for (id, count, expected) in [
            ("2x4", 1, 0.25),
            ("wood_panel", 1, 0.10),
            ("splinter", 1, 0.5),
            ("splinter", 2, 0.5),
            ("nail", 1, 2. / 3.),
            ("nail", 2, 1. / 3.),
        ] {
            assert!((share(id, count) - expected).abs() < 0.01, "{id} {count}");
        }
        assert_eq!(share("nail", 0), 0.);
    }
}
