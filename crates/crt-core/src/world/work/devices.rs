//! `ACT_HAND_CRANK` (`hand_crank_do_turn`) and `ACT_SCAN_BOOK`
//! (`book_scanning.cpp`) as shared work-engine jobs under
//! `gates::MISC_ACTIVITIES`.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[cfg(test)]
use super::Work;
use super::{
    Activity, Answer, Choice, Finish, Flow, Interruption, Job, Order, Plan, Resumed, Target, Words,
    Worker,
};
use crate::{
    world::{gates, World},
    Item,
};

const CRANK_INTERVAL_MOVES: u32 = 14_400; // 144 seconds (~2.4 min)
const CRANK_FATIGUE_LIMIT: i32 = 575; // BN fatigue_levels::dead_tired
const CHARGER: &str = "hand_crank_charger";
const CHARGER_AMOUNT: u32 = 2; // BN `charge_amount` of the charger
const SCAN_MINUTE_MOVES: u32 = 6_000; // 1 minute

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CrankNotes {
    last_step: u32,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScanNotes {
    reader: u64,
    last_minute: u32,
}

fn crank_capacity(world: &World<'_>, id: u64) -> Option<(u32, u32)> {
    let it = world.instance(id)?;
    if it.position.is_some() {
        return None;
    }
    let def = world.item_definition(it.kind)?;
    if let Some(cell) = def.battery {
        if !cell.rechargeable {
            return None;
        }
        let level = world.battery(id).map_or(0, |b| b.charges);
        return Some((level, cell.capacity));
    }
    if (def.id == "hand_crank_charger" || def.flags.contains("RECHARGE")) && def.tool_capacity > 0 {
        let level = world.tool_charges(id).unwrap_or(0);
        return Some((level, def.tool_capacity));
    }
    None
}

/// What one crank order fills.
struct Crank {
    cell: u64,
    level: u32,
    capacity: u32,
    /// Charges for each interval.
    amount: u32,
}

fn too_tired(world: &World<'_>) -> bool {
    let needs = world.needs.as_ref();
    needs.is_some_and(|needs| needs.fatigue >= CRANK_FATIGUE_LIMIT)
}

/// The charger as BN's `hand_crank_actor`: it fills the cell inside it. As
/// for every other tool of CRT, a loose carried cell serves too.
fn charger(world: &World<'_>, id: u64) -> bool {
    let kind = world.instance(id).filter(|it| it.position.is_none());
    kind.is_some_and(|it| world.item_id(it.kind) == CHARGER)
}

/// The cells that a charger can fill: its own ones, else the carried ones.
fn charger_cells(world: &World<'_>, id: u64) -> Vec<Crank> {
    let state = |cell: u64| {
        let level = world.battery(cell).filter(|it| it.rechargeable)?;
        Some(Crank {
            cell,
            level: level.charges,
            capacity: level.capacity,
            amount: CHARGER_AMOUNT,
        })
    };
    let inner: Vec<_> = world.inner_cells(id).filter_map(|c| state(c.0)).collect();
    if !inner.is_empty() {
        return inner;
    }
    let mut loose: Vec<_> = world
        .instances()
        .filter(|it| it.position.is_none() && world.tool_takes(id, it.kind))
        .map(|it| it.id)
        .collect();
    loose.sort_unstable();
    loose.into_iter().filter_map(state).collect()
}

/// The cell that this order fills now. A full one only if no other is left.
fn crank(world: &World<'_>, id: u64) -> Option<Crank> {
    if charger(world, id) {
        let mut cells = charger_cells(world, id);
        let open = cells.iter().position(|it| it.level < it.capacity);
        return (!cells.is_empty()).then(|| cells.swap_remove(open.unwrap_or(0)));
    }
    // Older campaigns recorded the cell or rechargeable tool itself as
    // the work target, including in paused jobs and replay commands.
    if world.in_wave(gates::ITEMS_HAND_CRANK_CHARGER) {
        return None;
    }
    let (level, capacity) = crank_capacity(world, id)?;
    Some(Crank {
        cell: id,
        level,
        capacity,
        amount: 1,
    })
}

impl World<'_> {
    /// The type of the cell that a hand-crank charger fills now, and whether
    /// it is full.
    pub fn crank_cell(&self, id: u64) -> Option<(Item, bool)> {
        let it = crank(self, id).filter(|_| charger(self, id))?;
        let cell = self.instance(it.cell);
        let cell = cell.or_else(|| self.nested_instance(it.cell))?;
        Some((cell.kind, it.level >= it.capacity))
    }
}

