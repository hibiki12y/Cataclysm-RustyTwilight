//! Draw a single overmap tile in its real surroundings. Preserve both the
//! rotation chosen by JSON mapgen and the orientation of the overmap special.
use super::{
    nested, scenario_section, sites::lab::scenario_lab, GeneratedMap, MapLibrary, Neighbors,
    SiteSection,
};
use crate::{gates, overmap::SECTOR_SIZE, Catalog, Point, Wave};
use anyhow::{ensure, Result};

fn orientation(id: &str) -> (&str, u16) {
    ["_north", "_east", "_south", "_west"]
        .iter()
        .zip(0..)
        .find_map(|(suffix, turns)| Some((id.strip_suffix(suffix)?, turns)))
        .unwrap_or((id, 0))
}

/// Map linear `ants_*`/`acid_ants_*` IDs emitted by mutable anthill expansion
/// onto their `data/json/mapgen/bugs/ants.json` base templates and clockwise
/// quarter-turn rotations (`0..4`).
fn ants_linear_template(id: &str) -> Option<(&'static str, u16)> {
    let (acid, suffix) = if let Some(rest) = id.strip_prefix("acid_ants") {
        (true, rest)
    } else {
        let rest = id.strip_prefix("ants")?;
        (false, rest)
    };
    let (shape, turns) = match suffix {
        "_ns" => (0, 0),
        "_ew" => (0, 1),
        "_end_north" => (1, 0),
        "_end_east" => (1, 1),
        "_end_south" => (1, 2),
        "_end_west" => (1, 3),
        "_es" => (2, 0),
        "_sw" => (2, 1),
        "_wn" => (2, 2),
        "_ne" => (2, 3),
        "_esw" => (3, 0),
        "_nsw" => (3, 1),
        "_new" => (3, 2),
        "_nes" => (3, 3),
        "_nesw" => (4, 0),
        _ => return None,
    };
    const ANTS: [&str; 5] = [
        "ants_straight",
        "ants_end",
        "ants_curved",
        "ants_tee",
        "ants_four_way",
    ];
    const ACID_ANTS: [&str; 5] = [
        "acid_ants_straight",
        "acid_ants_end",
        "acid_ants_curved",
        "acid_ants_tee",
        "acid_ants_four_way",
    ];
    Some((if acid { ACID_ANTS[shape] } else { ANTS[shape] }, turns))
}

/// The rooms that the laboratories of a game have. Earlier games keep the
/// ground that they had, and each rule has all rooms of the one before it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd)]
pub(crate) enum LabRules {
    Plain,
    /// The whole Central Lab, and the accidents of every laboratory.
    Whole,
    /// The rooms beside a sewer, a slime pit or an ant hill too.
    Beside,
    /// Wave 28: hive builtin, convention gunshow chunks, wasp and stream chunks.
    HiveChunks,
    /// Open wave: crater, hiway_ns, and hiway_ew builtin mapgens.
    CraterHighway,
    /// Wave 36: draw lab_security_z-1/-2/-4 via security_floor (#345).
    SecurityWing,
    /// Open wave: rotate nested neighbor checks into unrotated record frame (#373).
    NeighborRotation,
    /// Open wave: Codex mapgen fixes (#424, #428, #429, #430, #431, #434, #436, #448).
    CodexMapgenFixes,
    /// Open wave: Codex mapgen batch 2 (#438, #447, #449).
    CodexMapgenB2,
    /// Open wave: Codex wave-2 mapgen batch 1 (#457 #458 #459 #470 #471 #472 #473 #474 #483 #486).
    CodexMapgenW2B1,
    /// Open wave: Codex wave-2 mapgen batch 2 (#462 #466 #475 #476 #479 #480).
    CodexMapgenW2B2,
    /// Open wave: resolve linear ants_*/acid_ants_* shapes to ants.json templates (#516).
    AntsLinearMapgen,
}

impl LabRules {
    pub(crate) fn of(wave: Wave) -> Self {
        if wave.reaches(gates::W_ANTS_LINEAR_MAPGEN) {
            Self::AntsLinearMapgen
        } else if wave.reaches(gates::W_CODEX_MAPGEN_W2_B2) {
            Self::CodexMapgenW2B2
        } else if wave.reaches(gates::W_CODEX_MAPGEN_W2_B1) {
            Self::CodexMapgenW2B1
        } else if wave.reaches(gates::W_CODEX_MAPGEN_B2) {
            Self::CodexMapgenB2
        } else if wave.reaches(gates::W_CODEX_MAPGEN_FIXES) {
            Self::CodexMapgenFixes
        } else if wave.reaches(gates::W_NEIGHBOR_ROTATION) {
            Self::NeighborRotation
        } else if wave.reaches(gates::W_SECURITY_FLOOR) {
            Self::SecurityWing
        } else if wave.reaches(gates::W_CRATER_HIGHWAY_MAPGEN) {
            Self::CraterHighway
        } else if wave.reaches(gates::W_HIVE_MAPGEN) {
            Self::HiveChunks
        } else if wave.reaches(gates::W_LAB_NEIGHBORS) {
            Self::Beside
        } else if wave.reaches(gates::W_CENTRAL_LAB) {
            Self::Whole
        } else {
            Self::Plain
        }
    }
}

/// The sections that the games before `W_CENTRAL_LAB` left as bare earth.
pub(crate) fn late_section(id: &str) -> bool {
    matches!(
        id,
        "central_lab_core"
            | "central_lab_core_center"
            | "central_lab_core_corner"
            | "central_lab_core_edge"
            | "central_lab_finale_access_edge"
            | "central_lab_stairs"
    )
}

