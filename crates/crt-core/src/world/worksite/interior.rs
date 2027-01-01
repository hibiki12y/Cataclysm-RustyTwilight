//! Interior site interactions (`src/iexamine.cpp`): curtains, door peephole,
//! light switches and
//! readable/writable signs. Every rule is
//! strictly gated on [`gates::W_INTERIOR`].

mod transform;

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::{
    world::{
        features::subsystem::Subsystem,
        gates,
        items::has_flag,
        survey::PEEK_MOVES,
        work::{
            Answer, Ask, Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Work,
            Worker,
        },
        World,
    },
    Cell, Definition, Direction, FieldKind, Point,
};

const MAX_SIGN_BYTES: usize = 256;
const CURTAIN_TEAR_MOVES: u32 = 1000;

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

fn is_curtain_terrain(ter: &Definition) -> bool {
    ter.id == "t_curtains"
        || ter.id == "t_window_curtains"
        || ter.flags.contains("BARRICADABLE_WINDOW_CURTAINS")
        || ter.close.as_deref() == Some("t_curtains")
}

/// BN lets the survivor reach through an open window from either side.
/// A closed window or wall protects the curtains from outside.
fn window_without_curtains<'a>(w: &World<'a>, cell: Cell<'a>) -> Option<&'a Definition> {
    let site = &cell.terrain.site;
    if site.examine.as_deref() != Some("curtains")
        || (has_flag(cell, "WALL") || has_flag(cell, "BARRICADABLE_WINDOW_CURTAINS"))
            && !w.map.inside(w.player)
    {
        return None;
    }
    let window = w
        .map
        .catalog()
        .terrain(site.curtain_transform.as_deref()?)?;
    (window.id != cell.terrain.id).then_some(window)
}

fn curtain_target<'a>(w: &World<'a>, worker: Worker, target: &Target) -> Option<Cell<'a>> {
    if worker != Worker::Survivor || !w.in_wave(gates::W_INTERIOR) {
        return None;
    }
    if let Target::Neighbor(dir) = *target {
        return w.neighbor_curtain(dir);
    }
    let p = square_of(target)?;
    if !is_adjacent(w.player, p) {
        return None;
    }
    let cell = w.map.at(p)?;
    if w.scenario_origin().is_some() {
        return window_without_curtains(w, cell).map(|_| cell);
    }
    is_curtain_terrain(cell.terrain).then_some(cell)
}

fn closed_curtain_target(w: &World<'_>, worker: Worker, target: &Target) -> Option<()> {
    let cell = curtain_target(w, worker, target)?;
    (w.scenario_origin().is_none()
        || cell.terrain.close.is_none() && has_flag(cell, "BARRICADABLE_WINDOW_CURTAINS"))
    .then_some(())
}

fn peephole_target(w: &World<'_>, worker: Worker, target: &Target) -> Option<()> {
    if worker != Worker::Survivor || !w.in_wave(gates::W_INTERIOR) {
        return None;
    }
    if let Target::Neighbor(dir) = *target {
        return w.neighbor_peephole(dir).map(|_| ());
    }
    let p = square_of(target)?;
    if !is_adjacent(w.player, p) {
        return None;
    }
    let cell = w.map.at(p)?;
    if w.scenario_origin().is_some() {
        return (w.examine_action(p) == Some("door_peephole") && w.map.inside(w.player))
            .then_some(());
    }
    let is_door = cell.terrain.flags.contains("DOOR") || cell.terrain.open.is_some();
    (is_door && cell.terrain.id != "t_door_o" && !w.map.outdoors(w.player)).then_some(())
}

fn only_if(ok: bool) -> Vec<crate::world::work::Choice> {
    super::pry::only(ok)
}

/// BN's `game::peek` spends 200 moves in all. The work engine pays that
/// cost before showing the view. Non-scenario campaigns retain the original
/// two-part cost so their recorded work still replays at the same time.
fn peek_plan(world: &World<'_>) -> Plan {
    Plan {
        moves: if world.scenario_origin().is_some() {
            PEEK_MOVES
        } else {
            100
        },
        note: None,
    }
}

fn finish_peek(world: &mut World<'_>, target: &Target) -> Result<()> {
    match *target {
        Target::Neighbor(dir) => world.observe_neighbor_peek(dir),
        Target::Square(at) if world.scenario_origin().is_some() => world.observe_peek(at),
        Target::Square(at) => return world.peek_through(at),
        _ => unreachable!("checked peek target"),
    }
    Ok(())
}

