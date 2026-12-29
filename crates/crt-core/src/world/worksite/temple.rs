//! Temple switches and pedestals: `fswitch`, `pedestal_temple`, and
//! `pedestal_wyrm` (BN `src/iexamine.cpp`).

use anyhow::{ensure, Context, Result};

use crate::{
    gates,
    random::Random,
    world::{
        work::{Choice, Finish, Job, Plan, Target, Words},
        TimedEventKind, World,
    },
    Cell, Point,
};

const PETRIFIED_EYE: &str = "petrified_eye";

const SWITCH_TERRAINS: [&str; 4] = ["t_switch_rg", "t_switch_gb", "t_switch_rb", "t_switch_even"];

/// Flip a color-rock switch in the temple (BN `iexamine::fswitch`).
pub(super) const FSWITCH: Job = Job {
    id: "temple_fswitch",
    wave: gates::W_TEMPLE,
    name: ("사원 스위치 전환", "Flip temple switch"),
    choices: |world, _, target| {
        if let Target::Square(at) = *target {
            if world.temple_switch_at(at) {
                return vec![Choice::default()];
            }
        }
        Vec::new()
    },
    plan: |_, _| {
        Ok(Plan {
            moves: 100,
            ..Plan::default()
        })
    },
    finish: |world, work| {
        if let Target::Square(at) = work.order.target {
            let _ = world.flip_temple_switch(at)?;
        }
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

/// Place a petrified eye on the temple pedestal (BN `iexamine::pedestal_temple`).
pub(super) const PEDESTAL_TEMPLE: Job = Job {
    id: "temple_pedestal",
    wave: gates::W_TEMPLE,
    name: ("받침대에 눈 놓기", "Place eye on pedestal"),
    choices: |world, _, target| {
        if let Target::Square(at) = *target {
            if world
                .map
                .at(at)
                .is_some_and(|c| c.terrain.id == "t_pedestal_temple")
            {
                return vec![Choice::default()];
            }
        }
        Vec::new()
    },
    plan: |world, order| {
        if let Target::Square(at) = order.target {
            if world.eye_on_ground_or_carried(at).is_some() {
                return Ok(Plan::default());
            }
        }
        Err(Words::new(
            "이 받침대는 눈 모양의 도형이 새겨져 있고, 맨 위에는 큰 반구 형태의 흔적이 있습니다.",
            "This pedestal is engraved in eye-shaped diagrams, and has a large semi-spherical indentation at the top.",
        ))
    },
    finish: |world, work| {
        if let Target::Square(at) = work.order.target {
            if world.use_temple_pedestal(at)? {
                return Ok(Finish {
                    said: vec![Words::new(
                        "받침대가 바닥 안으로 사라집니다...",
                        "The pedestal sinks into the ground…",
                    )],
                    ..Finish::default()
                });
            }
        }
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

/// Remove the petrified eye from the wyrm pedestal (BN `iexamine::pedestal_wyrm`).
pub(super) const PEDESTAL_WYRM: Job = Job {
    id: "temple_pedestal_wyrm",
    wave: gates::W_TEMPLE,
    name: ("받침대에서 눈 꺼내기", "Take eye from pedestal"),
    choices: |world, _, target| {
        if let Target::Square(at) = *target {
            if world
                .map
                .at(at)
                .is_some_and(|c| c.terrain.id == "t_pedestal_wyrm")
                && world.item_id_on_ground(at, PETRIFIED_EYE).is_some()
            {
                return vec![Choice::default()];
            }
        }
        Vec::new()
    },
    finish: |world, work| {
        if let Target::Square(at) = work.order.target {
            let _ = world.use_wyrm_pedestal(at)?;
        }
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

impl World<'_> {
    fn in_reach(&self, at: Point) -> bool {
        self.player.x.abs_diff(at.x) <= 1 && self.player.y.abs_diff(at.y) <= 1
    }

    fn temple_switch_at(&self, at: Point) -> bool {
        self.map
            .at(at)
            .is_some_and(|c| SWITCH_TERRAINS.contains(&c.terrain.id.as_str()))
    }

    fn item_id_on_ground(&self, at: Point, wanted: &str) -> Option<u64> {
        self.instances()
            .find(|it| it.position == Some(at) && self.item_id(it.kind) == wanted)
            .map(|it| it.id)
    }

    fn eye_on_ground_or_carried(&self, at: Point) -> Option<u64> {
        self.item_id_on_ground(at, PETRIFIED_EYE)
            .or_else(|| self.carrying_item_id(PETRIFIED_EYE))
    }

    /// Flip a temple switch at `at` (BN `iexamine::fswitch`). Toggles matching
    /// colored rock/floor tiles across `y in at.y..=at.y + 5` and schedules
    /// `TimedEventKind::TempleSpawn` in 3 seconds when lifecycle is enabled.
    /// Returns the number of tiles changed. Rock never closes over a creature,
    /// see `set_temple_tiles`.
    pub fn flip_temple_switch(&mut self, at: Point) -> Result<usize> {
        ensure!(
            self.in_wave(gates::W_TEMPLE),
            "temple switch needs wave {}",
            gates::W_TEMPLE
        );
        ensure!(self.in_reach(at), "temple switch is out of reach");
        let switch_id = self
            .map
            .at(at)
            .context("switch square out of bounds")?
            .terrain
            .id
            .clone();
        ensure!(
            SWITCH_TERRAINS.contains(&switch_id.as_str()),
            "square is not a temple switch"
        );
        let y_end = (at.y.saturating_add(5)).min(self.map.height().saturating_sub(1));
        let width = self.map.width();
        let mut updates = Vec::new();
        for y in at.y..=y_end {
            if switch_id == "t_switch_even" && (y - at.y) % 2 != 1 {
                continue;
            }
            for x in 0..width {
                let p = Point { x, y };
                let Some(cell) = self.map.at(p) else {
                    continue;
                };
                if let Some(next_id) = toggled_terrain(&switch_id, &cell.terrain.id) {
                    if let Some(terrain) = self.map.catalog().terrain(next_id) {
                        updates.push((p, Cell { terrain, ..cell }));
                    }
                }
            }
        }
        let changed = self.set_temple_tiles(updates);
        if self.lifecycle.is_some() {
            self.schedule_event(TimedEventKind::TempleSpawn, 3)?;
        }
        Ok(changed)
    }

    /// Use the temple pedestal at `at` with a `petrified_eye` on `at` or
    /// carried by the survivor (BN `iexamine::pedestal_temple`). Consumes the
    /// eye, turns the pedestal into `t_dirt`, and schedules `TempleOpen` in
    /// 10 seconds.
    pub fn use_temple_pedestal(&mut self, at: Point) -> Result<bool> {
        ensure!(
            self.in_wave(gates::W_TEMPLE),
            "temple pedestal needs wave {}",
            gates::W_TEMPLE
        );
        ensure!(self.in_reach(at), "temple pedestal is out of reach");
        let cell = self.map.at(at).context("pedestal square out of bounds")?;
        ensure!(
            cell.terrain.id == "t_pedestal_temple",
            "square is not a temple pedestal"
        );
        let Some(eye) = self.eye_on_ground_or_carried(at) else {
            return Ok(false);
        };
        let dirt = self
            .map
            .catalog()
            .terrain("t_dirt")
            .context("catalog missing t_dirt")?;
        self.dismiss_item(eye);
        self.edit_site(
            at,
            Cell {
                terrain: dirt,
                ..cell
            },
        );
        self.schedule_event(TimedEventKind::TempleOpen, 10)?;
        Ok(true)
    }

    /// Remove the `petrified_eye` from the wyrm pedestal at `at`
    /// (BN `iexamine::pedestal_wyrm`). Moves the eye to the survivor, spawns
    /// dark wyrms around every `t_orifice`, emits a vol-100 sound, turns the
    /// pedestal into `t_rock_floor`, and schedules `SpawnWyrms` in 30–60s.
    pub fn use_wyrm_pedestal(&mut self, at: Point) -> Result<bool> {
        ensure!(
            self.in_wave(gates::W_TEMPLE),
            "wyrm pedestal needs wave {}",
            gates::W_TEMPLE
        );
        ensure!(self.in_reach(at), "wyrm pedestal is out of reach");
        let cell = self.map.at(at).context("pedestal square out of bounds")?;
        ensure!(
            cell.terrain.id == "t_pedestal_wyrm",
            "square is not a wyrm pedestal"
        );
        let Some(eye) = self.item_id_on_ground(at, PETRIFIED_EYE) else {
            return Ok(false);
        };
        let rock_floor = self
            .map
            .catalog()
            .terrain("t_rock_floor")
            .context("catalog missing t_rock_floor")?;
        let eye_kind = self
            .map
            .catalog()
            .item_kind(PETRIFIED_EYE)
            .context("catalog missing petrified_eye")?;
        self.insert_items(eye_kind, 1, None)?;
        self.dismiss_item(eye);
        let mut rng = Random(self.combat.0 ^ self.elapsed_moves ^ 0x7779_726d);
        if self.lifecycle.is_some() {
            self.spawn_wyrms_at_orifices(&mut rng);
        }
        self.noise(at, 100, self.elapsed_moves);
        self.edit_site(
            at,
            Cell {
                terrain: rock_floor,
                ..cell
            },
        );
        if self.lifecycle.is_some() {
            let delay = 30 + rng.below(31) as u32;
            self.schedule_event(TimedEventKind::SpawnWyrms, delay)?;
        }
        Ok(true)
    }
}

fn toggled_terrain(switch: &str, current: &str) -> Option<&'static str> {
    match switch {
        "t_switch_rg" => match current {
            "t_rock_red" => Some("t_floor_red"),
            "t_floor_red" => Some("t_rock_red"),
            "t_rock_green" => Some("t_floor_green"),
            "t_floor_green" => Some("t_rock_green"),
            _ => None,
        },
        "t_switch_gb" => match current {
            "t_rock_blue" => Some("t_floor_blue"),
            "t_floor_blue" => Some("t_rock_blue"),
            "t_rock_green" => Some("t_floor_green"),
            "t_floor_green" => Some("t_rock_green"),
            _ => None,
        },
        "t_switch_rb" => match current {
            "t_rock_blue" => Some("t_floor_blue"),
            "t_floor_blue" => Some("t_rock_blue"),
            "t_rock_red" => Some("t_floor_red"),
            "t_floor_red" => Some("t_rock_red"),
            _ => None,
        },
        "t_switch_even" => match current {
            "t_rock_red" => Some("t_floor_red"),
            "t_floor_red" => Some("t_rock_red"),
            "t_rock_green" => Some("t_floor_green"),
            "t_floor_green" => Some("t_rock_green"),
            "t_rock_blue" => Some("t_floor_blue"),
            "t_floor_blue" => Some("t_rock_blue"),
            _ => None,
        },
        _ => None,
    }
}
