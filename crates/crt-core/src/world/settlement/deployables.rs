//! Deploying and folding portable furniture (`deploy_furn`,
//! `iexamine::deployed_furniture`) and tents (`deploy_tent`,
//! `iexamine::portable_structure`). No extra saved state is needed because
//! furniture changes live in the settlement's cell edits.

use super::World;
use crate::{
    catalog::{DeployTent, UseRule},
    character::StartingItem,
    gates,
    work::{Answer, Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Work, Worker},
    Direction, Point,
};
use anyhow::{bail, ensure, Context, Result};

const DEPLOY_FURN_MOVES: u32 = 200;
const FOLD_MOVES: u32 = 200;
const FOLD_FURN_ACTION: &str = "deployed_furniture";
const FOLD_TENT_ACTION: &str = "portable_structure";

fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

fn on_foot(world: &World<'_>) -> Result<(), Words> {
    if world.is_riding() {
        return Err(words(
            "탑승 중에는 할 수 없습니다.",
            "You cannot do that while mounted.",
        ));
    }
    Ok(())
}

fn square(order: &Order) -> Result<Point, Words> {
    match order.target {
        Target::Square(at) => Ok(at),
        _ => Err(words("접을 대상이 없습니다.", "Nothing to take down.")),
    }
}

fn deployed_item(world: &World<'_>, at: Point, examine: &str) -> Option<String> {
    if !world.in_wave(gates::ITEMS_DEPLOYABLES) {
        return None;
    }
    let furn = world.map().at(at)?.furniture?;
    let also_folds = world.scenario_origin().is_some()
        && examine == FOLD_FURN_ACTION
        && matches!(
            world.examine_action(at),
            Some("deployed_furniture" | "transform" | "fireplace")
        );
    (also_folds || furn.site.examine.as_deref() == Some(examine))
        .then(|| furn.site.deployed_item.clone())
        .flatten()
}

fn tent_rule<'a>(world: &'a World<'_>, item_id: &str) -> Option<&'a DeployTent> {
    let data = world.map().catalog();
    let def = data.item_definition(item_id)?;
    def.uses.values().find_map(|action| match &action.rule {
        UseRule::DeployTent(rule) => Some(rule.as_ref()),
        _ => None,
    })
}

fn chebyshev(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

fn tent_points(center: Point, radius: u16) -> impl Iterator<Item = Point> {
    let x0 = center.x.saturating_sub(radius);
    let x1 = center.x.saturating_add(radius);
    let y0 = center.y.saturating_sub(radius);
    let y1 = center.y.saturating_add(radius);
    (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| Point { x, y }))
}

fn check_tent_intact(world: &World<'_>, center: Point, rule: &DeployTent) -> bool {
    let r = i32::from(rule.radius);
    let cx = i32::from(center.x);
    let cy = i32::from(center.y);
    for dy in -r..=r {
        for dx in -r..=r {
            let (Some(x), Some(y)) = (u16::try_from(cx + dx).ok(), u16::try_from(cy + dy).ok())
            else {
                return false;
            };
            let dest = Point { x, y };
            let Some(fid) = world
                .map()
                .at(dest)
                .and_then(|c| c.furniture)
                .map(|f| f.id.as_str())
            else {
                return false;
            };
            let ok = if dest == center {
                let want = rule.floor_center.as_deref().unwrap_or(&rule.floor);
                fid == want
            } else if chebyshev(dest, center) < rule.radius {
                fid == rule.floor
            } else {
                fid == rule.wall || fid == rule.door_opened || fid == rule.door_closed
            };
            if !ok {
                return false;
            }
        }
    }
    true
}

fn saved_fold(work: &Work, moves: u32) -> Result<()> {
    ensure!(
        work.notes.is_null()
            && work.order.answer == Answer::None
            && matches!(work.order.target, Target::Square(_))
            && work.total == moves,
        "invalid record of {}",
        work.job
    );
    Ok(())
}

