use super::*;
use sdl2::keyboard::Mod;
use std::sync::OnceLock;

fn creator() -> &'static Creator {
    static DATA: OnceLock<Creator> = OnceLock::new();
    DATA.get_or_init(|| {
        Creator::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn key(code: Keycode) -> Event {
    Event::KeyDown {
        timestamp: 0,
        window_id: 1,
        keycode: Some(code),
        scancode: None,
        keymod: Mod::NOMOD,
        repeat: false,
    }
}

/// The first typed digit replaces the suggested seed. Backspace edits one
/// digit at a time and excess digits cannot overflow the campaign seed.
#[test]
fn edit_seed_without_overflow() {
    let mut draft = Draft::default();
    draft.digit('\u{8}');
    assert_eq!(draft.seed().unwrap(), 4);
    draft.digit('\u{8}');
    assert_eq!(draft.seed().unwrap(), 0);
    for ch in u64::MAX.to_string().chars() {
        draft.digit(ch);
    }
    draft.digit('9');
    assert_eq!(draft.seed().unwrap(), u64::MAX);
    draft.editing = false;
    draft.digit('5');
    draft.digit('4');
    assert_eq!(draft.seed().unwrap(), 54);
}

/// SDL number keys edit the world seed only on its row. The same keys
/// navigate slots without loading or overwriting a save.
#[test]
fn shortcuts_follow_the_current_page() {
    let mut title = Title::default();
    assert_eq!(title.event(key(Keycode::UP)), Some(Action::Focus(2)));
    assert_eq!(title.event(key(Keycode::N)), Some(Action::New));
    assert_eq!(title.event(key(Keycode::F3)), Some(Action::Load));
    title.page = Page::Continue;
    assert_eq!(title.event(key(Keycode::KP_2)), Some(Action::Focus(1)));
    assert_eq!(title.event(key(Keycode::UP)), Some(Action::Focus(3)));
    assert_eq!(title.event(key(Keycode::RETURN)), Some(Action::Confirm));
    title.page = Page::Create;
    assert_eq!(title.event(key(Keycode::KP_2)), Some(Action::Digit('2')));
    assert_eq!(title.event(key(Keycode::UP)), Some(Action::Focus(8)));
    title.index = 1;
    assert_eq!(title.event(key(Keycode::KP_2)), None);
    assert_eq!(
        title.event(key(Keycode::PAGEDOWN)),
        Some(Action::Adjust(1, 10))
    );
    assert_eq!(title.event(key(Keycode::F2)), Some(Action::Language));
}

/// Exercise every BN scenario and wrap around the list. The profession and
/// starting location must remain legal even when a scenario restricts both.
#[test]
fn scenario_changes_keep_only_permitted_choices() {
    let c = creator();
    let mut draft = Draft::default();
    draft.normalize(c);
    let original = draft.options.scenario.clone();
    let mut visited = std::collections::BTreeSet::new();
    loop {
        assert!(visited.insert(draft.options.scenario.clone()));
        for (field, delta) in [(Field::Profession, -1), (Field::Location, 1)] {
            draft.change(c, field, delta);
            let opts = &draft.options;
            assert!(c.characters.permits(&opts.scenario, &opts.profession));
            assert!(c.characters.scenarios[&opts.scenario]
                .allowed_locs
                .contains(opts.location.as_ref().unwrap()));
        }
        draft.change(c, Field::Scenario, 1);
        if draft.options.scenario == original {
            break;
        }
    }
    assert!(visited.contains("missed"));
    assert_eq!(draft.options.location.as_deref(), Some("sloc_shelter"));
}

/// A second skill must not replace the first. Enforce normal point costs
/// until the user explicitly chooses freeform character creation.
#[test]
fn skill_purchase_uses_the_shared_budget() {
    let c = creator();
    let mut draft = Draft::default();
    draft.normalize(c);
    draft.change(c, Field::Level, 1);
    assert_eq!(draft.options.skills["survival"], 2);
    draft.change(c, Field::Skill, 1);
    draft.change(c, Field::Level, 10);
    assert_eq!(draft.options.skills[&draft.skill], 10);
    assert_eq!(draft.options.skills.len(), 2);
    assert!(draft.preview(c).is_err());
    draft.change(c, Field::Points, 1);
    let p = draft.preview(c).unwrap();
    assert!(p.points.skills < 0);
    draft.change(c, Field::Level, -10);
    assert_eq!(draft.options.skills.len(), 1);
    draft.change(c, Field::Points, -1);
    assert_eq!(draft.preview(c).unwrap().points.skills, 7);
}

/// Compare the real campaign and a fresh checkpoint restore with the same
/// seeded preview, including the selected site and physical starting clothes.
#[test]
fn new_game_and_resume_match_the_displayed_survivor() {
    let c = creator();
    let mut draft = Draft::default();
    draft.options.scenario = "missed".into();
    draft.options.profession = "clown".into();
    draft.normalize(c);
    draft.change(c, Field::Location, 1);
    draft.change(c, Field::Gender, 1);
    draft.change(c, Field::Level, 1);
    draft.digit('5');
    draft.digit('4');
    let profile = draft.preview(c).unwrap();
    assert_eq!(profile.location, "sloc_house_boarded");
    assert!(profile.female);
    assert_eq!(profile.skills["survival"], 2);
    let mut session = c.session(&draft).unwrap();
    assert_eq!(session.mission.character(), Some(&profile));
    let world = &session.mission.world;
    assert!(profile.items.iter().any(|item| item.id == "clown_wig"));
    assert!(world
        .instances()
        .any(|i| world.item_id(i.kind) == "clown_wig" && i.position.is_none()));
    session.key('%').unwrap();
    let bytes = checkpoint::encode(&c.data, &session).unwrap();
    let restored = checkpoint::decode_with_maps(&bytes, &c.data, c.maps()).unwrap();
    assert_eq!(restored.mission.character(), Some(&profile));
    assert_eq!(restored.mode, crate::controls::Mode::Character);
    assert_eq!(checkpoint::encode(&c.data, &restored).unwrap(), bytes);
}

/// The last creation option mirrors BN's default. Toggling it starts
/// an opt-in campaign and never changes the character's point pool.
#[test]
fn new_campaign_can_choose_wandering_hordes() {
    let c = creator();
    let mut draft = Draft::default();
    draft.normalize(c);
    let before = draft.preview(c).unwrap().points.skills;
    assert_eq!(draft.value(c, Field::Hordes, Language::En), "Off");
    draft.change(c, Field::Hordes, 1);
    assert_eq!(draft.value(c, Field::Hordes, Language::Ko), "켜짐");
    assert!(c.session(&draft).unwrap().mission.world.hordes_enabled());
    assert_eq!(draft.preview(c).unwrap().points.skills, before);
    draft.change(c, Field::Hordes, -1);
    assert!(!c.session(&draft).unwrap().mission.world.hordes_enabled());
}
