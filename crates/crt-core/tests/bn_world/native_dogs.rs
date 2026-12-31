//! BN stores active actors in the survivor file and unloaded ones as
//! alternating submap keys and actor records in the local overmap.
#[path = "native_dogs/leashes.rs"]
mod leashes;
use super::*;

fn archive(files: &Files, rows: Value) {
    edit_native(files, "o.-1.-1", |o| o["monster_map"] = rows);
}

fn whistles(files: &Files) {
    edit_native(files, "test.sav", |body| {
        body["player"]["worn"] = json!([{"typeid":"backpack"}]);
        body["player"]["inv"] = json!([{"typeid":"dog_whistle"},{"typeid":"dog_whistle_wood"}]);
    });
}

fn held(w: &World<'_>, name: &str) -> u64 {
    w.instances()
        .find(|it| it.position.is_none() && w.item_id(it.kind) == name)
        .unwrap()
        .id
}

fn trained(s: &BnSave) -> World<'static> {
    let mut w = tactical(s);
    w.enable_native_rescue_dogs().unwrap();
    w
}

/// The last submap of overmap -1 starts at -12. A saved local position
/// may be negative or include several submap widths in older BN worlds.
#[test]
fn native_archive_joins_negative_coordinates_after_the_active_slots() {
    let files = Files::new();
    archive(
        &files,
        json!([
            [359,359,0],{"typeid":"mon_dog","posx":-2,"posy":25,"friendly":-1,"hp":24},
            [359,359,0],{"typeid":"mon_cat","pos_abs":[-6,-5,0],"hp":11},
            [359,359,0],{"typeid":"mon_dog","pos_abs":[-2,-1,0],"hp":0,"dead":true},
            [359,359,0],{"typeid":"mon_dog","pos_abs":[-2,-1,0],"hp":6,"hallucination":true},
            [12,15,0],{"typeid":"unavailable_remote_mod"}
        ]),
    );
    let s = files.load().unwrap();
    assert!(s.includes_native_dogs());
    let raw = serde_json::to_value(&s).unwrap();
    let states = &raw["nearby"]["actors"]["states"];
    assert!(states[0].get("archived").is_none());
    assert_eq!(states[1]["archived"], true);
    assert_eq!(states[2]["archived"], true);
    let copy: BnSave = serde_json::from_value(raw).unwrap();
    drop(files);
    let w = trained(&copy);
    let found: Vec<_> = w
        .monsters()
        .iter()
        .map(|m| (copy.world_position(m.position).unwrap(), m.hp))
        .collect();
    assert_eq!(
        found,
        [
            ([-10, -10, 0], 41),
            ([-2, -11, 0], 24),
            ([-6, -5, 0], 11),
            ([-2, -1, 0], 6)
        ]
    );
    let mut other = trained(&copy);
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(other.monsters(), w.monsters());
}

/// A broken pair, a misplaced actor or an occupied square must not
/// reassign an active actor's slot or synthesize an extra creature.
#[test]
fn native_archive_rejects_misaligned_keys_and_duplicate_occupants() {
    let files = Files::new();
    let good = json!({"typeid":"mon_dog","pos_abs":[-2,-11,0],"hp":24});
    for rows in [
        json!([[359, 359, 0]]),
        json!([[360, 359, 0], good]),
        json!([[359, -1, 0], good]),
        json!([[359, 359, 11], good]),
        json!([[359,359,0],{"typeid":"mon_dog","pos_abs":[-13,-11,0],"hp":24}]),
        json!([[359,359,0],{"typeid":"mon_dog","pos_abs":[-2,-11,1],"hp":24}]),
        json!([[359,359,0],{"typeid":"mon_dog","pos_abs":[-10,-10,0],"hp":24}]),
        json!([[359, 359, 0], good, [359, 359, 0], good]),
    ] {
        archive(&files, rows.clone());
        assert!(files.load().is_err(), "{rows}");
    }
}

/// A closed door hides the archived dog from the survivor, but the whistle
/// still reaches it. A wild dog and a friendly cat never change orders.
#[test]
fn native_dog_whistles_toggle_only_friendly_canines_and_spend_no_time() {
    let files = Files::new();
    whistles(&files);
    actors(
        &files,
        json!([
            {"typeid":"mon_dog","pos_abs":[-10,-10,0],"hp":22},
            {"typeid":"mon_cat","pos_abs":[-4,-5,0],"hp":12,"friendly":-1}
        ]),
    );
    archive(
        &files,
        json!([[359,359,0],{
            "typeid":"mon_dog","pos_abs":[-7,-10,0],"friendly":-1,"hp":24
        }]),
    );
    let s = files.load().unwrap();
    let mut w = trained(&s);
    let first = held(&w, "dog_whistle");
    let second = held(&w, "dog_whistle_wood");
    assert!(!w.sees(w.player(), w.monsters()[2].position));
    assert!(!tactical(&s).can_blow_dog_whistle(first));
    let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(w.blow_dog_whistle(first).unwrap(), 1);
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(
        w.monsters()
            .iter()
            .map(|m| m.is_docile())
            .collect::<Vec<_>>(),
        [false, false, true]
    );
    let mut other = trained(&s);
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(other.monsters(), w.monsters());
    assert_eq!(other.blow_dog_whistle(second).unwrap(), 1);
    assert_eq!(
        serde_json::to_value(other.snapshot().unwrap()).unwrap(),
        before
    );
}

