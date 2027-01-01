//! Terrain changes are validated against the original BN transformation and
//! replayed on the regenerated zone before opening or closing saved doors.
use super::{Spell, SpellEffect, SpellPreview, World};
use crate::{Cell, Map, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Alteration {
    at: u64,
    spell: String,
    level: u8,
    center: Point,
    pub(super) tile: Point,
    result: String,
}

fn options<'a>(map: &Map<'a>, spell: &Spell, p: Point) -> Vec<(Cell<'a>, u64)> {
    let Some(cell) = map.spell_cell(p) else {
        return vec![];
    };
    let Some(table) = spell
        .rules
        .as_ref()
        .and_then(|r| r.product.as_deref())
        .and_then(|id| map.catalog().spell_transform(id))
    else {
        return vec![];
    };
    let valid = |rule: &Value| {
        rule["valid_terrain"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|id| id == &cell.terrain.id))
            || rule["valid_flags"].as_array().is_some_and(|flags| {
                flags
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|key| cell.terrain.flags.contains(key))
            })
    };
    let clear = cell.furniture.is_some_and(|f| {
        table["furniture"].as_array().is_some_and(|rules| {
            rules.iter().any(|rule| {
                rule["result"] == "f_null"
                    && rule["valid_flags"].as_array().is_some_and(|flags| {
                        flags
                            .iter()
                            .filter_map(Value::as_str)
                            .any(|key| f.flags.contains(key))
                    })
            })
        })
    });
    let furniture = if clear { None } else { cell.furniture };
    let Some(rule) = table["terrain"]
        .as_array()
        .and_then(|rules| rules.iter().find(|r| valid(r)))
    else {
        return if clear {
            vec![(Cell { furniture, ..cell }, 1)]
        } else {
            vec![]
        };
    };
    let choice = |id: &str, weight: u64| {
        let terrain = map.catalog().terrain(id)?;
        let changed = Cell { terrain, furniture };
        // Do not strand actors, leave a dangling stair or invalidate a
        // regenerated building entrance by excavating its support.
        (weight > 0
            && map.supported(changed)
            && !["GOES_UP", "GOES_DOWN"]
                .iter()
                .any(|flag| cell.terrain.flags.contains(*flag))
            && (terrain.id != cell.terrain.id || clear)
            && (cell.move_cost().is_none() || changed.move_cost().is_some()))
        .then_some((changed, weight))
    };
    let result = &rule["result"];
    if let Some(id) = result.as_str() {
        return choice(id, 1).into_iter().collect();
    }
    result
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| choice(v[0].as_str()?, v[1].as_u64()?.min(u64::from(u32::MAX))))
        .collect()
}

