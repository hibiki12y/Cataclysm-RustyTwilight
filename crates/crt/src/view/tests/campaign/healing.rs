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

/// BN tells why a monster in view loses health in the sun. A darkman stands in
/// the open by day; the screen names it in both languages, also after a reload.
#[test]
fn a_monster_burning_in_the_sun_is_named() {
    let mut s = pen_with("sunburn", Start::default(), |raw| {
        raw["active_monsters"] = json!([
            {"typeid":"mon_darkman","pos_abs":[3,2,0],"speed":1}
        ]);
    });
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
