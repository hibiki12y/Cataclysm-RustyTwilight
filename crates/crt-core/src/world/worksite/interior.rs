//! Interior site interactions (`src/iexamine.cpp`): curtains, door peephole,
//! light switches and
//! readable/writable signs. Every rule is
//! strictly gated on [`gates::W_INTERIOR`].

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
    Cell, Definition, Point,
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

fn curtain_target(w: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    if worker != Worker::Survivor || !w.in_wave(gates::W_INTERIOR) {
        return None;
    }
    let p = square_of(target)?;
    if !is_adjacent(w.player, p) {
        return None;
    }
    let cell = w.map.at(p)?;
    if w.scenario_origin().is_some() {
        return window_without_curtains(w, cell).map(|_| p);
    }
    is_curtain_terrain(cell.terrain).then_some(p)
}

fn closed_curtain_target(w: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    let p = curtain_target(w, worker, target)?;
    let cell = w.map.at(p)?;
    (w.scenario_origin().is_none()
        || cell.terrain.close.is_none() && has_flag(cell, "BARRICADABLE_WINDOW_CURTAINS"))
    .then_some(p)
}

fn peephole_target(w: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    if worker != Worker::Survivor || !w.in_wave(gates::W_INTERIOR) {
        return None;
    }
    let p = square_of(target)?;
    if !is_adjacent(w.player, p) {
        return None;
    }
    let cell = w.map.at(p)?;
    if w.scenario_origin().is_some() {
        return (w.examine_action(p) == Some("door_peephole") && w.map.inside(w.player))
            .then_some(p);
    }
    let is_door = cell.terrain.flags.contains("DOOR") || cell.terrain.open.is_some();
    (is_door && cell.terrain.id != "t_door_o" && !w.map.outdoors(w.player)).then_some(p)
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

fn finish_peek(world: &mut World<'_>, at: Point) -> Result<()> {
    if world.scenario_origin().is_some() {
        world.observe_peek(at);
        Ok(())
    } else {
        world.peek_through(at)
    }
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
        let p = closed_curtain_target(w, work.order.worker, &work.order.target)
            .context("no curtains to peek through")?;
        finish_peek(w, p)?;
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
        Ok(peek_plan(w))
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let p = peephole_target(w, work.order.worker, &work.order.target)
            .context("cannot peek through door")?;
        finish_peek(w, p)?;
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

/// The neighbouring furniture of the order, if it has this examine action.
fn fixture(w: &World<'_>, worker: Worker, target: &Target, action: &str) -> Option<Point> {
    if worker != Worker::Survivor || !w.in_wave(gates::W_INTERIOR) {
        return None;
    }
    let p = square_of(target)?;
    let near = p == w.player || is_adjacent(w.player, p);
    let examine = w.map.at(p)?.furniture?.site.examine.as_deref();
    (near && examine == Some(action)).then_some(p)
}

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
            said: vec![words("딸깍.", "Click.")],
            next: None,
        })
    },
    ..Job::PLAIN
};

/// A BN transform is available for the furniture on this square only.
fn transform_target<'a>(
    world: &World<'a>,
    worker: Worker,
    target: &Target,
) -> Option<(Point, &'a str)> {
    if world.scenario_origin().is_none() || world.is_riding() {
        return None;
    }
    let at = fixture(world, worker, target, "transform")?;
    let furniture = world.map.at(at)?.furniture?;
    let id = furniture.site.transforms_into.as_deref()?;
    (id != furniture.id && world.has_tile(true, id)).then_some((at, id))
}

/// BN `iexamine::transform` costs two seconds, including when there is no
/// other choice in the menu. Power is evaluated by the resulting appliance.
pub(super) const TRANSFORM: Job = Job {
    id: "transform_furniture",
    wave: gates::W_INTERIOR,
    name: ("가구 전환", "Transform furniture"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| only_if(transform_target(world, worker, target).is_some()),
    plan: |world, order| {
        transform_target(world, order.worker, &order.target)
            .ok_or_else(|| words("전환할 가구가 없습니다.", "No furniture to transform."))?;
        Ok(Plan {
            moves: 200,
            note: None,
        })
    },
    finish: |world, work| {
        let (at, id) = transform_target(world, work.order.worker, &work.order.target)
            .context("furniture has changed")?;
        world.reshape(at, true, id)?;
        Ok(Finish::default())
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
                "잠기지 않은 금고를 엽니다.",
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
                "문맹이라 표지판의 글을 읽을 수 없습니다.",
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
                    "표지판을 그대로 둡니다.",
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
                "표지판에 글을 적었습니다.",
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

    fn shelter() -> Result<World<'static>> {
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
                wave: Wave::CURRENT,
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
        let mut world = shelter()?;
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
        let mut world = shelter()?;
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
}
