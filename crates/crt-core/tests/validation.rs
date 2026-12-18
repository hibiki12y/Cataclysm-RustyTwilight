use crt_core::{Catalog, MapSpec, Point};

/// A child can precede its abstract parent. Flag edits apply only to that child.
#[test]
fn out_of_order_inheritance_and_flags() {
    let data = Catalog::from_json(
        r#"[
        {"type":"terrain", "id":"a", "copy-from":"b", "name":"child",
         "extend":{"flags":["WET"]}, "delete":{"flags":["OLD"]}},
        {"type":"terrain", "id":"b", "copy-from":"base", "name":"parent"},
        {"type":"terrain", "abstract":"base", "move_cost":3, "symbol":".", "flags":["OLD","FLAT"]},
        {"type":"item_group", "id":"a"}
    ]"#,
    )
    .unwrap();
    assert_eq!(data.terrains().len(), 2);
    assert!(data.terrain("base").is_none());
    let child = data.terrain("a").unwrap();
    assert_eq!(
        (child.cost, child.symbol, child.name.as_str()),
        (3, '.', "child")
    );
    assert!(child.flags.contains("WET") && child.flags.contains("FLAT"));
    assert!(!child.flags.contains("OLD"));
    assert!(data.terrain("b").unwrap().flags.contains("OLD"));
}

/// Reject incomplete content and broken links with enough context to find the problem.
#[test]
fn bad_references_do_not_silently_fall_back() {
    for (input, message) in [
        (
            r#"[{"type":"terrain","id":"a","copy-from":"b"},{"type":"terrain","id":"b","copy-from":"a"}]"#,
            "cycle",
        ),
        (r#"{"type":"terrain","id":"a","copy-from":"gone"}"#, "gone"),
        (
            r#"[{"type":"terrain","id":"a"},{"type":"terrain","id":"a"}]"#,
            "duplicate",
        ),
        (
            r#"{"type":"terrain","id":"a","move_cost":1,"name":"a","symbol":".","open":"lost"}"#,
            "lost",
        ),
        (
            r#"{"type":"furniture","id":"a","move_cost":1,"name":"a","symbol":"."}"#,
            "move_cost_mod",
        ),
        (
            r#"{"type":"terrain","id":"a","move_cost":-1,"name":"a","symbol":"."}"#,
            "negative",
        ),
        (
            r#"{"type":"terrain","id":"a","flags":[],"extend":{"flags":["x"]}}"#,
            "flags",
        ),
        (r#"{"type":"terrain","id":"a","abstract":"b"}"#, "abstract"),
        ("[]", "no terrain"),
    ] {
        let error = Catalog::from_json(input).unwrap_err();
        assert!(format!("{error:#}").contains(message), "{error:#}");
    }
}

/// Reject empty, ragged or unmapped maps before a player can enter the world.
#[test]
fn malformed_maps_fail_before_play() {
    let catalog = Catalog::from_json(
        r#"{"type":"terrain","id":"t","move_cost":2,"name":"ground","symbol":"."}"#,
    )
    .unwrap();
    for input in [
        r#"{"rows":[]}"#,
        r#"{"rows":[""]}"#,
        r#"{"rows":[".",".."],"fill_ter":"t"}"#,
        r#"{"rows":["?"],"terrain":{".":"t"}}"#,
        r#"{"rows":["."],"fill_ter":"missing"}"#,
        r#"{"rows":["."],"fill_ter":"t","furniture":{".":"missing"}}"#,
    ] {
        let spec: MapSpec = serde_json::from_str(input).unwrap();
        assert!(spec.build(&catalog).is_err(), "{input}");
    }
}

/// Check BN's strict tie-breaking rule and all octants, including the zero-length special case.
#[test]
fn line_endpoints_and_octants() {
    let start = Point { x: 10, y: 10 };
    let straight = start.line_to(Point { x: 14, y: 12 }).collect::<Vec<_>>();
    assert_eq!(
        straight,
        [
            Point { x: 11, y: 10 },
            Point { x: 12, y: 11 },
            Point { x: 13, y: 11 },
            Point { x: 14, y: 12 }
        ]
    );
    for x in 0..=20 {
        for y in 0..=20 {
            let end = Point { x, y };
            let line = start.line_to(end).collect::<Vec<_>>();
            assert_eq!(line.last(), Some(&end));
            let steps = x.abs_diff(start.x).max(y.abs_diff(start.y));
            assert_eq!(line.len(), usize::from(steps.max(1)));
            if start != end {
                assert!(!line.contains(&start));
            }
        }
    }
}

/// The BN flag reader accepts a single tag for replacement, extension and deletion.
#[test]
fn scalar_flag_edits_match_array_edits() {
    let catalog = Catalog::from_json(
        r#"[
        {"type":"terrain", "abstract":"base", "flags":"OLD", "move_cost":2, "symbol":"."},
        {"type":"terrain", "id":"t", "name":"ground", "copy-from":"base",
         "extend":{"flags":"TRANSPARENT"}, "delete":{"flags":"OLD"}}
    ]"#,
    )
    .unwrap();
    let flags = &catalog.terrain("t").unwrap().flags;
    assert_eq!(flags.len(), 1);
    assert!(flags.contains("TRANSPARENT"));
}

/// Aliases may point forward, including in inheritance and door references, but cannot shadow ids.
#[test]
fn aliases_are_scoped_and_unambiguous() {
    let tiles = r##"[
        {"type":"terrain","id":"closed","copy-from":"old_open","open":"old_open","move_cost":0},
        {"type":"terrain","id":"open","alias":["old_open","second"],"name":"door","symbol":".","move_cost":2},
        {"type":"furniture","id":"bench","alias":"old_open","name":"seat","symbol":"#","move_cost_mod":1}
    ]"##;
    let catalog = Catalog::from_json(tiles).unwrap();
    assert_eq!(catalog.terrain("closed").unwrap().name, "door");
    assert_eq!(catalog.furniture("old_open").unwrap().id, "bench");
    for bad in ["closed", "open", ""] {
        let err = Catalog::from_json(&tiles.replace("second", bad)).unwrap_err();
        assert!(format!("{err:#}").contains("alias"));
    }
    let duplicate = tiles.replace(r#""id":"closed""#, r#""id":"closed","alias":"second""#);
    assert!(Catalog::from_json(&duplicate).is_err());
}
