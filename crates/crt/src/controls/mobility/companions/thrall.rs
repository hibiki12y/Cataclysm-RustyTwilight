//! Zombie slaves and BN's slaughter of a pet. The list of animals is their
//! menu also in a game without the native pet rules.
use anyhow::Context;
use crt_core::{PetBagAction, PetBagSlot};

use super::super::actions::{done, AnimalAction, Entry};
use crate::view::marks::Tone;

/// Marks the row that takes an item back, in [`Entry`] numbers.
const TAKE: u64 = 1 << 63;

/// BN's "Slaughter" of pet_menu. The row is dangerous: only Y says yes, as to
/// BN's question "Really kill the %s?".
pub(crate) const SLAUGHTER: AnimalAction = AnimalAction {
    id: 21,
    entries: |site| {
        if !site.world().can_slaughter_pet(site.dir) {
            return vec![];
        }
        let detail = format!(
            "{}{}",
            site.tr(
                "정말 죽입니까? Y로 확인. ",
                "Really kill it? Y to confirm. "
            ),
            site.moves(150)
        );
        let label = site.tr("도축하기", "Slaughter");
        vec![Entry::new(0, label, detail).dangerous()]
    },
    run: |game, target| {
        game.mission.world.slaughter_pet(target.dir)?;
        Ok(done(game, Tone::Warn, |_, lang| {
            lang.text(
                "깔끔하게 숨통을 끊었습니다.",
                "With a clean cut you put it down.",
            )
            .into()
        }))
    },
    answer: None,
};

/// Loading and unloading a thrall. With the native pet storage the movement
/// menu has both.
pub(crate) const LOAD: AnimalAction = AnimalAction {
    id: 22,
    entries: |site| {
        let world = site.world();
        if world.native_pet_bags_enabled() {
            return vec![];
        }
        let Some(bag) = world.pet_bag(site.creature) else {
            return vec![];
        };
        world
            .pet_bag_actions(site.dir)
            .into_iter()
            .filter_map(|action| {
                let (arg, label) = match action {
                    PetBagAction::Store(id) => (
                        id,
                        format!("{}: {}", site.tr("싣기", "Load"), site.item(id)),
                    ),
                    PetBagAction::Take(slot @ PetBagSlot::Stored(id)) => {
                        let kind = &bag.contents.iter().find(|i| i.slot == slot)?.kind;
                        let label = format!("{}: {}", site.tr("내리기", "Unload"), site.kind(kind));
                        (id | TAKE, label)
                    }
                    _ => return None,
                };
                let cost = world.pet_bag_cost(site.dir, action)?;
                Some(Entry::new(arg, label, site.moves(cost)))
            })
            .collect()
    },
    run: |game, target| {
        let world = &mut game.mission.world;
        let action = world
            .pet_bag_actions(target.dir)
            .into_iter()
            .find(|&action| match action {
                PetBagAction::Store(id) => id == target.arg,
                PetBagAction::Take(PetBagSlot::Stored(id)) => id | TAKE == target.arg,
                _ => false,
            })
            .context("the item or the bag is gone")?;
        world.interact_pet_bag(target.dir, action)?;
        Ok(done(game, Tone::Good, |_, lang| {
            lang.text("짐을 옮겼습니다.", "You move the load.").into()
        }))
    },
    answer: None,
};
