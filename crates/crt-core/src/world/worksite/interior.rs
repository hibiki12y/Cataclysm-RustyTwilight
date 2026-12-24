//! Interior site interactions (`src/iexamine.cpp`): curtains, door peephole,
//! light switches, readable/writable signs, and slot machines. Every rule is
//! strictly gated on [`gates::W_INTERIOR`].

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::{
    random::Random,
    world::{
        features::subsystem::Subsystem,
        gates,
        work::{Finish, Interruption, Job, Order, Plan, Target, Words, Work, Worker},
        World,
    },
    Point,
};

const MAX_SIGN_BYTES: usize = 256;
const CURTAIN_TEAR_MOVES: u32 = 1000;
const SLOT_PRICE_CENTS: i64 = 1000;
const SLOT_SALT: u64 = 0x736c_6f74_6d61_6368;

/// Player-written sign text per visited zone and square coordinate `"x,y"`.
/// Stored via `features::subsystems!` so empty state is omitted from snapshots
/// and released saves stay unchanged.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Signs {
    entries: BTreeMap<String, BTreeMap<String, String>>,
}

impl Signs {
    fn key(p: Point) -> String {
        format!("{},{}", p.x, p.y)
    }

    fn parse_key(k: &str) -> Result<Point> {
        let (x, y) = k.split_once(',').context("invalid sign coordinate")?;
        Ok(Point {
            x: x.parse().context("invalid sign x")?,
            y: y.parse().context("invalid sign y")?,
        })
    }

