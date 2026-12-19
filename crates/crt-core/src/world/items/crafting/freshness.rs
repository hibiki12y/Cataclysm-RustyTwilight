//! BN cooking transfers the greatest fraction of shelf life already spent.
//! A two-hour-old berry can be less fresh than a day-old smoked cut of meat.
use super::World;
use crate::{
    crafting::{Consumption, Usage},
    Catalog,
};

#[derive(Clone, Copy)]
pub(super) struct Rot {
    pub(super) seconds: u64,
    shelf: u64,
}

impl Rot {
    fn older_than(self, other: Self) -> bool {
        u128::from(self.seconds) * u128::from(other.shelf)
            > u128::from(other.seconds) * u128::from(self.shelf)
    }

    pub(super) fn age_for(self, data: &Catalog, name: &str) -> u64 {
        let shelf = data
            .item_kind(name)
            .and_then(|item| data.food_stats(item))
            .map_or(0, |stats| stats.spoils_seconds);
        // The planner excludes rotten inputs. Divide after multiplying so
        // that a change in shelf life loses at most one whole second.
        (u128::from(self.seconds) * u128::from(shelf) / u128::from(self.shelf)) as u64
    }
}

impl World<'_> {
    pub(super) fn ingredient_rot(&self, used: &Usage) -> Option<Rot> {
        if !self.ingredient_age_enabled() {
            return None;
        }
        let food = self.food(used.holder.unwrap_or(used.id))?;
        (food.stats.spoils_seconds > 0).then_some(Rot {
            seconds: food.age_seconds,
            shelf: food.stats.spoils_seconds,
        })
    }

    pub(super) fn oldest_ingredient(&self, usage: &Consumption) -> Rot {
        usage
            .components
            .iter()
            .filter_map(|used| self.ingredient_rot(used))
            .fold(
                Rot {
                    seconds: 0,
                    shelf: 1,
                },
                |oldest, next| {
                    if next.older_than(oldest) {
                        next
                    } else {
                        oldest
                    }
                },
            )
    }
}