/// Peek through closed curtains without tearing them down (`src/iexamine.cpp:5410`).
pub(super) const CURTAIN_PEEK: Job = Job {
    id: "curtain_peek",
    wave: gates::W_INTERIOR,
    name: ("커튼 너머 엿보기", "Peek through curtains"),
    interruption: Interruption::Restart,
    choices: |w, worker, target| only_if(closed_curtain_target(w, worker, target).is_some()),
    plan: |w, order: &Order| {
        closed_curtain_target(w, order.worker, &order.target)
            .ok_or_else(|| words("엿볼 커튼이 없습니다.", "No curtains to peek through."))?;
        Ok(peek_plan(w))
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        closed_curtain_target(w, work.order.worker, &work.order.target)
            .context("no curtains to peek through")?;
        finish_peek(w, &work.order.target)?;
        Ok(Finish {
            said: vec![words(
                "커튼을 살짝 걷고 살펴 봅니다.",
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
        let cell = curtain_target(w, work.order.worker, &work.order.target)
            .context("no curtains to tear down")?;
        match work.order.target {
            Target::Square(p) => w.tear_down_curtains(p)?,
            Target::Neighbor(dir) => {
                let (zone, at) = w.scenario_neighbor(dir).context("window is out of reach")?;
                let terrain =
                    window_without_curtains(w, cell).context("missing curtain transform")?;
                let changed = Cell { terrain, ..cell };
                let reserved = w
                    .neighbor_return_square(&zone, at, changed)
                    .context("no return square beside the window")?;
                w.edit_floor(&zone, at, changed)?;
                let floor = w
                    .zones
                    .parked
                    .get_mut(&zone)
                    .context("missing window floor")?;
                std::sync::Arc::make_mut(floor).player = reserved;
                w.invalidate_visibility();
                w.drop_curtain_parts()?;
            }
            _ => unreachable!("checked curtain target"),
        }
        Ok(Finish {
            said: vec![words(
                "커튼을 뜯어내고 창문틀에서 커튼 봉을 빼냅니다.",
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
        Ok(peek_plan(w))
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        peephole_target(w, work.order.worker, &work.order.target)
            .context("cannot peek through door")?;
        finish_peek(w, &work.order.target)?;
        Ok(Finish {
            said: vec![words(
                "외시경으로 엿봅니다.",
                "You peek through the peephole.",
            )],
            next: None,
        })
    },
    check: |_, _| Ok(()),
    ..Job::PLAIN
};

impl<'a> World<'a> {
    /// A neighboring window or peephole is reachable only on an existing
    /// floor. Test indoors at the survivor, even when the parked map's
    /// reserved return square is on the other side of the door.
    pub fn neighbor_interior(&self, dir: Direction) -> Option<Cell<'a>> {
        if !self.in_wave(gates::B_SCENARIO_NEIGHBORS)
            || self
                .player
                .neighbor(dir)
                .is_some_and(|at| self.map.at(at).is_some())
            || !self.settlement_enabled()
            || self.is_riding()
            || self.mutation_powered("SHELL2")
            || self.bionic_active("bio_blindfold")
        {
            return None;
        }
        let (zone, at) = self.scenario_neighbor(dir)?;
        let cell = self.zone_map(&zone)?.at(at)?;
        if self.vehicle_in_zone(&zone, at).is_some() || self.npc_in_zone(&zone, at).is_some() {
            return None;
        }
        match self.surface_action(cell) {
            Some("door_peephole") if self.map.inside(self.player) => Some(cell),
            Some("curtains") if cell.furniture.is_none() => {
                window_without_curtains(self, cell).map(|_| cell)
            }
            _ => None,
        }
    }

    /// A curtain that can be reached from the survivor's side of the window.
    pub fn neighbor_curtain(&self, dir: Direction) -> Option<Cell<'a>> {
        self.neighbor_interior(dir)
            .filter(|&cell| self.surface_action(cell) == Some("curtains"))
    }

    /// A door that the survivor can look through without opening it.
    pub fn neighbor_peephole(&self, dir: Direction) -> Option<Cell<'a>> {
        self.neighbor_interior(dir)
            .filter(|&cell| self.surface_action(cell) == Some("door_peephole"))
    }

    /// Restore only a view that could be obtained from the same square now.
    pub(in crate::world) fn can_peek_neighbor(&self, dir: Direction) -> bool {
        let target = Target::Neighbor(dir);
        closed_curtain_target(self, Worker::Survivor, &target).is_some()
            || peephole_target(self, Worker::Survivor, &target).is_some()
    }

    /// Remove the curtain rod and leave the window defined by the terrain.
    /// Earlier games replay their original transition to a domestic window.
    pub fn tear_down_curtains(&mut self, p: Point) -> Result<()> {
        ensure!(
            self.in_wave(gates::W_INTERIOR),
            "interior rules are not active in this wave"
        );
        ensure!(is_adjacent(self.player, p), "not adjacent to curtains");
        let cell = self.map.at(p).context("invalid tile")?;
        let data = self.map.catalog();
        let next_ter = if self.scenario_origin().is_some() {
            window_without_curtains(self, cell)
                .context("no accessible curtains at target square")?
        } else {
            let is_curtain = cell.terrain.id == "t_curtains"
                || cell.terrain.flags.contains("BARRICADABLE_WINDOW_CURTAINS");
            ensure!(is_curtain, "no curtains at target square");
            data.terrain("t_window_domestic")
                .context("missing t_window_domestic")?
        };
        let mut updated = cell;
        updated.terrain = next_ter;
        self.set_site_tile(p, updated);
        self.drop_curtain_parts()
    }

    fn drop_curtain_parts(&mut self) -> Result<()> {
        let data = self.map.catalog();
        for (item_id, count) in [
            ("nail", 4_u16),
            ("sheet", 2_u16),
            ("stick", 1_u16),
            ("string_36", 1_u16),
        ] {
            if let Some(kind) = data.item_kind(item_id) {
                // BN spawns one pack with four charges, not four full packs.
                if item_id == "nail"
                    && self
                        .item_definition(kind)
                        .is_some_and(|d| d.count_by_charges)
                {
                    let first = self.insert_items(kind, 1, Some(self.player))?;
                    self.set_pack_charges(first, count);
                } else {
                    self.insert_items(kind, count, Some(self.player))?;
                }
            }
        }
        self.refresh_senses();
        Ok(())
    }

    /// BN `toggle_lights`: every lamp of the switch's overmap tile that has
    /// the flag of the switch turns into its `transforms_into`.
    fn toggle_lights(&mut self, switch: Point) -> Result<usize> {
        let furniture = self.map.at(switch).and_then(|c| c.furniture);
        let off = furniture.is_some_and(|f| f.flags.contains("L_OFF"));
        let flag = if off { "L_OFF" } else { "L_ON" };
        let data = self.map.catalog();
        let tile = |v: u16| v / 24 * 24;
        let mut count = 0;
        for y in tile(switch.y)..tile(switch.y).saturating_add(24).min(self.map.height()) {
            for x in tile(switch.x)..tile(switch.x).saturating_add(24).min(self.map.width()) {
                let p = Point { x, y };
                let Some(mut cell) = self.map.at(p) else {
                    continue;
                };
                let next = cell
                    .furniture
                    .filter(|f| f.flags.contains(flag))
                    .and_then(|f| data.furniture(f.site.transforms_into.as_deref()?));
                if let Some(next) = next {
                    cell.furniture = Some(next);
                    self.set_site_tile(p, cell);
                    count += 1;
                }
            }
        }
        self.refresh_senses();
        Ok(count)
    }

    /// Whether a sign stands on this square.
    fn is_sign(&self, p: Point) -> bool {
        self.map
            .at(p)
            .and_then(|c| c.furniture)
            .is_some_and(|f| f.site.examine.as_deref() == Some("sign"))
    }

    /// What the survivor wrote on the sign of this square. The writing of the
    /// map stays below it.
    pub fn written_sign(&self, p: Point) -> Option<&str> {
        if !self.in_wave(gates::W_INTERIOR) || !self.is_sign(p) {
            return None;
        }
        self.features
            .signs
            .as_ref()
            .and_then(|s| s.get(self.active_zone(), p))
    }

    /// Drop the written text of a sign that is gone.
    pub(in crate::world) fn forget_sign(&mut self, zone: &str, p: Point) {
        if let Some(signs) = self.features.signs.as_mut() {
            if let Some(map) = signs.entries.get_mut(zone) {
                map.remove(&Signs::key(p));
                if map.is_empty() {
                    signs.entries.remove(zone);
                }
            }
            if signs.is_empty() {
                self.features.signs = None;
            }
        }
    }

    fn write_sign(&mut self, p: Point, text: &str) -> Result<()> {
        ensure!(
            !text.is_empty() && text.len() <= MAX_SIGN_BYTES && !text.chars().any(char::is_control),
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
            .insert(Signs::key(p), text.to_owned());
        Ok(())
    }

    /// A carried pen, marker or spray can with something left in it.
    fn writing_tool(&self) -> Option<u64> {
        self.instances()
            .filter(|it| it.position.is_none())
            .filter(|it| {
                self.item_definition(it.kind)
                    .is_some_and(|def| def.flags.contains("WRITE_MESSAGE"))
            })
            .map(|it| it.id)
            .find(|&id| self.tool_charges(id).is_some_and(|n| n > 0))
    }
}

/// A square the survivor can reach for an interior job.
fn surface<'a>(w: &World<'a>, worker: Worker, target: &Target) -> Option<(Point, Cell<'a>)> {
    if worker != Worker::Survivor || !w.in_wave(gates::W_INTERIOR) {
        return None;
    }
    let p = square_of(target)?;
    let near = p == w.player || is_adjacent(w.player, p);
    near.then_some((p, w.map.at(p)?))
}

/// The neighbouring furniture of the order, if it has this examine action.
fn fixture(w: &World<'_>, worker: Worker, target: &Target, action: &str) -> Option<Point> {
    let (p, cell) = surface(w, worker, target)?;
    (cell.furniture?.site.examine.as_deref() == Some(action)).then_some(p)
}

fn lit_fireplace(world: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    let at = fixture(world, worker, target, "fireplace")?;
    (!world.is_riding()
        && !world.vehicle_wall(world.player, at)
        && world.field_at(at, FieldKind::Fire) > 0)
        .then_some(at)
}

/// BN's fireplace action removes the entire fire before paying 200 moves.
/// Dousing an exposed fire with water remains a separate command.
pub(super) const EXTINGUISH: Job = Job {
    id: "extinguish_fireplace",
    wave: gates::W_INTERIOR,
    name: ("불 끄기", "Extinguish fire"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| only_if(lit_fireplace(world, worker, target).is_some()),
    plan: |world, order| {
        lit_fireplace(world, order.worker, &order.target)
            .ok_or_else(|| words("끌 불이 없습니다.", "There is no fire to extinguish."))?;
        Ok(Plan {
            moves: 200,
            note: None,
        })
    },
    start: |world, work| {
        let at = lit_fireplace(world, work.order.worker, &work.order.target)
            .context("no fire in this fireplace")?;
        world.remove_field(at, FieldKind::Fire);
        Ok(())
    },
    check: |_, work| {
        ensure!(
            work.total == 200
                && work.notes.is_null()
                && work.order.answer == Answer::None
                && matches!(work.order.target, Target::Square(_)),
            "invalid fireplace work"
        );
        Ok(())
    },
    finish: |world, work| {
        let at = square_of(&work.order.target).context("missing fireplace square")?;
        let Some(furniture) = world.map.at(at).and_then(|cell| cell.furniture) else {
            return Ok(Finish::default());
        };
        let en = furniture.name.as_str();
        let ko = match en {
            "fireplace" => "벽난로",
            "wood stove" => "장작 난로",
            "brazier" => "화로",
            "hobo stove" => "간이 난로",
            "fire barrel (200L)" => "기름통 (200L)",
            "fire barrel (100L)" => "기름통 (100L)",
            "fire ring" => "모닥불 터",
            "furnace" => "난방기",
            "oven" => "오븐",
            "RV kitchen unit" => "RV 주방장비",
            _ => en,
        };
        Ok(Finish {
            said: vec![Words::new(
                format!("몇 번 힘껏 움직여 {ko} 안의 불을 껐습니다."),
                format!("With a few determined moves you put out the fire in the {en}."),
            )],
            next: None,
        })
    },
    ..Job::PLAIN
};

/// BN `iexamine::toggle_lights`, without a cost in moves.
pub(super) const LIGHT_SWITCH: Job = Job {
    id: "light_switch",
    wave: gates::W_INTERIOR,
    name: ("불 켜고 끄기", "Switch the lights"),
    choices: |w, worker, target| only_if(fixture(w, worker, target, "toggle_lights").is_some()),
    plan: |w, order: &Order| {
        fixture(w, order.worker, &order.target, "toggle_lights")
            .ok_or_else(|| words("스위치가 없습니다.", "There is no switch here."))?;
        Ok(Plan::default())
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let p = fixture(w, work.order.worker, &work.order.target, "toggle_lights")
            .context("no switch here")?;
        w.toggle_lights(p)?;
        Ok(Finish {
            said: vec![words("찰칵.", "Click.")],
            next: None,
        })
    },
    ..Job::PLAIN
};

struct Transform<'a> {
    at: Point,
    source: &'a Definition,
    furniture: bool,
    into: &'a str,
}

/// Furniture takes precedence, even if only the terrain can transform.
fn transform_target<'a>(
    world: &World<'a>,
    worker: Worker,
    target: &Target,
) -> Option<Transform<'a>> {
    if world.scenario_origin().is_none() || world.is_riding() {
        return None;
    }
    let (at, cell) = surface(world, worker, target)?;
    let source = cell.furniture.unwrap_or(cell.terrain);
    if source.site.examine.as_deref() != Some("transform") {
        return None;
    }
    let furniture = cell.furniture.is_some();
    let into = source.site.transforms_into.as_deref()?;
    (into != source.id && world.has_tile(furniture, into)).then_some(Transform {
        at,
        source,
        furniture,
        into,
    })
}

/// BN `iexamine::transform` costs two seconds, including when there is no
/// other choice in the menu. Power is evaluated by the resulting appliance.
pub(super) const TRANSFORM: Job = Job {
    id: "transform_furniture",
    wave: gates::W_INTERIOR,
    name: ("가구 변경", "Transform furniture"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        transform_target(world, worker, target)
            .map(|change| Choice {
                label: change.source.site.prompt.as_deref().map(transform::words),
                ..Choice::default()
            })
            .into_iter()
            .collect()
    },
    plan: |world, order| {
        transform_target(world, order.worker, &order.target)
            .ok_or_else(|| words("전환할 가구가 없습니다.", "No furniture to transform."))?;
        Ok(Plan {
            moves: 200,
            note: None,
        })
    },
    finish: |world, work| {
        let change = transform_target(world, work.order.worker, &work.order.target)
            .context("surface has changed")?;
        world.reshape(change.at, change.furniture, change.into)?;
        Ok(Finish {
            said: change
                .source
                .site
                .message
                .as_deref()
                .map(transform::words)
                .into_iter()
                .collect(),
            next: None,
        })
    },
    ..Job::PLAIN
};

/// BN opens an unlocked safe immediately before checking for loot.
pub(super) const OPEN_SAFE: Job = Job {
    id: "open_safe",
    wave: gates::W_INTERIOR,
    name: ("금고 열기", "Open the safe"),
    choices: |world, worker, target| {
        only_if(
            world.scenario_origin().is_some()
                && !world.is_riding()
                && fixture(world, worker, target, "open_safe").is_some(),
        )
    },
    finish: |world, work| {
        let at = fixture(world, work.order.worker, &work.order.target, "open_safe")
            .context("no unlocked safe")?;
        world.reshape(at, true, "f_safe_o")?;
        Ok(Finish {
            said: vec![words(
                "잠금 해제된 금고를 엽니다.",
                "You open the unlocked safe.",
            )],
            next: None,
        })
    },
    ..Job::PLAIN
};

/// BN `iexamine::sign`: write over a sign, 20 moves and one charge of the pen.
pub(super) const SIGN: Job = Job {
    id: "write_sign",
    wave: gates::W_INTERIOR,
    name: ("표지판에 쓰기", "Write on the sign"),
    interruption: Interruption::Restart,
    choices: |w, worker, target| {
        let Some(p) = fixture(w, worker, target, "sign") else {
            return Vec::new();
        };
        let now = w.written_sign(p).unwrap_or_default().to_owned();
        vec![Choice {
            ask: Ask::Text {
                limit: MAX_SIGN_BYTES,
                now,
            },
            ..Choice::default()
        }]
    },
    plan: |w, order: &Order| {
        let p = fixture(w, order.worker, &order.target, "sign")
            .ok_or_else(|| words("표지판이 없습니다.", "There is no sign here."))?;
        let note = if w.illiterate()
            && (w.written_sign(p).is_some()
                || w.annotated_map().and_then(|m| m.sign_at(p)).is_some())
        {
            Some(words(
                "문맹이라서 표지판에 뭐라고 적혀 있는지 읽을 수 없습니다.",
                "You're illiterate, and can't read the message on the sign.",
            ))
        } else {
            None
        };
        if w.writing_tool().is_none() {
            return Err(words(
                "글을 쓸 도구가 없습니다.",
                "You have nothing to write with.",
            ));
        }
        let moves = match &order.answer {
            Answer::Text(text) if !text.trim().is_empty() => {
                20 * u32::try_from(text.trim().len()).unwrap_or(u32::MAX / 20)
            }
            Answer::None => 0,
            _ => {
                return Err(words(
                    "표지판을 그대로 뒀습니다.",
                    "You leave the sign alone.",
                ))
            }
        };
        Ok(Plan { moves, note })
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let p = fixture(w, work.order.worker, &work.order.target, "sign")
            .context("the sign is gone")?;
        let Answer::Text(text) = &work.order.answer else {
            anyhow::bail!("nothing to write");
        };
        let pen = w.writing_tool().context("nothing to write with")?;
        w.write_sign(p, text.trim())?;
        w.spend_tool_charges(pen, 1);
        Ok(Finish {
            said: vec![words(
                "표지판에 그래피티를 남겼습니다.",
                "You graffiti a message onto the sign.",
            )],
            next: None,
        })
    },
    ..Job::PLAIN
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::checkout, overmap::ScenarioStart, Action, Calendar, Direction, Outcome,
        Survivor, Wave,
    };

    fn shelter(wave: Wave) -> Result<World<'static>> {
        let (data, maps) = checkout();
        let (mut world, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                seed: 42,
                location: data
                    .character_catalog()?
                    .start_location("sloc_shelter")
                    .unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave,
            },
        )?;
        world.enable_settlement(Calendar::default())?;
        world.clear_starting_monsters(world.player())?;
        Ok(world)
    }

    /// Inspect both sides of a real shelter window. Drawing the curtains back
    /// removes the peek option, and taking them down must yield supplies only once.
    #[test]
    fn shelter_curtains_and_peepholes_follow_the_terrain() -> Result<()> {
        // Seed 42 had the east-facing window through 0.238.
        let mut world = shelter(Wave::of_release("0.238.0").unwrap())?;
        let data = world.map().catalog();
        let at = world.player().neighbor(Direction::East).unwrap();
        let offer = |w: &World<'_>, job: &str| {
            w.work_offers(Worker::Survivor, &Target::Square(at))
                .into_iter()
                .find(|o| o.job.id == job)
                .map(|o| o.order)
        };
        assert_eq!(world.map.at(at).unwrap().terrain.id, "t_curtains");
        assert!(offer(&world, "curtain_peek").is_some());
        assert!(offer(&world, "door_peephole").is_none());

        let mut outside = world.clone();
        outside.player = at.neighbor(Direction::East).unwrap();
        assert!(offer(&outside, "curtain_peek").is_none());
        assert!(offer(&outside, "curtain_tear").is_none());
        assert!(outside.tear_down_curtains(at).is_err());

        assert_eq!(world.apply(Action::Open(Direction::East)), Outcome::Opened);
        assert!(offer(&world, "curtain_peek").is_none());
        let order = offer(&world, "curtain_tear").unwrap();
        world.start_work("curtain_tear", order, u32::MAX)?;
        assert_eq!(world.map.at(at).unwrap().terrain.id, "t_window_no_curtains");
        assert!(offer(&world, "curtain_tear").is_none());
        assert!(world.tear_down_curtains(at).is_err());

        for (id, allowed) in [
            ("t_door_c", false),
            ("t_door_c_peep", true),
            ("t_door_o_peep", false),
        ] {
            let door = Cell {
                terrain: data.terrain(id).unwrap(),
                furniture: None,
            };
            world.set_site_tile(at, door);
            outside.set_site_tile(at, door);
            assert_eq!(offer(&world, "door_peephole").is_some(), allowed, "{id}");
            assert!(offer(&outside, "door_peephole").is_none());
        }
        Ok(())
    }

    /// The standard open key charges its own move cost. A BN examine opens
    /// an unlocked safe for free, and operates a lamp once for 200 moves.
    #[test]
    fn examining_furniture_uses_only_the_cost_of_its_action() -> Result<()> {
        let mut world = shelter(Wave::CURRENT)?;
        let data = world.map().catalog();
        let at = world.player().neighbor(Direction::East).unwrap();
        for (from, to, job, cost) in [
            ("f_safe_c", "f_safe_o", "open_safe", 0),
            (
                "f_floor_lamp_off",
                "f_floor_lamp",
                "transform_furniture",
                200,
            ),
        ] {
            world.set_site_tile(
                at,
                Cell {
                    terrain: data.terrain("t_floor").unwrap(),
                    furniture: Some(data.furniture(from).unwrap()),
                },
            );
            assert!(world.can_examine_at(at));
            let [offer] = &world.examine_offers(at)[..] else {
                panic!("expected exactly one examine action for {from}");
            };
            assert_eq!(offer.job.id, job);
            assert_eq!(offer.plan.as_ref().unwrap().moves, cost);
            let start = world.elapsed_moves();
            let elapsed = u64::from(world.elapsed_cost(cost));
            world.start_work(job, offer.order.clone(), u32::MAX)?;
            assert_eq!(world.map().at(at).unwrap().furniture.unwrap().id, to);
            assert_eq!(world.elapsed_moves() - start, elapsed);
        }
        Ok(())
    }

    /// Flip the bench twice over a utility light. Only the furniture may
    /// change, and each side must use its own text with the same saved order.
    #[test]
    fn bench_transform_uses_the_original_prompt_and_message() -> Result<()> {
        let mut world = shelter(Wave::CURRENT)?;
        let data = world.map().catalog();
        let at = world.player().neighbor(Direction::East).unwrap();
        let bench = data.furniture("f_bench").unwrap();
        let terrain = data.terrain("t_utility_light").unwrap();
        world.set_site_tile(
            at,
            Cell {
                terrain,
                furniture: Some(data.furniture("f_locker").unwrap()),
            },
        );
        assert!(!world
            .work_offers(Worker::Survivor, &Target::Square(at))
            .iter()
            .any(|offer| offer.job.id == TRANSFORM.id));
        world.set_site_tile(
            at,
            Cell {
                terrain,
                furniture: Some(bench),
            },
        );
        let mut saved_rules = bench.site.clone();
        saved_rules.prompt = None;
        saved_rules.message = None;
        assert_eq!(
            serde_json::to_value(&saved_rules)?,
            serde_json::to_value(&bench.site)?
        );
        for (to, prompt, message) in [
            (
                "f_bench_flipped",
                words("벤치 뒤집기", "Flip bench"),
                words(
                    "벤치를 옆으로 뒤집었다.",
                    "You kick the bench over onto its side.",
                ),
            ),
            (
                "f_bench",
                words("벤치 원래대로 되돌려놓기", "Set bench upright"),
                words(
                    "벤치를 원래대로 되돌려놓았습니다.",
                    "You set the bench back upright.",
                ),
            ),
        ] {
            let [offer] = &world.examine_offers(at)[..] else {
                panic!("expected one transform");
            };
            assert_eq!(offer.job.id, TRANSFORM.id);
            assert_eq!(offer.label.as_ref(), Some(&prompt));
            assert_eq!(
                offer.order,
                super::super::pry::bare_order(Worker::Survivor, at)
            );
            assert_eq!(offer.plan.as_ref().unwrap().moves, 200);
            let start = world.elapsed_moves();
            let elapsed = u64::from(world.elapsed_cost(200));
            let report = world.start_work(TRANSFORM.id, offer.order.clone(), u32::MAX)?;
            assert_eq!(report.said, [message]);
            assert_eq!(world.elapsed_moves() - start, elapsed);
            assert_eq!(world.map().at(at).unwrap().terrain.id, terrain.id);
            assert_eq!(world.map().at(at).unwrap().furniture.unwrap().id, to);
        }
        Ok(())
    }
}
