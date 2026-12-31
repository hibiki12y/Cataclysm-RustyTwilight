//! Sprites for the web overmap. BN draws its overmap from the same tileset as
//! the map (`cata_tiles::draw_om`), and falls back on letters only where the
//! tileset has nothing. The letters stay in the text screen.

use std::collections::BTreeMap;

use crt_core::{OvermapTurn, World};
use serde::Serialize;

use super::{
    campaign::{map_colors, ScenarioAtlas},
    Language,
};
use crate::controls::{MapView, Session};

/// One terrain type and the letter BN draws without a sprite.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub(crate) struct ChartLook {
    /// Tile ids in the order to try them.
    pub looks: Vec<String>,
    pub glyph: char,
    pub fg: u8,
}

/// The squares around the cursor, row by row from the northwest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ChartTiles {
    pub center: [i32; 3],
    pub size: [u16; 2],
    pub looks: Vec<ChartLook>,
    /// The viewed floor, then each floor below it down to the ground. A roof
    /// sprite has holes that show the floor under it. Every floor is a list
    /// of runs: a value and how often it repeats. 0 is not known. Otherwise
    /// the value is `1 + look * 20 + turn`, where turn is 0–3 for quarter
    /// turns and `4 + links` for roads.
    pub floors: Vec<Vec<u32>>,
    /// The open mission's marked place, on or off this view.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mission: Option<[i32; 3]>,
    /// The known cities and their names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cities: Vec<([i32; 2], &'static str)>,
    /// The switches of the player that are not as BN has them at first.
    pub view: MapView,
    /// The terrain under the cursor, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
}

const TURNS: u32 = 20;

/// The name and color of an overmap terrain, by its full id.
pub(super) fn place(world: &World, language: Language, id: &str) -> Option<(String, u8)> {
    let data = world.map().catalog();
    let (key, _, color) = data.overmap_display(id)?;
    let name = language.named(data, crt_core::Named::OvermapTerrain, key);
    Some((name.to_owned(), map_colors(color).0))
}

impl ChartTiles {
    /// Only squares the survivor knows are named, on lower floors too.
    pub(super) fn new(game: &Session, language: Language) -> Self {
        let center @ [_, _, z] = game.overmap_center();
        let size @ [cols, rows] = game.web_overmap_grid();
        let atlas = ScenarioAtlas::charted(game);
        let view = game.scenario_controls.map_view;
        let data = game.mission.world.map().catalog();
        let mut looks = Vec::new();
        let mut known = BTreeMap::new();
        let mut value = |at: [i32; 3]| {
            let Some(id) = atlas.known_id(at).map(|id| atlas.drawn(id)) else {
                return 0;
            };
            *known.entry(id).or_insert_with(|| {
                let Some(sprite) = data.overmap_sprite(id) else {
                    return 0;
                };
                let (glyph, fg) = atlas
                    .sign(id)
                    .map_or(('?', 7), |(glyph, color)| (glyph, map_colors(color).0));
                let look = ChartLook {
                    // No tileset has pictures for the use of the land.
                    looks: if view.land_use {
                        Vec::new()
                    } else {
                        sprite.looks.iter().map(|id| (*id).to_owned()).collect()
                    },
                    glyph,
                    fg,
                };
                let index = looks.iter().position(|l| *l == look).unwrap_or_else(|| {
                    looks.push(look);
                    looks.len() - 1
                });
                let turn = match sprite.turn {
                    OvermapTurn::Quarters(n) => u32::from(n),
                    OvermapTurn::Links(n) => 4 + u32::from(n),
                };
                1 + index as u32 * TURNS + turn
            })
        };
        let mut floors = Vec::new();
        for floor in (if z > 0 { 0 } else { z }..=z).rev() {
            let mut runs: Vec<u32> = Vec::new();
            for row in 0..i32::from(rows) {
                for col in 0..i32::from(cols) {
                    let at = center[0]
                        .checked_add(col - i32::from(cols / 2))
                        .zip(center[1].checked_add(row - i32::from(rows / 2)));
                    let next = at.map_or(0, |(x, y)| value([x, y, floor]));
                    match runs.as_mut_slice() {
                        [.., last, count] if *last == next => *count += 1,
                        _ => runs.extend([next, 1]),
                    }
                }
            }
            floors.push(runs);
        }
        Self {
            center,
            size,
            looks,
            floors,
            mission: (game.mission.world.scenario_mission_targets().next()).filter(|_| !view.bare),
            cities: atlas.cities(language, z),
            view,
            place: ScenarioAtlas::new(&game.mission)
                .tile_at(language, center, 0, 0)
                .map(|tile| tile.name.to_owned()),
        }
    }
}
