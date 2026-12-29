//! BN cooking transfers the greatest fraction of shelf life already spent.
//! A two-hour-old berry can be less fresh than a day-old smoked cut of meat.
use super::{history::Part, World};
use crate::{
    crafting::{Consumption, Usage},
    Catalog,
};

#[derive(Clone, Copy)]
pub(super) struct Rot {
    pub(super) seconds: i128,
    shelf: u64,
}

impl Rot {
    fn oldest(rots: impl Iterator<Item = Self>) -> Self {
        let fresh = Self {
            seconds: 0,
            shelf: 1,
        };
        rots.fold(fresh, |oldest, next| {
            if next.older_than(oldest) {
                next
            } else {
                oldest
            }
        })
    }

    /// The oldest ingredient sets the result's age, starting at zero.
    /// A component keeps its own signed rot in case it is returned.
    fn age(self) -> u128 {
        self.seconds.max(0) as u128
    }

    fn older_than(self, other: Self) -> bool {
        self.age() * u128::from(other.shelf) > other.age() * u128::from(self.shelf)
    }

    pub(super) fn age_for(self, data: &Catalog, name: &str) -> u64 {
        let shelf = data
            .item_kind(name)
            .and_then(|item| data.food_stats(item))
            .map_or(0, |stats| stats.spoils_seconds);
        // The planner excludes rotten inputs. Divide after multiplying so
        // that a change in shelf life loses at most one whole second.
        (self.age() * u128::from(shelf) / u128::from(self.shelf)) as u64
    }
}

impl World<'_> {
    pub(super) fn ingredient_rot(&self, used: &Usage) -> Option<Rot> {
        if !self.ingredient_age_enabled() {
            return None;
        }
        let food = self.food(used.holder.unwrap_or(used.id))?;
        (food.stats.spoils_seconds > 0).then_some(Rot {
            seconds: i128::from(food.age_seconds) - i128::from(food.freshness_bonus),
            shelf: food.stats.spoils_seconds,
        })
    }

    pub(super) fn oldest_ingredient(&self, usage: &Consumption) -> Rot {
        Rot::oldest(
            usage
                .components
                .iter()
                .filter_map(|used| self.ingredient_rot(used)),
        )
    }

    /// The same for parts that a started job already holds.
    pub(super) fn oldest_part<'p>(&self, parts: impl Iterator<Item = &'p Part>) -> Rot {
        let data = self.map().catalog();
        Rot::oldest(parts.filter_map(|part| {
            Some(Rot {
                seconds: part.age_seconds?,
                shelf: data.food_stats(data.item_kind(&part.kind)?)?.spoils_seconds,
            })
        }))
    }
}
