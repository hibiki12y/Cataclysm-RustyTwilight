//! An action that exists only in the tests, written like any other: this
//! file, its `mod` line and one entry in `ACTIONS`. A dog called Greeter has it.
use super::super::actions::{done, AnimalAction, Entry};
use crate::view::marks::Tone;

pub(crate) const GREET: AnimalAction = AnimalAction {
    id: 255,
    entries: |site| {
        let name = site.world().pet_display_name(site.creature);
        if name != Some("Greeter") {
            return vec![];
        }
        vec![Entry::new(7, site.tr("인사하기", "Greet"), site.moves(100))]
    },
    run: |game, target| {
        game.mission.apply(crt_core::Action::Wait);
        Ok(done(game, Tone::Good, |_, lang| {
            format!("{} {}", lang.text("인사", "Hello"), target.arg)
        }))
    },
    answer: None,
};