fn scanned_var_key(book_id: &str) -> String {
    format!("scanned_book:{book_id}")
}

fn reader_has_book_key(world: &World<'_>, reader_id: u64, key: &str) -> bool {
    world
        .item_state(reader_id)
        .is_some_and(|s| s.vars.contains_key(key))
}

fn reader_has_book(world: &World<'_>, reader_id: u64, book_id: &str) -> bool {
    reader_has_book_key(world, reader_id, &scanned_var_key(book_id))
}

fn reader_cost(world: &World<'_>, reader_id: u64) -> u32 {
    world
        .instance(reader_id)
        .and_then(|r| world.item_definition(r.kind))
        .map_or(0, |d| d.charges_per_use)
}

fn is_valid_reader_key(world: &World<'_>, reader_id: u64, key: &str, require_power: bool) -> bool {
    let Some(r) = world.instance(reader_id).filter(|i| i.position.is_none()) else {
        return false;
    };
    let Some(def) = world.item_definition(r.kind) else {
        return false;
    };
    if !def.flags.contains("DIGITAL_STORAGE") || reader_has_book_key(world, reader_id, key) {
        return false;
    }
    if !require_power {
        return true;
    }
    let cost = def.charges_per_use;
    cost == 0 || world.power(reader_id).is_some_and(|(_, c)| c >= cost)
}

fn is_valid_reader(world: &World<'_>, reader_id: u64, book_id: &str, require_power: bool) -> bool {
    is_valid_reader_key(world, reader_id, &scanned_var_key(book_id), require_power)
}

fn find_powered_reader(world: &World<'_>, book_id: &str) -> Option<u64> {
    let key = scanned_var_key(book_id);
    world
        .instances()
        .find(|it| is_valid_reader_key(world, it.id, &key, true))
        .map(|it| it.id)
}

fn parse_crank(value: &Value) -> Result<CrankNotes> {
    if value.is_null() {
        return Ok(CrankNotes::default());
    }
    serde_json::from_value(value.clone()).context("invalid hand crank notes")
}

fn parse_scan(value: &Value) -> Result<ScanNotes> {
    serde_json::from_value(value.clone()).context("invalid book scan notes")
}