/// A saved docile order is reversible. An unrelated actor cannot gain
/// that order by editing a CRT snapshot or changing its original mood.
#[test]
fn native_dog_orders_validate_the_owner_on_restore() {
    let files = Files::new();
    whistles(&files);
    actors(
        &files,
        json!([
            {"typeid":"mon_dog","pos_abs":[-10,-10,0],"hp":22,"friendly":-1,
             "effects":{"docile":{"12":{"bp":"num_bp","eff_type":"docile","duration":1,"intensity":1}}}},
            {"typeid":"mon_dog","pos_abs":[-8,-9,0],"hp":21}
        ]),
    );
    let s = files.load().unwrap();
    let mut w = trained(&s);
    assert!(w.monsters()[0].is_docile());
    let mut altered = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut raw = serde_json::to_value(&s).unwrap();
    raw["nearby"]["actors"]["states"][0]["mood"]["friendly"] = json!(false);
    let invalid: BnSave = serde_json::from_value(raw).unwrap();
    assert!(invalid.validate().is_err());
    let forged = altered.pointer_mut("/zones/0/monsters/1").unwrap();
    forged["timers"] = json!({"ready":{},"holding_until":0,"docile":true});
    let attempt = serde_json::from_value(altered).unwrap();
    assert!(w.restore_snapshot(&attempt, |_| unreachable!()).is_err());
    assert!(!w.monsters()[1].is_docile());
    assert_eq!(w.blow_dog_whistle(held(&w, "dog_whistle")).unwrap(), 1);
    let mut other = trained(&s);
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(!other.monsters()[0].is_docile());
}

/// Use a real water cube to exercise the oxygen check. Both kinds of
/// whistle must leave the survivor's breath, items and time untouched.
#[test]
fn native_dog_underwater_whistles_are_rejected_atomically() {
    let files = Files::new();
    whistles(&files);
    let s = files.load().unwrap();
    let spec: crt_core::MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_water_cube"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.import_bn_save(&s).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_native_rescue_dogs().unwrap();
    assert!(w.oxygen().is_some());
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    for name in ["dog_whistle", "dog_whistle_wood"] {
        let id = held(&w, name);
        assert!(!w.can_blow_dog_whistle(id));
        assert!(w.blow_dog_whistle(id).is_err());
        assert_eq!(serde_json::to_vec(&w.snapshot().unwrap()).unwrap(), before);
    }
}

fn ceiling(f: &Files, z: i32, terrain: Value) {
    let dir = f.0.join(format!("maps/-1.-1.{z}"));
    fs::create_dir_all(&dir).unwrap();
    let group = json!([{"coordinates":[-1,-1,z],"terrain":terrain,"version":30,
        "spawns":[["mon_zombie",12,2,3,-1,-1,false,"NONE"]]}]);
    fs::write(dir.join(format!("-1.-1.{z}.map")), group.to_string()).unwrap();
}

fn noon(s: &BnSave) -> World<'static> {
    let mut w = start(s);
    w.enable_senses(crt_core::Calendar::new(0, 12, 30).unwrap())
        .unwrap();
    w
}

/// An inaccessible upper submap can admit sunlight without becoming
/// a destination or contributing its own monsters to the lower floor. As in BN
/// `build_sunlight_cache`, the four neighbors of a hole get the full light, and
/// a corner gets the light that spreads there in two steps.
#[test]
fn native_dog_daylight_uses_a_saved_ceiling_and_survives_source_deletion() {
    let files = Files::new();
    let mut ground = map();
    ground[0]["terrain"] = json!([["t_floor", 144]]);
    files.map(&ground);
    let legacy = noon(&files.load().unwrap());
    assert!(legacy.light_at(legacy.player()) < legacy.ambient_light());
    // The only opening is one square southeast and then east of the player.
    for (before, open, percent) in [
        (78, "t_open_air", 86),
        (78, "t_ramp_down_low", 86),
        (66, "t_open_air", 100),
        (66, "t_ramp_down_low", 100),
    ] {
        ceiling(
            &files,
            1,
            json!([["t_flat_roof", before], open, ["t_flat_roof", 143 - before]]),
        );
        let s = files.load().unwrap();
        assert_eq!(s.floor_heights(), [0]);
        let w = noon(&s);
        assert_eq!(w.monsters().len(), 1);
        assert!(w.ambient_light() > 40);
        let light = u16::from(w.ambient_light()) * percent / 100;
        assert_eq!(u16::from(w.light_at(w.player())), light);
        let west = Point {
            x: w.player().x - 1,
            y: w.player().y,
        };
        assert!(w.light_at(west) < w.light_at(w.player()));
    }
    let s = files.load().unwrap();
    let live = noon(&s).snapshot().unwrap();
    let bytes = serde_json::to_vec(&s).unwrap();
    ceiling(&files, 2, json!([["t_flat_roof", 144]]));
    let mut closed = noon(&files.load().unwrap());
    assert!(closed.light_at(closed.player()) < closed.ambient_light());
    assert!(closed.restore_snapshot(&live, |_| unreachable!()).is_err());
    drop(files);
    let mut resumed = noon(&serde_json::from_slice(&bytes).unwrap());
    resumed.restore_snapshot(&live, |_| unreachable!()).unwrap();
    assert_eq!(resumed.light_at(resumed.player()), resumed.ambient_light());
}

