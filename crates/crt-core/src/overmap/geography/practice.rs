//! A small place that was drawn by hand and lies alone in the wild. The
//! tutorial needs the same squares in every game, under the rules of an
//! ordinary scenario world: the same map window, floors, travel and saves.
use std::{collections::BTreeMap, sync::Arc};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;

use super::{
    unique::Ownership, Catalog, Fingerprint, Grid, LabRules, Land, ScenarioMap, Tile, SIZE,
};
use crate::{overmap::SECTOR_SIZE, MapSpec, Point};

/// Where the place starts, far from every edge of its overmap.
const MIDDLE: i32 = SIZE / 2;
/// No place needs more. The limit keeps it inside the first map window.
const REACH: i32 = 2;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plot {
    /// Overmap tiles to the east, to the south and up from the start.
    at: Tile,
    /// The overmap terrain that names the tile.
    terrain: String,
    map: MapSpec,
}

/// The hand-drawn tiles. Everything around them is thick forest without
/// anyone in it, so nothing depends on luck.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PracticeGround {
    /// The square of the starting tile where the survivor stands.
    pub start: Point,
    tiles: Vec<Plot>,
    #[serde(skip)]
    hash: u64,
}

impl PracticeGround {
    /// Reads a place. A change of its text changes the fingerprint of the
    /// world, so a save of the older place is refused in one clear step.
    pub fn read(json: &str) -> Result<Arc<Self>> {
        let mut ground: Self = serde_json::from_str(json).context("invalid practice ground")?;
        let mut hash = Fingerprint::new();
        hash.update(json.as_bytes());
        ground.hash = hash.finish();
        ensure!(
            ground.start.x < SECTOR_SIZE && ground.start.y < SECTOR_SIZE,
            "the start lies outside its tile"
        );
        ensure!(ground.plot([0; 3]).is_some(), "no starting tile");
        for (i, plot) in ground.tiles.iter().enumerate() {
            let [x, y, z] = plot.at;
            ensure!(
                x.abs() <= REACH && y.abs() <= REACH && (-REACH..=REACH).contains(&z),
                "a tile lies too far away"
            );
            ensure!(
                ground.tiles[..i].iter().all(|other| other.at != plot.at),
                "two tiles at {:?}",
                plot.at
            );
        }
        Ok(Arc::new(ground))
    }

    fn plot(&self, at: Tile) -> Option<&Plot> {
        self.tiles.iter().find(|plot| plot.at == at)
    }
}

impl ScenarioMap {
    /// The overmap of a hand-drawn place. Its edge is closed, and it has no
    /// towns, roads or special sites of its own.
    pub(crate) fn practice_for_wave(
        data: &Catalog,
        seed: u64,
        ground: Arc<PracticeGround>,
        wave: crate::Wave,
    ) -> Result<Self> {
        let source = data.geography()?.of_wave(Some(wave));
        let start = [MIDDLE, MIDDLE, 0];
        let mut grid = Grid::new(seed, [0, 0]);
        grid.land.fill(Land::Thick);
        for plot in &ground.tiles {
            let [x, y, z] = plot.at;
            grid.put([MIDDLE + x, MIDDLE + y, z], plot.terrain.clone());
        }
        let mut hash = Fingerprint::new();
        hash.update(&source.rules.to_le_bytes());
        hash.update(&seed.to_le_bytes());
        hash.update(&ground.hash.to_le_bytes());
        Ok(Self {
            start,
            fingerprint: hash.finish(),
            bordered: true,
            seed,
            wave: Some(wave),
            extra: None,
            labs: LabRules::Plain,
            region_rules: false,
            ownership: Ownership::from_start(&grid),
            grids: BTreeMap::from([([0, 0], Arc::new(grid))]),
            destinations: BTreeMap::new(),
            practice: Some(ground),
        })
    }

    /// The hand-drawn map of a tile.
    pub(crate) fn drawn(&self, [x, y, z]: Tile) -> Option<(&str, &MapSpec)> {
        let [sx, sy, sz] = self.start;
        let plot = self.practice.as_ref()?.plot([x - sx, y - sy, z - sz])?;
        Some((&plot.terrain, &plot.map))
    }

    pub(crate) fn is_practice(&self) -> bool {
        self.practice.is_some()
    }
}
