//! BN `emp_blast` effects on consoles and card readers (`src/explosion.cpp`).
//! Consoles always turn into `t_console_broken`. Card readers roll 1..=100:
//! 1..=39 breaks the reader, 40..=80 does nothing, 81..=92 unlocks nearby
//! `t_door_metal_locked` tiles to `t_floor`, and 93..=100 does both.
use crate::{gates, Point, World};

const CARD_READER_DOOR_RADIUS: i32 = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Machine {
    Console,
    CardReader,
}

fn is_emp_card_reader(terrain: &str) -> bool {
    matches!(
        terrain,
        "t_card_science" | "t_card_military" | "t_card_industrial"
    )
}

impl World<'_> {
    /// Apply BN `emp_blast` terrain effects to every exposed console and card
    /// reader within `radius` of `center` in deterministic row-major order.
    pub(super) fn emp_machines(&mut self, center: Point, radius: u16) {
        if !self.in_wave(gates::COMBAT_EMP_MACHINES) || !self.settlement_enabled() {
            return;
        }
        let ys = center.y.saturating_sub(radius)..=center.y.saturating_add(radius);
        let xs = center.x.saturating_sub(radius)..=center.x.saturating_add(radius);
        let mut targets = Vec::new();
        for y in ys {
            for x in xs.clone() {
                let at = Point { x, y };
                let Some(cell) = self.map.at(at) else {
                    continue;
                };
                if self.exposed(center, at, radius).is_none() {
                    continue;
                }
                let is_console = cell.terrain.flags.contains("CONSOLE")
                    || cell.furniture.is_some_and(|f| f.flags.contains("CONSOLE"));
                if is_console {
                    targets.push((at, Machine::Console));
                } else if is_emp_card_reader(&cell.terrain.id) {
                    targets.push((at, Machine::CardReader));
                }
            }
        }
        if targets.is_empty() {
            return;
        }
        for (at, kind) in targets {
            match kind {
                Machine::Console => self.break_console_by_emp(at),
                Machine::CardReader => self.emp_card_reader(at),
            }
        }
    }

    fn break_console_by_emp(&mut self, at: Point) {
        let Some(broken) = self.map.catalog().terrain("t_console_broken") else {
            return;
        };
        let Some(mut cell) = self.map.at(at) else {
            return;
        };
        cell.terrain = broken;
        self.edit_site(at, cell);
    }

    fn emp_card_reader(&mut self, at: Point) {
        let rn = 1 + self.pulse_rolls().below(100);
        if !(40..=92).contains(&rn) {
            if let Some(broken) = self.map.catalog().terrain("t_card_reader_broken") {
                if let Some(mut cell) = self.map.at(at) {
                    cell.terrain = broken;
                    self.edit_site(at, cell);
                }
            }
        }
        if rn > 80 {
            self.open_card_reader_doors(at);
        }
    }

    fn open_card_reader_doors(&mut self, center: Point) {
        let Some(floor) = self.map.catalog().terrain("t_floor") else {
            return;
        };
        for dy in -CARD_READER_DOOR_RADIUS..=CARD_READER_DOOR_RADIUS {
            for dx in -CARD_READER_DOOR_RADIUS..=CARD_READER_DOOR_RADIUS {
                let (Ok(x), Ok(y)) = (
                    u16::try_from(i32::from(center.x) + dx),
                    u16::try_from(i32::from(center.y) + dy),
                ) else {
                    continue;
                };
                let at = Point { x, y };
                if let Some(mut cell) = self.map.at(at) {
                    if cell.terrain.id == "t_door_metal_locked" {
                        cell.terrain = floor;
                        self.edit_site(at, cell);
                    }
                }
            }
        }
    }
}
