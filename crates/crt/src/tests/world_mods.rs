//! The mod list of an imported BN world, from the file to a resumed game.
use super::*;
use crate::{
    checkpoint::Checkpoint,
    compat::{self, Options},
    mission::Start,
};
use crt_core::MapLibrary;
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

/// A BN world folder with one survivor, removed again after the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-world-mods-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn listing(mods: &Value) -> Self {
        let folder = Self::new();
        folder.write("mods.json", &mods.to_string());
        folder
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn options(&self) -> Options {
        Options {
            import: Some(self.0.join("test.sav")),
            world: true,
            ..Default::default()
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn core() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}

fn names(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

/// The chosen mod ids and the notices as one text.
fn chosen(options: &Options) -> (Option<Vec<String>>, String) {
    let choice = options.choose(&core(), None).unwrap();
    let ids = choice.plan.map(|p| p.ids().map(str::to_owned).collect());
    let lines: Vec<_> = choice.notices.into_iter().map(|n| n.en).collect();
    (ids, lines.join("\n"))
}

fn refusal(options: &Options) -> String {
    let error = options.choose(&core(), None).err().expect("a refused list");
    format!("{error:#}")
}

/// BN keeps the order of mods.json, moves its core to the front, drops
/// repeats and applies replacements.json. A hidden mod still belongs to an
/// existing world. Compare the plan for several lists with that order.
#[test]
fn a_world_list_sets_the_mod_order() {
    for (listed, expected) in [
        (
            json!(["bn", "novitamins", "no_npc_food"]),
            &["bn", "novitamins", "no_npc_food"][..],
        ),
        (
            json!(["no_npc_food", "bn", "novitamins", "no_npc_food"]),
            &["bn", "no_npc_food", "novitamins"],
        ),
        (
            json!(["dda", "magiclysm", "novitamins", "MagicalNights"]),
            &["bn", "MagicalNights", "novitamins"],
        ),
        (json!(["bn", "tablet_ebook"]), &["bn", "tablet_ebook"]),
    ] {
        let (ids, notices) = chosen(&Folder::listing(&listed).options());
        assert_eq!(ids, Some(names(expected)), "{listed}");
        assert!(notices.contains(&expected.join(", ")), "{notices}");
        assert!(!notices.contains("dependencies"), "{notices}");
    }
    // A pack that the list lacks is loaded before the mod that needs it.
    let (ids, notices) = chosen(&Folder::listing(&json!(["bn", "aftershock"])).options());
    assert_eq!(ids, Some(names(&["bn", "exotic_ammo", "aftershock"])));
    assert!(notices.contains("dependencies load first"), "{notices}");
}

/// A copied save has no list, and a world may name only the core or nothing.
/// Each must start as it did before lists were read: without a plan, a
/// fingerprint or a message. The survivor import reads the same list.
#[test]
fn a_world_without_mods_starts_as_before() {
    assert_eq!(
        chosen(&Folder::new().options()),
        (None, String::new()),
        "no list"
    );
    for listed in [json!([]), json!(["bn"]), json!(["bn", "dda", "bn"])] {
        let folder = Folder::listing(&listed);
        assert_eq!(chosen(&folder.options()), (None, String::new()), "{listed}");
    }
    let folder = Folder::listing(&json!(["bn", "novitamins"]));
    let survivor = Options {
        world: false,
        ..folder.options()
    };
    assert_eq!(chosen(&survivor).0, Some(names(&["bn", "novitamins"])));
}

/// --mods replaces the world's list. The notice must name what was left out,
/// what was added or the other order, and stay silent for the same list. It
/// also opens a world whose own list is damaged or names a missing mod.
#[test]
fn an_explicit_list_wins_and_reports_the_difference() {
    let folder = Folder::listing(&json!(["bn", "novitamins", "no_npc_food"]));
    let explicit = |folder: &Folder, ids: &[&str]| {
        chosen(&Options {
            mods: Some(names(ids)),
            ..folder.options()
        })
    };
    let (ids, notices) = explicit(&folder, &["no_npc_food", "speedydex"]);
    assert_eq!(ids, Some(names(&["bn", "no_npc_food", "speedydex"])));
    assert_eq!(
        notices,
        "--mods differs from the mods of the world (left out: novitamins; added: speedydex)"
    );
    let (ids, notices) = explicit(&folder, &["no_npc_food", "novitamins"]);
    assert_eq!(ids, Some(names(&["bn", "no_npc_food", "novitamins"])));
    assert!(
        notices.contains("the world's order is bn, novitamins, no_npc_food"),
        "{notices}"
    );
    let (_, notices) = explicit(&folder, &["novitamins", "no_npc_food"]);
    assert_eq!(notices, "");
    folder.write("mods.json", r#"["bn", "gone_mod"]"#);
    let (ids, notices) = explicit(&folder, &["novitamins"]);
    assert_eq!(ids, Some(names(&["bn", "novitamins"])));
    assert!(notices.contains("left out: gone_mod"), "{notices}");
    folder.write("mods.json", r#"["bn", 3]"#);
    let (ids, notices) = explicit(&folder, &["novitamins"]);
    assert_eq!(ids, Some(names(&["bn", "novitamins"])));
    assert!(notices.contains("cannot compare --mods"), "{notices}");
}

/// A Korean player reads the same facts as an English one. Collect every kind
/// of notice and check that both texts name the same mods and options, and
/// that only one of them is Korean.
#[test]
fn world_notices_come_in_both_languages() {
    let folder = Folder::listing(&json!(["bn", "aftershock", "speedydex"]));
    let explicit = |ids: &[&str]| Options {
        mods: Some(names(ids)),
        ..folder.options()
    };
    let mut notices = vec![];
    for options in [
        folder.options(),
        explicit(&["novitamins"]),
        explicit(&["speedydex", "aftershock"]),
    ] {
        notices.extend(options.choose(&core(), None).unwrap().notices);
    }
    folder.write("mods.json", r#"["bn", 3]"#);
    notices.extend(explicit(&["bn"]).choose(&core(), None).unwrap().notices);
    assert_eq!(notices.len(), 6);
    for notice in &notices {
        let hangul = |text: &str| text.chars().any(|c| ('가'..='힣').contains(&c));
        assert!(hangul(&notice.ko), "{}", notice.ko);
        assert!(!hangul(&notice.en), "{}", notice.en);
        for word in [
            "aftershock",
            "novitamins",
            "speedydex",
            "--mods",
            "--lua-mods",
        ] {
            assert_eq!(notice.ko.contains(word), notice.en.contains(word), "{word}");
        }
    }
}

/// Playing without a missing mod would lose its items. Every missing name
/// must reach the player at once. Conflicts and damaged lists stop as well.
#[test]
fn an_unusable_world_list_stops_with_the_reason() {
    for (listed, reasons) in [
        (
            json!(["bn", "gone_mod", "novitamins", "Cata++"]),
            &["not installed: gone_mod, Cata++", "--mods-dir"][..],
        ),
        (
            json!(["bn", "No_Fungi", "dangerous_fungi"]),
            &["No_Fungi", "dangerous_fungi", "--mods"],
        ),
        (json!({"bn": true}), &["mods.json", "--mods"]),
        (json!(["bn", 3]), &["mods.json", "--mods"]),
    ] {
        let error = refusal(&Folder::listing(&listed).options());
        for reason in reasons {
            assert!(error.contains(reason), "{error}");
        }
    }
    let folder = Folder::new();
    fs::create_dir(folder.0.join("mods.json")).unwrap();
    assert!(refusal(&folder.options()).contains("expected a regular file"));
}

/// The list of a world must never approve code. Without --lua-mods the
/// notice names every scripted mod, and approving one leaves the rest off.
/// A mod outside the list is refused because it would change the world.
#[test]
fn a_world_list_does_not_approve_scripts() {
    let folder = Folder::listing(&json!([
        "bn",
        "speedydex",
        "novitamins",
        "change_hairstyle"
    ]));
    let (_, notices) = chosen(&folder.options());
    assert!(
        notices.contains("scripts stay off in: bn, speedydex, change_hairstyle."),
        "{notices}"
    );
    let approve = |id: &str| Options {
        lua: Some(names(&[id])),
        ..folder.options()
    };
    if cfg!(feature = "lua") {
        let (ids, notices) = chosen(&approve("speedydex"));
        assert_eq!(ids.unwrap().len(), 4);
        assert!(
            notices.contains("scripts stay off in: bn, change_hairstyle."),
            "{notices}"
        );
        let error = refusal(&approve("gunchair"));
        assert!(error.contains("Select gunchair with --mods"), "{error}");
    } else {
        assert!(refusal(&approve("speedydex")).contains("--features lua"));
    }
}

/// Two mods rename the same floor. The later one in mods.json must win, so
/// swapping the two lines changes the loaded data. The small private mod
/// directory also names a pack with a plus sign, as some BN packs do.
#[test]
fn the_later_mod_in_the_list_wins() {
    let folder = Folder::new();
    let floor = |name: &str| json!({"type":"terrain","id":"t_floor","name":name,"symbol":".","move_cost":2});
    folder.write("json/floor.json", &json!([floor("plain")]).to_string());
    folder.write(
        "mods/bn/modinfo.json",
        r#"[{"type":"MOD_INFO","id":"bn","name":"core","core":true,"path":"../../json"}]"#,
    );
    for id in ["oak++", "pine"] {
        let info = json!({"type":"MOD_INFO","id":id,"name":id,"dependencies":["bn"]});
        folder.write(
            &format!("mods/{id}/modinfo.json"),
            &json!([info, floor(id)]).to_string(),
        );
    }
    for [first, last] in [["oak++", "pine"], ["pine", "oak++"]] {
        folder.write("mods.json", &json!(["bn", first, last]).to_string());
        let plan = folder.options().choose(&folder.0.join("json"), None);
        let (data, _) = plan.unwrap().plan.unwrap().load_with_maps().unwrap();
        assert_eq!(data.terrain("t_floor").unwrap().name, last);
    }
}

/// What main.rs does between the options and the first key.
fn begin<'a>(
    options: &Options,
    plan: Option<&crt_core::mods::ModPlan>,
    data: &'a Catalog,
    maps: &'a MapLibrary,
) -> Session<'a> {
    let save = options.read_import(data).unwrap();
    let mut game = Start {
        campaign: true,
        seed: Some(42),
        bn_import: save.as_ref(),
        ..Default::default()
    }
    .prepare(data, Some(maps))
    .unwrap();
    let setup = options.setup(data, plan, save).unwrap();
    compat::activate(&mut game, data, setup, &[]).unwrap();
    game.activate_start().unwrap();
    Session::new(game)
}

fn stored(folder: &Folder, data: &Catalog, game: &Session) -> (Vec<u8>, Checkpoint) {
    let bytes = checkpoint::encode(data, game).unwrap();
    let path = folder.0.join("slot");
    fs::write(&path, &bytes).unwrap();
    (bytes, checkpoint::load(&path).unwrap())
}

/// The survivor carries a flag and stands beside a piece of furniture that
/// only exist in one mod. Without the world's list this import fails. Save
/// with the bag open, change the world's list, and load the data that the
/// checkpoint names. The game must continue like one that never stopped, and
/// both languages must show the modded item at both terminal sizes.
#[test]
fn a_modded_world_resumes_without_its_list() {
    let folder = Folder::listing(&json!(["bn", "pride_flags", "change_hairstyle"]));
    let player = json!({"turn":43200,"player":{"id":1,"name":"Kai","abs_pos":[-7,-7,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "worn":[{"typeid":"backpack"}],"inv":[{"typeid":"rainbow_flag"}]}});
    folder.write("test.sav", &format!("# version 30\n{player}"));
    let map = json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],
        "furniture":[[6,5,"f_rainbow_flag_wood"]]}]);
    folder.write("maps/-1.-1.0/-1.-1.0.map", &map.to_string());
    let options = folder.options();
    let error = options.read_import(catalog()).err().unwrap();
    assert!(format!("{error:#}").contains("rainbow_flag"), "{error:#}");

    let plan = options.choose(&core(), None).unwrap().plan;
    let (data, maps) = compat::start_maps(&core(), plan.as_ref()).unwrap();
    let mut whole = begin(&options, plan.as_ref(), &data, &maps);
    let report = crate::report(&whole.mission);
    assert_eq!(
        report["mods"]["ids"],
        json!(["bn", "pride_flags", "change_hairstyle"])
    );
    assert_eq!(report["mods"]["lua_ids"], json!([]));
    assert_eq!(report["inventory"]["rainbow_flag"], 1);
    check_screen(&whole, &[("I 가방", "I bag")]);
    for (cols, rows) in [(56, 21), (80, 24)] {
        let view = View {
            language: Language::Ko,
            color: false,
        };
        // The furniture of the mod is drawn right of the survivor.
        let map = view.frame(&whole, cols, rows).replace(' ', "");
        assert!(map.contains("@i"), "{map}");
    }
    whole.replay(".i").unwrap();
    check_screen(&whole, &[("LGBTQ+", "LGBTQ+")]);

    let (bytes, saved) = stored(&folder, &data, &whole);
    folder.write("mods.json", r#"["bn", "gone_mod"]"#);
    let choice = Options::default().choose(&core(), Some(&saved)).unwrap();
    assert!(choice.notices.is_empty());
    let (data, maps) = compat::start_maps(&core(), choice.plan.as_ref()).unwrap();
    let mut resumed = checkpoint::restore(saved, &data, Some(&maps)).unwrap();
    assert_eq!(checkpoint::encode(&data, &resumed).unwrap(), bytes);
    for keys in ["i", "a.", "r"] {
        for game in [&mut whole, &mut resumed] {
            game.replay(keys).unwrap();
        }
        assert_eq!(
            crate::report(&whole.mission),
            crate::report(&resumed.mission),
            "{keys}"
        );
    }
}

/// An import from v0.46 was made before CRT read mod lists. Put a list beside
/// its checkpoint: the campaign must still load the core data only, without a
/// message, and play on as it does when no list is there.
#[test]
fn an_earlier_import_ignores_a_list_beside_it() {
    let bytes = include_bytes!("../../tests/checkpoint/fixtures/import-046.json");
    let folder = Folder::new();
    fs::write(folder.0.join("slot"), bytes).unwrap();
    let (data, maps) = Catalog::load_with_start_maps(&core()).unwrap();
    let play = || {
        let saved = checkpoint::load(&folder.0.join("slot")).unwrap();
        let choice = Options::default().choose(&core(), Some(&saved)).unwrap();
        assert!(choice.plan.is_none() && choice.notices.is_empty());
        let mut game = checkpoint::restore(saved, &data, Some(&maps)).unwrap();
        let before = crate::report(&game.mission);
        assert!(before.get("mods").is_none());
        game.replay("..").unwrap();
        (before, checkpoint::encode(&data, &game).unwrap())
    };
    let alone = play();
    folder.write("mods.json", r#"["bn", "pride_flags"]"#);
    assert!(alone == play());
}
