//! Electronic locks: hacking with an electrohack or the fingerhack implant
//! (BN `try_start_hacking`, `hacking_activity_actor`), the card readers that
//! `settlement/access.rs` does not already serve (`iexamine::cardreader*`) and
//! the mask reader of Foodplace. The science reader keeps its own command.

use anyhow::{Context, Result};
use serde_json::Value;

use super::pry::{bare_order, blocked_refusal, check_work, only, riding_refusal, square};
use crate::{
    character::StartingItem,
    gates,
    random::Random,
    world::{
        statistics::Happening,
        work::{
            Activity, Choice, Finish, Interruption, Job, Order, Plan, Resumed, Target, Words, Work,
            Worker,
        },
        TimedEventKind, World,
    },
    Cell, Point,
};

const ELECTROHACK: &str = "electrohack";
const FINGERHACK: &str = "bio_fingerhack";
const BIONIC: &str = "bionic";
/// Charges of an electrohack for one hack, and again for a short circuit.
const CHARGES: u32 = 25;
/// The same for the implant.
const JOULES: u64 = 25_000;
/// Five minutes of BN moves.
const HACK_MOVES: u32 = 30_000;
/// One second of BN moves.
const SWIPE_MOVES: u32 = 100;
const MASKS: [&str; 2] = ["foodperson_mask", "foodperson_mask_on"];

/// BN `hack_attempt`: below zero is a short circuit, -5 and less ruins the
/// tool, and 6 or more opens the lock.
fn hack_roll(level: i32, rolls: &mut Random) -> i32 {
    (f64::from(level) + rolls.normal_offset(5.0)).ceil() as i32
}

/// What hacking a square does when it works.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Lock {
    Reader,
    Safe,
    GasPump,
    /// BN takes the hack of the mask reader, but has no effect for it.
    MaskReader,
}

/// The examine action of the terrain, or else of the furniture.
fn actions<'a>(cell: Cell<'a>) -> [Option<&'a str>; 2] {
    [
        cell.terrain.site.examine.as_deref(),
        cell.furniture.and_then(|f| f.site.examine.as_deref()),
    ]
}

fn has_action(cell: Cell<'_>, action: &str) -> bool {
    actions(cell).contains(&Some(action))
}

impl World<'_> {
    /// Who answers an intercom on this square.
    pub fn intercom_speaker(&self, at: Point) -> Option<u32> {
        let zone = self.active_zone();
        let found = self.npcs().find(|npc| {
            npc.zone == zone && self.distance_to(npc.position, at) < 10 && self.intercom_voice(npc)
        });
        found.map(|npc| npc.id)
    }

    /// Whether this resident answers intercoms.
    pub(in crate::world) fn intercom_voice(&self, npc: &crate::world::community::Npc) -> bool {
        npc.template == "robofac_intercom"
            || self
                .map
                .catalog()
                .community_catalog()
                .ok()
                .and_then(|d| d.templates().get(&npc.template))
                .is_some_and(|t| t.class == "NC_ROBOFAC_INTERCOM")
    }
}