    fn get(&self, zone: &str, p: Point) -> Option<&str> {
        self.entries
            .get(zone)
            .and_then(|m| m.get(&Self::key(p)))
            .map(String::as_str)
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl Subsystem for Signs {
    fn wave() -> u16 {
        gates::W_INTERIOR
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(
            world.in_wave(gates::W_INTERIOR),
            "sign text is not active in this wave"
        );
        ensure!(!self.entries.is_empty(), "empty signs record");
        for (zone, map) in &self.entries {
            ensure!(!zone.is_empty(), "empty sign zone");
            ensure!(
                zone == world.active_zone() || world.zones.parked.contains_key(zone),
                "unknown sign zone"
            );
            ensure!(!map.is_empty(), "empty sign zone map");
            let on_active = zone == world.active_zone();
            for (coord, text) in map {
                let p = Self::parse_key(coord)?;
                if on_active {
                    ensure!(world.map.at(p).is_some(), "sign coordinate out of bounds");
                }
                ensure!(
                    !text.is_empty()
                        && text.len() <= MAX_SIGN_BYTES
                        && !text.chars().any(char::is_control),
                    "invalid sign text"
                );
            }
        }
        Ok(())
    }
}

fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

fn is_adjacent(a: Point, b: Point) -> bool {
    a != b && a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1
}

fn square_of(target: &Target) -> Option<Point> {
    match *target {
        Target::Square(p) => Some(p),
        _ => None,
    }
}

fn is_curtain_terrain(ter: &crate::Definition) -> bool {
    ter.id == "t_curtains"
        || ter.id == "t_window_curtains"
        || ter.flags.contains("BARRICADABLE_WINDOW_CURTAINS")
        || ter.close.as_deref() == Some("t_curtains")
}

fn toggled_light_id(id: &str) -> Option<&'static str> {
    Some(match id {
        "f_light_switch" => "f_light_switch_on",
        "f_light_switch_on" => "f_light_switch",
        "f_olight_off" => "f_olight_on",
        "f_olight_on" => "f_olight_off",
        "f_olight_nogrid_off" => "f_olight_nogrid",
        "f_olight_nogrid" => "f_olight_nogrid_off",
        _ => return None,
    })
}

fn curtain_target(w: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    if worker != Worker::Survivor || !w.in_wave(gates::W_INTERIOR) {
        return None;
    }
    let p = square_of(target)?;
    if !is_adjacent(w.player, p) {
        return None;
    }
    let cell = w.map.at(p)?;
    is_curtain_terrain(cell.terrain).then_some(p)
}

fn peephole_target(w: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    if worker != Worker::Survivor || !w.in_wave(gates::W_INTERIOR) {
        return None;
    }
    let p = square_of(target)?;
    if !is_adjacent(w.player, p) || w.map.outdoors(w.player) {
        return None;
    }
    let cell = w.map.at(p)?;
    let is_door = cell.terrain.flags.contains("DOOR") || cell.terrain.open.is_some();
    (is_door && cell.terrain.id != "t_door_o").then_some(p)
}

fn only_if(ok: bool) -> Vec<crate::world::work::Choice> {
    super::pry::only(ok)
}

/// Peek through closed curtains without tearing them down (`src/iexamine.cpp:5410`).
pub(super) const CURTAIN_PEEK: Job = Job {
    id: "curtain_peek",
    wave: gates::W_INTERIOR,
    name: ("커튼 너머 엿보기", "Peek through curtains"),
    interruption: Interruption::Restart,
    choices: |w, worker, target| only_if(curtain_target(w, worker, target).is_some()),
    plan: |w, order: &Order| {
        curtain_target(w, order.worker, &order.target)
            .ok_or_else(|| words("엿볼 커튼이 없습니다.", "No curtains to peek through."))?;
        Ok(Plan {
            moves: 100,
            note: None,
        })
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let p = curtain_target(w, work.order.worker, &work.order.target)
            .context("no curtains to peek through")?;
        w.peek_through(p)?;
        Ok(Finish {
            said: vec![words(
                "커튼 사이로 조심스럽게 밖을 내다봅니다.",
                "You carefully peek through the curtains.",
            )],
            next: None,
        })
    },
    check: |_, _| Ok(()),
    ..Job::PLAIN
};

/// Tear down curtains (`src/iexamine.cpp:5414-5425`), replacing the terrain
/// and dropping 4 nails, 2 sheets, 1 stick, and 1 string_36.
pub(super) const CURTAIN_TEAR: Job = Job {
    id: "curtain_tear",
    wave: gates::W_INTERIOR,
    name: ("커튼 떼어내기", "Tear down curtains"),
    interruption: Interruption::Restart,
    choices: |w, worker, target| only_if(curtain_target(w, worker, target).is_some()),
    plan: |w, order: &Order| {
        curtain_target(w, order.worker, &order.target)
            .ok_or_else(|| words("떼어낼 커튼이 없습니다.", "No curtains to tear down."))?;
        Ok(Plan {
            moves: CURTAIN_TEAR_MOVES,
            note: None,
        })
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let p = curtain_target(w, work.order.worker, &work.order.target)
            .context("no curtains to tear down")?;
        w.tear_down_curtains(p)?;
        Ok(Finish {
            said: vec![words(
                "창틀에서 커튼과 커튼봉을 떼어냈습니다.",
                "You tear the curtains and curtain rod off the windowframe.",
            )],
            next: None,
        })
    },
    check: |_, _| Ok(()),
    ..Job::PLAIN
};

/// Peek through a closed door peephole without opening the door (`src/iexamine.cpp:2079`).
pub(super) const PEEPHOLE: Job = Job {
    id: "door_peephole",
    wave: gates::W_INTERIOR,
    name: ("엿보기 구멍으로 보기", "Peek through peephole"),
    interruption: Interruption::Restart,
    choices: |w, worker, target| only_if(peephole_target(w, worker, target).is_some()),
    plan: |w, order: &Order| {
        peephole_target(w, order.worker, &order.target)
            .ok_or_else(|| words("엿볼 수 있는 문이 아닙니다.", "Cannot peek through here."))?;
        Ok(Plan {
            moves: 100,
            note: None,
        })
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let p = peephole_target(w, work.order.worker, &work.order.target)
            .context("cannot peek through door")?;
        w.peek_through(p)?;
        Ok(Finish {
            said: vec![words(
                "엿보기 구멍으로 건너편을 살핍니다.",
                "You peek through the peephole.",
            )],
            next: None,
        })
    },
    check: |_, _| Ok(()),
    ..Job::PLAIN
};

impl<'a> World<'a> {
    /// Open or close a window with curtains, refreshing sight/lighting.
    pub fn toggle_curtains(&mut self, p: Point) -> Result<()> {
        ensure!(
            self.in_wave(gates::W_INTERIOR),
            "interior rules are not active in this wave"
        );
        ensure!(is_adjacent(self.player, p), "not adjacent to curtains");
        let cell = self.map.at(p).context("invalid tile")?;
        ensure!(
            is_curtain_terrain(cell.terrain),
            "tile is not a window with curtains"
        );
        let next_id = match cell.terrain.id.as_str() {
            "t_curtains" => "t_window_domestic".to_owned(),
            "t_window_domestic" => "t_curtains".to_owned(),
            _ => {
                if let Some(open) = cell
                    .terrain
                    .open
                    .as_deref()
                    .filter(|&id| id != cell.terrain.id)
                {
                    open.to_owned()
                } else if let Some(close) = cell
                    .terrain
                    .close
                    .as_deref()
                    .filter(|&id| id != cell.terrain.id)
                {
                    close.to_owned()
                } else {
                    anyhow::bail!("tile cannot toggle curtains");
                }
            }
        };
        let ter = self
            .map
            .catalog()
            .terrain(&next_id)
            .context("unknown curtain terrain")?;
        let mut updated = cell;
        updated.terrain = ter;
        self.set_site_tile(p, updated);
        self.refresh_senses();
        Ok(())
    }

