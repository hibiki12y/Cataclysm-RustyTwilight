//! Quiet maps and combat maps use the same parked ground storage.

use crt_core::{Catalog, MapSpec, Point, Survivor, World};
use serde_json::json;

/// Seed 42 covers the original ids as well as the new nested/rotated
/// records. Enter every playable map twice and compare all physical ids,
/// positions and actor health before advancing the local clock.
#[test]
#[ignore = "extended release check for 2501 possible connected maps"]
fn original_and_expanded_sectors_preserve_physical_items_and_occupants() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = Catalog::load_with_maps(&path).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".....","....."],"fill_ter":"t_floor"})).unwrap();
    let mut base = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    base.set_survivor(Survivor::new(&data)).unwrap();
    base.give_starting_item(data.item_kind("rock").unwrap())
        .unwrap();
    let mut counts = [0; 4];
    let mut rejected = std::collections::BTreeMap::new();
    for id in maps.ids().chain(maps.additional_ids(&data)) {
        counts[0] += 1;
        let generated = maps.build_populated(&data, id, 42).unwrap();
        let sector = match World::from_sector(generated, 42) {
            Ok(s) => s,
            Err(e) => {
                let reason = e.to_string();
                *rejected.entry(reason).or_insert(0) += 1;
                continue;
            }
        };
        let mut w = base.clone();
        w.enter_zone(id, Some(sector)).unwrap();
        counts[1] += 1;
        counts[2] += usize::from(!w.monsters().is_empty());
        let snapshot = |w: &World<'_>| {
            (
                w.player(),
                w.instances().collect::<Vec<_>>(),
                w.monsters()
                    .iter()
                    .map(|m| (m.position, m.kind.id().to_owned(), m.hp))
                    .collect::<Vec<_>>(),
            )
        };
        let initial = snapshot(&w);
        counts[3] += initial.1.len() - 1;
        w.enter_zone("valley", None).unwrap();
        assert_eq!(w.instances().count(), 1, "{id}");
        assert_eq!(w.instance(1), base.instance(1));
        w.enter_zone(id, None).unwrap();
        assert_eq!(snapshot(&w), initial, "{id}");
        w.advance_time(100).unwrap();
    }
    eprintln!("maps/playable/populated/ground = {counts:?}, rejected = {rejected:?}");
    assert_eq!(counts, [2501, 2458, 613, 48627]);
    assert_eq!(rejected.len(), 2);
    assert_eq!(rejected["no free encounter starting square"], 42);
    assert_eq!(
        rejected["no room for bubblewrap near Point { x: 4, y: 20 }"],
        1
    );
}