/// BN `ACT_HAND_CRANK`: turn the charger every 144 seconds to fill a
/// compatible cell. Stop when the cell is full or the worker is exhausted.
pub(in crate::world) const HAND_CRANK: Job = Job {
    id: "hand_crank",
    wave: gates::MISC_ACTIVITIES,
    name: ("손 발전기", "Hand crank"),
    activities: &[Activity {
        id: "ACT_HAND_CRANK",
        read: |_, worker, saved| {
            let item = saved.row["targets"]
                .get(0)
                .and_then(saved.item)
                .context("missing hand crank item")?;
            Ok(Resumed {
                order: Order {
                    worker,
                    target: Target::Item(item),
                    pick: String::new(),
                    tool: None,
                    answer: Answer::None,
                },
                notes: json!(CrankNotes::default()),
            })
        },
    }],
    tools: &[],
    interruption: Interruption::Resume,
    choices: |world, worker, target| {
        if worker != Worker::Survivor {
            return Vec::new();
        }
        match *target {
            Target::Item(id)
                if charger(world, id)
                    || crank(world, id).is_some_and(|it| it.level < it.capacity) =>
            {
                vec![Choice::default()]
            }
            _ => Vec::new(),
        }
    },
    plan: |world, order| {
        let Target::Item(id) = order.target else {
            return Err(Words::new(
                "충전할 물건이 아닙니다.",
                "Not a rechargeable item.",
            ));
        };
        if world.oxygen().is_some() {
            return Err(Words::new(
                "수중에서 작동할 정도로 방수 성능이 뛰어나지는 않습니다.",
                "It's not waterproof enough to work underwater.",
            ));
        }
        if too_tired(world) {
            return Err(Words::new(
                "크랭크질을 계속하기에는 너무 지쳤습니다.",
                "You're too exhausted to keep cranking.",
            ));
        }
        let Some(it) = crank(world, id) else {
            return Err(if charger(world, id) {
                Words::new(
                    "재충전 가능한 배터리가 필요합니다.",
                    "You need a rechargeable battery cell to charge.",
                )
            } else {
                Words::new("충전할 수 없는 물건입니다.", "This item cannot be charged.")
            });
        };
        if it.level >= it.capacity {
            return Err(Words::new(
                "이미 가득 찼습니다.",
                "The battery is already fully charged.",
            ));
        }
        let steps = (it.capacity - it.level).div_ceil(it.amount);
        Ok(Plan {
            moves: steps.saturating_mul(CRANK_INTERVAL_MOVES),
            note: None,
        })
    },
    ready: |world, work| {
        let Target::Item(id) = work.order.target else {
            return Err(Words::new("충전 대상이 없습니다.", "Missing crank target."));
        };
        if world.oxygen().is_some() {
            return Err(Words::new(
                "수중에서 작동할 정도로 방수 성능이 뛰어나지는 않습니다.",
                "It's not waterproof enough to work underwater.",
            ));
        }
        let Some(it) = crank(world, id) else {
            return Err(Words::new(
                "물건을 더 이상 들고 있지 않습니다.",
                "You no longer carry the item.",
            ));
        };
        if work.worked < work.total && it.level >= it.capacity {
            return Err(Words::new(
                "이미 가득 찼습니다.",
                "The battery is already fully charged.",
            ));
        }
        Ok(())
    },
    pace: |world, work| world.activity_pace("ACT_HAND_CRANK", work.order.worker),
    turn: |world, work| {
        let Target::Item(id) = work.order.target else {
            anyhow::bail!("hand crank target must be an item");
        };
        let mut notes = parse_crank(&work.notes)?;
        let step = work.worked / CRANK_INTERVAL_MOVES;
        if step > notes.last_step {
            notes.last_step = step;
            work.notes = serde_json::to_value(&notes)?;
            if let Some(needs) = world.needs.as_mut() {
                needs.fatigue = needs.fatigue.saturating_add(1);
            }
            if let Some(survivor) = world.survivor.as_mut() {
                survivor.stamina = survivor.stamina.saturating_sub(36);
            }
            if let Some(it) = crank(world, id) {
                let after = (it.level + it.amount).min(it.capacity);
                world.set_cell_level(it.cell, after);
                if after >= it.capacity {
                    return Ok(Flow::Done);
                }
            }
        }
        if too_tired(world) {
            return Ok(Flow::Done);
        }
        Ok(Flow::Go)
    },
    finish: |world, work| {
        let with_charger = matches!(work.order.target, Target::Item(id) if charger(world, id));
        let said = if !with_charger {
            Words::new("충전을 마쳤습니다.", "You finish charging the battery.")
        } else if too_tired(world) {
            Words::new(
                "크랭크질을 계속하기에는 너무 지쳤습니다.",
                "You're too exhausted to keep cranking.",
            )
        } else {
            Words::new(
                "배터리를 완전히 충전했습니다.",
                "You've charged the battery completely.",
            )
        };
        Ok(Finish {
            said: vec![said],
            next: None,
        })
    },
    check: |_, work| {
        let _ = parse_crank(&work.notes)?;
        Ok(())
    },
    ..Job::PLAIN
};