    /// Tear down curtains at `p`, replacing the tile with `t_window_domestic`
    /// and dropping BN's `4` nails, `2` sheets, `1` stick, and `1` `string_36`.
    pub fn tear_down_curtains(&mut self, p: Point) -> Result<()> {
        ensure!(
            self.in_wave(gates::W_INTERIOR),
            "interior rules are not active in this wave"
        );
        ensure!(is_adjacent(self.player, p), "not adjacent to curtains");
        let cell = self.map.at(p).context("invalid tile")?;
        let is_curtain = cell.terrain.id == "t_curtains"
            || cell.terrain.flags.contains("BARRICADABLE_WINDOW_CURTAINS");
        ensure!(is_curtain, "no curtains at target square");
        let data = self.map.catalog();
        let next_ter = data
            .terrain("t_window_domestic")
            .context("missing t_window_domestic")?;
        let mut updated = cell;
        updated.terrain = next_ter;
        self.set_site_tile(p, updated);
        for (item_id, count) in [
            ("nail", 4_u16),
            ("sheet", 2_u16),
            ("stick", 1_u16),
            ("string_36", 1_u16),
        ] {
            if let Some(kind) = data.item_kind(item_id) {
                self.insert_items(kind, count, Some(self.player))?;
            }
        }
        self.refresh_senses();
        Ok(())
    }

