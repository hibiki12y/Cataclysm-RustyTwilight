//! Exercise mission-specific placement against the actual BN map index.
use crt_core::{community::Goal, overmap::Building, Catalog, Direction};
use std::path::Path;
/// Build every field objective from the checkout, including the nested
/// shelter, procedural forest, field overlays and both laboratory types.
#[test]
fn all_assignment_sites_have_a_reachable_gate() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = Catalog::load_with_start_maps(&path).unwrap();
    let sites = data.site_catalog().unwrap();
    let c = data.community_catalog().unwrap();
    let mut failures = Vec::new();
    let mut count = 0;
    for quest in c
        .missions()
        .values()
        .filter(|q| matches!(q.goal, Goal::Assignment(_)))
    {
        count += 1;
        let id = &quest.id;
        if let Err(e) = c.with_assignment(id, None) {
            failures.push(format!("{id} {e:#}"));
        }
        match Building::assignment(&data, &maps, &sites, quest, 42) {
            Ok(b) => {
                assert!(b.gate(Direction::West).is_some());
                let w = b.fresh(0).unwrap();
                let (name, _, _) = w.field_target().unwrap();
                assert_eq!(name, id);
            }
            Err(e) => failures.push(format!("{id} {e:#}")),
        }
    }
    assert_eq!(count, 26);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
