//! Special construction callbacks from BN `src/construction.cpp`:
//! `check_no_trap`, `done_grave`, `done_vehicle`, `done_trunk_plank`,
//! `done_window_curtains`, `done_extract_maybe_revert_to_dirt`,
//! `done_mark_firewood`, and `done_mark_practice_target`.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};

use super::World;
use crate::character::{MoraleGain, MoraleSubject};
use crate::crafting::RecipeCatalog;
use crate::world::gates;
use crate::Point;

const FIREWOOD_TRAP: &str = "tr_firewood_source";
const PRACTICE_TRAP: &str = "tr_practice_target";

/// Output counts from `done_trunk_plank` (`src/construction.cpp:1881`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TrunkPlankReport {
    pub logs: u32,
    pub planks: u32,
    pub splinters: u32,
}

/// Summary of `done_grave` (`src/construction.cpp:1890`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GraveReport {
    pub buried: usize,
    pub proper_burial: bool,
    pub morale_bonus: i32,
}

impl World<'_> {
    fn require_special_constructions(&self) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_CONSTRUCTION_SPECIAL),
            "special constructions require items-construction-special rules"
        );
        Ok(())
    }

    /// BN `construct::check_no_trap`: true only when no trap occupies `p`.
    pub fn check_no_trap(&self, p: Point) -> bool {
        self.traps_on(p).next().is_none()
    }

    /// BN `construct::done_mark_firewood`.
    pub fn done_mark_firewood(&mut self, p: Point) -> Result<()> {
        self.require_special_constructions()?;
        ensure!(self.check_no_trap(p), "trap on the construction site");
        self.mark_trap(p, FIREWOOD_TRAP)
    }

    /// BN `construct::done_mark_practice_target`.
    pub fn done_mark_practice_target(&mut self, p: Point) -> Result<()> {
        self.require_special_constructions()?;
        ensure!(self.check_no_trap(p), "trap on the construction site");
        self.mark_trap(p, PRACTICE_TRAP)
    }

    fn drop_item_at_player(&mut self, id: &str, count: u32) -> Result<()> {
        let item = self
            .map
            .catalog()
            .item_kind(id)
            .with_context(|| format!("unknown item {id}"))?;
        let count = u16::try_from(count).with_context(|| format!("too many {id} items"))?;
        self.place_ground_stack(self.player, item, count)
    }

    /// BN `construct::done_window_curtains`: drops nails (1..=4), 2 sheets,
    /// 1 stick, and 1 string_36 on the survivor's square.
    pub fn done_window_curtains(&mut self) -> Result<()> {
        self.require_special_constructions()?;
        let mut rolls = self.settlement.as_ref().context("no settlement")?.rolls;
        let nails = 1 + rolls.below(4) as u32;
        for (id, count) in [
            ("nail", nails),
            ("sheet", 2),
            ("stick", 1),
            ("string_36", 1),
        ] {
            self.drop_item_at_player(id, count)?;
        }
        self.settlement.as_mut().context("no settlement")?.rolls = rolls;
        Ok(())
    }

    /// BN `construct::done_extract_maybe_revert_to_dirt`: 1/10 chance to turn
    /// the extraction square back to `t_dirt`. Returns true if reverted.
    pub fn done_extract_maybe_revert_to_dirt(&mut self, p: Point) -> Result<bool> {
        self.require_special_constructions()?;
        let dirt = self
            .map
            .catalog()
            .terrain("t_dirt")
            .context("missing t_dirt")?;
        let mut cell = self.map.at(p).context("site outside map")?;
        let mut rolls = self.settlement.as_ref().context("no settlement")?.rolls;
        let revert = rolls.below(10) == 0;
        self.settlement.as_mut().context("no settlement")?.rolls = rolls;
        if revert {
            cell.terrain = dirt;
            self.edit_site(p, cell);
            self.refresh_senses();
        }
        Ok(revert)
    }

    /// BN `construct::done_trunk_plank`: cuts `rng(2, 3)` logs into planks and
    /// splinters using fabrication skill (`chop_planks_finish`).
    pub fn done_trunk_plank(&mut self) -> Result<TrunkPlankReport> {
        self.require_special_constructions()?;
        let fab = i32::from(self.skill("fabrication"));
        let mut rolls = self.settlement.as_ref().context("no settlement")?.rolls;
        let logs = 2 + rolls.below(2) as u32;
        let mut report = TrunkPlankReport {
            logs,
            ..Default::default()
        };
        for _ in 0..logs {
            let raw = (2.0 + f64::from(fab) + rolls.normal_offset(1.0)).round() as i32;
            let planks = raw.clamp(0, 10) as u32;
            let wasted = 10 - planks;
            let scraps = wasted + rolls.below(u64::from(wasted * 2) + 1) as u32;
            report.planks += planks;
            report.splinters += scraps;
        }
        if report.planks > 0 {
            self.drop_item_at_player("2x4", report.planks)?;
        }
        if report.splinters > 0 {
            self.drop_item_at_player("splinter", report.splinters)?;
        }
        self.settlement.as_mut().context("no settlement")?.rolls = rolls;
        Ok(report)
    }

    /// BN `construct::done_grave`: buries corpses on `p`, grants `morale_funeral`
    /// to `SPIRITUAL` survivors for human corpses, and clears `SEALED` grave
    /// furniture on a proper burial.
    pub fn done_grave(&mut self, p: Point) -> Result<GraveReport> {
        self.require_special_constructions()?;
        let mut cell = self.map.at(p).context("site outside map")?;
        let proper_burial = cell.furniture.is_some_and(|f| f.flags.contains("SEALED"));
        let burial_morale = if proper_burial { 50 } else { 25 };
        let buried = self.bury_corpses_at(p);
        let spiritual = self.has_mutation("SPIRITUAL");
        let mut granted = 0;
        for monster_id in &buried {
            let is_human = self
                .map
                .catalog()
                .monster_definition(monster_id)
                .is_some_and(|d| d.flags.contains("HUMAN"));
            if is_human && spiritual {
                let gain = MoraleGain {
                    kind: "morale_funeral",
                    subject: MoraleSubject::None,
                    bonus: burial_morale,
                    max: 75,
                    lasts: 86_400,
                    fades: 3_600,
                    capped: false,
                };
                if self.training().is_some() && self.add_morale(&gain).is_ok() {
                    granted = burial_morale;
                }
            }
        }
        if proper_burial {
            cell.furniture = None;
            self.edit_site(p, cell);
            self.refresh_senses();
        }
        Ok(GraveReport {
            buried: buried.len(),
            proper_burial,
            morale_bonus: granted,
        })
    }

    /// BN `construct::done_vehicle`: delegates to [`World::build_vehicle`].
    pub fn done_vehicle(
        &mut self,
        p: Point,
        part: &str,
        recipes: &RecipeCatalog,
        skills: &BTreeMap<String, u8>,
    ) -> Result<(u32, crate::world::vehicles::VehicleReport)> {
        self.require_special_constructions()?;
        self.build_vehicle(p, part, recipes, skills)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::death::KillCredit;
    use crate::{Calendar, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::path::Path;
    use std::sync::OnceLock;

    fn p(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_with_start_maps(&root).unwrap().0
        })
    }

    fn world(wave: Option<Wave>) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", ".....", "....."],
            "fill_ter": "t_dirt",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), p(1, 1)).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data())).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_ranged().unwrap();
        w.enable_traps(42).unwrap();
        w
    }

    /// `done_mark_firewood` and `done_mark_practice_target` persist across
    /// snapshots, refuse occupied trap tiles (`check_no_trap`), and are
    /// rejected on earlier waves.
    #[test]
    fn markers_persist_and_refuse_occupied_or_old_wave() {
        let mut w = world(Some(Wave::CURRENT));
        let site = p(2, 1);
        assert!(w.check_no_trap(site));
        w.done_mark_firewood(site).unwrap();
        assert!(!w.check_no_trap(site));
        assert!(w.done_mark_practice_target(site).is_err());
        w.done_mark_practice_target(p(3, 1)).unwrap();

        let snap = w.snapshot().unwrap();
        let mut copy = world(Some(Wave::CURRENT));
        copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(
            copy.known_trap(site).map(|t| t.id.as_str()),
            Some("tr_firewood_source")
        );
        assert_eq!(
            copy.known_trap(p(3, 1)).map(|t| t.id.as_str()),
            Some("tr_practice_target")
        );

        let mut old = world(Some(Wave::of_release("0.209.0").unwrap()));
        assert!(old.done_mark_firewood(site).is_err());
        assert!(old.restore_snapshot(&snap, |_| unreachable!()).is_err());
    }

    /// `done_window_curtains` spawns nails (1..=4), 2 sheets, 1 stick, and
    /// 1 string_36; `done_trunk_plank` yields planks and splinters from 2..=3
    /// logs; `done_extract_maybe_revert_to_dirt` reverts roughly 1/10 of clay
    /// tiles to `t_dirt`.
    #[test]
    fn curtains_trunk_planks_and_extract_follow_bn() {
        let mut w = world(Some(Wave::CURRENT));
        w.done_window_curtains().unwrap();
        let counts: BTreeMap<_, _> = w
            .items_at(p(1, 1))
            .iter()
            .map(|&(k, n)| (w.item_id(k).to_owned(), n))
            .collect();
        assert!((1..=4).contains(&counts["nail"]));
        assert_eq!(counts["sheet"], 2);
        assert_eq!(counts["stick"], 1);
        assert_eq!(counts["string_36"], 1);

        let mut t = world(Some(Wave::CURRENT));
        let report = t.done_trunk_plank().unwrap();
        assert!((2..=3).contains(&report.logs));
        assert!(report.planks + report.splinters > 0);

        let mut reverted = 0;
        let clay = data().terrain("t_clay").unwrap();
        for seed in 0..50_u64 {
            let mut e = world(Some(Wave::CURRENT));
            e.settlement.as_mut().unwrap().rolls =
                crate::random::Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let cell = crate::Cell {
                terrain: clay,
                furniture: None,
            };
            e.set_site_tile(p(2, 1), cell);
            if e.done_extract_maybe_revert_to_dirt(p(2, 1)).unwrap() {
                reverted += 1;
                assert_eq!(e.map.at(p(2, 1)).unwrap().terrain.id, "t_dirt");
            }
        }
        assert!(reverted > 0 && reverted < 20, "reverted={reverted}/50");
    }

    /// Placing a firewood marker on a tile whose initial map trap was
    /// removed persists cleanly across `snapshot()` and `restore_snapshot()`.
    #[test]
    fn marker_on_removed_initial_trap_round_trips() {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", ".....", "....."],
            "fill_ter": "t_dirt",
        }))
        .unwrap();
        let site = p(2, 0);
        let make = || {
            let mut map = spec.build(data()).unwrap();
            map.initial_traps.push(crate::TrapPlacement {
                position: site,
                id: "tr_beartrap",
            });
            let mut w = World::new(map, p(1, 1)).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data())).unwrap();
            w.seed_combat(42);
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_lifecycle(42).unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.enable_ranged().unwrap();
            w.enable_traps(42).unwrap();
            w
        };
        let mut w = make();
        w.remove_trap_at(site);
        assert!(w.check_no_trap(site));
        w.done_mark_firewood(site).unwrap();
        assert!(!w.check_no_trap(site));

        let snap = w.snapshot().unwrap();
        let mut copy = make();
        copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(
            copy.known_trap(site).map(|t| t.id.as_str()),
            Some("tr_firewood_source")
        );
    }

    /// `done_grave` removes corpses on the site, grants `morale_funeral` to a
    /// `SPIRITUAL` survivor burying a `HUMAN` corpse, and clears `SEALED`
    /// furniture on a proper burial.
    #[test]
    fn grave_buries_corpse_and_clears_sealed_furniture() {
        let mut w = world(Some(Wave::CURRENT));
        let survivor = w.survivor().unwrap();
        let profile = crate::character::CharacterProfile::valley(survivor, 0);
        w.enable_training(&profile).unwrap();
        w.enable_mutations(&["SPIRITUAL"]).unwrap();
        w.apply(crate::Action::Wait);
        let site = p(2, 1);
        w.spawn_monster(site, "mon_blank").unwrap();
        let mut blasts = Default::default();
        w.hit_in(0, 1000, KillCredit::Survivor, &mut blasts);
        blasts.resolve(&mut w);
        let cell = crate::Cell {
            terrain: data().terrain("t_dirt").unwrap(),
            furniture: Some(data().furniture("f_coffin_c").unwrap()),
        };
        w.set_site_tile(site, cell);
        assert_eq!(w.corpses().count(), 1);
        let report = w.done_grave(site).unwrap();
        assert_eq!(report.buried, 1);
        assert!(report.proper_burial);
        assert_eq!(report.morale_bonus, 50);
        assert!(w.map.at(site).unwrap().furniture.is_none());
        assert_eq!(w.corpses().count(), 0);
    }
}