impl World<'_> {
    /// CRT has no armor values for the Foodperson mask. It is worn like a
    /// badge, so that the mask reader can see it.
    pub(in crate::world) fn mask_token(&self, item: crate::Item) -> bool {
        self.in_wave(gates::W_HACKING) && MASKS.contains(&self.item_id(item))
    }

    fn hackable(&self, worker: Worker, target: &Target) -> Option<(Point, Lock)> {
        let (at, cell) = square(self, worker, target)?;
        if has_action(cell, "cardreader") {
            (self.has_tile(false, "t_card_reader_broken")).then_some((at, Lock::Reader))
        } else if has_action(cell, "gunsafe_el") {
            self.has_tile(true, "f_gunsafe_o")
                .then_some((at, Lock::Safe))
        } else if has_action(cell, "cardreader_fp") && !self.carries_mask() {
            Some((at, Lock::MaskReader))
        } else if self.in_wave(gates::W_PAYMENT)
            && has_action(cell, "pay_gas")
            && !self.gas_pumps(at).is_empty()
            && self.gas_tank(at).is_some()
        {
            Some((at, Lock::GasPump))
        } else {
            None
        }
    }

    fn carried_ids(&self, ids: &[&str]) -> Vec<u64> {
        self.instances()
            .filter(|it| it.position.is_none() && ids.contains(&self.item_id(it.kind)))
            .map(|it| it.id)
            .collect()
    }

    fn carries_mask(&self) -> bool {
        !self.carried_ids(&MASKS).is_empty()
    }

    fn wears_mask(&self) -> bool {
        self.worn_armor_ids().any(|id| {
            self.instance(id)
                .is_some_and(|it| MASKS.contains(&self.item_id(it.kind)))
        })
    }

    fn charged_electrohack(&self) -> Option<u64> {
        self.carried_ids(&[ELECTROHACK])
            .into_iter()
            .find(|&id| self.power(id).is_some_and(|(_, level)| level >= CHARGES))
    }

    /// BN `use_charges`: up to one use from whatever electrohacks have left.
    fn drain_electrohacks(&mut self) {
        let mut left = CHARGES;
        for id in self.carried_ids(&[ELECTROHACK]) {
            if let Some((holder, level)) = self.power(id) {
                let take = left.min(level);
                if take > 0 && self.drain(holder, take) {
                    left -= take;
                }
            }
        }
    }

    /// BN `hack_level`: four points of intelligence are one level of skill.
    fn hack_level(&self) -> i32 {
        let intelligence =
            self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence));
        i32::from(self.skill("computer")) + (i32::from(intelligence) - 8) / 4
    }

    /// A siren, and above the ground a police search in 30 minutes.
    fn hacking_alarm(&mut self) {
        self.happened(Happening::TriggersAlarm);
        self.noise(self.player, 120, self.elapsed_moves);
        if self.map.elevation() > 0 && !self.event_queued(TimedEventKind::Wanted) {
            // A queue that is full only loses the police.
            let _ = self.schedule_event(TimedEventKind::Wanted, 1800);
        }
    }

    /// The effects of a short circuit, BN's roll below zero.
    fn short_circuit(&mut self, work: &mut Work, roll: i32, said: &mut Vec<Words>) {
        said.push(Words::new(
            "합선을 일으킵니다!",
            "You cause a short circuit!",
        ));
        let bionic = work.order.pick == BIONIC;
        if bionic {
            self.change_implant_power(-(JOULES as i64));
        } else {
            self.drain_electrohacks();
        }
        if roll <= -5 {
            if bionic {
                said.push(Words::new(
                    "바이오닉 전력을 흡수당합니다!",
                    "Your power is drained!",
                ));
                // BN rng(25, kJ left), which also runs downwards.
                let left = self.bionic_power_j() / 1000;
                let (low, high) = (left.min(25), left.max(25));
                let lost = low + work.rolls.below(high - low + 1);
                self.change_implant_power(-i64::try_from(lost * 1000).unwrap_or(i64::MAX));
            } else if let Some(&id) = self.carried_ids(&[ELECTROHACK]).first() {
                said.push(Words::new(
                    "전자 해킹 장치가 고장났습니다!",
                    "Your electrohack is ruined!",
                ));
                self.dismiss_item(id);
            }
        }
        self.hacking_alarm();
        said.push(Words::new("경보가 울립니다!", "You hear an alarm sound!"));
    }
}

fn hack_ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    world
        .hackable(work.order.worker, &work.order.target)
        .filter(|&(at, _)| world.work_square(at).is_ok())
        .map(drop)
        .ok_or_else(blocked_refusal)
}