impl<'a> World<'a> {
    pub(super) fn spell_terrain_targets<'w>(
        &'w self,
        spell: &'w Spell,
        level: u8,
        center: Point,
    ) -> impl Iterator<Item = Point> + 'w {
        let radius = spell.radius(level);
        self.nearby_squares(center, radius).filter(move |&p| {
            self.distance_to(center, p) <= radius && !options(&self.map, spell, p).is_empty()
        })
    }
    pub(super) fn alter_terrain(
        &mut self,
        spell: &Spell,
        cast: SpellPreview,
        power: i32,
    ) -> Result<()> {
        let tiles: Vec<_> = self
            .spell_terrain_targets(spell, cast.level, cast.target)
            .collect();
        let zone = self.active_zone().to_owned();
        for p in tiles {
            let (old, cell, changes_to_push) = {
                let state = self.magic.as_mut().expect("magic");
                if power > 1 && state.rolls.below(power as u64) != 0 {
                    continue;
                }
                let rows = options(&self.map, spell, p);
                let mut roll = if rows.len() <= 1 {
                    0
                } else {
                    state.rolls.below(rows.iter().map(|r| r.1).sum())
                };
                let (cell, _) = rows
                    .into_iter()
                    .find(|(_, weight)| {
                        if roll < *weight {
                            return true;
                        }
                        roll -= *weight;
                        false
                    })
                    .context("missing terrain change")?;
                let old = self.map.at(p);
                let changes = state.terrain.entry(zone.clone()).or_default();
                // An edit since the last spell already holds its result.
                if !self.map.spell_changed(p) {
                    changes.retain(|change| change.tile != p);
                }
                self.map.apply_spell_cell(p, cell);
                let entry = Alteration {
                    spell: spell.id.clone(),
                    at: self.elapsed_moves,
                    level: cast.level,
                    center: cast.target,
                    tile: p,
                    result: cell.terrain.id.clone(),
                };
                changes.push(entry);
                (
                    old,
                    cell,
                    old.map(|o| o.furniture.map(|f| &f.id) != cell.furniture.map(|f| &f.id))
                        .unwrap_or(false),
                )
            };
            if changes_to_push {
                if let Some(old) = old {
                    self.sync_site_fixture(p, old, cell);
                }
            }
        }
        self.refresh_senses();
        Ok(())
    }

    /// Repeat one saved change if the spell can still produce it.
    fn replay_alteration(&self, change: &Alteration, map: &mut Map<'a>, paused: u64) -> Result<()> {
        self.magic.as_ref().context("missing magic")?;
        let spell = self.spell(&change.spell).context("unknown terrain spell")?;
        ensure!(
            change.at < paused
                && spell.effect == Some(SpellEffect::Transform)
                && self.knows_effect_source(&change.spell, change.level)
                && map.at(change.center).is_some()
                && self.distance_to(change.center, change.tile) <= spell.radius(change.level),
            "invalid terrain spell history"
        );
        let (cell, _) = options(map, spell, change.tile)
            .into_iter()
            .find(|(cell, _)| cell.terrain.id == change.result)
            .context("invalid spell terrain result")?;
        map.apply_spell_cell(change.tile, cell);
        Ok(())
    }

    /// Campaigns before v0.206 saved the result of a spell as the original
    /// tile of a later edit. Find the spells cast before that edit and give
    /// them to it. The caller passes the tile it expected to regenerate.
    pub(in crate::world) fn absorb_spells(
        &mut self,
        id: &str,
        map: &mut Map<'a>,
        paused: u64,
        at: Point,
        expected: impl Fn(Cell<'a>) -> bool,
    ) -> bool {
        let rows: Vec<_> = self
            .magic
            .as_ref()
            .and_then(|state| state.terrain.get(id))
            .into_iter()
            .flatten()
            .filter(|change| change.tile == at)
            .cloned()
            .collect();
        let Some(base) = map.at(at) else { return false };
        let absorbed = rows.iter().position(|change| {
            self.replay_alteration(change, map, paused).is_ok() && map.at(at).is_some_and(&expected)
        });
        map.rebuild_tile(at, base);
        let (Some(last), Some(state)) = (absorbed, self.magic.as_mut()) else {
            return false;
        };
        let changes = state.terrain.get_mut(id).expect("altered zone");
        let mut left = last + 1;
        changes.retain(|change| {
            let drop = change.tile == at && left > 0;
            left -= usize::from(drop);
            !drop
        });
        if changes.is_empty() {
            state.terrain.remove(id);
        }
        true
    }

    /// Each transformation scans the map from the start. The next
    /// effect may return to an earlier tile or change the same tile again.
    fn ordered_alterations(&self, first: &Alteration, next: &Alteration) -> bool {
        if first.at != next.at {
            return first.at < next.at;
        }
        if first.spell == next.spell || !self.in_wave(crate::gates::ITEMS_SPELL_TARGETS) {
            return (first.tile.y, first.tile.x) < (next.tile.y, next.tile.x);
        }
        // A second scan in the same cast must follow the item's declaration.
        first.center == next.center
            && self.item_spell_sources().any(|(spell, _)| {
                let children = spell.rules.iter().flat_map(|r| &r.followups);
                let mut sequence = std::iter::once(&spell.id).chain(children.map(|step| &step.id));
                sequence.any(|id| id == &first.spell) && sequence.any(|id| id == &next.spell)
            })
    }

    pub(in crate::world) fn restore_spell_terrain(
        &self,
        id: &str,
        map: &mut Map<'a>,
        paused: u64,
    ) -> Result<()> {
        let Some(changes) = self.magic.as_ref().and_then(|s| s.terrain.get(id)) else {
            return Ok(());
        };
        ensure!(
            self.arcana_enabled() && !changes.is_empty(),
            "unexpected spell terrain"
        );
        let mut previous = None;
        for change in changes {
            ensure!(
                previous.map_or(true, |p| self.ordered_alterations(p, change)),
                "invalid terrain spell history"
            );
            self.replay_alteration(change, map, paused)?;
            previous = Some(change);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, MapSpec, Survivor, Wave};
    use serde_json::json;

    /// What: casting a furniture-clearing `SpellEffect::Transform` spell
    /// (`alter_terrain`) on `f_standing_tank` and `f_solar_unit` removes them
    /// from `Site` fixture caches immediately and keeps those caches clear
    /// after `restore_snapshot` replays the spell. Why: Pass 2 `#319` P0-2
    /// (`alter_terrain` bypassed `Site::update_fixture` and `restore_site` ran
    /// before `restore_spell_terrain`). How: override `move_earth`'s transform
    /// table to clear `TRANSPARENT` furniture (matching `earthshaper_pillar`),
    /// run `alter_terrain` on `f_standing_tank` and `f_solar_unit`, check
    /// `site_fixture_counts()` immediately and after `restore_snapshot`.
    #[test]
    fn alter_terrain_clears_site_fixtures_and_rescans_on_restore() {
        static DATA: std::sync::OnceLock<crate::Catalog> = std::sync::OnceLock::new();
        let data = DATA.get_or_init(|| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
            let pack = root.join("mods/MagicalNights");
            let mut cat = crate::Catalog::load(&root.join("json")).unwrap();
            cat.load_spells(&pack.join("Spells")).unwrap();
            cat.enable_spell_effects(&pack).unwrap();
            cat.set_spell_transform(
                "move_earth",
                json!({
                    "type": "ter_furn_transform",
                    "id": "move_earth",
                    "furniture": [{"result": "f_null", "valid_flags": ["TRANSPARENT"]}]
                }),
            );
            cat
        });
        let tank_at = Point { x: 2, y: 1 };
        let solar_at = Point { x: 3, y: 1 };
        let battery_at = Point { x: 2, y: 2 };
        let make = || {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": [".....", ".....", "....."],
                "fill_ter": "t_floor"
            }))
            .unwrap();
            let mut map = spec.build(data).unwrap();
            let floor = data.terrain("t_floor").unwrap();
            map.rebuild_tile(
                tank_at,
                Cell {
                    terrain: floor,
                    furniture: Some(data.furniture("f_standing_tank_plumbed").unwrap()),
                },
            );
            map.rebuild_tile(
                solar_at,
                Cell {
                    terrain: floor,
                    furniture: Some(data.furniture("f_solar_unit").unwrap()),
                },
            );
            map.rebuild_tile(
                battery_at,
                Cell {
                    terrain: floor,
                    furniture: Some(data.furniture("f_battery").unwrap()),
                },
            );
            let mut w = World::new(map, Point { x: 1, y: 1 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_settlement(Calendar::new(0, 12, 30).unwrap())
                .unwrap();
            let wiring = crate::world::settlement::Wiring {
                nodes: Default::default(),
                links: Vec::new(),
            };
            w.enable_native_networks(&wiring, Default::default())
                .unwrap();
            w.enable_magic(20, &[("move_earth", 20)]).unwrap();
            w
        };
        let mut w = make();
        let (tanks, devices, banks) = w.site_fixture_counts();
        assert!(tanks > 0 && devices > 0 && banks > 0);
        w.advance_time(100).unwrap();
        let spell = data.spell("move_earth").unwrap();
        let cast = w.preview_spell("move_earth", tank_at).unwrap();
        w.alter_terrain(spell, cast, 1).unwrap();
        for extra in [solar_at, battery_at] {
            if w.map.at(extra).unwrap().furniture.is_some() {
                let cast = w.preview_spell("move_earth", extra).unwrap();
                w.alter_terrain(spell, cast, 1).unwrap();
            }
        }
        assert!(w.map.at(tank_at).unwrap().furniture.is_none());
        assert!(w.map.at(solar_at).unwrap().furniture.is_none());
        assert!(w.map.at(battery_at).unwrap().furniture.is_none());
        assert_eq!(w.site_fixture_counts(), (0, 0, 0));
        w.advance_time(100).unwrap();

        let snap = w.snapshot().unwrap();
        let mut resumed = make();
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(resumed.site_fixture_counts(), (0, 0, 0));
    }
}