/// Taking down a deployed table or fire container is instant in BN.
/// Older, partially completed folds retain their saved cost.
fn instant_fold(world: &World<'_>, at: Point) -> bool {
    world.scenario_origin().is_some()
        && matches!(world.examine_action(at), Some("transform" | "fireplace"))
}

pub(super) const FOLD_FURNITURE: Job = Job {
    id: "fold_furniture",
    wave: gates::ITEMS_DEPLOYABLES,
    name: ("가구 접기", "Take down"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        if deployed_item(world, at, FOLD_FURN_ACTION).is_none() {
            return Vec::new();
        }
        vec![Choice::default()]
    },
    plan: |world, order| {
        on_foot(world)?;
        let at = square(order)?;
        if deployed_item(world, at, FOLD_FURN_ACTION).is_none() {
            return Err(words("접을 가구가 없습니다.", "No furniture to take down."));
        }
        Ok(Plan {
            moves: if instant_fold(world, at) {
                0
            } else {
                FOLD_MOVES
            },
            note: None,
        })
    },
    ready: |world, work| {
        on_foot(world)?;
        let at = square(&work.order)?;
        deployed_item(world, at, FOLD_FURN_ACTION)
            .map(|_| ())
            .ok_or_else(|| words("접을 가구가 없습니다.", "No furniture to take down."))
    },
    check: |_, work| saved_fold(work, FOLD_MOVES),
    finish: |world, work| {
        let at = square(&work.order)?;
        let Some(item_id) = deployed_item(world, at, FOLD_FURN_ACTION) else {
            return Ok(Finish {
                said: vec![words("접을 가구가 없습니다.", "No furniture to take down.")],
                next: None,
            });
        };
        let Some(mut cell) = world.map().at(at) else {
            bail!("missing tile");
        };
        let instant = instant_fold(world, at);
        let said = if instant {
            let name = &cell.furniture.context("missing deployed furniture")?.name;
            let ko = match name.as_str() {
                "tourist table" => "여행 테이블을 접었습니다.",
                "flipped tourist table" => "뒤집어진 여행 테이블을 접었습니다.",
                "brazier" => "화로를 거두었습니다.",
                "hobo stove" => "간이 난로를 거두었습니다.",
                _ => "가구를 접었습니다.",
            };
            // BN drops the item before removing the fixture, using the
            // original square's storage limit and ordinary overflow rules.
            let item = StartingItem {
                id: item_id.clone(),
                count: 1,
                ..StartingItem::default()
            };
            world.place_overflowing(at, &[item], false)?;
            words(ko, &format!("You take down the {name}."))
        } else {
            words("가구를 접었습니다.", "You take down the furniture.")
        };
        cell.furniture = None;
        world.edit_site(at, cell);
        if !instant {
            if let Some(kind) = world.map().catalog().item_kind(&item_id) {
                let _ = world.insert_items(kind, 1, Some(at));
            }
        }
        Ok(Finish {
            said: vec![said],
            next: None,
        })
    },
    ..Job::PLAIN
};