fn plan_hack(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    if world.is_riding() {
        return Err(riding_refusal());
    }
    world
        .hackable(order.worker, &order.target)
        .filter(|&(at, _)| world.work_square(at).is_ok())
        .ok_or_else(blocked_refusal)?;
    if world.has_mutation("ILLITERATE") {
        return Err(Words::new("글을 읽을 수 없습니다!", "You cannot read!"));
    }
    let powered = if order.pick == BIONIC {
        world.has_bionic(FINGERHACK) && world.bionic_power_j() >= JOULES
    } else {
        world.charged_electrohack().is_some()
    };
    if !powered {
        return Err(Words::new(
            "충전된 해킹 툴이 없습니다!",
            "You don't have a hacking tool with enough charges!",
        ));
    }
    Ok(Plan {
        moves: HACK_MOVES,
        note: Some(if order.pick == BIONIC {
            Words::new("25 kJ", "25 kJ")
        } else {
            Words::new("전력 25", "25 charges")
        }),
    })
}

fn finish_hack(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let Some((at, lock)) = world.hackable(work.order.worker, &work.order.target) else {
        return Ok(Finish::default());
    };
    let level = world.hack_level();
    world.practice("computer", 20, 99);
    let roll = hack_roll(level, &mut work.rolls);
    let mut said = Vec::new();
    if roll < 0 {
        world.short_circuit(work, roll, &mut said);
    } else if roll < 6 {
        said.push(Words::new(
            "해킹에 실패했지만, 경보음은 울리지 않았습니다.",
            "You fail the hack, but no alarms are triggered.",
        ));
    } else {
        match lock {
            Lock::Safe => {
                world.reshape(at, true, "f_gunsafe_o")?;
                said.push(Words::new(
                    "금고 문이 활짝 열립니다.",
                    "The door on the safe swings open.",
                ));
            }
            Lock::Reader => {
                world.reshape(at, false, "t_card_reader_broken")?;
                world.unlock_door_rows(at)?;
                said.push(Words::new(
                    "조작판을 활성화시켰습니다!",
                    "You activate the panel!",
                ));
                said.push(Words::new(
                    "인근 출입구의 잠금이 해제되었습니다.",
                    "The nearby doors unlock.",
                ));
            }
            Lock::GasPump => {
                let routed = world
                    .gas_pumps(at)
                    .into_iter()
                    .find(|_| true)
                    .map(|pump| world.route_all_gas_to_pump(at, pump))
                    .transpose()?
                    .unwrap_or(false);
                if routed {
                    said.push(Words::new(
                        "단말기를 해킹해 남은 연료를 전부 펌프로 보냈습니다!",
                        "You hack the terminal and route all available fuel to your pump!",
                    ));
                } else {
                    said.push(Words::new(
                        "아무 일도 일어나지 않았습니다.",
                        "Nothing happens.",
                    ));
                }
            }
            Lock::MaskReader => {}
        }
    }
    Ok(Finish {
        said,
        ..Finish::default()
    })
}

