//! A burning creature carries its fire away from the flames on the map,
//! and a gasoline zombie killed while lit is far more dangerous.
use super::{fit_name, View, DANGER, MINT};
use crate::mission::Mission;
use crt_core::{Combatant, FlameOutcome, Monster, World};
use unicode_width::UnicodeWidthStr;

pub(crate) fn on_fire(world: &World, monster: &Monster) -> bool {
    monster.burning_until() > world.elapsed_moves()
}

impl View {
    /// BN draws burning creatures on red and keeps their own color.
    pub(super) fn burning(&self, color: u8, symbol: char) -> String {
        if self.color {
            format!("\x1b[38;5;{color};48;5;88m{symbol}\x1b[0m")
        } else {
            symbol.to_string()
        }
    }

    /// Lead with the worst fire of the last action and count the others.
    pub(super) fn flame_line(&self, game: &Mission, cols: u16) -> Option<String> {
        let deaths = game.world.flame_deaths();
        if deaths.is_empty() && game.world.on_fire() {
            let text = self.language.text(
                "  몸에 불이 붙었습니다! 대기(.)하면 끕니다.",
                "  You're on fire! Wait (.) to put it out.",
            );
            return Some(self.paint(DANGER, text));
        }
        let worst = deaths.iter().map(|death| death.outcome).max()?;
        let death = deaths.iter().find(|death| death.outcome == worst)?;
        let tr = |ko, en| self.language.text(ko, en);
        let (color, what) = match worst {
            FlameOutcome::Fizzled => (
                MINT,
                tr("불꽃이 사그라졌습니다.", "flames sputter and die out."),
            ),
            FlameOutcome::Ignited => (
                DANGER,
                tr(
                    "죽으면서 불길에 휩싸였습니다!",
                    "bursts into flames as it dies!",
                ),
            ),
            FlameOutcome::Exploded => (
                DANGER,
                tr("폭발하며 불길이 번집니다!", "explodes and spreads fire!"),
            ),
        };
        let mut tail = format!(": {what}");
        if deaths.len() > 1 {
            tail.push_str(&format!("  +{}", deaths.len() - 1));
        }
        let who = Combatant::Monster(death.monster.clone());
        let room = usize::from(cols).saturating_sub(2 + tail.width());
        let name = fit_name(&self.actor(game, &who), room);
        Some(self.paint(color, format!("  {name}{tail}")))
    }

    /// Name the first item that the last blast destroyed in sight and count
    /// the others.
    pub(super) fn toll_line(&self, game: &Mission, cols: u16) -> Option<String> {
        let toll = game.world.blast_toll()?;
        let head = self
            .language
            .text("  폭발로 부서진 물품: ", "  Detonation destroyed: ");
        let tail = if toll.destroyed > 1 {
            format!("  +{}", toll.destroyed - 1)
        } else {
            String::new()
        };
        let room = usize::from(cols).saturating_sub(head.width() + tail.width());
        let name = fit_name(&toll.first, room);
        Some(self.paint(DANGER, format!("{head}{name}{tail}")))
    }
}
