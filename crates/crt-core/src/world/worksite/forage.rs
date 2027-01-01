//! Wild plants, the maple tap and fertilizer, as BN's `iexamine.cpp`, and what
//! the calendar does to them: BN `restock_fruits` and `produce_sap` of
//! `mapbuffer.cpp`. Items come first and the time of a job follows, so each job
//! changes the world in `finish`.

mod clock;
mod plants;
mod trees;

pub(super) use plants::{DAHLIA, PICK, POPPY, SEARCH};
pub(super) use trees::{FERTILIZE, HICKORY_ROOT, TAP, UNTAP, VESSEL, VESSEL_TAKE};

use anyhow::Result;

use crate::{
    catalog::Definition,
    world::{
        work::{Choice, Order, Target, Words, Work, Worker},
        World,
    },
    Calendar, Cell, ItemInstance, Outcome, Point, SpawnKind,
};

fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

/// The square that an order names.
fn square_of(order: &Order) -> Option<Point> {
    match order.target {
        Target::Square(p) => Some(p),
        _ => None,
    }
}

/// The only choice of a job that asks for nothing.
fn line() -> Vec<Choice> {
    vec![Choice::default()]
}

/// The `examine_action` of a square and the furniture or terrain that has it.
/// As BN, furniture with an action hides the terrain.
fn examined(cell: Cell<'_>) -> (&Definition, bool) {
    match cell.furniture.filter(|f| f.site.examine.is_some()) {
        Some(furniture) => (furniture, true),
        None => (cell.terrain, false),
    }
}

fn action(cell: Cell<'_>) -> &str {
    examined(cell).0.site.examine.as_deref().unwrap_or("")
}

/// What one job brought in, by name and number of items.
#[derive(Default)]
struct Found {
    taken: Vec<(String, u32)>,
    feet: Vec<(String, u32)>,
}

fn tally(list: &mut Vec<(String, u32)>, name: &str, count: u32) {
    match list.iter_mut().find(|row| row.0 == name) {
        Some(row) => row.1 = row.1.saturating_add(count),
        None => list.push((name.to_owned(), count)),
    }
}

/// At most six kinds, because the message line is cut at the right.
fn listed(list: &[(String, u32)]) -> String {
    let mut text: Vec<_> = list
        .iter()
        .take(6)
        .map(|(name, count)| format!("{name} {count}"))
        .collect();
    if list.len() > 6 {
        text.push("…".into());
    }
    text.join(", ")
}

impl Found {
    fn is_empty(&self) -> bool {
        self.taken.is_empty() && self.feet.is_empty()
    }

    fn said(&self, ko: &str, en: &str) -> Vec<Words> {
        let mut said = Vec::new();
        for (list, ko, en) in [
            (&self.taken, ko, en),
            (&self.feet, "발밑에 놓음", "At your feet"),
        ] {
            if !list.is_empty() {
                let list = listed(list);
                said.push(Words::new(format!("{ko}: {list}"), format!("{en}: {list}")));
            }
        }
        said
    }
}

impl<'a> World<'a> {
    /// A square whose plant the survivor can work on, their own one included.
    /// As BN `game::examine`, a resident, a friendly animal or a vehicle takes
    /// the square, and any other creature does not.
    fn plant_site(&self, p: Point) -> Option<Cell<'a>> {
        let near = self.player.x.abs_diff(p.x) <= 1 && self.player.y.abs_diff(p.y) <= 1;
        let free = self.npc_at(p).is_none()
            && self.vehicle_at(p).is_none()
            && !self
                .zombies
                .iter()
                .any(|m| m.position == p && m.friendly_animal());
        (self.settlement_enabled() && self.hp > 0 && near && free)
            .then(|| self.map.at(p))
            .flatten()
    }

    /// BN `game::examine` refuses every one of these squares to a rider.
    fn on_foot(&self) -> Result<(), Words> {
        if self.is_riding() {
            return Err(words(
                "탑승 중에는 할 수 없습니다.",
                "You cannot do that while mounted.",
            ));
        }
        Ok(())
    }

    fn flora_target(&self, worker: Worker, target: &Target) -> Option<(Point, Cell<'a>)> {
        match (worker, target) {
            (Worker::Survivor, &Target::Square(p)) => Some((p, self.plant_site(p)?)),
            _ => None,
        }
    }

    /// The square of an order whose tile still has one of these actions.
    fn flora_square(&self, order: &Order, actions: &[&str]) -> Result<(Point, Cell<'a>), Words> {
        self.on_foot()?;
        square_of(order)
            .and_then(|p| Some((p, self.plant_site(p)?)))
            .filter(|&(_, cell)| actions.contains(&action(cell)))
            .ok_or_else(|| words("이제 할 수 없는 일입니다.", "This cannot be done now."))
    }

    fn flora_calendar(&self) -> Option<Calendar> {
        Some(self.settlement.as_ref()?.calendar)
    }

    /// Spring is 0.
    fn flora_season(&self) -> usize {
        self.flora_calendar()
            .map_or(0, |c| c.at(self.elapsed_moves).season as usize)
    }

    fn survival(&self) -> u32 {
        u32::from(self.skill("survival"))
    }

    fn kind_name(&self, id: &str) -> String {
        let data = self.map.catalog();
        data.item_definition(id)
            .map_or_else(|| id.to_owned(), |d| d.name.clone())
    }

    /// Make one item of a harvest at the feet and take it, as BN
    /// `handle_harvest`. It stays if `leave` or if the pack cannot hold it.
    fn gather(&mut self, id: &str, leave: bool, found: &mut Found) -> Result<()> {
        let data = self.map.catalog();
        let Some(def) = data.item_definition(id) else {
            return Ok(());
        };
        if def.liquid || !data.spawn_enabled(SpawnKind::Item, id) {
            return Ok(());
        }
        let amount = if def.count_by_charges {
            u32::from(def.default_charges).max(1)
        } else {
            1
        };
        let name = self.kind_name(id);
        let mut made = Vec::new();
        self.make_product(id, amount, self.player, None, &mut made)?;
        for item in made {
            if !leave && matches!(self.pickup_preview(item), Outcome::PickedUp(_)) {
                self.pickup(item);
                tally(&mut found.taken, &name, 1);
            } else {
                tally(&mut found.feet, &name, 1);
            }
        }
        Ok(())
    }

    /// BN `practice_survival_while_foraging`.
    fn practice_foraging(&mut self, work: &mut Work) {
        let base = self.training().map_or(8, |t| t.stats.intelligence);
        let cap = self.effective_intelligence(base) / 2 + 1;
        let amount = 1 + work.rolls.below(2 * u64::from(cap));
        self.practice("survival", amount as u32, cap);
    }

    /// BN `has_quality`: a carried item or an implant has it, also an implant
    /// that is switched off.
    fn carried_quality(&self, quality: &str) -> bool {
        let Ok(recipes) = self.map.catalog().recipe_catalog() else {
            return false;
        };
        let serves = |id: &str| recipes.quality(id, quality).is_some_and(|level| level >= 1);
        self.instances()
            .any(|i| i.position.is_none() && serves(self.item_id(i.kind)))
            || self
                .installed_bionics()
                .filter_map(|(b, _)| b.fake_item.as_deref())
                .chain(self.mutation_fake_items())
                .any(serves)
    }

    /// The items that lie on a square, the oldest first.
    fn lying_on(&self, p: Point) -> Vec<ItemInstance> {
        let mut items: Vec<_> = self.instances().filter(|i| i.position == Some(p)).collect();
        items.sort_by_key(|i| i.id);
        items
    }
}