pub(super) const HACK: Job = Job {
    id: "hack_lock",
    wave: gates::W_HACKING,
    name: ("전자 잠금 해킹", "Hack the lock"),
    activities: &[Activity {
        id: "ACT_HACKING",
        read: |_, worker, saved| {
            let at =
                (saved.absolute)(&saved.row["placement"]).context("the lock is out of reach")?;
            let mut order = bare_order(worker, at);
            // An old save with no data used the tool.
            if saved.row["actor"]["actor_data"]["using_bionic"] == true {
                order.pick = BIONIC.into();
            }
            Ok(Resumed {
                order,
                notes: Value::Null,
            })
        },
    }],
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        if world.hackable(worker, target).is_none() {
            return Vec::new();
        }
        let implant = world.has_bionic(FINGERHACK);
        let mut choices = Vec::new();
        if !implant || !world.carried_ids(&[ELECTROHACK]).is_empty() {
            choices.push(Choice {
                label: Some(Words::new("전자 해킹 장치", "electrohack")),
                ..Choice::default()
            });
        }
        if implant {
            choices.push(Choice {
                pick: BIONIC.into(),
                label: Some(Words::new("손가락 해킹 장치", "Fingerhack")),
                ..Choice::default()
            });
        }
        choices
    },
    plan: plan_hack,
    start: |world, work| {
        if work.order.pick == BIONIC {
            world.change_implant_power(-(JOULES as i64));
        } else {
            let id = world
                .charged_electrohack()
                .context("no charged electrohack")?;
            let (holder, _) = world.power(id).context("the electrohack has no power")?;
            anyhow::ensure!(
                world.drain(holder, CHARGES),
                "the electrohack lacks charges"
            );
        }
        Ok(())
    },
    ready: hack_ready,
    pace: |world, work| world.activity_pace("ACT_HACKING", work.order.worker),
    finish: finish_hack,
    check: |_, work| {
        anyhow::ensure!(
            work.order.pick.is_empty() || work.order.pick == BIONIC,
            "unknown hacking tool"
        );
        check_work(work, 1, HACK_MOVES)
    },
    ..Job::PLAIN
};

/// The readers that take something that the survivor shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Slot {
    /// Unlocks door rows and disarms turrets.
    Doors,
    /// The Hub 01 reader, which a swipe only breaks.
    Robofac,
    /// A plutonium generator, which the card releases.
    Generator,
}

/// The reader of a square and the card that it takes.
fn card_slot(
    world: &World<'_>,
    worker: Worker,
    target: &Target,
) -> Option<(Point, Slot, &'static str)> {
    let (at, cell) = square(world, worker, target)?;
    if has_action(cell, "cardreader") {
        match cell.terrain.id.as_str() {
            "t_card_science" => Some((at, Slot::Doors, "id_science")),
            "t_card_military" => Some((at, Slot::Doors, "id_military")),
            _ => Some((at, Slot::Doors, "id_industrial")),
        }
    } else if has_action(cell, "cardreader_robofac") {
        world
            .has_tile(false, "t_card_reader_broken")
            .then_some((at, Slot::Robofac, "id_science"))
    } else if has_action(cell, "cardreader_plutgen") {
        world
            .has_tile(false, "t_concrete")
            .then_some((at, Slot::Generator, "id_military"))
    } else {
        None
    }
}

fn carries_card(world: &World<'_>, card: &str) -> bool {
    world
        .map
        .catalog()
        .item_kind(card)
        .is_some_and(|kind| world.count(kind) > 0)
}

fn swipe_ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    let (_, slot, card) = card_slot(world, work.order.worker, &work.order.target)
        .filter(|&(at, ..)| world.work_square(at).is_ok())
        .ok_or_else(blocked_refusal)?;
    if carries_card(world, card) {
        return Ok(());
    }
    Err(if slot == Slot::Robofac {
        Words::new(
            "이 카드 인식기 모델은 처음 보는 종류입니다. 해킹이 불가능해보입니다.",
            "You have never seen this card reader model before.  Hacking it seems impossible.",
        )
    } else if slot == Slot::Generator {
        Words::new(
            "플루토늄 발전기에는 핵심 보안 장치가 달려있습니다. 적절한 ID 카드가 없다면 직접 떼어내야 합니다.",
            "The plutonium generator has significant security measures in place. Without the necessary ID, you'll have to remove it by hand.",
        )
    } else {
        Words::new("맞는 신분증이 없습니다.", "You have no matching ID card.")
    })
}