/// What: the middle of a roof three squares wide keeps the sun out. Why: BN
/// calls a square beside an open one outside, so its record of a roof cannot
/// tell a narrow one from none, and imports lit the floor like a field. How:
/// compare the squares below such a strip and beside it, before and after the
/// import went through a save.
#[test]
fn a_narrow_roof_stops_the_sun() {
    let files = Files::new();
    let mut ground = map();
    ground[0]["terrain"] = json!([["t_floor", 144]]);
    files.map(&ground);
    let mut strip = vec![json!(["t_open_air", 5])];
    for _ in 0..11 {
        strip.extend([json!(["t_flat_roof", 3]), json!(["t_open_air", 9])]);
    }
    strip.extend([json!(["t_flat_roof", 3]), json!(["t_open_air", 4])]);
    ceiling(&files, 1, Value::Array(strip));
    let save = files.load().unwrap();
    let saved = serde_json::to_value(&save).unwrap();
    assert_eq!(saved["nearby"]["chunks"][0]["bare"][5], 0b1111_0001_1111);
    for save in [save, serde_json::from_value(saved).unwrap()] {
        let mut w = save.build_nearby(data()).unwrap();
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_senses(crt_core::Calendar::new(0, 12, 30).unwrap())
            .unwrap();
        let Point { x, y } = w.player();
        let [west, middle, east] = [4, 6, 8].map(|column| {
            let x = x - x % 12 + column;
            w.light_at(Point { x, y })
        });
        assert_eq!([west, east], [w.ambient_light(); 2]);
        assert!(middle < east, "{middle} {east}");
    }
}

/// Test a light path across the negative-to-zero submap boundary, a real
/// tent canopy, and the bounds of the serialized twelve-bit exposure rows.
#[test]
fn native_dog_daylight_checks_edges_and_rejects_forged_rows() {
    let files = Files::new();
    ceiling(&files, 1, json!([["t_flat_roof", 144]]));
    let neighbor = files.0.join("maps/0.-1.1");
    fs::create_dir_all(&neighbor).unwrap();
    fs::write(
        neighbor.join("0.-1.1.map"),
        json!([{
            "version":30,"coordinates":[0,-1,1],"terrain":[["t_open_air",144]]
        }])
        .to_string(),
    )
    .unwrap();
    let s = files.load().unwrap();
    let mut raw = serde_json::to_value(s).unwrap();
    let rows = &mut raw["nearby"]["chunks"][0]["sky"];
    assert_eq!(rows[5], 1 << 11);
    rows[5] = json!(1 << 12);
    assert!(serde_json::from_value::<BnSave>(raw)
        .unwrap()
        .validate()
        .is_err());
    let mut ground = map();
    ground[0]["furniture"] = json!([[6, 6, "f_canvas_floor"]]);
    files.map(&ground);
    ceiling(
        &files,
        1,
        json!([["t_flat_roof", 78], "t_open_air", ["t_flat_roof", 65]]),
    );
    let shielded = noon(&files.load().unwrap());
    assert!(shielded.light_at(shielded.player()) < shielded.ambient_light());
    for bad in [
        json!([["t_flat_roof", 145]]),
        json!([["t_open_air", 143]]),
        json!([["t_open_air", 0], ["t_flat_roof", 144]]),
    ] {
        ceiling(&files, 1, bad);
        assert!(files.load().is_err());
    }
}

#[path = "native_dogs/followers.rs"]
mod followers;

#[path = "native_dogs/leash_loader.rs"]
mod leash_loader;

#[path = "native_dogs/orders.rs"]
mod orders;

#[path = "native_dogs/bags.rs"]
mod bags;

#[path = "native_dogs/bag_loader.rs"]
mod bag_loader;

#[path = "native_dogs/stash_activity.rs"]
mod stash_activity;

#[path = "native_dogs/stairs.rs"]
mod stairs;

#[path = "native_dogs/carriers.rs"]
mod carriers;

#[path = "native_dogs/armor.rs"]
mod armor;

#[path = "native_dogs/feeding.rs"]
mod feeding;

#[path = "native_dogs/armor_loader.rs"]
mod armor_loader;

#[path = "native_dogs/bond_loader.rs"]
mod bond_loader;

#[path = "native_dogs/play.rs"]
mod play;

#[path = "native_dogs/training.rs"]
mod training;
