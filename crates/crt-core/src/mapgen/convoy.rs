//! The BN country road is sixteen tiles wide. Apply the mission's
//! unrotated nested chunk after painting the pavement and dashed center.
use super::{GeneratedMap, MapLibrary, SiteSection, SpawnKind};
use crate::{Catalog, Point};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};

impl MapLibrary {
    pub(crate) fn mission_chunk(&self, id: &str) -> Result<&Value> {
        self.mission_chunks.get(id).context("missing mission chunk")
    }

    pub(crate) fn factory_layer<'a>(
        &self,
        data: &'a Catalog,
        nests: &[Value],
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        self.projected_template(
            data,
            json!({"rows":vec![" ".repeat(24);24],"fill_ter":"t_floor","place_nested":nests}),
            seed,
        )
    }

    pub(crate) fn convoy_site<'a>(
        &self,
        data: &'a Catalog,
        updates: &[Value],
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let [update] = updates else {
            anyhow::bail!("missing convoy update")
        };
        let nests = &update["place_nested"];
        ensure!(
            nests == &json!([{"chunks":["robofac_mi2_convoy_ambush_chunk"],"x":0,"y":0}]),
            "unexpected convoy placement"
        );
        let g = self.country_road(data, nests, seed)?;
        let bodies: Vec<_> = g
            .spawns
            .iter()
            .filter(|s| s.kind == SpawnKind::Item && s.id == "rmi2_corpse")
            .collect();
        ensure!(
            matches!(bodies.as_slice(),[s] if s.count==1 && s.position==Point{x:14,y:17}),
            "invalid convoy casualty"
        );
        Ok(g)
    }

    /// The mill's north road and the convoy use the same BN road profile.
    pub(super) fn country_road<'a>(
        &self,
        data: &'a Catalog,
        nests: &Value,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let rows: Vec<String> = (0..24)
            .map(|y| {
                (0..24)
                    .map(|x| {
                        if !(4..20).contains(&y) {
                            ' '
                        } else if matches!(y, 11 | 12) && x % 4 != 3 {
                            'y'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect();
        let mut g = self.projected_template(
            data,
            json!({
                "rows":rows,"fill_ter":"t_region_groundcover",
                "terrain":{".":"t_pavement","y":"t_pavement_y"},
                "place_nested":nests
            }),
            seed,
        )?;
        g.map.section = Some(SiteSection {
            map: "road_ew".into(),
            origin: Point { x: 0, y: 0 },
            turns: 0,
        });
        g.map.section_seed = Some(seed);
        Ok(g)
    }
}
