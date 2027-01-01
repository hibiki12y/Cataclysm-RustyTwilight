//! Implants on the powers screen that act once when chosen, some of them at a
//! target. `.` runs the implant, `h/l/u/n` move its square and `,/;` cycle
//! through the creatures in sight.

use anyhow::{Context, Result};
use crt_core::{BionicAim, Point, World};

use super::{
    powers::{PowersMenu, PowersPage, PowersReport},
    Session,
};
use crate::mission::Mission;

impl Session<'_> {
    /// BN keeps the window open. Each recorded change also leaves it so the
    /// following action replays from the map regardless of cursor movement.
    pub(super) fn bionic_setting(&mut self, key: char) -> Result<()> {
        let menu = &mut self.powers;
        let w = &mut self.mission.world;
        let Some((b, _)) = w.installed_bionics().nth(menu.index) else {
            return Ok(());
        };
        let id = &b.id;
        let choosing = menu.choosing_start;
        if choosing {
            let percent = match key {
                '0' => {
                    menu.choosing_start = false;
                    return Ok(());
                }
                'o' => 0,
                't' => 25,
                'f' => 50,
                's' => 75,
                'a' => 99,
                _ => anyhow::bail!("choose a start threshold"),
            };
            w.set_bionic_auto_start(id, Some(percent))?;
            menu.choosing_start = false;
        } else if key == 'H' {
            w.toggle_bionic_sprite(id)?;
        } else if w.bionic_fuel_saving(id).is_none() {
            menu.blocked = true;
            menu.blocked_reason = Some(if key == 'S' {
                "fuel_saving"
            } else {
                "auto_start"
            });
            anyhow::bail!("not a fueled implant");
        } else if key == 'S' {
            w.toggle_bionic_fuel_saving(id)?;
        } else if w.bionic_auto_start(id).is_some() {
            w.set_bionic_auto_start(id, None)?;
        } else {
            menu.typing = false;
            menu.choosing_start = true;
            return Ok(());
        }
        menu.typing = false;
        self.commands.truncate(self.committed);
        let prompt = if choosing { "A" } else { "" };
        self.commands
            .push_str(&format!("0b{}{prompt}{key}0", menu.index + 1));
        self.commit_setting();
        Ok(())
    }
}

impl PowersMenu {
    /// The implant of the chosen row, when it takes a target.
    pub(crate) fn bionic_aim(self, w: &World) -> Option<BionicAim> {
        if self.page != PowersPage::Implants {
            return None;
        }
        let (b, _) = w.installed_bionics().nth(self.index)?;
        w.bionic_use(&b.id).filter(|&aim| aim != BionicAim::None)
    }

    /// Whether the cursor of the chosen implant may stand on `p`.
    pub(crate) fn bionic_square(self, w: &World, p: Point) -> bool {
        let origin = w.player();
        let near = p.x.abs_diff(origin.x).max(p.y.abs_diff(origin.y));
        !self.typing
            && self.target == 0
            && w.map().at(p).is_some()
            && match self.bionic_aim(w) {
                Some(BionicAim::Adjacent) => near == 1,
                Some(BionicAim::Square) => true,
                _ => false,
            }
    }

    /// The square that `.` would use: the cursor, else the listed creature.
    pub(crate) fn bionic_target(self, w: &World) -> Option<Point> {
        match self.bionic_aim(w)? {
            BionicAim::Square => self
                .aim
                .or_else(|| Self::targets(w).get(self.target).copied()),
            _ => self.aim,
        }
    }

    /// Run the implant of the chosen row and record the keys that chose it.
    pub(super) fn run_bionic(self, next: &mut World, id: &str, command: &mut String) -> Result<()> {
        let target = match self.bionic_aim(next) {
            Some(_) => Some(self.target_keys(next, command)?),
            None => None,
        };
        next.use_bionic(id, target)
    }

    /// Whether the chosen implant has a gun that `+` can steady first.
    pub(crate) fn gun_aims(self, w: &World) -> bool {
        self.page == PowersPage::Implants
            && w.ranged_enabled()
            && self.bionic_aim(w) == Some(BionicAim::Square)
    }

    /// `+` aims the built-in gun at the chosen square and records the keys.
    pub(super) fn aim_implant(self, game: &mut Mission) -> Result<String> {
        let mut next = game.world.clone();
        next.clear_action_feedback();
        let start = next.elapsed_moves();
        let (b, _) = next
            .installed_bionics()
            .nth(self.index)
            .context("no implant")?;
        let mut command = format!("0b{}", self.index + 1);
        let target = self.target_keys(&next, &mut command)?;
        next.aim_bionic(&b.id, target)?;
        command.push('+');
        let report = PowersReport {
            action: PowersPage::Implants,
            moves: next.elapsed_moves() - start,
            complete: true,
            units: 5,
            hits: 0,
            healed: 0,
            experience: None,
            self_damage: None,
            fuel_j: None,
            drawn: Vec::new(),
        };
        game.world = next;
        game.last = None;
        if game.world.hp() == 0 {
            game.phase = crate::mission::Phase::Dead;
        }
        game.clear_work_reports();
        game.campaign.as_mut().context("campaign")?.powers_report = Some(report);
        Ok(command)
    }

    /// The keys that chose the square, and the square.
    fn target_keys(self, w: &World, command: &mut String) -> Result<Point> {
        if let Some(p) = self.aim {
            let origin = w.player();
            let across = if p.x < origin.x { "h" } else { "l" };
            command.push_str(&across.repeat(usize::from(p.x.abs_diff(origin.x))));
            let down = if p.y < origin.y { "u" } else { "n" };
            command.push_str(&down.repeat(usize::from(p.y.abs_diff(origin.y))));
        } else {
            command.push_str(&";".repeat(self.target));
        }
        self.bionic_target(w).context("choose a target")
    }
}