fn finish_swipe(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let Some((at, slot, card)) = card_slot(world, work.order.worker, &work.order.target) else {
        return Ok(Finish::default());
    };
    let inserted = Words::new("ID 카드를 넣었습니다.", "You insert your ID card.");
    let said = match slot {
        Slot::Doors => {
            if world.swipe_card(at, card)? > 0 {
                vec![
                    inserted,
                    Words::new(
                        "인근 출입구의 잠금이 해제되었습니다.",
                        "The nearby doors unlock.",
                    ),
                ]
            } else {
                vec![Words::new(
                    "인근의 출입구는 이미 열려있습니다.",
                    "The nearby doors are already opened.",
                )]
            }
        }
        Slot::Robofac | Slot::Generator => {
            let kind = world
                .map
                .catalog()
                .item_kind(card)
                .context("missing card")?;
            anyhow::ensure!(world.consume(kind), "no unequipped ID card");
            if slot == Slot::Robofac {
                world.reshape(at, false, "t_card_reader_broken")?;
                let answered = world.intercom_speaker(at).is_some();
                let reply = if answered {
                    Words::new(
                        "인터컴 너머에서 응답이 들립니다.",
                        "Someone responds through the intercom.",
                    )
                } else {
                    Words::new("대답이 없습니다.", "No one responds.")
                };
                vec![
                    Words::new(
                        "카드 인식기에 합선이 일어납니다!",
                        "The card reader short circuits!",
                    ),
                    reply,
                ]
            } else {
                world.reshape(at, false, "t_concrete")?;
                let generator = StartingItem {
                    id: "plut_generator_item".into(),
                    count: 1,
                    ..StartingItem::default()
                };
                world.place_overflowing(at, &[generator], false)?;
                vec![
                    inserted,
                    Words::new(
                        "플루토늄 발전기가 삑삑 소리를 내고는 기계적으로 철컥거리는 소리와 함께 둘러싼 회로로부터 떨어져나옵니다.",
                        "The plutonium generator beeps twice, then disengages from the surrounding conduits with a series of mechanical clunks.",
                    ),
                ]
            }
        }
    };
    Ok(Finish {
        said,
        ..Finish::default()
    })
}

pub(super) const SWIPE: Job = Job {
    id: "swipe_id",
    wave: gates::W_HACKING,
    name: ("신분증 긁기", "Swipe your ID card"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| only(card_slot(world, worker, target).is_some()),
    plan: |world, order| {
        if world.is_riding() {
            return Err(riding_refusal());
        }
        let (at, ..) = card_slot(world, order.worker, &order.target).ok_or_else(blocked_refusal)?;
        world.work_square(at).map_err(|_| blocked_refusal())?;
        swipe_ready(
            world,
            &Work::new(world, &SWIPE, order.clone(), &Plan::default()),
        )?;
        Ok(Plan {
            moves: SWIPE_MOVES,
            note: None,
        })
    },
    ready: swipe_ready,
    finish: finish_swipe,
    check: |_, work| check_work(work, SWIPE_MOVES, SWIPE_MOVES),
    ..Job::PLAIN
};

/// The mask reader next to the survivor.
fn mask_reader(world: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    let (at, cell) = square(world, worker, target)?;
    (has_action(cell, "cardreader_fp")
        && ["t_door_metal_c", "t_door_metal_locked"]
            .iter()
            .all(|id| world.has_tile(false, id)))
    .then_some(at)
}

/// The squares within three of `center` whose terrain is one of `ids`.
fn doors_near(world: &World<'_>, center: Point, ids: &[&str]) -> Vec<Point> {
    (center.y.saturating_sub(3)..=center.y.saturating_add(3))
        .flat_map(|y| {
            (center.x.saturating_sub(3)..=center.x.saturating_add(3)).map(move |x| Point { x, y })
        })
        .filter(|&p| {
            world
                .map
                .at(p)
                .is_some_and(|c| ids.contains(&c.terrain.id.as_str()))
        })
        .collect()
}

const LOCKED: &[&str] = &["t_door_metal_locked"];
const UNLOCKED: &[&str] = &["t_door_metal_o", "t_door_metal_c"];

fn mask_plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    if world.is_riding() {
        return Err(riding_refusal());
    }
    mask_reader(world, order.worker, &order.target)
        .filter(|&at| world.work_square(at).is_ok())
        .ok_or_else(blocked_refusal)?;
    if !world.wears_mask() {
        return Err(Words::new(
            "\"푸드퍼슨 감지됨. 자신의 진짜 모습을 보여주세요.\"",
            "\"FOODPERSON DETECTED.  Please make yourself presentable.\"",
        ));
    }
    Ok(Plan {
        moves: SWIPE_MOVES,
        note: None,
    })
}

