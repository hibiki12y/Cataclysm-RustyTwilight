//! Standalone mapgen previews use section-local coordinates, independent of the live game.

use std::collections::BTreeMap;

use crt_core::{GeneratedMap, Point, Spawn, SpawnKind};
use serde_json::json;

use super::Language;

pub enum SpawnFormat {
    Map,
    Json,
}

fn marker(spawn: &Spawn) -> char {
    match spawn.kind {
        SpawnKind::Item => '!',
        SpawnKind::Monster => 'M',
    }
}

pub fn preview(
    generated: &GeneratedMap,
    id: &str,
    seed: u64,
    language: Language,
    format: Option<SpawnFormat>,
) -> String {
    let map = &generated.map;
    if matches!(format, Some(SpawnFormat::Json)) {
        let spawns: Vec<_> = generated.spawns.iter().map(|s| json!({
            "kind": s.kind, "id": s.id, "position": [s.position.x, s.position.y], "count": s.count
        })).collect();
        return json!({
            "id": id, "seed": seed, "size": [map.width(), map.height()], "spawns": spawns
        })
        .to_string();
    }

    // Read the list in the same order as the map. Keep separate placements on the same square.
    let mut squares = BTreeMap::<_, Vec<_>>::new();
    if format.is_some() {
        for spawn in &generated.spawns {
            let Point { x, y } = spawn.position;
            squares.entry((y, x)).or_default().push(spawn);
        }
    }
    let mut lines = vec![format!(
        "{id}  |  {}×{}  |  {} {seed}",
        map.width(),
        map.height(),
        language.text("시드", "Seed")
    )];
    for y in 0..map.height() {
        let mut row = String::new();
        for x in 0..map.width() {
            let pos = Point { x, y };
            let symbol = match squares.get(&(y, x)).map(Vec::as_slice) {
                Some([spawn]) => marker(spawn),
                Some(_) => '&',
                None => {
                    let tile = map
                        .at(pos)
                        .and_then(|c| c.furniture)
                        .map(|f| f.symbol)
                        .or_else(|| map.terrain_symbol(pos))
                        .expect("preview coordinates within map");
                    // Fixtures such as sinks also use '&'. Reserve all three markers on overlays.
                    match tile {
                        '!' | 'M' | '&' if format.is_some() => '·',
                        _ => tile,
                    }
                }
            };
            row.push(symbol);
        }
        lines.push(row);
    }
    if format.is_some() {
        lines.push(
            language
                .text(
                    "! 아이템  M 몬스터  & 겹침  |  왼쪽 위 (0, 0)",
                    "! Item  M Monster  & Overlap  |  Top left (0, 0)",
                )
                .into(),
        );
        if squares.is_empty() {
            lines.push(language.text("배치 없음", "No placements").into());
        }
        for ((y, x), spawns) in squares {
            for spawn in spawns {
                lines.push(format!(
                    "({x}, {y})  {}  {} × {}",
                    marker(spawn),
                    spawn.id,
                    spawn.count
                ));
            }
        }
    }
    lines.join("\n")
}

/// All three markers also occur as BN tiles. A mixed stack must hide its tile, keep
/// both counts and leave no misleading markers on empty squares in the overlay.
#[test]
fn mixed_stack_and_colliding_tiles() {
    use crt_core::{Catalog, MapSpec};

    let data = Catalog::from_json(
        r#"[
            {"type":"terrain","id":"a","name":"a","symbol":"!","move_cost":2},
            {"type":"terrain","id":"b","name":"b","symbol":"M","move_cost":2},
            {"type":"terrain","id":"c","name":"c","symbol":"&","move_cost":2},
            {"type":"GENERIC","id":"wood"},
            {"type":"MONSTER","id":"mon_demo"}
        ]"#,
    )
    .unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["aabbcc"], "terrain":{"a":"a","b":"b","c":"c"},
        "place_item":[{"item":"wood","x":1,"y":0},{"item":"wood","amount":4,"x":2,"y":0}],
        "place_monster":[{"monster":"mon_demo","pack_size":3,"x":2,"y":0},
                         {"monster":"mon_demo","x":4,"y":0}]
    }))
    .unwrap();
    let generated = spec.build_populated(&data, 42).unwrap();
    let show = |format| preview(&generated, "test", 42, Language::En, format);
    assert_eq!(show(None).lines().nth(1), Some("!!MM&&"));
    let overlay = show(Some(SpawnFormat::Map));
    assert_eq!(overlay.lines().nth(1), Some("·!&·M·"));
    assert!(overlay.contains("(2, 0)  !  wood × 4\n(2, 0)  M  mon_demo × 3"));
    let report: serde_json::Value = serde_json::from_str(&show(Some(SpawnFormat::Json))).unwrap();
    assert_eq!(report["spawns"][1]["count"], 4);
    assert_eq!(report["spawns"][2]["count"], 3);
}
