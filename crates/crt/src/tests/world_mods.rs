//! The mod list of an imported BN world, from the file to a resumed game.
use super::*;
use crate::{
    checkpoint::Checkpoint,
    compat::{self, Options},
    mission::Start,
};
use crt_core::{MapLibrary, SaveFault};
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
    let choice = options.choose(&core(), None, Language::En).unwrap();
    let ids = choice.plan.map(|p| p.ids().map(str::to_owned).collect());
    let lines: Vec<_> = choice.notices.into_iter().map(|n| n.en).collect();
    (ids, lines.join("\n"))
}

fn refusal(options: &Options) -> String {
    let error = options
        .choose(&core(), None, Language::En)
        .err()
        .expect("a refused list");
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
        "--mods differs from the mods of the world (left out: novitamins; added: speedydex)\n\
         scripts stay off in: speedydex. Allow them with --lua-mods in a build with --features lua"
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
        notices.extend(options.choose(&core(), None, Language::En).unwrap().notices);
    }
    folder.write("mods.json", r#"["bn", 3]"#);
    notices.extend(
        explicit(&["bn"])
            .choose(&core(), None, Language::En)
            .unwrap()
            .notices,
    );
    assert_eq!(notices.len(), 7);
    for notice in &notices {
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

/// A player who asks for a scripted mod must learn that only its data is
/// loaded, with a BN world and without one. The core also has scripts, but
/// nobody asked for it. Approved scripts and a resumed game need no notice.
#[test]
fn a_chosen_mod_with_scripts_is_named() {
    let choose = |ids: &[&str], lua: Option<&str>| {
        chosen(&Options {
            mods: Some(names(ids)),
            lua: lua.map(|id| names(&[id])),
            ..Default::default()
        })
        .1
    };
    assert_eq!(choose(&["bn", "novitamins"], None), "");
    let notice = choose(&["speedydex", "novitamins", "change_hairstyle"], None);
    assert!(
        notice.starts_with("scripts stay off in: speedydex, change_hairstyle."),
        "{notice}"
    );
    if cfg!(feature = "lua") {
        assert_eq!(choose(&["speedydex"], Some("speedydex")), "");
        let notice = choose(&["speedydex", "change_hairstyle"], Some("speedydex"));
        assert!(notice.contains("off in: change_hairstyle."), "{notice}");
    }
}

fn hangul(text: &str) -> bool {
    text.chars().any(|c| ('가'..='힣').contains(&c))
}

/// Every refusal of a list must say in the language of the player which mods
/// are meant and which option helps. Collect one refusal of each kind, from a
/// world, from --mods and from --lua-mods, and compare the two languages.
#[test]
fn refusals_come_in_both_languages() {
    let world = |listed: &Value| {
        let folder = Folder::listing(listed);
        (folder.options(), folder)
    };
    let explicit = |ids: &[&str]| Options {
        mods: Some(names(ids)),
        ..Default::default()
    };
    let missing = world(&json!(["bn", "gone_mod"]));
    let conflict = world(&json!(["bn", "No_Fungi", "dangerous_fungi"]));
    let damaged = world(&json!({"bn": true}));
    let mut scripted = world(&json!(["bn", "speedydex"]));
    scripted.0.lua = Some(names(&["gunchair", "change_hairstyle"]));
    let outside: &[&str] = if cfg!(feature = "lua") {
        &["gunchair, change_hairstyle", "--mods", "--lua-mods"]
    } else {
        &["--lua-mods", "--features lua"]
    };
    let directory = Options {
        root: Some(core()),
        ..Default::default()
    };
    for (options, words) in [
        (&missing.0, &["gone_mod", "--mods-dir", "--mods"][..]),
        (&conflict.0, &["No_Fungi", "dangerous_fungi", "--mods"]),
        (&damaged.0, &["mods.json", "--mods"]),
        (&scripted.0, outside),
        (
            &explicit(&["gone_mod", "novitamins", "lost_mod"]),
            &["gone_mod, lost_mod", "--mods-dir"],
        ),
        (
            &explicit(&["No_Fungi", "dangerous_fungi"]),
            &["No_Fungi", "dangerous_fungi"],
        ),
        (
            &explicit(&["tablet_ebook"]),
            &["tablet_ebook", "--include-obsolete"],
        ),
        (&directory, &["--mods-dir", "--include-obsolete"]),
    ] {
        let [ko, en] = [Language::Ko, Language::En].map(|language| {
            let choice = options.choose(&core(), None, language);
            format!("{:#}", choice.err().expect("a refused list"))
        });
        assert!(hangul(&ko) && !hangul(&en), "{ko}\n{en}");
        for word in words {
            assert!(ko.contains(word) && en.contains(word), "{word}\n{ko}\n{en}");
        }
    }
}

/// The ids of --mods are read before a later --lang, so their refusal is kept
/// in both languages until the end of the program. Translate a repeated, an
/// invalid and an absent id and check that each text names what is wrong.
#[test]
fn a_malformed_mod_id_is_refused_in_both_languages() {
    for (arg, word) in [
        (Some("fix,fix"), "fix"),
        (Some("fix,-x"), "\"-x\""),
        (Some("fix,"), "\"\""),
        (None, "--mods"),
    ] {
        let [ko, en] = [Language::Ko, Language::En].map(|language| {
            let refused = compat::ids("--mods", arg.map(Into::into)).unwrap_err();
            format!("{:#}", compat::translate(refused.into(), language))
        });
        assert!(hangul(&ko) && !hangul(&en), "{ko}\n{en}");
        assert!(ko.contains(word) && en.contains(word), "{ko}\n{en}");
    }
}

/// --mods-dir replaces the standard directory. The first refusal must say so,
/// because a directory with only the missing mod lacks the core. The second
/// one must not blame the world for that: it names the directory that is not
/// complete. A complete directory then opens the world.
#[test]
fn a_mod_directory_has_to_hold_the_core() {
    let folder = Folder::listing(&json!(["bn", "gone_mod"]));
    folder.write("json/floor.json", "[]");
    let core_info =
        r#"[{"type":"MOD_INFO","id":"bn","name":"core","core":true,"path":"../../json"}]"#;
    let added = r#"[{"type":"MOD_INFO","id":"gone_mod","name":"added","dependencies":["bn"]}]"#;
    folder.write("mods/bn/modinfo.json", core_info);
    folder.write("only/gone_mod/modinfo.json", added);
    let data = folder.0.join("json");
    let standard = folder.0.canonicalize().unwrap().join("mods");
    let options = folder.options();
    let refused = |options: &Options| {
        let choice = options.choose(&data, None, Language::En);
        format!("{:#}", choice.err().expect("a refused list"))
    };
    let first = refused(&options);
    assert!(first.contains("not installed: gone_mod."), "{first}");
    assert!(first.contains(&standard.display().to_string()), "{first}");
    assert!(
        first.contains("beside the BN JSON directory that holds every mod, also bn"),
        "{first}"
    );
    let only = Options {
        root: Some(folder.0.join("only")),
        ..folder.options()
    };
    let second = refused(&only);
    assert!(
        second.contains("--mods-dir replaces the standard"),
        "{second}"
    );
    assert!(
        second.contains("only must lie beside the BN JSON directory and hold every mod, also bn"),
        "{second}"
    );
    // A copy of all mods away from the data has a core without data.
    folder.write("only/away/bn/modinfo.json", core_info);
    let away = refused(&only);
    assert!(away.contains("cannot read the mods in"), "{away}");
    assert!(
        away.contains("must lie beside the BN JSON directory"),
        "{away}"
    );
    folder.write("mods/gone_mod/modinfo.json", added);
    let plan = options.choose(&data, None, Language::En).unwrap().plan;
    assert!(plan.unwrap().ids().eq(["bn", "gone_mod"]));
    // The advice for --mods-dir works too.
    fs::rename(&standard, folder.0.join("other")).unwrap();
    let other = Options {
        root: Some(folder.0.join("other")),
        ..folder.options()
    };
    let plan = other.choose(&data, None, Language::En).unwrap().plan;
    assert!(plan.unwrap().ids().eq(["bn", "gone_mod"]));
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
        let plan = folder
            .options()
            .choose(&folder.0.join("json"), None, Language::En);
        let (data, _) = plan.unwrap().plan.unwrap().load_with_maps().unwrap();
        assert_eq!(data.terrain("t_floor").unwrap().name, last);
        // The main menu lists the mods in the same order.
        let names: Vec<_> = data.mods().iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["core", first, last]);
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

    let plan = options.choose(&core(), None, Language::En).unwrap().plan;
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
    let choice = Options::default()
        .choose(&core(), Some(&saved), Language::En)
        .unwrap();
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
    let (data, maps) = crate::client::tests::checkout();
    let play = || {
        let saved = checkpoint::load(&folder.0.join("slot")).unwrap();
        let choice = Options::default()
            .choose(&core(), Some(&saved), Language::En)
            .unwrap();
        assert!(choice.plan.is_none() && choice.notices.is_empty());
        let mut game = checkpoint::restore(saved, data, Some(maps)).unwrap();
        let before = crate::report(&game.mission);
        assert!(before.get("mods").is_none());
        game.replay("..").unwrap();
        (before, checkpoint::encode(data, &game).unwrap())
    };
    let alone = play();
    folder.write("mods.json", r#"["bn", "pride_flags"]"#);
    assert!(alone == play());
}

/// An ability that no survivor can have stops the import. The refusal must be
/// in the language of the player and name the ability, the value and the
/// range, also for a value that no byte can hold. Read such a save and
/// translate the error.
#[test]
fn an_impossible_ability_is_refused_in_the_players_language() {
    let folder = Folder::new();
    let path = folder.0.join("test.sav");
    for (field, value, ko, en) in [
        ("str_max", 0, "힘", "strength"),
        ("dex_max", -1, "민첩", "dexterity"),
        ("int_max", 101, "지능", "intelligence"),
        ("per_max", 300, "지각", "perception"),
    ] {
        let mut player = json!({"name":"Kai","str_max":8,"dex_max":8,"int_max":8,"per_max":8,
            "stamina":8000});
        player[field] = json!(value);
        let save = json!({"turn":43200,"player":player});
        fs::write(&path, format!("# version 30\n{save}")).unwrap();
        for (language, expected) in [
            (
                Language::Ko,
                format!("{ko}은 1부터 100까지여야 합니다. 주어진 값: {value}"),
            ),
            (
                Language::En,
                format!("{en} must be from 1 to 100, not {value}"),
            ),
        ] {
            let refused = crt_core::BnSave::load(&path, catalog()).unwrap_err();
            let shown = format!("{:#}", compat::translate(refused, language));
            assert_eq!(shown, format!("{}: {expected}", path.display()));
        }
    }
}

/// A damaged save or BN world is refused in the language of the player. The
/// file that was read stays in front, and the cause of a bad value below.
#[test]
fn a_damaged_save_is_refused_in_the_players_language() {
    let cause = serde_json::from_str::<String>("7").unwrap_err();
    for (fault, ko) in [
        (
            SaveFault::TileVarsTwice,
            "BN 타일 변수가 중복됩니다".to_owned(),
        ),
        (
            SaveFault::Conversation("scavenger".into()),
            "scavenger과(와)의 대화 상태가 올바르지 않습니다".to_owned(),
        ),
        (
            SaveFault::TileVarValue(cause),
            format!(
                "BN 타일 변수가 올바르지 않습니다: {}",
                serde_json::from_str::<String>("7").unwrap_err()
            ),
        ),
    ] {
        let en = fault.to_string();
        let refused = anyhow::Error::from(fault).context("loading p.json");
        let shown = format!("{:#}", compat::translate(refused, Language::Ko));
        assert_eq!(shown, format!("loading p.json: {ko}"), "{en}");
    }
}