fn mask_ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    mask_plan(world, &work.order).map(drop)
}

pub(super) const PRESS_MASK: Job =
    Job {
        id: "press_mask",
        wave: gates::W_HACKING,
        name: ("판독기에 가면 대기", "Press the mask on the reader"),
        interruption: Interruption::Ignore,
        choices: |world, worker, target| {
            only(mask_reader(world, worker, target).is_some_and(|at| {
                world.carries_mask() && !doors_near(world, at, LOCKED).is_empty()
            }))
        },
        plan: mask_plan,
        ready: mask_ready,
        finish: |world, work| {
            let Some(at) = mask_reader(world, work.order.worker, &work.order.target) else {
                return Ok(Finish::default());
            };
            for p in doors_near(world, at, LOCKED) {
                world.reshape(p, false, "t_door_metal_c")?;
            }
            world.noise(at, 50, world.elapsed_moves);
            Ok(Finish {
                said: vec![
                    Words::new(
                        "인근 출입구의 잠금이 해제되었습니다.",
                        "The nearby doors are unlocked.",
                    ),
                    Words::new(
                        "\"안녕하세요, 푸드퍼슨. 돌아오신걸 환영합니다.\"",
                        "\"Hello Foodperson.  Welcome home.\"",
                    ),
                ],
                ..Finish::default()
            })
        },
        check: |_, work| check_work(work, SWIPE_MOVES, SWIPE_MOVES),
        ..Job::PLAIN
    };

