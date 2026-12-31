//! BN's failures of a terminal (`computer_session::activate_random_failure`):
//! what happens to the survivor who did not get past its security. One row for
//! each failure that CRT knows; a terminal that lists another one cannot be
//! hacked. BN's two pump failures are on no console.

use anyhow::{Context, Result};

use super::{HackReport, SampleError};
use crate::{
    random::Random,
    world::{
        gates,
        lifecycle::{BirthCause, Newborn, Side},
        World,
    },
    DamageType, FieldKind, Item, MonsterDefinition, Point, SpawnKind, TimedEventKind,
};

/// BN's search by the police after an alarm, in seconds.
const SEARCH: u32 = 30 * 60;
/// Terrain that a `PATH_AVOID_DANGER_1` robot does not step on, although it
/// could move there.
const DEADLY: [&str; 4] = ["t_lava", "t_pit", "t_pit_spiked", "t_pit_glass"];

/// A robot from the compartments of a terminal. It is an ordinary one in every
/// way.
pub(in crate::world) static CONSOLE_FAILURE: BirthCause = BirthCause {
    name: "console_failure",
    wave: gates::W_CONSOLE_CORE_HACKING,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none()
            && birth.side == Side::Wild
            && matches!(birth.kind.as_str(), "mon_manhack" | "mon_secubot")
    },
    shape: |_, _| {},
};

pub(super) struct FailureRule {
    /// BN id.
    name: &'static str,
    /// The wave of the package that brought the row. A game without it treats
    /// the failure as unknown.
    wave: u16,
    pub(super) run: for<'a> fn(&mut World<'a>, &mut Random) -> Result<HackReport>,
}

const fn rule(
    name: &'static str,
    run: for<'a> fn(&mut World<'a>, &mut Random) -> Result<HackReport>,
) -> FailureRule {
    let wave = gates::W_CONSOLE_CORE_HACKING;
    FailureRule { name, wave, run }
}

#[rustfmt::skip] // One line per entry, so that branches can add their own.
static FAILURES: &[FailureRule] = &[
    rule("alarm", |world, _| { world.sound_alarm()?; Ok(HackReport::Alarm) }),
    FailureRule { name: "amigara", wave: gates::W_CONSOLE_ACTIONS, run: |world, rng| world.fail_amigara(rng) },
    rule("damage", |world, rng| Ok(world.console_shock(rng))),
    rule("destroy_blood", |world, _| world.destroy_samples(Sample::Blood).map(HackReport::Blood)),
    rule("destroy_data", |world, _| world.destroy_data().map(HackReport::Data)),
    rule("manhacks", |world, rng| {
        let count = 4 + rng.below(5) as u8;
        Ok(HackReport::Manhacks(world.release_robots("mon_manhack", count, rng)))
    }),
    // BN's null failure: only the lockout stays.
    rule("null", |_, _| Ok(HackReport::Locked)),
    rule("secubots", |world, rng| Ok(HackReport::Secubots(world.release_robots("mon_secubot", 1, rng)))),
    rule("shutdown", |world, _| { world.shut_down_consoles()?; Ok(HackReport::Shutdown) }),
];

pub(super) fn find<'r>(world: &World<'_>, name: &str) -> Option<&'r FailureRule> {
    FAILURES
        .iter()
        .find(|rule| rule.name == name && world.in_wave(rule.wave))
}

#[derive(Clone, Copy)]
enum Sample {
    /// A data bank on the blue square of a scanner.
    Data,
    /// A blood draw kit in a centrifuge.
    Blood,
}