/// BN `ACT_SCAN_BOOK`: photographs a carried book onto a powered
/// `DIGITAL_STORAGE` reader, spending reader power once per minute and storing
/// `scanned_book:<id>` on the reader's `NativeItemState::vars`.
pub(in crate::world) const SCAN_BOOK: Job = Job {
    vehicle: |_| None,
    id: "scan_book",
    wave: gates::MISC_ACTIVITIES,
    name: ("책 스캔", "Scan book"),
    activities: &[Activity {
        id: "ACT_SCAN_BOOK",
        read: |_, worker, saved| {
            let reader = saved.row["targets"]
                .get(0)
                .and_then(saved.item)
                .context("missing scan reader")?;
            let book = saved.row["targets"]
                .get(1)
                .and_then(saved.item)
                .context("missing scan book")?;
            Ok(Resumed {
                order: Order {
                    worker,
                    target: Target::Item(book),
                    pick: String::new(),
                    tool: Some(reader),
                    answer: Answer::None,
                },
                notes: json!(ScanNotes {
                    reader,
                    last_minute: 0,
                }),
            })
        },
    }],
    tools: &[],
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        if worker != Worker::Survivor {
            return Vec::new();
        }
        let Target::Item(book_id) = *target else {
            return Vec::new();
        };
        let Some(it) = world.instance(book_id).filter(|i| i.position.is_none()) else {
            return Vec::new();
        };
        let Some(def) = world.item_definition(it.kind) else {
            return Vec::new();
        };
        if def.kind != "BOOK" || def.flags.contains("DIGITAL") {
            return Vec::new();
        }
        if find_powered_reader(world, &def.id).is_none() {
            return Vec::new();
        }
        vec![Choice::default()]
    },
    plan: |world, order| {
        let Target::Item(book_id) = order.target else {
            return Err(Words::new("책이 아닙니다.", "Not a book."));
        };
        let Some(it) = world.instance(book_id).filter(|i| i.position.is_none()) else {
            return Err(Words::new(
                "물리 형태의 읽을거리가 있어야 스캔할 수 있습니다.",
                "You need physical reading material to scan.",
            ));
        };
        let Some(def) = world.item_definition(it.kind) else {
            return Err(Words::new("알 수 없는 책입니다.", "Unknown book."));
        };
        if def.kind != "BOOK" || def.flags.contains("DIGITAL") {
            return Err(Words::new(
                "실물 책만 스캔할 수 있습니다.",
                "Only physical books can be scanned.",
            ));
        }
        let reader_id = match order.tool {
            Some(id) => {
                if reader_has_book(world, id, &def.id) {
                    return Err(Words::new(
                        "이 판본은 이미 리더기에 포함되어 있습니다.",
                        "This copy is already installed on the reader.",
                    ));
                }
                if !is_valid_reader(world, id, &def.id, true) {
                    return Err(Words::new(
                        "전력이 공급되는 리더기가 있어야 스캔할 수 있습니다.",
                        "You need a powered reader to scan.",
                    ));
                }
                id
            }
            None => match find_powered_reader(world, &def.id) {
                Some(id) => id,
                None => {
                    return Err(Words::new(
                        "전력이 공급되는 리더기가 있어야 스캔할 수 있습니다.",
                        "You need a powered reader to scan.",
                    ));
                }
            },
        };
        if reader_has_book(world, reader_id, &def.id) {
            return Err(Words::new(
                "이 판본은 이미 리더기에 포함되어 있습니다.",
                "This copy is already installed on the reader.",
            ));
        }
        let minutes = (def.volume_ml / 50).max(1) as u32;
        Ok(Plan {
            moves: minutes * SCAN_MINUTE_MOVES,
            note: None,
        })
    },
    start: |world, work| {
        let Target::Item(book_id) = work.order.target else {
            anyhow::bail!("scan target must be a book");
        };
        let it = world.instance(book_id).context("missing book")?;
        let def = world.item_definition(it.kind).context("missing book def")?;
        let reader = work
            .order
            .tool
            .or_else(|| find_powered_reader(world, &def.id))
            .context("missing powered reader")?;
        work.notes = serde_json::to_value(ScanNotes {
            reader,
            last_minute: 0,
        })?;
        Ok(())
    },
    ready: |world, work| {
        let Target::Item(book_id) = work.order.target else {
            return Err(Words::new("책이 없습니다.", "Missing book."));
        };
        let notes =
            parse_scan(&work.notes).map_err(|_| Words::new("손상된 기록", "Invalid notes"))?;
        let Some(it) = world.instance(book_id).filter(|i| i.position.is_none()) else {
            return Err(Words::new(
                "물리 형태의 읽을거리가 있어야 스캔할 수 있습니다.",
                "You need physical reading material to scan.",
            ));
        };
        let Some(def) = world.item_definition(it.kind) else {
            return Err(Words::new("알 수 없는 책입니다.", "Unknown book."));
        };
        if def.kind != "BOOK" || def.flags.contains("DIGITAL") {
            return Err(Words::new(
                "실물 책만 스캔할 수 있습니다.",
                "Only physical books can be scanned.",
            ));
        }
        if !is_valid_reader(world, notes.reader, &def.id, work.worked < work.total) {
            return Err(Words::new(
                "책이나 전력 있는 리더가 없습니다.",
                "You need the book and a powered reader.",
            ));
        }
        Ok(())
    },
    pace: |world, work| world.activity_pace("ACT_SCAN_BOOK", work.order.worker),
    turn: |world, work| {
        let mut notes = parse_scan(&work.notes)?;
        let minute = work.worked / SCAN_MINUTE_MOVES;
        if minute > notes.last_minute {
            notes.last_minute = minute;
            work.notes = serde_json::to_value(&notes)?;
            let cost = reader_cost(world, notes.reader);
            if cost > 0 {
                let Some((holder, level)) = world.power(notes.reader) else {
                    return Ok(Flow::Stop(Words::new(
                        "전력이 부족합니다.",
                        "The reader is out of power.",
                    )));
                };
                if level < cost || !world.drain(holder, cost) {
                    return Ok(Flow::Stop(Words::new(
                        "전력이 부족합니다.",
                        "The reader is out of power.",
                    )));
                }
            }
        }
        Ok(Flow::Go)
    },
    finish: |world, work| {
        let Target::Item(book_id) = work.order.target else {
            anyhow::bail!("scan target must be a book");
        };
        let notes = parse_scan(&work.notes)?;
        let it = world.instance(book_id).context("missing book")?;
        let book_type = world.item_id(it.kind).to_owned();
        let key = scanned_var_key(&book_type);
        world.update_item_state(notes.reader, |state| {
            state.vars.insert(key, "1".to_owned());
        })?;
        Ok(Finish {
            said: vec![Words::new(
                "책을 기기에 스캔하여 저장했습니다.",
                "You save a digital copy of the book on your reader.",
            )],
            next: None,
        })
    },
    check: |world, work| {
        let notes = parse_scan(&work.notes)?;
        anyhow::ensure!(
            (1..=world.items.last_id).contains(&notes.reader),
            "unknown scan reader item id"
        );
        Ok(())
    },
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, MapSpec, Point, Wave};

    const HOME: Point = Point { x: 1, y: 1 };

    fn yard() -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": vec!["..."; 3], "fill_ter": "t_floor"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w
    }

    fn charge(w: &mut World<'_>, id: u64, added: u32, capacity: u32) {
        let level = w.battery(id).map_or(0, |cell| cell.charges);
        w.set_cell_level(id, (level + added).min(capacity));
    }

    /// Rechargeable cells and tools cannot generate power. Check both
    /// direct orders and the nearby menu before and after adding a charger.
    #[test]
    fn only_the_charger_offers_hand_crank_work() {
        let mut w = yard();
        for kind in [
            "light_battery_cell",
            "light_disposable_cell",
            "smart_phone",
            "elec_jackhammer",
        ] {
            let id = w
                .give_starting_item(data().item_kind(kind).unwrap())
                .unwrap();
            let order = Order {
                worker: Worker::Survivor,
                target: Target::Item(id),
                pick: String::new(),
                tool: None,
                answer: Answer::None,
            };
            let error = w.start_work("hand_crank", order, 60_000).unwrap_err();
            assert_eq!(
                error.to_string(),
                "the job has no such choice here",
                "{kind}"
            );
        }
        let offers = |w: &World<'_>| {
            w.nearby_offers()
                .into_iter()
                .filter(|offer| offer.job.id == "hand_crank")
                .map(|offer| offer.order.target)
                .collect::<Vec<_>>()
        };
        assert!(offers(&w).is_empty());
        assert_eq!(w.elapsed_moves(), 0);
        let charger = w
            .give_starting_item(data().item_kind(CHARGER).unwrap())
            .unwrap();
        assert_eq!(offers(&w), [Target::Item(charger)]);
    }

    /// Crank a charger with a cell one charge below capacity to check
    /// fatigue, exhaustion, the final partial charge and checkpoint restore.
    #[test]
    fn hand_crank_charges_tool_spends_fatigue_and_stops_when_full() {
        let mut w = yard();
        let charger = w
            .give_starting_item(data().item_kind(CHARGER).unwrap())
            .unwrap();
        let cell_kind = data().item_kind("light_battery_cell").unwrap();
        let cell = w.give_starting_item(cell_kind).unwrap();
        let (cur, cap) = crank_capacity(&w, cell).unwrap();
        if cur >= cap {
            w.drain(cell, 1);
        } else if cap - cur > 1 {
            charge(&mut w, cell, cap - cur - 1, cap);
        }
        assert_eq!(crank_capacity(&w, cell), Some((cap - 1, cap)));

        let order = Order {
            worker: Worker::Survivor,
            target: Target::Item(charger),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        let plan = (HAND_CRANK.plan)(&w, &order).unwrap();
        assert_eq!(plan.moves, CRANK_INTERVAL_MOVES);
        let mut work = Work::new(&w, &HAND_CRANK, order, &plan);
        work.worked = CRANK_INTERVAL_MOVES;
        let flow = (HAND_CRANK.turn)(&mut w, &mut work).unwrap();
        assert_eq!(flow, Flow::Done);
        assert_eq!(crank_capacity(&w, cell), Some((cap, cap)));
        assert_eq!(w.needs.as_ref().unwrap().fatigue, 1);

        // Non-rechargeable disposable battery or plain tool is refused.
        if let Some(disp) = data()
            .item_definitions()
            .find(|d| d.battery.is_some_and(|b| !b.rechargeable))
        {
            let disp_kind = data().item_kind(&disp.id).unwrap();
            let disp_item = w.give_starting_item(disp_kind).unwrap();
            assert_eq!(crank_capacity(&w, disp_item), None);
        }
        let lighter_kind = data().item_kind("lighter").unwrap();
        let lighter = w.give_starting_item(lighter_kind).unwrap();
        assert_eq!(crank_capacity(&w, lighter), None);

        // Exhaustion refuses starting.
        w.drain(cell, cap);
        w.needs.as_mut().unwrap().fatigue = CRANK_FATIGUE_LIMIT;
        let order2 = Order {
            worker: Worker::Survivor,
            target: Target::Item(charger),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        assert!((HAND_CRANK.plan)(&w, &order2).is_err());

        // Start via start_work and verify snapshot round-trip, then finish
        // end-to-end when the final charge brings the cell to `cap`.
        w.needs.as_mut().unwrap().fatigue = 0;
        w.drain(cell, cap);
        charge(&mut w, cell, cap - 1, cap);
        let mut restored = w.clone();
        let report = w
            .start_work("hand_crank", order2, CRANK_INTERVAL_MOVES)
            .unwrap();
        assert_eq!(report.end, super::super::WorkEnd::Finished);
        assert_eq!(crank_capacity(&w, cell), Some((cap, cap)));
        assert!(w.current_work().is_none());
        let snap = w.snapshot().unwrap();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(crank_capacity(&restored, cell), Some((cap, cap)));
        assert!(restored.current_work().is_none());
    }

    /// What: a hand-crank charger fills the cell inside it, else a loose one
    /// that fits, by 2 charges in 144 s. Why: BN's `hand_crank_actor`. How:
    /// ask without a cell, with one of a wrong size, then crank a loose cell
    /// that misses three charges.
    #[test]
    fn a_charger_fills_a_cell_that_fits() {
        let mut w = yard();
        let give = |w: &mut World<'static>, id: &str| {
            let kind = data().item_kind(id).unwrap();
            w.give_starting_item(kind).unwrap()
        };
        let charger = give(&mut w, CHARGER);
        let order = || Order {
            worker: Worker::Survivor,
            target: Target::Item(charger),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        let refusal = (HAND_CRANK.plan)(&w, &order()).unwrap_err();
        assert_eq!(
            refusal.en,
            "You need a rechargeable battery cell to charge."
        );
        give(&mut w, "medium_battery_cell");
        assert_eq!(w.crank_cell(charger), None);
        let cell = give(&mut w, "light_battery_cell");
        let capacity = w.battery(cell).unwrap().capacity;
        w.set_cell_level(cell, capacity);
        let kind = w.instance(cell).unwrap().kind;
        assert_eq!(w.crank_cell(charger), Some((kind, true)));
        assert!((HAND_CRANK.plan)(&w, &order()).is_err());
        w.set_cell_level(cell, capacity - 3);
        assert_eq!(w.crank_cell(charger), Some((kind, false)));
        let plan = (HAND_CRANK.plan)(&w, &order()).unwrap();
        assert_eq!(plan.moves, 2 * CRANK_INTERVAL_MOVES);
        let report = w.start_work("hand_crank", order(), u32::MAX).unwrap();
        assert_eq!(report.end, super::super::WorkEnd::Finished);
        assert_eq!(w.battery(cell).unwrap().charges, capacity);
        assert!(w.needs.as_ref().unwrap().fatigue >= 2);
    }

    /// Checks that `SCAN_BOOK` requires a powered `DIGITAL_STORAGE` reader,
    /// spends power per minute, survives snapshot round-trip, saves
    /// `scanned_book:<id>` on the reader, and refuses duplicate scans.
    #[test]
    fn scan_book_requires_powered_reader_and_records_copy_across_resume() {
        let mut w = yard();
        let book_id = data()
            .item_definitions()
            .find(|d| d.kind == "BOOK" && !d.flags.contains("DIGITAL"))
            .expect("physical book")
            .id
            .clone();
        let book_kind = data().item_kind(&book_id).unwrap();
        let reader_kind = data().item_kind("camera").unwrap();
        let cell_kind = data().item_kind("light_battery_cell").unwrap();
        let book = w.give_starting_item(book_kind).unwrap();
        let reader = w.give_starting_item(reader_kind).unwrap();
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Item(book),
            pick: String::new(),
            tool: Some(reader),
            answer: Answer::None,
        };
        assert!((SCAN_BOOK.plan)(&w, &order).is_err());

        let cell = w.give_starting_item(cell_kind).unwrap();
        let (_, cap) = crank_capacity(&w, cell).unwrap();
        charge(&mut w, cell, 20, cap);
        let plan = (SCAN_BOOK.plan)(&w, &order).unwrap();
        assert!(plan.moves >= SCAN_MINUTE_MOVES);

        // Verify SCAN_BOOK completes cleanly via start_work when the reader
        // starts with exact power (reaching 0 on the final minute).
        let mut exact = yard();
        let exact_book = exact.give_starting_item(book_kind).unwrap();
        let exact_reader = exact.give_starting_item(reader_kind).unwrap();
        let exact_cell = exact.give_starting_item(cell_kind).unwrap();
        let (_, exact_cap) = crank_capacity(&exact, exact_cell).unwrap();
        let cost = reader_cost(&exact, exact_reader);
        let minutes = plan.moves / SCAN_MINUTE_MOVES;
        let needed = cost.saturating_mul(minutes);
        if let Some(level) = exact.battery(exact_cell).map(|b| b.charges) {
            if level > needed {
                exact.drain(exact_cell, level - needed);
            } else if needed > level {
                charge(&mut exact, exact_cell, needed - level, exact_cap);
            }
        }
        let exact_order = Order {
            worker: Worker::Survivor,
            target: Target::Item(exact_book),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        };
        let report = exact
            .start_work("scan_book", exact_order, plan.moves.saturating_mul(4))
            .unwrap();
        assert_eq!(report.end, super::super::WorkEnd::Finished);
        assert!(reader_has_book(&exact, exact_reader, &book_id));
        assert!(exact.current_work().is_none());

        // Start via start_work (with tool: None since SCAN_BOOK has no declared Tool list)
        // and verify full World snapshot/restore.
        let mut restored = w.clone();
        let start_order = Order {
            tool: None,
            ..order.clone()
        };
        w.start_work("scan_book", start_order, SCAN_MINUTE_MOVES / 2)
            .unwrap();
        let snap = w.snapshot().unwrap();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();

        let mut work = Work::new(&restored, &SCAN_BOOK, order.clone(), &plan);
        (SCAN_BOOK.start)(&mut restored, &mut work).unwrap();
        work.worked = SCAN_MINUTE_MOVES;
        assert_eq!(
            (SCAN_BOOK.turn)(&mut restored, &mut work).unwrap(),
            Flow::Go
        );
        (SCAN_BOOK.check)(&restored, &work).unwrap();
        // Unknown reader id rejected by check.
        let mut bad = work.clone();
        bad.notes = json!(ScanNotes {
            reader: u64::MAX,
            last_minute: 0,
        });
        assert!((SCAN_BOOK.check)(&restored, &bad).is_err());

        (SCAN_BOOK.finish)(&mut restored, &mut work).unwrap();
        assert!(reader_has_book(&restored, reader, &book_id));
        assert!((SCAN_BOOK.plan)(&restored, &order).is_err());
    }

    /// What: `find_powered_reader` skips readers that lack power or already hold
    /// `scanned_book:<id>` and returns the next valid powered reader.
    /// Why: `[SAFE-9]` hoists the formatted var key out of the reader scan loop.
    /// How: carry two cameras (first already marked scanned) and power both;
    /// verify the second camera is picked, then mark it scanned and expect `None`.
    #[test]
    fn find_powered_reader_skips_scanned_and_unpowered_readers() {
        let mut w = yard();
        let book_id = "manual_test";
        let reader_kind = data().item_kind("camera").unwrap();
        let cell_kind = data().item_kind("light_battery_cell").unwrap();
        let first = w.give_starting_item(reader_kind).unwrap();
        let second = w.give_starting_item(reader_kind).unwrap();
        // Without power, neither reader is eligible.
        assert_eq!(find_powered_reader(&w, book_id), None);

        let cell = w.give_starting_item(cell_kind).unwrap();
        let (_, cap) = crank_capacity(&w, cell).unwrap();
        charge(&mut w, cell, 20, cap);
        assert_eq!(find_powered_reader(&w, book_id), Some(first));

        // Mark first reader as already holding the book; second must be chosen.
        w.update_item_state(first, |state| {
            state.vars.insert(scanned_var_key(book_id), "1".into());
        })
        .unwrap();
        assert_eq!(find_powered_reader(&w, book_id), Some(second));

        // Once both readers have the book, no reader matches.
        w.update_item_state(second, |state| {
            state.vars.insert(scanned_var_key(book_id), "1".into());
        })
        .unwrap();
        assert_eq!(find_powered_reader(&w, book_id), None);
    }
}