impl MapLibrary {
    pub(crate) fn scenario_tile<'a>(
        &self,
        data: &'a Catalog,
        terrain: &str,
        around: &Neighbors,
        (seed, z): (u64, i32),
        labs: LabRules,
    ) -> Result<GeneratedMap<'a>> {
        let (id, facing) = if let Some((template, turns)) = (labs >= LabRules::AntsLinearMapgen)
            .then(|| ants_linear_template(terrain))
            .flatten()
        {
            (template, turns)
        } else if data.geography()?.is_linear(terrain) {
            (terrain, 0)
        } else {
            orientation(terrain)
        };
        ensure!(
            labs >= LabRules::Whole || !late_section(id),
            "{id} is new to this game"
        );
        // JSON spans draw a river_shore predecessor. Supply its wet sides
        // here so adjacent rotated spans keep the river running underneath.
        let shore = matches!(
            id,
            "bridge"
                | "bridge_under"
                | "bridgehead_ground"
                | "dam"
                | "dam_under"
                | "dam_center_under"
                | "damhead_ground"
        )
        .then(|| around.river_neighbors(id));
        let full =
            |g: &GeneratedMap<'_>| (g.map.width(), g.map.height()) == (SECTOR_SIZE, SECTOR_SIZE);
        let (mut placed, turns) = if labs >= LabRules::CodexMapgenW2B1
            && matches!(id, "temple" | "temple_stairs" | "temple_finale")
        {
            (super::sites::temple::draw(data, id, around, (seed, z))?, 0)
        } else if labs >= LabRules::CodexMapgenW2B1 && matches!(id, "slimepit" | "slimepit_down") {
            let place = super::SlimePit {
                down: id == "slimepit_down",
                surface: z == 0,
                under_down: around.toward(8) == Some("slimepit_down"),
            };
            (MapLibrary::slime_pit(data, place, seed)?, 0)
        } else if let Some(mut lab) = scenario_lab(data, self, id, around, (seed, z), labs)? {
            let turns = if z == 0 { facing } else { 0 };
            nested::rotate_section(&mut lab, turns)?;
            (lab, turns)
        } else if let Some(mut drawn) = self
            .scenario_record(
                data,
                id,
                seed,
                shore.as_ref().unwrap_or(around),
                facing,
                labs >= LabRules::HiveChunks,
                labs >= LabRules::NeighborRotation,
                labs >= LabRules::CodexMapgenFixes,
                labs >= LabRules::CodexMapgenB2,
                labs >= LabRules::CodexMapgenW2B1,
                labs >= LabRules::CodexMapgenW2B2,
            )
            .ok()
            .filter(full)
        {
            // #472: pair B10's `central_lab_finale_access_up` stairs with
            // down stairs in the B9 corner directly above it.
            if labs >= LabRules::CodexMapgenW2B1
                && id == "central_lab_finale_access_corner"
                && around
                    .toward(9)
                    .is_some_and(|b| b.starts_with("central_lab_finale_access_up"))
            {
                let down = data
                    .terrain("t_stairs_down")
                    .ok_or_else(|| anyhow::anyhow!("missing t_stairs_down"))?;
                for y in 11..=12 {
                    for x in 11..=12 {
                        let p = Point { x, y };
                        drawn.map.rebuild_tile(
                            p,
                            crate::Cell {
                                terrain: down,
                                furniture: None,
                            },
                        );
                    }
                }
                drawn.spawns.retain(|s| {
                    !((11..=12).contains(&s.position.x) && (11..=12).contains(&s.position.y))
                });
            }
            let turns = drawn.map.section.as_ref().map_or(facing, |s| s.turns);
            (drawn, turns)
        } else if (labs >= LabRules::SecurityWing
            && matches!(
                id,
                "lab_security_z-1" | "lab_security_z-2" | "lab_security_z-4"
            ))
            || (labs >= LabRules::CodexMapgenB2 && id == "lab_security_z-5")
        {
            let (mut drawn, local) = self.security_floor(data, id, seed, true)?;
            nested::rotate_section(&mut drawn, facing)?;
            (drawn, (local + facing) % 4)
        } else if let Some(drawn) = self.scenario_tower(data, id, seed, facing)? {
            (drawn, facing)
        } else if let Some(drawn) = scenario_section(
            data,
            terrain,
            around,
            seed,
            labs >= LabRules::HiveChunks,
            labs >= LabRules::CraterHighway,
        )? {
            (drawn, facing)
        } else {
            let (mut drawn, local) = self.special_section(data, id, seed)?;
            nested::rotate_section(&mut drawn, facing)?;
            (drawn, (local + facing) % 4)
        };
        ensure!(full(&placed), "incomplete overmap terrain {terrain}");
        placed.map.section = Some(SiteSection {
            map: id.to_owned(),
            origin: Point { x: 0, y: 0 },
            turns,
        });
        placed.map.section_seed = Some(seed);
        Ok(placed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::checkout, SpawnKind};

    /// What: expanded linear `ants_*` and `acid_ants_*` IDs must resolve to
    /// their `bugs/ants.json` templates rotated so open tunnels match the
    /// suffix directions, `above: anthill` / `acid_anthill` places return
    /// slopes on `*_nesw`, and pre-gate `CodexMapgenW2B2` remains unchanged.
    /// Why: reproduces #516 (`case524-v255ah-ah_b1.png`).
    #[test]
    fn ants_and_acid_ants_linear_tunnels_draw_and_rotate() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        let shapes = [
            ("_ns", [true, false, true, false]),
            ("_ew", [false, true, false, true]),
            ("_end_north", [false, false, true, false]),
            ("_end_east", [false, false, false, true]),
            ("_end_south", [true, false, false, false]),
            ("_end_west", [false, true, false, false]),
            ("_es", [false, true, true, false]),
            ("_sw", [false, false, true, true]),
            ("_wn", [true, false, false, true]),
            ("_ne", [true, true, false, false]),
            ("_esw", [false, true, true, true]),
            ("_nsw", [true, false, true, true]),
            ("_new", [true, true, false, true]),
            ("_nes", [true, true, true, false]),
            ("_nesw", [true, true, true, true]),
        ];
        for prefix in ["ants", "acid_ants"] {
            for (suffix, [want_n, want_e, want_s, want_w]) in shapes {
                let id = format!("{prefix}{suffix}");
                let drawn = maps.scenario_tile(
                    data,
                    &id,
                    &neighbors,
                    (42, -1),
                    LabRules::AntsLinearMapgen,
                )?;
                let has_open = |pts: &[(u16, u16)]| {
                    pts.iter().any(|&(x, y)| {
                        drawn
                            .map
                            .at(Point { x, y })
                            .is_some_and(|c| c.terrain.id != "t_rock")
                    })
                };
                let n: Vec<_> = (0..24).map(|x| (x, 0)).collect();
                let s: Vec<_> = (0..24).map(|x| (x, 23)).collect();
                let w: Vec<_> = (0..24).map(|y| (0, y)).collect();
                let e: Vec<_> = (0..24).map(|y| (23, y)).collect();
                assert_eq!(has_open(&n), want_n, "{id} north");
                assert_eq!(has_open(&e), want_e, "{id} east");
                assert_eq!(has_open(&s), want_s, "{id} south");
                assert_eq!(has_open(&w), want_w, "{id} west");
            }
        }
        for (id, above) in [
            ("ants_nesw", "anthill_north"),
            ("acid_ants_nesw", "acid_anthill_north"),
        ] {
            let under_hill = Neighbors::default().with("above", above);
            let drawn =
                maps.scenario_tile(data, id, &under_hill, (42, -1), LabRules::AntsLinearMapgen)?;
            let slopes = (0..24)
                .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                .filter(|&p| {
                    drawn
                        .map
                        .at(p)
                        .is_some_and(|c| c.terrain.id == "t_slope_up")
                })
                .count();
            assert_eq!(slopes, 4, "{id} under {above} should place return slopes");
        }
        assert!(maps
            .scenario_tile(
                data,
                "ants_es",
                &neighbors,
                (42, -1),
                LabRules::CodexMapgenW2B2,
            )
            .is_err());
        Ok(())
    }

    /// A steeple is a rotating building even though its name ends in
    /// "end". A dead-end road keeps its direction in the terrain ID.
    #[test]
    fn scenario_steeple_and_road_end_use_their_own_rotations() -> Result<()> {
        let (data, maps) = checkout();
        for (name, id, turns, z) in [
            ("church_steeple_end_south", "church_steeple_end", 2, 5),
            ("road_end_south", "road_end_south", 0, 0),
        ] {
            let tile =
                maps.scenario_tile(data, name, &Neighbors::default(), (42, z), LabRules::Beside)?;
            let part = tile.map.section.as_ref().unwrap();
            assert_eq!(part.map, id);
            assert_eq!(part.turns, turns);
            if z == 5 {
                assert!((0..24).any(|x| (0..24).any(|y| tile
                    .map
                    .at(Point { x, y })
                    .unwrap()
                    .terrain
                    .id
                    == "t_stairs_down")));
            }
        }
        Ok(())
    }

    /// What: all eastern ground tiles of `convention_center` draw in
    /// scenario/ruled mode without falling back to open ground. Why: four
    /// 19×19 gunshow nested chunks specify `x`/`y: [0, 19]`, which caused
    /// `convention_nested_gunshow` to fail chunk validation (`#256`). How:
    /// call `scenario_tile` across `convention_{3_0,3_1,3_2,4_0,4_1,4_2}_0_north`.
    #[test]
    fn convention_center_eastern_ground_tiles_draw() -> Result<()> {
        let (data, maps) = checkout();
        for name in [
            "convention_3_0_0_north",
            "convention_3_1_0_north",
            "convention_3_2_0_north",
            "convention_4_0_0_north",
            "convention_4_1_0_north",
            "convention_4_2_0_north",
        ] {
            let tile = maps.scenario_tile(
                data,
                name,
                &Neighbors::default(),
                (42, 0),
                LabRules::HiveChunks,
            )?;
            assert_eq!((tile.map.width(), tile.map.height()), (24, 24), "{name}");
        }
        Ok(())
    }

    /// What: `radio_tower_top` and `stream` actually draw their repaired
    /// `radio_tower_wasp` (`5×5`, `x/y: [0, 5]`) and `stream_8x8_ll_01`
    /// (`8×8`, `x/y: [0, 8]`) nested chunks in ruled scenario mode. Why:
    /// `SpawnRule::validate` rejects `hi >= mapgensize`, which previously
    /// dropped those variants (`#268`). How: sweep fixed seeds on
    /// `maps.scenario_tile` until a wasp monster and `f_beaver_dam` appear.
    #[test]
    fn radio_tower_wasp_and_stream_beaver_chunks_draw() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        let saw_wasp = (0..120).any(|seed| {
            maps.scenario_tile(
                data,
                "radio_tower_top",
                &neighbors,
                (seed, 2),
                LabRules::HiveChunks,
            )
            .ok()
            .is_some_and(|tile| {
                tile.spawns
                    .iter()
                    .any(|s| s.kind == SpawnKind::Monster && s.id.contains("wasp"))
            })
        });
        assert!(saw_wasp, "expected radio_tower_wasp to spawn wasps");
        let saw_dam = (0..250).any(|seed| {
            maps.scenario_tile(data, "stream", &neighbors, (seed, 0), LabRules::HiveChunks)
                .ok()
                .is_some_and(|tile| {
                    (0..24).any(|x| {
                        (0..24).any(|y| {
                            tile.map
                                .at(Point { x, y })
                                .and_then(|c| c.furniture)
                                .is_some_and(|f| f.id == "f_beaver_dam")
                        })
                    })
                })
        });
        assert!(saw_dam, "expected stream_8x8_ll_01 to draw f_beaver_dam");
        Ok(())
    }

    /// Pre-Wave-28 saves must not activate hive, convention gunshow palettes,
    /// or the Wave-28 radio_tower_wasp/stream_8x8_ll_01 special variants,
    /// while Wave 28+ saves draw them unchanged (`#279`).
    #[test]
    fn wave28_mapgen_additions_stay_gated_for_older_saves() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        assert!(maps
            .scenario_tile(data, "hive", &neighbors, (42, 0), LabRules::Beside)
            .is_err());
        assert!(maps
            .scenario_tile(data, "hive", &neighbors, (42, 0), LabRules::HiveChunks)
            .is_ok());
        assert!(maps
            .scenario_tile(
                data,
                "convention_2_0_0_north",
                &neighbors,
                (42, 0),
                LabRules::Beside
            )
            .is_err());
        assert!(maps
            .scenario_tile(
                data,
                "convention_2_0_0_north",
                &neighbors,
                (42, 0),
                LabRules::HiveChunks
            )
            .is_ok());
        let old_dam = (0..250).any(|seed| {
            maps.scenario_tile(data, "stream", &neighbors, (seed, 0), LabRules::Beside)
                .ok()
                .is_some_and(|tile| {
                    (0..24).any(|x| {
                        (0..24).any(|y| {
                            tile.map
                                .at(Point { x, y })
                                .and_then(|c| c.furniture)
                                .is_some_and(|f| f.id == "f_beaver_dam")
                        })
                    })
                })
        });
        assert!(!old_dam, "pre-Wave-28 saves must skip stream_8x8_ll_01");
        assert_eq!(
            LabRules::of(Wave::of_release("0.234.0").unwrap()),
            LabRules::Beside
        );
        assert_eq!(
            LabRules::of(Wave::of_release("0.235.0").unwrap()),
            LabRules::HiveChunks
        );
        assert_eq!(
            LabRules::of(Wave::of_release("0.240.0").unwrap()),
            LabRules::CraterHighway
        );
        assert_eq!(
            LabRules::of(Wave::of_release("0.243.0").unwrap()),
            LabRules::SecurityWing
        );
        assert_eq!(
            LabRules::of(Wave::of_release("0.245.0").unwrap()),
            LabRules::NeighborRotation
        );
        assert_eq!(LabRules::of(Wave::CURRENT), LabRules::AntsLinearMapgen);
        Ok(())
    }

    /// Checks: `lab_security_z-1/-2/-4` draw via `security_floor` under
    /// `W_SECURITY_FLOOR` (`#345`), keeping pre-gate waves unchanged, with
    /// matching stairs at `(1, 11)` and `(1, 12)` between B1, B2, and B3.
    #[test]
    fn security_floor_wings_draw_and_match_stairs() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        assert!(maps
            .scenario_tile(
                data,
                "lab_security_z-2_north",
                &neighbors,
                (69, -2),
                LabRules::CraterHighway,
            )
            .is_err());

        for (name, z) in [
            ("lab_security_z-1_north", -1),
            ("lab_security_z-2_north", -2),
            ("lab_security_z-4_north", -4),
        ] {
            let tile =
                maps.scenario_tile(data, name, &neighbors, (69, z), LabRules::SecurityWing)?;
            assert_eq!((tile.map.width(), tile.map.height()), (24, 24), "{name}");
        }

        let b1 = maps.scenario_tile(
            data,
            "lab_security_z-1_north",
            &neighbors,
            (69, -1),
            LabRules::SecurityWing,
        )?;
        let b2 = maps.scenario_tile(
            data,
            "lab_security_z-2_north",
            &neighbors,
            (69, -2),
            LabRules::SecurityWing,
        )?;
        let b3 = maps.scenario_tile(
            data,
            "lab_security_z-3_north",
            &neighbors,
            (69, -3),
            LabRules::SecurityWing,
        )?;
        assert_eq!(
            b3.map.at(Point { x: 1, y: 11 }).unwrap().terrain.id,
            "t_stairs_up"
        );
        assert_eq!(
            b2.map.at(Point { x: 1, y: 11 }).unwrap().terrain.id,
            "t_stairs_down"
        );
        assert_eq!(
            b2.map.at(Point { x: 1, y: 12 }).unwrap().terrain.id,
            "t_stairs_up"
        );
        assert_eq!(
            b1.map.at(Point { x: 1, y: 12 }).unwrap().terrain.id,
            "t_stairs_down"
        );
        Ok(())
    }

    /// Checks: rotated Central Lab security corners evaluate nested `neighbors`
    /// in the unrotated record frame (`#373`), opening doors toward the
    /// corridor instead of the bunker wall while leaving pre-gate waves unchanged.
    #[test]
    fn central_lab_corners_rotate_neighbor_conditions() -> Result<()> {
        let (data, maps) = checkout();
        let nw_around = Neighbors::default()
            .with("north", "central_lab_perimeter_edge_north")
            .with("east", "central_lab_surface_security_bunker_north")
            .with("south", "central_lab_surface_security_edge_east")
            .with("west", "central_lab_surface_utilities_north");
        let id = "central_lab_surface_security_corner";

        // Pre-gate (`false`) preserves the old bug (door into bunker wall).
        let old = maps.build_on_with_rotation(data, id, 104, &nw_around, 3, false)?;
        assert_eq!(
            old.map.at(Point { x: 23, y: 12 }).unwrap().terrain.id,
            "t_door_metal_locked"
        );
        assert_eq!(
            old.map.at(Point { x: 12, y: 23 }).unwrap().terrain.id,
            "t_wall_metal"
        );

        // Fixed (`true` / `maps.build_on`) seals the bunker wall and opens south.
        let nw = maps.build_on(data, id, 104, &nw_around, 3)?;
        for y in [12, 13] {
            assert_eq!(
                nw.map.at(Point { x: 23, y }).unwrap().terrain.id,
                "t_wall_metal"
            );
            assert_eq!(
                nw.map.at(Point { x: y, y: 23 }).unwrap().terrain.id,
                "t_door_metal_locked"
            );
        }

        // Control NE corner (turns = 0) keeps its west bunker solid and opens south.
        let ne_around = Neighbors::default()
            .with("north", "central_lab_perimeter_edge_north")
            .with("east", "central_lab_surface_medical_center_north")
            .with("south", "central_lab_surface_security_edge_west")
            .with("west", "central_lab_surface_security_bunker_north");
        let ne = maps.build_on(data, id, 104, &ne_around, 0)?;
        for y in [12, 13] {
            assert_eq!(
                ne.map.at(Point { x: 0, y }).unwrap().terrain.id,
                "t_wall_metal"
            );
        }
        assert_eq!(
            ne.map.at(Point { x: 10, y: 23 }).unwrap().terrain.id,
            "t_door_metal_locked"
        );
        assert_eq!(
            ne.map.at(Point { x: 11, y: 23 }).unwrap().terrain.id,
            "t_door_metal_locked"
        );
        Ok(())
    }

    /// Out-of-range placements in `retirement_community_27..=40`, `p_resort_1nw`,
    /// and `p_resort_pm` are skipped under `CodexMapgenFixes` (`#428`), while
    /// pre-gate `NeighborRotation` keeps rejecting them.
    #[test]
    fn codex_428_out_of_range_placements_preserve_retirement_and_resort() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        let mut ids: Vec<String> = (27..=40)
            .map(|n| format!("retirement_community_{n}_south"))
            .collect();
        ids.push("p_resort_1nw_north".into());
        ids.push("p_resort_pm_north".into());
        for id in &ids {
            assert!(
                maps.scenario_tile(data, id, &neighbors, (42, 0), LabRules::NeighborRotation)
                    .is_err(),
                "pre-gate must keep rejecting {id}"
            );
            let tile =
                maps.scenario_tile(data, id, &neighbors, (42, 0), LabRules::CodexMapgenFixes)?;
            assert_eq!((tile.map.width(), tile.map.height()), (24, 24), "{id}");
        }
        let sec35 = maps.scenario_tile(
            data,
            "retirement_community_35_north",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenFixes,
        )?;
        let brick = (0..24)
            .flat_map(|y| (0..24).map(move |x| Point { x, y }))
            .filter(|&p| sec35.map.at(p).unwrap().terrain.id == "t_brick_wall")
            .count();
        assert!(
            brick >= 40,
            "expected brick walls in section 35, got {brick}"
        );
        let resort = maps.scenario_tile(
            data,
            "p_resort_pm_north",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenFixes,
        )?;
        let doors = (0..24)
            .flat_map(|y| (0..24).map(move |x| Point { x, y }))
            .filter(|&p| resort.map.at(p).unwrap().terrain.id == "t_door_metal_locked")
            .count();
        assert!(doors >= 8, "expected locked gate doors, got {doors}");
        Ok(())
    }

    /// Symbol-keyed graffiti in `park_vending.json` no longer erases
    /// `vending_park_1`/`vending_park_2` under `CodexMapgenFixes` (`#429`),
    /// while pre-gate `NeighborRotation` stays unchanged.
    #[test]
    fn codex_429_vending_park_draws_with_symbol_graffiti() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        let mut fences = 0;
        let mut atms = 0;
        let mut graffiti = 0;
        for id in ["vending_park_1_south", "vending_park_2_south"] {
            assert!(
                maps.scenario_tile(data, id, &neighbors, (42, 0), LabRules::NeighborRotation)
                    .is_err(),
                "pre-gate must keep rejecting {id}"
            );
            let tile =
                maps.scenario_tile(data, id, &neighbors, (42, 0), LabRules::CodexMapgenFixes)?;
            for y in 0..24 {
                for x in 0..24 {
                    let p = Point { x, y };
                    match tile.map.at(p).unwrap().terrain.id.as_str() {
                        "t_chainfence" => fences += 1,
                        "t_atm" => atms += 1,
                        _ => {}
                    }
                    if tile.map.graffiti_at(p).is_some() {
                        graffiti += 1;
                    }
                }
            }
        }
        assert!(fences > 80, "expected chain-link fence, got {fences}");
        assert_eq!(atms, 2);
        assert!(graffiti > 0, "expected symbol graffiti notes to be placed");
        Ok(())
    }

    /// Abandoned farm sections with `set` `point: "bash"` draw and apply
    /// post-row bash damage under `CodexMapgenFixes` (`#430`), while pre-gate
    /// `NeighborRotation` keeps rejecting them.
    #[test]
    fn codex_430_abandoned_farm_sections_draw_with_bash() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        for (id, expected_ter, min_count) in [
            ("cabin_aban1_north", "t_wall_log", 60),
            ("car_corner_aban1_north", "t_wall_wood", 10),
            ("dirtplaza_aban1_north", "t_fence", 10),
        ] {
            assert!(
                maps.scenario_tile(data, id, &neighbors, (42, 0), LabRules::NeighborRotation)
                    .is_err(),
                "pre-gate must keep rejecting {id}"
            );
            let tile =
                maps.scenario_tile(data, id, &neighbors, (42, 0), LabRules::CodexMapgenFixes)?;
            let count = (0..24)
                .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                .filter(|&p| tile.map.at(p).unwrap().terrain.id == expected_ter)
                .count();
            assert!(
                count >= min_count,
                "{id}: expected >= {min_count} {expected_ter}, got {count}"
            );
        }
        // Bash damage actually ran after painting rows on cabin_aban1.
        let cabin = maps.scenario_tile(
            data,
            "cabin_aban1_north",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenFixes,
        )?;
        assert_ne!(
            cabin.map.at(Point { x: 7, y: 7 }).unwrap().terrain.id,
            "t_window_domestic"
        );
        Ok(())
    }

    /// `cabin_1` draws its walls and 12 rubble piles under `CodexMapgenFixes`
    /// (`#431`), while pre-gate `NeighborRotation` keeps rejecting it.
    #[test]
    fn codex_431_cabin_with_rubble_draws_ground_floor() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        assert!(maps
            .scenario_tile(
                data,
                "cabin_1_north",
                &neighbors,
                (42, 0),
                LabRules::NeighborRotation
            )
            .is_err());
        let tile = maps.scenario_tile(
            data,
            "cabin_1_north",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenFixes,
        )?;
        let walls = (0..24)
            .flat_map(|y| (0..24).map(move |x| Point { x, y }))
            .filter(|&p| tile.map.at(p).unwrap().terrain.id == "t_wall_log")
            .count();
        let rubble = (0..24)
            .flat_map(|y| (0..24).map(move |x| Point { x, y }))
            .filter(|&p| {
                tile.map
                    .at(p)
                    .and_then(|c| c.furniture)
                    .is_some_and(|f| f.id == "f_rubble")
            })
            .count();
        assert!(walls >= 80, "expected cabin log walls, got {walls}");
        assert_eq!(rubble, 12);
        Ok(())
    }

    /// `urban_35_4` replaces the counter at `(19, 2)` with `t_stairs_up` to
    /// match `urban_35_8`'s down stair under `CodexMapgenFixes` (`#434`), while
    /// pre-gate `NeighborRotation` keeps the counter.
    #[test]
    fn codex_434_urban_hospital_basement_matches_down_stair() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        let old = maps.scenario_tile(
            data,
            "urban_35_4_north",
            &neighbors,
            (42, -1),
            LabRules::NeighborRotation,
        )?;
        let old_cell = old.map.at(Point { x: 19, y: 2 }).unwrap();
        assert_eq!(old_cell.terrain.id, "t_linoleum_white");
        assert_eq!(old_cell.furniture.map(|f| f.id.as_str()), Some("f_counter"));

        let fixed = maps.scenario_tile(
            data,
            "urban_35_4_north",
            &neighbors,
            (42, -1),
            LabRules::CodexMapgenFixes,
        )?;
        let cell = fixed.map.at(Point { x: 19, y: 2 }).unwrap();
        assert_eq!(cell.terrain.id, "t_stairs_up");
        assert!(cell.furniture.is_none());

        let upper = maps.scenario_tile(
            data,
            "urban_35_8_north",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenFixes,
        )?;
        assert_eq!(
            upper.map.at(Point { x: 19, y: 2 }).unwrap().terrain.id,
            "t_stairs_down"
        );
        Ok(())
    }

    /// `s_gas` spawns 1 physical gasoline item per placement roll (default 250
    /// charges each) under `CodexMapgenFixes` (`#436`), while pre-gate
    /// `NeighborRotation` preserves the 250× spawn count.
    #[test]
    fn codex_436_gas_station_liquid_does_not_multiply_by_default_charges() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        let old = maps.scenario_tile(
            data,
            "s_gas_south",
            &neighbors,
            (301, 0),
            LabRules::NeighborRotation,
        )?;
        let fixed = maps.scenario_tile(
            data,
            "s_gas_south",
            &neighbors,
            (301, 0),
            LabRules::CodexMapgenFixes,
        )?;
        let gas_sum = |tile: &GeneratedMap<'_>| -> (usize, u64) {
            let items: Vec<_> = tile
                .spawns
                .iter()
                .filter(|s| s.kind == SpawnKind::Item && s.id == "gasoline")
                .collect();
            (items.len(), items.iter().map(|s| u64::from(s.count)).sum())
        };
        let (old_rolls, old_count) = gas_sum(&old);
        let (new_rolls, new_count) = gas_sum(&fixed);
        assert!(
            old_rolls >= 200,
            "expected gas station rolls, got {old_rolls}"
        );
        assert_eq!(old_rolls, new_rolls);
        assert_eq!(old_count, (old_rolls as u64) * 250);
        assert_eq!(new_count, new_rolls as u64);
        Ok(())
    }

    /// `silo_finale` removes the dead-end down stair at `(19, 22)` under
    /// `CodexMapgenFixes` (`#424`), while preserving the up stair at `(19, 20)`
    /// and pre-gate `NeighborRotation` behavior.
    #[test]
    fn codex_424_silo_finale_removes_dead_end_down_stair() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        let old = maps.scenario_tile(
            data,
            "silo_finale_north",
            &neighbors,
            (42, -5),
            LabRules::NeighborRotation,
        )?;
        assert_eq!(
            old.map.at(Point { x: 19, y: 22 }).unwrap().terrain.id,
            "t_stairs_down"
        );
        let fixed = maps.scenario_tile(
            data,
            "silo_finale_north",
            &neighbors,
            (42, -5),
            LabRules::CodexMapgenFixes,
        )?;
        assert_eq!(
            fixed.map.at(Point { x: 19, y: 22 }).unwrap().terrain.id,
            "t_rock_floor"
        );
        assert_eq!(
            fixed.map.at(Point { x: 19, y: 20 }).unwrap().terrain.id,
            "t_stairs_up"
        );
        Ok(())
    }

    /// All four mutagen lab sections blocked by nested `set` `point: "bash"`
    /// chunks draw under `CodexMapgenFixes` (`#448`), while pre-gate
    /// `NeighborRotation` keeps rejecting them.
    #[test]
    fn codex_448_mutagen_lab_sections_draw_with_nested_bash() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        for (id, z) in [
            ("lab_2x2_MUT_tier_1_NW_east", -5),
            ("lab_2x2_MUT_tier_2_NW_final_flr_east", -6),
            ("lab_2x2_MUT_tier_2_SE_east", -6),
            ("lab_2x2_MUT_tier_2_SW_east", -6),
        ] {
            assert!(
                maps.scenario_tile(data, id, &neighbors, (42, z), LabRules::NeighborRotation)
                    .is_err(),
                "pre-gate must keep rejecting {id}"
            );
            let tile =
                maps.scenario_tile(data, id, &neighbors, (42, z), LabRules::CodexMapgenFixes)?;
            assert_eq!((tile.map.width(), tile.map.height()), (24, 24), "{id}");
            let floors = (0..24)
                .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                .filter(|&p| tile.map.at(p).unwrap().terrain.id != "t_dirt")
                .count();
            assert!(floors > 100, "{id}: expected built room, got {floors}");
        }
        // Check SE and SW up stairs exist on tier 2 B6 for both seeds 42 and 77.
        for seed in [42, 77] {
            for id in ["lab_2x2_MUT_tier_2_SE_east", "lab_2x2_MUT_tier_2_SW_east"] {
                let tile = maps.scenario_tile(
                    data,
                    id,
                    &neighbors,
                    (seed, -6),
                    LabRules::CodexMapgenFixes,
                )?;
                let has_up = (0..24)
                    .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                    .any(|p| tile.map.at(p).unwrap().terrain.id == "t_stairs_up");
                assert!(has_up, "{id} seed {seed}: missing t_stairs_up");
            }
        }
        Ok(())
    }

    /// `lab_security_z-5` (training floor) draws under `CodexMapgenB2`
    /// (`#447`) with stairs aligned to `lab_security_z-4` and B6 in both
    /// `east` and `south` rotations, while pre-gate `CodexMapgenFixes` rejects it.
    #[test]
    fn codex_447_security_training_floor_draws_and_matches_stairs() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        assert!(maps
            .scenario_tile(
                data,
                "lab_security_z-5_east",
                &neighbors,
                (42, -5),
                LabRules::CodexMapgenFixes
            )
            .is_err());
        for (seed, suffix, down_pts, up_pts) in [
            (
                42,
                "east",
                [Point { x: 4, y: 14 }, Point { x: 19, y: 14 }],
                [Point { x: 4, y: 15 }, Point { x: 19, y: 15 }],
            ),
            (
                77,
                "south",
                [Point { x: 9, y: 4 }, Point { x: 9, y: 19 }],
                [Point { x: 8, y: 4 }, Point { x: 8, y: 19 }],
            ),
        ] {
            let b4 = maps.scenario_tile(
                data,
                &format!("lab_security_z-4_{suffix}"),
                &neighbors,
                (seed, -4),
                LabRules::CodexMapgenB2,
            )?;
            let b5 = maps.scenario_tile(
                data,
                &format!("lab_security_z-5_{suffix}"),
                &neighbors,
                (seed, -5),
                LabRules::CodexMapgenB2,
            )?;
            for p in down_pts {
                assert_eq!(b4.map.at(p).unwrap().terrain.id, "t_stairs_down");
                assert_eq!(b5.map.at(p).unwrap().terrain.id, "t_stairs_down");
            }
            for p in up_pts {
                assert_eq!(b4.map.at(p).unwrap().terrain.id, "t_stairs_up");
                assert_eq!(b5.map.at(p).unwrap().terrain.id, "t_stairs_up");
            }
        }
        Ok(())
    }

    /// Both Trans-Coast security wings (`lab_security_z0N`/`z0S`) draw under
    /// `CodexMapgenB2` (`#449`) with rooms, furniture, and weighted
    /// `id_science` card placement, while pre-gate `CodexMapgenFixes` rejects them.
    #[test]
    fn codex_449_security_wings_draw_with_weighted_card() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        for base in ["lab_security_z0N", "lab_security_z0S"] {
            assert!(maps
                .scenario_tile(
                    data,
                    &format!("{base}_east"),
                    &neighbors,
                    (42, 0),
                    LabRules::CodexMapgenFixes
                )
                .is_err());
            for suffix in ["east", "south"] {
                let tile = maps.scenario_tile(
                    data,
                    &format!("{base}_{suffix}"),
                    &neighbors,
                    (42, 0),
                    LabRules::CodexMapgenB2,
                )?;
                let mut terrains = std::collections::BTreeSet::new();
                let mut furnished = 0;
                for y in 0..24 {
                    for x in 0..24 {
                        let cell = tile.map.at(Point { x, y }).unwrap();
                        terrains.insert(cell.terrain.id.as_str());
                        if cell.furniture.is_some() {
                            furnished += 1;
                        }
                    }
                }
                assert!(
                    terrains.len() >= 10,
                    "{base}_{suffix}: expected >=10 terrains, got {}",
                    terrains.len()
                );
                assert!(
                    furnished >= 30,
                    "{base}_{suffix}: expected >=30 furnished tiles, got {furnished}"
                );
            }
            let cards = (0..60)
                .filter(|&seed| {
                    maps.scenario_tile(
                        data,
                        &format!("{base}_east"),
                        &neighbors,
                        (seed, 0),
                        LabRules::CodexMapgenB2,
                    )
                    .ok()
                    .is_some_and(|tile| {
                        tile.spawns
                            .iter()
                            .any(|s| s.kind == SpawnKind::Item && s.id == "id_science")
                    })
                })
                .count();
            assert!(
                (1..60).contains(&cards),
                "{base}: expected weighted id_science spawn (0 < {cards} < 60)"
            );
        }
        Ok(())
    }

    /// Military airfield ground sections draw under `CodexMapgenW2B1` despite
    /// the `[50000, 1000000]` JP-8 liquid range (`#457`), while pre-gate
    /// `CodexMapgenB2` rejects them just like `0.251.0`.
    #[test]
    fn codex_457_military_airfield_large_jp8_draws_when_gated() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        assert!(maps
            .scenario_tile(
                data,
                "mil_airfield_1_2_east",
                &neighbors,
                (42, 0),
                LabRules::CodexMapgenB2
            )
            .is_err());
        let tile = maps.scenario_tile(
            data,
            "mil_airfield_1_2_east",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenW2B1,
        )?;
        let stairs = (0..24)
            .flat_map(|y| (0..24).map(move |x| Point { x, y }))
            .filter(|&p| tile.map.at(p).unwrap().terrain.id == "t_stairs_up")
            .count();
        assert!(stairs >= 2, "expected tower up stairs, got {stairs}");
        let fuel_section = maps.scenario_tile(
            data,
            "mil_airfield_0_0_east",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenW2B1,
        )?;
        assert_eq!(
            (fuel_section.map.width(), fuel_section.map.height()),
            (24, 24)
        );
        // Also verify a section containing `¹` JP-8 builds cleanly through World.
        for row in 0..7 {
            for col in 0..4 {
                let id = format!("mil_airfield_{row}_{col}_east");
                let built =
                    maps.scenario_tile(data, &id, &neighbors, (42, 0), LabRules::CodexMapgenW2B1)?;
                let has_jp8 = built
                    .spawns
                    .iter()
                    .any(|s| s.kind == SpawnKind::Item && s.id == "jp8");
                if has_jp8 {
                    let charges: u64 = built
                        .spawns
                        .iter()
                        .filter(|s| s.kind == SpawnKind::Item && s.id == "jp8")
                        .map(|s| {
                            if let Some(state) = &s.state {
                                let mut rng = state.stream(0);
                                let piece = state.unpack(data, "jp8", &mut rng).unwrap();
                                u64::from(piece.charges.unwrap_or(250))
                            } else {
                                u64::from(s.count) * 250
                            }
                        })
                        .sum();
                    assert!(
                        charges >= 50_000,
                        "{id}: expected >=50000 JP-8 charges, got {charges}"
                    );
                    return Ok(());
                }
            }
        }
        anyhow::bail!("no mil_airfield section spawned jp8");
    }

    /// St. John's dairy farm ground and second floors draw under
    /// `CodexMapgenW2B1` despite named monsters (`#458`), keeping pre-gate
    /// `CodexMapgenB2` rejection unchanged.
    #[test]
    fn codex_458_dairy_farm_named_monsters_draw_when_gated() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        for (id, z) in [
            ("farm_dairy_twd_3_east", 0),
            ("farm_dairy_twd_second_floor_3_east", 1),
        ] {
            assert!(maps
                .scenario_tile(data, id, &neighbors, (42, z), LabRules::CodexMapgenB2)
                .is_err());
            let tile =
                maps.scenario_tile(data, id, &neighbors, (42, z), LabRules::CodexMapgenW2B1)?;
            let non_dirt = (0..24)
                .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                .filter(|&p| tile.map.at(p).unwrap().terrain.id != "t_dirt")
                .count();
            assert!(non_dirt > 100, "{id}: expected built floor, got {non_dirt}");
        }
        let g = maps.scenario_tile(
            data,
            "farm_dairy_twd_3_north",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenW2B1,
        )?;
        let u = maps.scenario_tile(
            data,
            "farm_dairy_twd_second_floor_3_north",
            &neighbors,
            (42, 1),
            LabRules::CodexMapgenW2B1,
        )?;
        for p in [Point { x: 21, y: 14 }, Point { x: 21, y: 15 }] {
            assert_eq!(g.map.at(p).unwrap().terrain.id, "t_wood_stairs_up");
            assert_eq!(u.map.at(p).unwrap().terrain.id, "t_wood_stairs_down");
        }
        Ok(())
    }

    /// Collective center sections 6..=15 draw with bookcases under
    /// `CodexMapgenW2B1` despite `"//"` comments in item rules (`#459`), while
    /// pre-gate `CodexMapgenB2` rejects them.
    #[test]
    fn codex_459_collective_center_bookcases_draw_when_gated() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        for n in 6..=15 {
            let id = format!("collective_center_{n}_east");
            assert!(maps
                .scenario_tile(data, &id, &neighbors, (42, 0), LabRules::CodexMapgenB2)
                .is_err());
            let tile =
                maps.scenario_tile(data, &id, &neighbors, (42, 0), LabRules::CodexMapgenW2B1)?;
            let furnished = (0..24)
                .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                .filter(|&p| tile.map.at(p).unwrap().furniture.is_some())
                .count();
            assert!(
                furnished > 20,
                "{id}: expected furnished section, got {furnished}"
            );
        }
        Ok(())
    }

    /// Strange Temple draws its surface grate/pedestal, four underground
    /// puzzle types with matching stairs, and finale under `CodexMapgenW2B1`
    /// (`#470`), while pre-gate `CodexMapgenB2` rejects them.
    #[test]
    fn codex_470_strange_temple_all_six_levels_draw_when_gated() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        assert!(maps
            .scenario_tile(
                data,
                "temple_stairs",
                &neighbors,
                (13, 0),
                LabRules::CodexMapgenB2
            )
            .is_err());
        let top = maps.scenario_tile(
            data,
            "temple_stairs",
            &neighbors,
            (13, 0),
            LabRules::CodexMapgenW2B1,
        )?;
        for (x, y) in [(11, 11), (12, 11), (11, 12), (12, 12)] {
            assert_eq!(top.map.at(Point { x, y }).unwrap().terrain.id, "t_grate");
        }
        assert_eq!(
            top.map.at(Point { x: 13, y: 13 }).unwrap().terrain.id,
            "t_pedestal_temple"
        );
        let under = neighbors.clone().with("above", "temple_stairs");
        let mut saw_fire = false;
        let mut saw_flood = false;
        let mut saw_switch = false;
        let mut saw_toggle = false;
        for z in -4..=-1 {
            let floor = maps.scenario_tile(
                data,
                "temple_stairs",
                &under,
                (13, z),
                LabRules::CodexMapgenW2B1,
            )?;
            assert_eq!(
                floor.map.at(Point { x: 12, y: 0 }).unwrap().terrain.id,
                "t_stairs_down"
            );
            assert_eq!(
                floor.map.at(Point { x: 12, y: 23 }).unwrap().terrain.id,
                "t_stairs_up"
            );
            saw_fire |= floor
                .map
                .initial_fields
                .iter()
                .any(|f| f.kind == crate::FieldKind::FireVent);
            saw_flood |= floor
                .map
                .initial_traps
                .iter()
                .any(|t| t.id == "tr_temple_flood");
            saw_switch |= floor.map.at(Point { x: 14, y: 1 }).unwrap().terrain.id == "t_switch_rg";
            saw_toggle |= floor
                .map
                .initial_traps
                .iter()
                .any(|t| t.id == "tr_temple_toggle");
        }
        assert!(saw_fire && saw_flood && saw_switch && saw_toggle);
        let finale = maps.scenario_tile(
            data,
            "temple_finale",
            &under,
            (13, -5),
            LabRules::CodexMapgenW2B1,
        )?;
        assert_eq!(
            finale.map.at(Point { x: 12, y: 23 }).unwrap().terrain.id,
            "t_stairs_up"
        );
        assert_eq!(
            finale.map.at(Point { x: 0, y: 0 }).unwrap().terrain.id,
            "t_rock"
        );
        Ok(())
    }

    /// Slime pit surface and underground sections draw slime and paired
    /// slopes under `CodexMapgenW2B1` (`#471`), while pre-gate rejects them.
    #[test]
    fn codex_471_slime_pit_draws_slime_and_slopes_when_gated() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        assert!(maps
            .scenario_tile(
                data,
                "slimepit_down",
                &neighbors,
                (42, 0),
                LabRules::CodexMapgenB2
            )
            .is_err());
        let top = maps.scenario_tile(
            data,
            "slimepit_down",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenW2B1,
        )?;
        let count_ter = |m: &crate::Map<'_>, ter: &str| {
            (0..24)
                .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                .filter(|&p| m.at(p).unwrap().terrain.id == ter)
                .count()
        };
        assert_eq!(count_ter(&top.map, "t_slope_down"), 1);
        assert!(count_ter(&top.map, "t_slime") > 30);
        let below = maps.scenario_tile(
            data,
            "slimepit",
            &neighbors.clone().with("above", "slimepit_down"),
            (42, -1),
            LabRules::CodexMapgenW2B1,
        )?;
        assert_eq!(count_ter(&below.map, "t_slope_up"), 1);
        assert!(count_ter(&below.map, "t_slime") > 30);
        Ok(())
    }

    /// Central Lab B9 corner above `central_lab_finale_access_up` gains
    /// matching down stairs under `CodexMapgenW2B1` (`#472`), while B10 corners
    /// without that floor below and pre-gate saves keep metal floor.
    #[test]
    fn codex_472_central_lab_b9_corner_pairs_down_stairs() -> Result<()> {
        let (data, maps) = checkout();
        let above_up = Neighbors::default().with("below", "central_lab_finale_access_up_south");
        let old = maps.scenario_tile(
            data,
            "central_lab_finale_access_corner_south",
            &above_up,
            (42, -9),
            LabRules::CodexMapgenB2,
        )?;
        let new = maps.scenario_tile(
            data,
            "central_lab_finale_access_corner_south",
            &above_up,
            (42, -9),
            LabRules::CodexMapgenW2B1,
        )?;
        let other = maps.scenario_tile(
            data,
            "central_lab_finale_access_corner_west",
            &Neighbors::default(),
            (42, -10),
            LabRules::CodexMapgenW2B1,
        )?;
        for y in 11..=12 {
            for x in 11..=12 {
                let p = Point { x, y };
                assert_ne!(old.map.at(p).unwrap().terrain.id, "t_stairs_down");
                assert_eq!(new.map.at(p).unwrap().terrain.id, "t_stairs_down");
                assert_ne!(other.map.at(p).unwrap().terrain.id, "t_stairs_down");
            }
        }
        Ok(())
    }

    /// Hidden office tower lab floors draw with reinforced glass exteriors
    /// and connecting stairs under `CodexMapgenW2B1` (`#473`), while pre-gate
    /// `CodexMapgenB2` rejects them.
    #[test]
    fn codex_473_tower_lab_floors_draw_when_gated() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default().with("east", "tower_lab");
        for id in [
            "tower_lab",
            "tower_lab_filler",
            "tower_lab_stairs",
            "tower_lab_finale",
        ] {
            assert!(maps
                .scenario_tile(data, id, &neighbors, (42, 2), LabRules::CodexMapgenB2)
                .is_err());
            let tile =
                maps.scenario_tile(data, id, &neighbors, (42, 2), LabRules::CodexMapgenW2B1)?;
            assert_eq!(
                tile.map.at(Point { x: 0, y: 5 }).unwrap().terrain.id,
                "t_reinforced_glass",
                "{id}: exterior west wall should be reinforced glass"
            );
            if id == "tower_lab_stairs" {
                let has_down = (0..24)
                    .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                    .any(|p| tile.map.at(p).unwrap().terrain.id == "t_stairs_down");
                assert!(has_down, "tower_lab_stairs missing t_stairs_down");
            }
        }
        let under_stairs = neighbors.clone().with("above", "tower_lab_stairs");
        let filler = maps.scenario_tile(
            data,
            "tower_lab_filler",
            &under_stairs,
            (42, 1),
            LabRules::CodexMapgenW2B1,
        )?;
        let has_up = (0..24)
            .flat_map(|y| (0..24).map(move |x| Point { x, y }))
            .any(|p| filler.map.at(p).unwrap().terrain.id == "t_stairs_up");
        assert!(has_up, "tower_lab_filler below stairs missing t_stairs_up");
        Ok(())
    }

    /// Aircraft carrier 4b removes its two dead-end down stairs above the
    /// concrete wall & sewage pipe under `CodexMapgenW2B1` (`#474`), keeping
    /// the working 5b stairs and pre-gate 4b layout unchanged.
    #[test]
    fn codex_474_aircraft_carrier_4b_removes_dead_end_stairs() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        let old = maps.scenario_tile(
            data,
            "aircraft_carrier_4b_south",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenB2,
        )?;
        let new = maps.scenario_tile(
            data,
            "aircraft_carrier_4b_south",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenW2B1,
        )?;
        let five_b = maps.scenario_tile(
            data,
            "aircraft_carrier_5b_south",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenW2B1,
        )?;
        let count_down = |m: &crate::Map<'_>| {
            (0..24)
                .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                .filter(|&p| m.at(p).unwrap().terrain.id == "t_stairs_down")
                .count()
        };
        assert_eq!(count_down(&old.map), 2);
        assert_eq!(count_down(&new.map), 0);
        assert_eq!(count_down(&five_b.map), 2);
        Ok(())
    }

    /// Aircraft carrier 3a tanks preserve rolled JP-8 charges `<= 100` under
    /// `CodexMapgenW2B1` (`#483`) instead of rounding up to full 250-charge packs.
    #[test]
    fn codex_483_aircraft_carrier_jp8_preserves_partial_charges() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        let old = maps.scenario_tile(
            data,
            "aircraft_carrier_3a_south",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenB2,
        )?;
        let new = maps.scenario_tile(
            data,
            "aircraft_carrier_3a_south",
            &neighbors,
            (42, 0),
            LabRules::CodexMapgenW2B1,
        )?;
        let old_jp8: Vec<_> = old
            .spawns
            .iter()
            .filter(|s| s.kind == SpawnKind::Item && s.id == "jp8")
            .collect();
        assert!(!old_jp8.is_empty());
        assert!(old_jp8.iter().all(|s| s.state.is_none() && s.count == 1));
        let new_jp8: Vec<_> = new
            .spawns
            .iter()
            .filter(|s| s.kind == SpawnKind::Item && s.id == "jp8")
            .collect();
        assert!(!new_jp8.is_empty());
        let player = (0..24)
            .flat_map(|y| (0..24).map(move |x| Point { x, y }))
            .find(|&p| {
                new.map.standing_cost(p).is_some()
                    && !new
                        .spawns
                        .iter()
                        .any(|s| s.kind == SpawnKind::Item && s.id == "jp8" && s.position == p)
            })
            .expect("free deck square");
        let mut world_check = crate::World::new(new.map, player)?;
        world_check.enable_wave(Wave::CURRENT)?;
        for s in &new.spawns {
            if s.kind == SpawnKind::Item && s.id == "jp8" {
                world_check.place_spawn(s)?;
            }
        }
        let mut by_pos = std::collections::BTreeMap::<(u16, u16), u32>::new();
        for inst in world_check.instances() {
            assert_ne!(
                world_check.item_id(inst.kind),
                "jerrycan",
                "tank JP-8 must stay loose instead of wrapping in a jerrycan"
            );
            if world_check.item_id(inst.kind) == "jp8" {
                let p = inst.position.unwrap();
                *by_pos.entry((p.x, p.y)).or_default() +=
                    u32::from(world_check.pack_charges(inst.id).unwrap_or(1));
            }
        }
        assert!(!by_pos.is_empty());
        for ((x, y), charges) in by_pos {
            assert!(
                (1..=100).contains(&charges),
                "tank ({x},{y}) rolled {charges} JP-8 charges"
            );
        }
        Ok(())
    }

    /// Bar and hardware store block (`urban_38_4`) replaces the cupboard at
    /// `(12, 15)` with down stairs matching basement `urban_38_2` under
    /// `CodexMapgenW2B1` (`#486`), keeping pre-gate cupboard unchanged.
    #[test]
    fn codex_486_urban_38_4_replaces_cupboard_with_cellar_stair() -> Result<()> {
        let (data, maps) = checkout();
        let neighbors = Neighbors::default();
        let old = maps.scenario_tile(
            data,
            "urban_38_4_north",
            &neighbors,
            (37, 0),
            LabRules::CodexMapgenB2,
        )?;
        let new = maps.scenario_tile(
            data,
            "urban_38_4_north",
            &neighbors,
            (37, 0),
            LabRules::CodexMapgenW2B1,
        )?;
        let basement = maps.scenario_tile(
            data,
            "urban_38_2_north",
            &neighbors,
            (37, -1),
            LabRules::CodexMapgenW2B1,
        )?;
        let at = Point { x: 12, y: 15 };
        assert_eq!(old.map.at(at).unwrap().terrain.id, "t_floor");
        assert_eq!(old.map.at(at).unwrap().furniture.unwrap().id, "f_cupboard");
        assert_eq!(new.map.at(at).unwrap().terrain.id, "t_stairs_down");
        assert!(new.map.at(at).unwrap().furniture.is_none());
        assert_eq!(basement.map.at(at).unwrap().terrain.id, "t_stairs_up");
        Ok(())
    }

    /// Regular science train depots open their north entrance rails when an
    /// adjacent `subway_nsw` leads back south under `CodexMapgenW2B2` (`#462`),
    /// while pre-gate `CodexMapgenW2B1` and non-connecting subways stay walled.
    #[test]
    fn codex_462_lab_train_depot_links_adjacent_subway_tunnel() -> Result<()> {
        let (data, maps) = checkout();
        let linked = Neighbors::default().with("north", "subway_nsw");
        let unlinked = Neighbors::default().with("north", "subway_ew");
        let old = maps.scenario_tile(
            data,
            "lab_train_depot",
            &linked,
            (43, -2),
            LabRules::CodexMapgenW2B1,
        )?;
        let new = maps.scenario_tile(
            data,
            "lab_train_depot",
            &linked,
            (43, -2),
            LabRules::CodexMapgenW2B2,
        )?;
        let blocked = maps.scenario_tile(
            data,
            "lab_train_depot",
            &unlinked,
            (43, -2),
            LabRules::CodexMapgenW2B2,
        )?;
        let rails = |m: &crate::Map<'_>| {
            (0..24)
                .filter(|&x| m.at(Point { x, y: 0 }).unwrap().terrain.id.contains("rail"))
                .count()
        };
        assert_eq!(rails(&old.map), 0);
        assert!(rails(&new.map) >= 4, "expected north entrance rails");
        assert_eq!(rails(&blocked.map), 0);
        Ok(())
    }
}