    /// Flip all lights matching the switch's `L_OFF` / `L_ON` furniture flag on
    /// the active zone (`src/iexamine.cpp:1149-1159`), transforming each tile
    /// to its own paired furniture id and refreshing lighting.
    pub fn toggle_lights(&mut self, switch: Point) -> Result<usize> {
        ensure!(
            self.in_wave(gates::W_INTERIOR),
            "interior rules are not active in this wave"
        );
        ensure!(is_adjacent(self.player, switch), "not adjacent to switch");
        let cell = self.map.at(switch).context("invalid switch tile")?;
        let furn = cell.furniture.context("no light switch furniture here")?;
        let from_flag = if furn.flags.contains("L_OFF") {
            "L_OFF"
        } else if furn.flags.contains("L_ON") {
            "L_ON"
        } else {
            anyhow::bail!("furniture is not a light switch");
        };
        let w = self.map.width();
        let h = self.map.height();
        let mut updates = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let p = Point { x, y };
                if let Some(f) = self.map.at(p).and_then(|c| c.furniture) {
                    if f.flags.contains(from_flag) {
                        if let Some(next_id) = toggled_light_id(&f.id) {
                            updates.push((p, next_id));
                        }
                    }
                }
            }
        }
        let data = self.map.catalog();
        let mut count = 0_usize;
        for (p, next_id) in updates {
            let Some(next_furn) = data.furniture(next_id) else {
                continue;
            };
            if let Some(mut c) = self.map.at(p) {
                c.furniture = Some(next_furn);
                self.set_site_tile(p, c);
                count += 1;
            }
        }
        self.refresh_senses();
        Ok(count)
    }

    /// Read signage at `p`: player-written text first, then mapgen sign text.
    /// Returns `None` if the survivor is `ILLITERATE` or there is no text.
    pub fn read_sign(&self, p: Point) -> Option<String> {
        if !self.in_wave(gates::W_INTERIOR) || self.has_mutation("ILLITERATE") {
            return None;
        }
        if let Some(text) = self
            .features
            .signs
            .as_ref()
            .and_then(|s| s.get(self.active_zone(), p))
        {
            return Some(text.to_owned());
        }
        None
    }

    /// Write (or clear, when `text.trim().is_empty()`) player-authored sign
    /// text at adjacent tile `p`. Persists via `features.signs` (omitted when
    /// empty).
    pub fn write_sign(&mut self, p: Point, text: &str) -> Result<()> {
        ensure!(
            self.in_wave(gates::W_INTERIOR),
            "interior rules are not active in this wave"
        );
        ensure!(is_adjacent(self.player, p), "not adjacent to sign");
        ensure!(self.map.at(p).is_some(), "sign coordinate out of bounds");
        ensure!(
            !self.has_mutation("ILLITERATE"),
            "cannot write sign while illiterate"
        );
        let trimmed = text.trim();
        if trimmed.is_empty() {
            let zone = self.active_zone().to_owned();
            if let Some(signs) = self.features.signs.as_mut() {
                if let Some(map) = signs.entries.get_mut(&zone) {
                    map.remove(&Signs::key(p));
                    if map.is_empty() {
                        signs.entries.remove(&zone);
                    }
                }
                if signs.is_empty() {
                    self.features.signs = None;
                }
            }
            return Ok(());
        }
        ensure!(
            trimmed.len() <= MAX_SIGN_BYTES && !trimmed.chars().any(char::is_control),
            "invalid sign text"
        );
        let zone = self.active_zone().to_owned();
        let signs = self
            .features
            .signs
            .get_or_insert_with(|| Box::new(Signs::default()));
        signs
            .entries
            .entry(zone)
            .or_default()
            .insert(Signs::key(p), trimmed.to_owned());
        Ok(())
    }

    /// Play a slot machine once (`src/iexamine.cpp:1575-1615`), returning the
    /// net cash change in cents (`-$10` cost plus BN payout table:
    /// `1/5 -> $10`, `1/20 -> $50`, `1/50 -> $200`).
    pub fn play_slot_machine(&mut self, p: Point) -> Result<i64> {
        ensure!(
            self.in_wave(gates::W_INTERIOR),
            "interior rules are not active in this wave"
        );
        ensure!(is_adjacent(self.player, p), "not adjacent to slot machine");
        let cell = self.map.at(p).context("invalid slot machine tile")?;
        ensure!(
            cell.terrain.id == "t_slot_machine"
                || cell.furniture.is_some_and(|f| f.id == "f_slot_machine"),
            "no slot machine here"
        );
        let mut rolls = Random(
            self.elapsed_moves
                ^ u64::from(p.x).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ u64::from(p.y).wrapping_mul(0xbf58_476d_1ce4_e5b9)
                ^ SLOT_SALT,
        );
        let payout_cents: i64 = if rolls.below(5) == 0 {
            1000
        } else if rolls.below(20) == 0 {
            5000
        } else if rolls.below(50) == 0 {
            20_000
        } else {
            0
        };
        self.advance_activity(100)?;
        Ok(payout_cents - SLOT_PRICE_CENTS)
    }
}
