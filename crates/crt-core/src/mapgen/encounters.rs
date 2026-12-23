//! BN item retrieval updates reuse the normal mapgen and loot rolls. Blood
//! is a static visual mark on these maps and does not act as a hazard.
use super::{
    spawn::{Range, SpawnRolls},
    GeneratedMap, LootPlacement, MapLibrary, SiteSection, SpawnKind,
};
use crate::{random::Random, Catalog, Cell, Point};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Blood {
    x: Range,
    y: Range,
    field: String,
    intensity: u8,
    repeat: Range,
}

impl MapLibrary {
    pub(crate) fn prototype_site<'a>(
        &self,
        data: &'a Catalog,
        updates: &[Value],
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let [update] = updates else {
            anyhow::bail!("missing test field")
        };
        let mut source = update.clone();
        let object = source.as_object_mut().context("invalid field update")?;
        // The local projection intentionally uses the same regional ground
        // cover and symbol definitions as the other field missions.
        let marks = object.remove("fields").context("missing field marks")?;
        object.insert("fill_ter".into(), Value::from("t_region_groundcover"));
        let mut generated = self.projected_template(data, source, seed)?;
        generated.map.section = Some(SiteSection {
            map: "field".into(),
            origin: Point { x: 0, y: 0 },
            turns: 0,
        });
        generated.map.section_seed = Some(seed);
        for (y, row) in update["rows"]
            .as_array()
            .context("missing rows")?
            .iter()
            .enumerate()
        {
            for (x, key) in row.as_str().context("invalid row")?.chars().enumerate() {
                if let Some(v) = marks.get(key.to_string()) {
                    let intensity = v["intensity"].as_u64().context("invalid blood intensity")?;
                    ensure!(
                        v["field"] == "fd_blood" && (1..=3).contains(&intensity),
                        "unsupported field mark"
                    );
                    generated.map.mark_blood(
                        Point {
                            x: u16::try_from(x)?,
                            y: u16::try_from(y)?,
                        },
                        intensity as u8,
                    );
                }
            }
        }
        ensure!(
            generated
                .spawns
                .iter()
                .any(|s| s.kind == SpawnKind::Monster && s.id == "mon_robofac_prototype")
                && data.spawn_enabled(SpawnKind::Monster, "mon_robofac_prototype"),
            "missing robot prototype"
        );
        Ok(generated)
    }
}

impl GeneratedMap<'_> {
    pub(crate) fn prison_update(
        &mut self,
        section: &SiteSection,
        updates: &[Value],
        seed: u64,
    ) -> Result<()> {
        let [u] = updates else {
            anyhow::bail!("missing prison update")
        };
        let data = self.map.catalog();
        for tile in u["set"].as_array().context("missing prison door")? {
            let local = Point {
                x: serde_json::from_value(tile["x"].clone())?,
                y: serde_json::from_value(tile["y"].clone())?,
            };
            let at = section.translate(local).context("invalid prison door")?;
            ensure!(tile["point"] == "terrain", "unsupported prison placement");
            let terrain = data
                .terrain(tile["id"].as_str().context("missing terrain")?)
                .context("unknown cell door")?;
            self.map.rebuild_tile(
                at,
                Cell {
                    terrain,
                    furniture: None,
                },
            );
        }
        let mut marks = Random(seed ^ 0x626c_6f6f_646d_6170);
        for row in u["place_fields"]
            .as_array()
            .context("missing prison fields")?
        {
            let blood: Blood = serde_json::from_value(row.clone())?;
            ensure!(
                blood.field == "fd_blood"
                    && (1..=3).contains(&blood.intensity)
                    && blood.repeat.bounds().1 <= 576,
                "invalid blood placement"
            );
            for _ in 0..blood.repeat.pick(&mut marks) {
                let at = section
                    .translate(Point {
                        x: blood.x.pick(&mut marks),
                        y: blood.y.pick(&mut marks),
                    })
                    .context("invalid blood tile")?;
                self.map.mark_blood(at, blood.intensity);
            }
        }
        let mut rng = Random(seed ^ 0x7072_6973_6f6e_7631);
        let mut rolled = SpawnRolls::default();
        for row in u["place_loot"].as_array().context("missing prison loot")? {
            let rule: LootPlacement = serde_json::from_value(row.clone())?;
            rule.validate((24, 24), data.into())?;
            rule.roll(data, &mut rng, &mut rolled)?;
        }
        ensure!(
            rolled
                .spawns
                .iter()
                .any(|s| s.id == "visions_solitude" && data.spawn_enabled(s.kind, &s.id)),
            "missing prison book"
        );
        for mut spawn in rolled.spawns {
            if data.spawn_enabled(spawn.kind, &spawn.id) {
                spawn.position = section
                    .translate(spawn.position)
                    .context("invalid prison loot")?;
                self.spawns.push(spawn);
            }
        }
        Ok(())
    }
}

impl MapLibrary {
    /// lab_floorplans.json contains several lab_4side_filler variants. Only
    /// the Mk IV room pairs its blue scanner with a four-tower console.
    pub(crate) fn analyzer_room<'a>(
        &self,
        data: &'a Catalog,
        seed: u64,
    ) -> Result<(GeneratedMap<'a>, Point, Point)> {
        let mut rng = Random(seed ^ 0x616e_616c_797a_6572);
        for draw in std::iter::once(seed).chain((0..256).map(|_| rng.next())) {
            let Ok(lab) = self.build_expedition(data, "lab_4side_filler", draw) else {
                continue;
            };
            let Some(section) = lab.map.section.as_ref() else {
                continue;
            };
            let tile = |x, y| section.translate(Point { x, y });
            let matches = |x, y, id: &str| {
                tile(x, y)
                    .and_then(|p| lab.map.at(p))
                    .is_some_and(|cell| cell.terrain.id == id)
            };
            if matches(11, 7, "t_floor_blue")
                && matches(11, 8, "t_console")
                && [(10, 6), (12, 6), (10, 8), (12, 8)]
                    .into_iter()
                    .all(|(x, y)| matches(x, y, "t_radio_tower"))
            {
                let console = tile(11, 8).context("missing data analyzer")?;
                let pad = tile(11, 7).context("missing blue scanner")?;
                return Ok((lab, console, pad));
            }
        }
        anyhow::bail!("no lab analyzer room")
    }
}