impl World<'_> {
    /// The squares up to `reach` away from the survivor, row by row.
    fn around(&self, reach: u16) -> impl Iterator<Item = Point> {
        let center = self.player;
        let span = |middle: u16| middle.saturating_sub(reach)..=middle.saturating_add(reach);
        let columns = span(center.x);
        span(center.y).flat_map(move |y| columns.clone().map(move |x| Point { x, y }))
    }

    /// BN `failure_shutdown`: every console in the 3x3 round the survivor
    /// breaks, not only the one in use.
    pub(in crate::world) fn shut_down_consoles(&mut self) -> Result<usize> {
        let consoles: Vec<_> = self
            .around(1)
            .filter_map(|p| Some((p, self.map.at(p)?)))
            .filter(|(_, cell)| cell.terrain.flags.contains("CONSOLE"))
            .collect();
        if consoles.is_empty() {
            return Ok(0);
        }
        let broken = self
            .map
            .catalog()
            .terrain("t_console_broken")
            .context("missing broken console")?;
        for &(p, mut cell) in &consoles {
            cell.terrain = broken;
            self.edit_site(p, cell);
        }
        Ok(consoles.len())
    }

    /// BN `failure_alarm`: a siren, and above the ground a police search.
    pub(in crate::world) fn sound_alarm(&mut self) -> Result<()> {
        self.noise(self.player, 100, self.elapsed_moves);
        if self.map.elevation() > 0 && !self.event_queued(TimedEventKind::Wanted) {
            self.schedule_event(TimedEventKind::Wanted, SEARCH)?;
        }
        Ok(())
    }

    /// BN `is_elec_immune`, as far as CRT has its sources. Unlike a hazard
    /// field, a console asks for what is worn in every game.
    pub(in crate::world) fn shock_proof(&self) -> bool {
        self.spell_immune(DamageType::Electric)
            || self.implant_immunity(DamageType::Electric)
            || self.effect_immunity(DamageType::Electric)
            || self.worn_armor_ids().any(|id| {
                self.instance(id)
                    .and_then(|item| self.item_definition(item.kind))
                    .is_some_and(|def| def.flags.contains("ELECTRIC_IMMUNE"))
            })
    }

    /// BN `failure_damage`: one draw for all main parts, past any armor.
    fn console_shock(&mut self, rng: &mut Random) -> HackReport {
        if self.shock_proof() {
            return HackReport::Insulated;
        }
        let loss = 1 + rng.below(10) as u8;
        self.hurt_all(loss.into());
        HackReport::Shock(loss)
    }

    /// BN `monster::will_move_to` for the square of a new robot.
    fn robot_fits(&self, def: &MonsterDefinition, p: Point) -> bool {
        let Some(cell) = self.map.at(p) else {
            return false;
        };
        let terrain = cell.terrain;
        let squeezes = def.combat.size_penalty < 0 && terrain.flags.contains("SMALL_PASSAGE");
        let dangerous = def.flags.contains("PATH_AVOID_DANGER_1")
            && (DEADLY.contains(&terrain.id.as_str())
                || terrain.flags.contains("NO_FLOOR")
                || self
                    .fields_at(p)
                    .any(|(kind, _)| matches!(kind, FieldKind::Fire | FieldKind::Electricity)));
        self.has_room_for(def, p) && !squeezes && !dangerous
    }

    /// BN `failure_manhacks` and `failure_secubots`: each robot comes out on a
    /// free square of the 7x7 round the survivor, seen or not. Returns how many
    /// found room. A mod can remove the robot; then none comes.
    fn release_robots(&mut self, kind: &str, count: u8, rng: &mut Random) -> u8 {
        let data = self.map.catalog();
        let Some(def) = data
            .monster_definition(kind)
            .filter(|_| data.spawn_enabled(SpawnKind::Monster, kind))
        else {
            return 0;
        };
        let mut released = 0;
        for _ in 0..count {
            let free: Vec<_> = self
                .around(3)
                .filter(|&p| self.robot_fits(def, p))
                .collect();
            if free.is_empty() {
                break;
            }
            let position = free[rng.below(free.len() as u64) as usize];
            let young = Newborn {
                kind,
                maker: None,
                side: Side::Wild,
                position,
            };
            if self.give_birth(&CONSOLE_FAILURE, young).is_err() {
                break;
            }
            released += 1;
        }
        released
    }

    /// BN `failure_destroy_data`, with the drives on the scanners around.
    pub(in crate::world) fn destroy_data(&mut self) -> Result<SampleError> {
        self.destroy_samples(Sample::Data)
    }

    /// BN `failure_destroy_data` and `failure_destroy_blood`: every machine in
    /// the 5x5 round the survivor. Reports the first one in row order, or that
    /// a sample was destroyed.
    fn destroy_samples(&mut self, sample: Sample) -> Result<SampleError> {
        let machines: Vec<_> = self
            .around(2)
            .filter(|&p| {
                self.map.at(p).is_some_and(|cell| match sample {
                    Sample::Data => cell.terrain.id == "t_floor_blue",
                    Sample::Blood => cell.furniture.is_some_and(|f| f.id == "f_centrifuge"),
                })
            })
            .collect();
        let mut report = None;
        for p in machines {
            let found = self.destroy_sample(sample, p);
            if report.is_none() || found == SampleError::Destroyed {
                report = Some(found);
            }
        }
        Ok(report.unwrap_or(SampleError::NoMachine))
    }

    fn destroy_sample(&mut self, sample: Sample, p: Point) -> SampleError {
        // For BN a corpse is one more item of the square. CRT keeps it apart.
        let bodies = self.corpses().filter(|body| body.position == p).count();
        let kind: Item = match (self.items_at(p), bodies) {
            ([], 0) => return SampleError::Nothing,
            ([], 1) => return SampleError::WrongItem,
            (&[(kind, 1)], 0) => kind,
            _ => return SampleError::Several,
        };
        let Some(id) = self
            .instances()
            .find(|item| item.position == Some(p) && item.kind == kind)
            .map(|item| item.id)
        else {
            return SampleError::Nothing;
        };
        match sample {
            Sample::Data => {
                if self.item_id(kind) != "usb_drive" {
                    return SampleError::WrongItem;
                }
                if !self.has_recording(id) {
                    return SampleError::Empty;
                }
                self.forget_recording(id);
            }
            Sample::Blood => {
                if self.item_id(kind) != "vacutainer" {
                    return SampleError::WrongItem;
                }
                let Some(liquid) = self.contents(id) else {
                    return SampleError::Empty;
                };
                if !self
                    .item_definition(liquid.kind)
                    .is_some_and(|def| def.flags.contains("IS_BLOOD"))
                {
                    return SampleError::WrongContent;
                }
            }
        }
        self.dismiss_item(id);
        SampleError::Destroyed
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, path::Path};

    use super::*;
    use crate::{Catalog, MapSpec};

    /// The table is searched by the BN id and only in a game with the wave of
    /// the row, so a name must be there once.
    #[test]
    fn a_failure_has_one_row() {
        let mut names: Vec<_> = FAILURES.iter().map(|rule| rule.name).collect();
        names.dedup();
        assert_eq!(names.len(), FAILURES.len());
        assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
    }

    /// The blood data of an imported BN save counts as contents of its drive
    /// until all of it is handed in. Only then is the drive an empty one.
    #[test]
    fn an_imported_file_is_on_its_drive() {
        let data = Catalog::from_json(
            r#"[{"type":"terrain","id":"t_floor_blue","name":"pad","symbol":".","move_cost":2},
                {"type":"GENERIC","id":"usb_drive","name":"drive","volume":"10 ml","weight":"10 g"}]"#,
        )
        .unwrap();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows":["..."],"fill_ter":"t_floor_blue"
        }))
        .unwrap();
        let pad = Point { x: 2, y: 0 };
        for (files, expected) in [(1, SampleError::Destroyed), (0, SampleError::Empty)] {
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            let drive = w.place_single_by_id(pad, "usb_drive").unwrap();
            let kind = data.item_kind("usb_drive").unwrap();
            w.items.analysis_files = Some([(drive, (kind, files))].into());
            assert_eq!(w.destroy_sample(Sample::Data, pad), expected);
            assert_eq!(w.instance(drive).is_none(), files > 0);
        }
    }

    /// BN counts a corpse on the scanner or in the centrifuge as an item: with
    /// the sample there are two, and nothing breaks. Alone it is the wrong one.
    #[test]
    fn a_corpse_counts_as_an_item_on_a_machine() {
        let data = Catalog::from_json(
            r#"[{"type":"terrain","id":"t_floor_blue","name":"pad","symbol":".","move_cost":2},
                {"type":"MONSTER","id":"dummy","speed":0,"hp":1},
                {"type":"GENERIC","id":"rock","name":"rock","volume":"10 ml","weight":"10 g"}]"#,
        )
        .unwrap();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows":["..."],"fill_ter":"t_floor_blue"
        }))
        .unwrap();
        let pad = Point { x: 2, y: 0 };
        for sample in [Sample::Data, Sample::Blood] {
            for (items, expected) in [(0, SampleError::WrongItem), (1, SampleError::Several)] {
                let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
                w.enable_lifecycle(42).unwrap();
                w.spawn_monster(pad, "dummy").unwrap();
                assert!(w.kill_monster(0));
                assert_eq!(w.corpses().count(), 1);
                for _ in 0..items {
                    w.place_single_by_id(pad, "rock").unwrap();
                }
                assert_eq!(w.destroy_sample(sample, pad), expected);
                assert_eq!(w.items_at(pad).len(), items);
            }
        }
    }

    /// Every failure on a console of BN's data has a row, so each of them can
    /// be hacked.
    #[test]
    fn every_failure_of_the_data_has_a_row() {
        fn collect(value: &serde_json::Value, found: &mut BTreeSet<String>) {
            if let Some(failures) = value.get("failures").and_then(|f| f.as_array()) {
                let ids = failures.iter().filter_map(|f| f["action"].as_str());
                found.extend(ids.map(str::to_owned));
            }
            let fields = value.as_object().into_iter().flat_map(|o| o.values());
            let entries = value.as_array().into_iter().flatten();
            fields.chain(entries).for_each(|v| collect(v, found));
        }
        fn read(path: &Path, found: &mut BTreeSet<String>) {
            if path.is_dir() {
                let entries = std::fs::read_dir(path).unwrap();
                entries.for_each(|entry| read(&entry.unwrap().path(), found));
            } else if path.extension().is_some_and(|e| e == "json") {
                let text = std::fs::read_to_string(path).unwrap();
                if text.contains("\"failures\"") {
                    collect(&serde_json::from_str(&text).unwrap(), found);
                }
            }
        }
        let mut found = BTreeSet::new();
        read(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"),
            &mut found,
        );
        assert!(found.contains("damage"), "{found:?}");
        let unknown: Vec<_> = found
            .iter()
            .filter(|name| FAILURES.iter().all(|rule| rule.name != *name))
            .collect();
        assert!(unknown.is_empty(), "{unknown:?}");
    }
}