pub(super) const LOCK_DOORS: Job = Job {
    id: "lock_reader_doors",
    wave: gates::W_HACKING,
    name: ("근처 문 잠그기", "Lock the doors"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| {
        only(mask_reader(world, worker, target).is_some_and(|at| {
            world.wears_mask()
                && doors_near(world, at, LOCKED).is_empty()
                && !doors_near(world, at, UNLOCKED).is_empty()
        }))
    },
    plan: mask_plan,
    ready: mask_ready,
    finish: |world, work| {
        let Some(at) = mask_reader(world, work.order.worker, &work.order.target) else {
            return Ok(Finish::default());
        };
        let mut said = Vec::new();
        for p in doors_near(world, at, UNLOCKED) {
            if p == world.player {
                said.push(Words::new(
                    "문을 가로막고 있는 자리에서 비켜선 뒤에 다시 시도해야 합니다.",
                    "You are in the way of the door, move before trying again.",
                ));
            } else {
                world.reshape(p, false, "t_door_metal_locked")?;
            }
        }
        said.push(Words::new("근처 문을 잠갔습니다.", "You lock the doors."));
        Ok(Finish {
            said,
            ..Finish::default()
        })
    },
    check: |_, work| check_work(work, SWIPE_MOVES, SWIPE_MOVES),
    ..Job::PLAIN
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Wave};

    /// What: the dice of a hack have BN's odds, `ceil(normal(level, 5))`.
    /// Why: success, silence, alarm and ruin all come from this one roll.
    /// How: 200 000 rolls of one stream against the areas of the normal curve.
    #[test]
    fn a_hack_has_the_odds_of_bn() {
        // (level, ruined, short circuit, success)
        for (level, ruined, short, success) in [
            (0, 0.1587, 0.4207, 0.1587),
            (5, 0.0228, 0.1151, 0.5000),
            (10, 0.0013, 0.0139, 0.8413),
        ] {
            let mut rolls = Random(7);
            let all: Vec<_> = (0..200_000).map(|_| hack_roll(level, &mut rolls)).collect();
            let share = |test: fn(i32) -> bool| {
                all.iter().filter(|&&r| test(r)).count() as f64 / all.len() as f64
            };
            assert!((share(|r| r <= -5) - ruined).abs() < 0.004, "{level}");
            assert!((share(|r| r < 0) - short).abs() < 0.004, "{level}");
            assert!((share(|r| r >= 6) - success).abs() < 0.004, "{level}");
        }
    }

    /// What: an alarm calls the police in 30 minutes only above the ground.
    /// Why: BN `examp.z() > 0`, and only one search waits at a time. How: one
    /// flat map at both heights, with a second alarm.
    #[test]
    fn a_hacking_alarm_calls_the_police_above_the_ground() {
        let data = Catalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        for (elevation, queued) in [(0, 0), (1, 1)] {
            let spec: MapSpec =
                serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_floor"}))
                    .unwrap();
            let mut map = spec.build(&data).unwrap();
            map.set_elevation(elevation);
            let mut w = World::new(map, Point { x: 1, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(crate::Survivor::new(&data)).unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.enable_lifecycle(5).unwrap();
            w.enable_senses(Calendar::default()).unwrap();
            w.hacking_alarm();
            w.hacking_alarm();
            let police: Vec<_> = w
                .timed_events()
                .iter()
                .filter(|e| e.kind == TimedEventKind::Wanted)
                .collect();
            assert_eq!(police.len(), queued, "elevation {elevation}");
        }
    }

    /// What: a failed hack increments `triggers_alarm`, and a `pay_gas`
    /// console is hackable when pumps and a tank exist nearby. Why: BN
    /// `hacking_activity_actor::finish` sends `triggers_alarm` on `HACK_FAIL`
    /// and routes all tank fuel to the pump on `HACK_GAS` success. How: check
    /// `hacking_alarm()` stat bump and `hackable()` on a gas console map.
    #[test]
    fn hacking_alarm_counts_stat_and_pay_gas_is_hackable() {
        let data = Catalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": ["p.c.t"],
            "fill_ter": "t_floor",
            "terrain": {"p": "t_gas_pump", "t": "t_gas_tank"},
            "furniture": {"c": "f_aut_gas_console"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(&data)).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_lifecycle(5).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        let target = Target::Square(Point { x: 2, y: 0 });
        assert_eq!(
            w.hackable(Worker::Survivor, &target),
            Some((Point { x: 2, y: 0 }, Lock::GasPump))
        );
        let fuel = data.item_kind("gasoline").unwrap();
        w.place_loose_liquid(Point { x: 4, y: 0 }, fuel, 5_000, None)
            .unwrap();
        assert!(w
            .route_all_gas_to_pump(Point { x: 2, y: 0 }, Point { x: 0, y: 0 })
            .unwrap());
        assert_eq!(w.fuel_units(Point { x: 0, y: 0 }), 5_000);
        assert_eq!(w.fuel_units(Point { x: 4, y: 0 }), 0);

        w.hacking_alarm();
        assert!(w
            .statistics()
            .unwrap()
            .rows()
            .any(|(e, n)| *e == Happening::TriggersAlarm && n == 1));
    }

    /// What: hacking a `pay_gas` console runs end-to-end through `start_work` /
    /// `continue_work` across a save/resume, routes all tank fuel to the pump
    /// on success, respects closed wave `0.209.0`, and `GAS_PAY` shows an
    /// `ILLITERATE` warning note. Why: unit helpers alone do not cover the
    /// full job dispatch and persistence path. How: run `hack_lock` with high
    /// computer skill, save midway, resume, and verify fuel transfer.
    #[test]
    fn hacking_pay_gas_end_to_end_and_illiterate_note() {
        let data = Catalog::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        let make = |wave: Wave, illiterate: bool| {
            let spec: MapSpec = serde_json::from_value(serde_json::json!({
                "rows": ["p.c.t"],
                "fill_ter": "t_floor",
                "terrain": {"p": "t_gas_pump", "t": "t_gas_tank"},
                "furniture": {"c": "f_aut_gas_console"}
            }))
            .unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(crate::Survivor::new(&data)).unwrap();
            let bag = StartingItem {
                id: "backpack".into(),
                count: 1,
                ..StartingItem::default()
            };
            let tool = StartingItem {
                id: "electrohack".into(),
                count: 1,
                flags: ["no_auto_equip".into()].into(),
                ..StartingItem::default()
            };
            let cell = StartingItem {
                id: "light_battery_cell".into(),
                count: 1,
                charges: Some(100),
                flags: ["no_auto_equip".into()].into(),
                ..StartingItem::default()
            };
            let profile: crate::character::CharacterProfile =
                serde_json::from_value(serde_json::json!({
                    "scenario":"test","profession":"test","title":"test","female":false,"age":30,
                    "cash":0,"start_day":0,"location":"test",
                    "stats":{"strength":8,"dexterity":8,"intelligence":8,"perception":8},
                    "traits": if illiterate { vec!["ILLITERATE"] } else { vec![] },
                    "skills":{"computer":20},
                    "items":[bag, tool, cell],
                    "known_books":[],"points":{"stats":0,"traits":0,"skills":0}
                }))
                .unwrap();
            w.equip_profile(&profile).unwrap();
            let cell = data.item_kind("light_battery_cell").unwrap();
            let cid = w.instances().find(|it| it.kind == cell).unwrap().id;
            w.set_initial_charge(cid, 100).unwrap();
            if illiterate {
                w.enable_mutations(&["ILLITERATE"]).unwrap();
            }
            w.enable_training(&profile).unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.enable_lifecycle(5).unwrap();
            w.enable_senses(Calendar::default()).unwrap();
            let fuel = data.item_kind("gasoline").unwrap();
            w.place_loose_liquid(Point { x: 4, y: 0 }, fuel, 5_000, None)
                .unwrap();
            w
        };
        let console = Point { x: 2, y: 0 };
        let old = make(Wave::of_release("0.209.0").unwrap(), false);
        assert!(old
            .work_offers(Worker::Survivor, &Target::Square(console))
            .iter()
            .all(|o| o.job.id != "hack_lock"));

        let mut illit = make(Wave::CURRENT, true);
        let cash = data.item_kind("cash_card").unwrap();
        let card = illit.give_starting_item(cash).unwrap();
        illit.set_initial_charge(card, 10_000).unwrap();
        let gas_offer = illit
            .work_offers(Worker::Survivor, &Target::Square(console))
            .into_iter()
            .find(|o| o.job.id == "pay_gas" && o.order.pick == "buy/1")
            .unwrap();
        let mut ord = gas_offer.order;
        ord.answer = crate::work::Answer::Amount(1);
        let note = (gas_offer.job.plan)(&illit, &ord).unwrap().note.unwrap().en;
        assert!(note.contains("illiterate"), "{note}");

        let mut w = make(Wave::CURRENT, false);
        let offer = w
            .work_offers(Worker::Survivor, &Target::Square(console))
            .into_iter()
            .find(|o| o.job.id == "hack_lock")
            .unwrap();
        let rep = w.start_work("hack_lock", offer.order, 1_000).unwrap();
        assert_eq!(rep.end, crate::work::WorkEnd::Spent);
        let snap = w.snapshot().unwrap();
        let mut resumed = make(Wave::CURRENT, false);
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        let done = resumed.continue_work(100_000).unwrap();
        assert_eq!(done.end, crate::work::WorkEnd::Finished);
        assert_eq!(resumed.fuel_units(Point { x: 0, y: 0 }), 5_000);
        assert_eq!(resumed.fuel_units(Point { x: 4, y: 0 }), 0);
    }
}