pub(super) const FOLD_TENT: Job = Job {
    id: "fold_tent",
    wave: gates::ITEMS_DEPLOYABLES,
    name: ("텐트 접기", "Take down tent"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        if deployed_item(world, at, FOLD_TENT_ACTION)
            .and_then(|id| tent_rule(world, &id))
            .is_none()
        {
            return Vec::new();
        }
        vec![Choice::default()]
    },
    plan: |world, order| {
        on_foot(world)?;
        let at = square(order)?;
        let item_id = deployed_item(world, at, FOLD_TENT_ACTION)
            .ok_or_else(|| words("접을 텐트가 없습니다.", "No tent to take down."))?;
        let rule = tent_rule(world, &item_id)
            .ok_or_else(|| words("접을 텐트가 없습니다.", "No tent to take down."))?;
        if !check_tent_intact(world, at, rule) && rule.broken_type.is_none() {
            return Err(words(
                "텐트가 파손되어 접을 수 없습니다.",
                "The tent is broken and can not be picked up.",
            ));
        }
        Ok(Plan {
            moves: FOLD_MOVES,
            note: None,
        })
    },
    ready: |world, work| {
        on_foot(world)?;
        let at = square(&work.order)?;
        let item_id = deployed_item(world, at, FOLD_TENT_ACTION)
            .ok_or_else(|| words("접을 텐트가 없습니다.", "No tent to take down."))?;
        let rule = tent_rule(world, &item_id)
            .ok_or_else(|| words("접을 텐트가 없습니다.", "No tent to take down."))?;
        if !check_tent_intact(world, at, rule) && rule.broken_type.is_none() {
            return Err(words(
                "텐트가 파손되어 접을 수 없습니다.",
                "The tent is broken and can not be picked up.",
            ));
        }
        Ok(())
    },
    check: |_, work| saved_fold(work, FOLD_MOVES),
    finish: |world, work| {
        let at = square(&work.order)?;
        let Some(item_id) = deployed_item(world, at, FOLD_TENT_ACTION) else {
            return Ok(Finish {
                said: vec![words("접을 텐트가 없습니다.", "No tent to take down.")],
                next: None,
            });
        };
        let Some(rule) = tent_rule(world, &item_id).cloned() else {
            return Ok(Finish {
                said: vec![words("접을 텐트가 없습니다.", "No tent to take down.")],
                next: None,
            });
        };
        let intact = check_tent_intact(world, at, &rule);
        if !intact && rule.broken_type.is_none() {
            return Ok(Finish {
                said: vec![words(
                    "텐트가 파손되어 접을 수 없습니다.",
                    "The tent is broken and can not be picked up.",
                )],
                next: None,
            });
        }
        for pt in tent_points(at, rule.radius) {
            if let Some(mut cell) = world.map().at(pt) {
                cell.furniture = None;
                world.edit_site(pt, cell);
            }
        }
        let drop_id = if intact {
            item_id
        } else {
            rule.broken_type.expect("checked")
        };
        if let Some(kind) = world.map().catalog().item_kind(&drop_id) {
            let _ = world.insert_items(kind, 1, Some(at));
        }
        let said = if intact {
            words("텐트를 접었습니다.", "You take down the tent.")
        } else {
            words(
                "파손된 텐트를 걷었습니다.",
                "You take down the damaged tent.",
            )
        };
        Ok(Finish {
            said: vec![said],
            next: None,
        })
    },
    ..Job::PLAIN
};

