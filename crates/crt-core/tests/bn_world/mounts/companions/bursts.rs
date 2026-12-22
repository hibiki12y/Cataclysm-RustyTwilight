//! Bring burning creatures and their spare ammunition over from BN.
use super::*;

const CARRIER: &str = "mon_zombie_scientist_evolved_igor";

/// A creature two squares east of the survivor, alight for `seconds`.
fn blazing(kind: &str, seconds: i32) -> Value {
    let mut raw = idle(kind, json!([]));
    let m = &mut raw["active_monsters"][0];
    m["pos_abs"] = json!([-5, -7, 0]);
    m["hp"] = json!(80);
    m["effects"] = json!({"onfire":{"12":{
        "eff_type":"onfire","bp":"num_bp","intensity":1,"duration":seconds}}});
    raw
}

fn campaign(s: &BnSave) -> World<'static> {
    let mut w = start(s);
    w.enable_death_effects().unwrap();
    w.enable_death_spawns().unwrap();
    w.enable_death_blasts().unwrap();
    w
}

/// Remove the feature flag, as if v0.205 had written the import.
fn earlier(s: &BnSave) -> BnSave {
    let mut old = serde_json::to_value(s).unwrap();
    let flag = old.as_object_mut().unwrap().remove("death_blasts");
    assert_eq!(flag, Some(json!(true)));
    serde_json::from_value(old).unwrap()
}

/// BN had already dealt the damage of the saved second. A row with D
/// seconds left therefore burns D + 1 more times, even with D = 0, and a
/// reload in the middle may neither restart nor shorten it.
#[test]
fn an_imported_fire_burns_once_more_than_its_saved_seconds() {
    for seconds in [0, 1, 4] {
        let s = native(blazing("mon_zombie", seconds)).unwrap();
        let mut w = campaign(&s);
        let hp = |w: &World| w.monsters()[0].hp;
        let mut losses = Vec::new();
        for _ in 0..seconds + 3 {
            let before = hp(&w);
            w.advance_time(100).unwrap();
            losses.push(before - hp(&w));
            w = resume_from(campaign(&s), &w);
        }
        let (lit, out) = losses.split_at(seconds as usize + 1);
        assert!(lit.iter().all(|n| (5..=10).contains(n)), "{losses:?}");
        assert!(out.iter().all(|n| *n == 0), "{losses:?}");
    }
}

/// BN never lets a fire exceed 50 seconds and always puts it on the whole
/// body. A row on a fireproof robot has no effect there and is left out.
#[test]
fn only_a_possible_fire_is_imported() {
    native(blazing("mon_zombie", 50)).unwrap();
    let refused = |raw: Value| {
        let error = native(raw).unwrap_err();
        assert!(
            format!("{error:#}").contains("invalid BN monster fire"),
            "{error:#}"
        );
    };
    refused(blazing("mon_zombie", 51));
    let edit = |row: Value| {
        let mut raw = blazing("mon_zombie", 5);
        raw["active_monsters"][0]["effects"]["onfire"] = row;
        raw
    };
    refused(edit(json!({"12":{
        "eff_type":"onfire","bp":"num_bp","intensity":4,"duration":5}})));
    refused(edit(json!({"0":{
        "eff_type":"onfire","bp":"torso","intensity":1,"duration":5}})));
    let mut negative = blazing("mon_zombie", 5);
    negative["active_monsters"][0]["effects"]["onfire"]["12"]["duration"] = json!(-1);
    assert!(native(negative).is_err());
    let s = native(blazing("mon_tankbot", 5)).unwrap();
    assert!(!serde_json::to_string(&s).unwrap().contains("burning"));
    assert_eq!(campaign(&s).monsters()[0].burning_until(), 0);
}

/// Fire needs the rules of v0.206. An older import cannot hold it, and an
/// edited one with too long a fire is refused as well.
#[test]
fn an_older_import_cannot_contain_a_fire() {
    let s = native(blazing("mon_zombie", 5)).unwrap();
    let error = earlier(&s).build_nearby(data()).unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid BN death blast revision"),
        "{error:#}"
    );
    let mut long = serde_json::to_value(&s).unwrap();
    let mut found = 0;
    visit(&mut long, "burning", &mut |m| {
        found += 1;
        m["burning"] = json!(51);
    });
    assert_eq!(found, 1);
    let long: BnSave = serde_json::from_value(long).unwrap();
    let loaded = long.build_nearby(data()).and_then(|mut w| {
        w.import_bn_save(&long)?;
        w.enable_lifecycle(81)?;
        long.populate_nearby(&mut w)
    });
    let error = loaded.unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid BN monster fire"),
        "{error:#}"
    );
}

/// The evolved scientist has DROPS_AMMO but neither a gun nor an item form.
/// Its rounds are imported since v0.206 and only its death returns them, so
/// an import marked as older has to be refused when it lists any.
#[test]
fn ammunition_that_only_a_death_returns_needs_the_new_revision() {
    let s = native(deployed(CARRIER, json!({"bot_manhack":3}))).unwrap();
    assert!(serde_json::to_string(&s).unwrap().contains("robot_ammo"));
    let mut w = campaign(&s);
    resume_from(campaign(&s), &w);
    let error = earlier(&s).build_nearby(data()).unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid BN monster ammunition"),
        "{error:#}"
    );
    let error = earlier(&s).populate_nearby(&mut w).unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid BN monster ammunition"),
        "{error:#}"
    );
    // Rounds of a gun or an item form were legal before.
    for (kind, ammo) in [
        (CARRIER, json!({})),
        ("mon_turret_light", json!({"9mmfmj":90})),
    ] {
        let s = native(deployed(kind, ammo)).unwrap();
        earlier(&s).build_nearby(data()).unwrap();
    }
}
