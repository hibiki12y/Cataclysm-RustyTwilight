//! Import a monster that regenerates and watch it in both languages.
use super::mobility::leash::{pen_with, reload};
use super::*;
use crate::{client::status::Status, view::snapshot::Snapshot};
use serde_json::json;

/// A wounded radioactive zombie beside the survivor heals 5 each second. The
/// combat record and the tile view say so in both languages at both sizes,
/// also after a reload. The amount is never cut off.
#[test]
fn healing_in_view_is_named_with_its_amount() {
    let mut s = pen_with("healing", Start::default(), |raw| {
        raw["active_monsters"] = json!([
            {"typeid":"mon_zombie_radiation_2","pos_abs":[3,2,0],"hp":20,"speed":1}
        ]);
    });
    let hp = s.mission.world.monsters()[0].hp;
    s.key('.').unwrap();
    assert_eq!(s.mission.world.monsters()[0].hp, hp + 5);
    s = reload(&s);
    for (language, tail) in [
        (Language::Ko, ": 체력을 5 회복했습니다."),
        (Language::En, ": regenerates 5 damage."),
    ] {
        let line = Snapshot::new(&s, Status::default(), language)
            .healing
            .unwrap();
        assert!(line.ends_with(tail), "{line}");
    }
    s.key('?').unwrap();
    for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
        for (language, tail) in [
            (Language::Ko, ": 체력을 5 회복했습니다."),
            (Language::En, ": regenerates 5 damage."),
        ] {
            let view = View {
                language,
                color: false,
            };
            let screen = view.frame(&s, cols, rows);
            assert!(screen.contains(tail), "{cols}x{rows} {screen}");
            assert!(screen.lines().all(|line| line.width() <= usize::from(cols)));
        }
    }
}

/// A noon game on open ground with one imported monster beside the survivor.
/// The pen of the other test has a roof, which keeps the sun off.
fn open_ground(name: &str, monster: &str, hp: u16) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-{name}-{}", std::process::id()));
    let maps = dir.join("maps/0.0.0");
    std::fs::create_dir_all(&maps).unwrap();
    let path = dir.join("test.sav");
    let save = json!({"turn":43200,"player":{
        "name":"Explorer","abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"worn":[{"typeid":"backpack"}],"inv":[]},
        "active_monsters":[{"typeid":monster,"pos_abs":[3,2,0],"hp":hp,"speed":1}]
    });
    std::fs::write(&path, format!("# version 30\n{save}")).unwrap();
    let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_dirt",144]]}]);
    std::fs::write(maps.join("0.0.0.map"), map.to_string()).unwrap();
    let input = crt_core::BnSave::load_world(&path, data);
    std::fs::remove_dir_all(dir).unwrap();
    imported_campaign(input.unwrap(), Start::default())
}

/// BN tells why a monster in view loses health in the sun. A darkman stands in
/// the open by day; the screen names it in both languages, also after a reload.
#[test]
fn a_monster_burning_in_the_sun_is_named() {
    let mut s = open_ground("sunburn", "mon_darkman", 400);
    let hp = s.mission.world.monsters()[0].hp;
    s.key('.').unwrap();
    assert!(s.mission.world.monsters()[0].hp < hp);
    s = reload(&s);
    for (language, tail) in [
        (Language::Ko, ": 햇빛에 끔찍하게 타들어 갑니다!"),
        (Language::En, ": burns horribly in the sunlight!"),
    ] {
        let line = Snapshot::new(&s, Status::default(), language)
            .healing
            .unwrap();
        assert!(line.ends_with(tail), "{line}");
        let view = View {
            language,
            color: false,
        };
        s.key('?').unwrap();
        let screen = view.frame(&s, 80, 24);
        assert!(screen.contains(tail), "{screen}");
        s.key('?').unwrap();
    }
}
