//! Implants on the powers screen that act once when chosen, some of them at a
//! target. `.` runs the implant, `h/l/u/n` move its square and `,/;` cycle
//! through the creatures in sight.

use anyhow::{Context, Result};
use crt_core::{BionicAim, Point, World};

use super::powers::{PowersMenu, PowersPage};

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
        let target = if self.bionic_aim(next).is_some() {
            if let Some(p) = self.aim {
                let origin = next.player();
                let across = if p.x < origin.x { "h" } else { "l" };
                command.push_str(&across.repeat(usize::from(p.x.abs_diff(origin.x))));
                let down = if p.y < origin.y { "u" } else { "n" };
                command.push_str(&down.repeat(usize::from(p.y.abs_diff(origin.y))));
            } else {
                command.push_str(&";".repeat(self.target));
            }
            Some(self.bionic_target(next).context("choose a target")?)
        } else {
            None
        };
        next.use_bionic(id, target)
    }
}