impl World<'_> {
    /// Deploy a `deploy_furn` item onto an adjacent empty square.
    pub fn deploy_furniture(&mut self, id: u64, at: Point) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_DEPLOYABLES),
            "deployables are not enabled"
        );
        ensure!(self.hp > 0 && !self.is_riding(), "cannot deploy now");
        let it = self.instance(id).context("missing deployable item")?;
        ensure!(it.position.is_none(), "pick the item up first");
        ensure!(
            !self.holds_items(id) && self.contents(id).is_none(),
            "empty the item first"
        );
        let furn_id = self
            .uses_of(it.kind)
            .and_then(|uses| {
                uses.values().find_map(|action| match &action.rule {
                    UseRule::DeployFurn { furn_type } => Some(furn_type.clone()),
                    _ => None,
                })
            })
            .context("item cannot be deployed as furniture")?;
        ensure!(
            at != self.player && chebyshev(at, self.player) <= 1,
            "deploy onto an adjacent square"
        );
        ensure!(self.vehicle_at(at).is_none(), "vehicle is in the way");
        let cell = self.map().at(at).context("target outside map")?;
        let move_cost = cell.terrain.cost;
        ensure!(
            move_cost == 2 || move_cost == 3,
            "cannot deploy furniture on that terrain"
        );
        ensure!(cell.furniture.is_none(), "there is already furniture there");
        let furn = self
            .map()
            .catalog()
            .furniture(&furn_id)
            .context("unknown furniture type")?;
        if furn.flags.contains("SEALED") || furn.flags.contains("NOITEM") {
            let has_items = self.instances().any(|item| item.position == Some(at));
            ensure!(!has_items, "items are in the way");
        }
        let mut next = self.clone();
        let mut cell = cell;
        cell.furniture = Some(furn);
        next.edit_site(at, cell);
        next.dismiss_item(id);
        let cost = next.elapsed_cost(DEPLOY_FURN_MOVES);
        next.work(cost)?;
        *self = next;
        Ok(())
    }

    /// Deploy a `deploy_tent` kit in `dir` when the full square footprint is clear.
    pub fn deploy_tent(&mut self, id: u64, dir: Direction) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_DEPLOYABLES),
            "deployables are not enabled"
        );
        ensure!(self.hp > 0 && !self.is_riding(), "cannot deploy now");
        let it = self.instance(id).context("missing tent kit")?;
        ensure!(it.position.is_none(), "pick the item up first");
        ensure!(
            !self.holds_items(id) && self.contents(id).is_none(),
            "empty the item first"
        );
        let rule = self
            .uses_of(it.kind)
            .and_then(|uses| {
                uses.values().find_map(|action| match &action.rule {
                    UseRule::DeployTent(rule) => Some(rule.as_ref().clone()),
                    _ => None,
                })
            })
            .context("item cannot be deployed as a tent")?;
        let (dx, dy) = match dir {
            Direction::North => (0, -1),
            Direction::NorthEast => (1, -1),
            Direction::East => (1, 0),
            Direction::SouthEast => (1, 1),
            Direction::South => (0, 1),
            Direction::SouthWest => (-1, 1),
            Direction::West => (-1, 0),
            Direction::NorthWest => (-1, -1),
        };
        let step = i32::from(rule.radius) + 1;
        let cx = i32::from(self.player.x) + dx * step;
        let cy = i32::from(self.player.y) + dy * step;
        let center = Point {
            x: u16::try_from(cx).context("tent outside map")?,
            y: u16::try_from(cy).context("tent outside map")?,
        };
        let r = i32::from(rule.radius);
        let mut squares = Vec::new();
        for y in cy - r..=cy + r {
            for x in cx - r..=cx + r {
                let dest = Point {
                    x: u16::try_from(x).context("tent outside map")?,
                    y: u16::try_from(y).context("tent outside map")?,
                };
                ensure!(self.vehicle_at(dest).is_none(), "vehicle is in the way");
                ensure!(
                    dest != self.player
                        && !self.zombies.iter().any(|z| z.hp > 0 && z.position == dest)
                        && self.npc_at(dest).is_none(),
                    "creature is in the way"
                );
                let cell = self.map().at(dest).context("tent outside map")?;
                ensure!(
                    cell.terrain.cost > 0 && cell.terrain.flags.contains("FLAT"),
                    "terrain is not suitable for a tent"
                );
                ensure!(cell.furniture.is_none(), "there is already furniture there");
                squares.push(dest);
            }
        }
        let data = self.map().catalog();
        let wall = data.furniture(&rule.wall).context("unknown tent wall")?;
        let floor = data.furniture(&rule.floor).context("unknown tent floor")?;
        let floor_center = match &rule.floor_center {
            Some(id) => Some(data.furniture(id).context("unknown tent center floor")?),
            None => None,
        };
        let door = data
            .furniture(&rule.door_closed)
            .context("unknown tent door")?;
        let door_pos = self.player.neighbor(dir).context("tent door outside map")?;
        let mut next = self.clone();
        for dest in squares {
            let mut cell = next.map().at(dest).expect("checked");
            cell.furniture = Some(if dest == door_pos {
                door
            } else if dest == center {
                floor_center.unwrap_or(floor)
            } else if chebyshev(dest, center) < rule.radius {
                floor
            } else {
                wall
            });
            next.edit_site(dest, cell);
        }
        next.dismiss_item(id);
        next.reset_aim();
        next.invalidate_visibility();
        next.observe();
        *self = next;
        Ok(())
    }
}
