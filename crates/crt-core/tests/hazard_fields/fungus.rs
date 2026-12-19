use super::*;

fn catalog(target: &str, life: &str) -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
        {"type":"terrain","id":"t_floor","copy-from":"t_dirt","roof":"roof"},
        {"type":"terrain","id":"t_water_sh","copy-from":"t_dirt","flags":["TRANSPARENT","SWIMMABLE"]},
        {"type":"field_type","id":"fd_fungicidal_gas","half_life":life},
        {"type":"MONSTER","abstract":"living","hp":100,"speed":0,"material":"flesh","flags":["IMMOBILE"],"fungalize_into":target},
        {"type":"MONSTER","id":"fungal","hp":95,"speed":0,"species":["FUNGUS"],"material":"veggy","flags":["IMMOBILE","NO_BREATHE"]},
        {"type":"MONSTER","id":"skin","copy-from":"living"},
        {"type":"MONSTER","id":"human","copy-from":"living","material":"hflesh"},
        {"type":"MONSTER","id":"plant","copy-from":"living","material":"veggy"},
        {"type":"MONSTER","id":"insect","copy-from":"living","material":"iflesh"},
        {"type":"MONSTER","id":"bone","copy-from":"living","material":"bone"},
        {"type":"MONSTER","id":"robot","copy-from":"living","material":"steel"},
        {"type":"MONSTER","id":"mixed","copy-from":"robot","extend":{"material":["flesh"]}},
        {"type":"MONSTER","id":"immune","copy-from":"living","extend":{"flags":["NO_FUNG_DMG"]}},
        {"type":"MONSTER","id":"wild","copy-from":"living","fungalize_into":""}
    ]).to_string()).unwrap()
}

fn start(data: &Catalog, modern: bool) -> World<'_> {
    let mut w = game(data, "..........s.", 109, true);
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(109).unwrap();
    if modern {
        w.enable_fungal_monsters().unwrap();
    }
    for (i, id) in [
        "skin", "human", "plant", "insect", "bone", "mixed", "robot", "immune", "wild",
    ]
    .into_iter()
    .enumerate()
    {
        w.spawn_monster(p(i as u16 + 1), id).unwrap();
    }
    w
}

/// The listed materials inherit one target across copy-from. The empty
/// override, an immunity flag and an inorganic material are independent.
#[test]
fn fungus_resolves_materials_inheritance_and_immunity() {
    let data = catalog("fungal", "30 minutes");
    let mut w = start(&data, true);
    for x in 1..=8 {
        assert_eq!(w.make_fungus(p(x)), Some(true));
    }
    assert_eq!(w.make_fungus(p(9)), Some(false));
    assert!(w.monsters()[..6]
        .iter()
        .all(|m| m.kind.id() == "fungal" && m.hp == 95));
    for (m, id) in w.monsters()[6..].iter().zip(["robot", "immune", "wild"]) {
        assert_eq!((m.kind.id(), m.hp), (id, 100));
    }
    let mut copy = start(&data, true);
    restore(&mut copy, &save(&w)).unwrap();
    assert_eq!(save(&copy), save(&w));
}

/// Restore before the first contact. Changing only the target or gas
/// half-life must invalidate new worlds and leave old hashes untouched.
#[test]
fn fungus_rules_preserve_legacy_checkpoints() {
    let data = catalog("fungal", "30 minutes");
    let old = save(&start(&data, false));
    let current = save(&start(&data, true));
    assert!(old["lifecycle"].get("fungus").is_none());
    for revised in [catalog("", "30 minutes"), catalog("fungal", "15 minutes")] {
        restore(&mut start(&revised, false), &old).unwrap();
        assert!(restore(&mut start(&revised, true), &current).is_err());
    }
}

/// A single action can cross two contacts. Compare the exact HP and
/// movement history with split turns and check rapid underwater ageing.
#[test]
fn fungus_gas_exposure_survives_a_partial_turn() {
    let data = catalog("fungal", "30 minutes");
    let mut w = start(&data, true);
    for (x, kind) in [
        (1, FungalHaze),
        (1, FungicidalGas),
        (7, FungicidalGas),
        (9, FungalHaze),
        (10, FungicidalGas),
    ] {
        w.add_field(p(x), kind, 2).unwrap();
    }
    let initial = save(&w);
    w.advance_time(200).unwrap();
    let mut interrupted = start(&data, true);
    restore(&mut interrupted, &initial).unwrap();
    interrupted.advance_time(73).unwrap();
    let mut continued = start(&data, true);
    restore(&mut continued, &save(&interrupted)).unwrap();
    continued.advance_time(127).unwrap();
    assert_eq!(save(&continued), save(&w));
    assert_eq!(w.monsters()[0].kind.id(), "fungal");
    assert!((67..=87).contains(&w.monsters()[0].hp));
    assert_eq!(w.monsters()[6].hp, 100);
    assert!((60..=100).contains(&w.monsters()[8].hp));
    assert_eq!(w.monsters()[8].stunned_until(), 0);
    assert_eq!(w.field_at(p(10), FungicidalGas), 0);
}
