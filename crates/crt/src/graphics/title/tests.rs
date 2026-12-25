use super::*;
use crate::view::Language;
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
    assert_eq!(title.event(key(Keycode::UP)), Some(Action::Focus(3)));
    assert_eq!(title.event(key(Keycode::N)), Some(Action::New));
    assert_eq!(title.event(key(Keycode::T)), Some(Action::Tutorial));
    assert_eq!(title.event(key(Keycode::F3)), Some(Action::Load));
    title.page = Page::Continue;
    assert_eq!(title.event(key(Keycode::KP_2)), Some(Action::Focus(1)));
    assert_eq!(title.event(key(Keycode::UP)), Some(Action::Focus(3)));
    assert_eq!(title.event(key(Keycode::RETURN)), Some(Action::Confirm));
    title.page = Page::Create;
    assert_eq!(title.event(key(Keycode::KP_2)), Some(Action::Digit('2')));
    assert_eq!(
        title.event(key(Keycode::UP)),
        Some(Action::Focus(Field::ALL.len() - 1))
    );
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

/// BN leaves `RANDOM_NPC` off. The row turns it on for the new campaign.
#[test]
fn new_campaign_can_choose_random_survivors() {
    let c = creator();
    let mut draft = Draft::default();
    draft.normalize(c);
    assert_eq!(draft.value(c, Field::RandomNpcs, Language::En), "Off");
    assert!(!c
        .session(&draft)
        .unwrap()
        .mission
        .world
        .random_npcs_enabled());
    draft.change(c, Field::RandomNpcs, 1);
    assert_eq!(draft.value(c, Field::RandomNpcs, Language::Ko), "켜짐");
    let world = &c.session(&draft).unwrap().mission.world;
    assert!(world.random_npcs_enabled() && world.random_npcs_chosen());
}

/// One key on the title screen, as Title::run takes it.
fn type_key(title: &mut Title, code: Keycode) {
    let Some(action) = title.event(key(code)) else {
        return;
    };
    if let Some(Action::Digit(ch)) = title.begin(action, 7) {
        title.draft.digit(ch);
    }
}

/// F2 opens the language list and Esc or a choice returns to the page and row
/// that it came from. A half typed seed stays, also its state of typing.
#[test]
fn the_language_page_keeps_the_draft() {
    for leave in [Keycode::ESCAPE, Keycode::F2, Keycode::RETURN] {
        let mut title = Title {
            page: Page::Create,
            ..Default::default()
        };
        type_key(&mut title, Keycode::NUM_1);
        type_key(&mut title, Keycode::NUM_2);
        type_key(&mut title, Keycode::F2);
        assert!(title.page == Page::Language);
        assert_eq!((title.index, title.count()), (7, 13));
        type_key(&mut title, Keycode::DOWN);
        assert_eq!(title.draft.seed().unwrap(), 12);
        type_key(&mut title, leave);
        assert!(title.page == Page::Create && title.index == 0);
        type_key(&mut title, Keycode::NUM_3);
        assert_eq!(title.draft.seed().unwrap(), 123, "{leave:?}");
    }
    let mut title = Title::default();
    type_key(&mut title, Keycode::F2);
    let choice = title.event(key(Keycode::RETURN)).unwrap();
    assert_eq!(choice, Action::Speak(7));
    assert_eq!(title.begin(choice, 7), Some(Action::Speak(7)));
    assert!(title.page == Page::Home);
}

/// The names of the mods of a campaign appear only when the game starts. A
/// resume that fails after the data was read, and a new campaign, leave the
/// language of the title as it was and read nothing again.
pub(in crate::graphics) fn a_failed_start_keeps_no_mod_names(
    sdl: &sdl2::Sdl,
    display: &mut crate::graphics::draw::Display,
    root: &Path,
) {
    use crate::{
        graphics::keyboard_tests::client,
        mission::Start,
        translate::{Languages, Text},
    };

    let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let temp = std::env::temp_dir().join(format!("crt-title-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(temp.join("data/json")).unwrap();
    let slot_path = temp.join("save.json");
    let options = crate::compat::Options {
        mods: Some(vec!["bn".into(), "Arcana".into()]),
        ..Default::default()
    };
    let plan = options
        .choose(&data_dir, None, Language::Ko)
        .unwrap()
        .plan
        .unwrap();
    let (data, maps) = crate::compat::start_maps(&data_dir, Some(&plan)).unwrap();
    let mut mission = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(crt_core::Survivor::new(&data)),
        ..Default::default()
    }
    .build(&data, Some(&maps))
    .unwrap();
    let setup = options.setup(&data, Some(&plan), None).unwrap();
    crate::compat::activate(&mut mission, &data, setup, &[]).unwrap();
    mission.activate_start().unwrap();
    let slot = Slot {
        path: &slot_path,
        data_dir: &data_dir,
        data: &data,
    };
    slot.save(&Session::new(mission)).unwrap();

    let mut client = client();
    client.slots = crate::client::slots::Slots::new(&slot_path);
    client.languages = Languages::new(&temp.join("data/json"), None);
    client.language = client.languages.open(Locale::named("ko").unwrap()).0;
    let reads = client.languages.reads;
    let mut events = sdl.event_pump().unwrap();
    let pushed = sdl.event().unwrap();
    let mut window = Window {
        client: &mut client,
        display,
        events: &mut events,
        root,
    };
    let title = Title {
        page: Page::Continue,
        creator: Some(Creator::load(&data_dir).unwrap()),
        ..Default::default()
    };
    let unchanged = |window: &Window| {
        assert_eq!(window.client.language, Language::Ko);
        assert!(window.client.languages.mods().is_empty());
        assert_eq!(window.client.languages.reads, reads);
    };
    let backup = temp.join("save.json.bak");
    let refused = Paths {
        data: &data_dir,
        save: None,
        auto: Some(&backup),
    };
    for _ in 0..2 {
        assert!(title.resume(&mut window, &refused).is_err());
        unchanged(&window);
    }
    let paths = Paths {
        data: &data_dir,
        save: None,
        auto: None,
    };
    let quit = || pushed.push_event(Event::Quit { timestamp: 0 }).unwrap();
    let new_game = temp.join("new.json");
    window.client.slots = crate::client::slots::Slots::new(&new_game);
    quit();
    title.start(&mut window, &paths).unwrap().0.unwrap();
    unchanged(&window);
    window.client.slots = crate::client::slots::Slots::new(&slot_path);
    quit();
    title.resume(&mut window, &paths).unwrap().0.unwrap();
    assert!(matches!(window.client.language, Language::Loaded(_)));
    assert!(window.client.languages.mods()[..]
        .iter()
        .any(|folder| folder.ends_with("Arcana_BN")));
    assert_eq!(window.client.languages.reads, reads + 1);
    let text = Text {
        context: None,
        one: "Pattern Scroll (Consecrate)",
    };
    assert_eq!(
        window.client.language.find(&text, Some(1)),
        Some("양식 두루마리 (축성)")
    );
    std::fs::remove_dir_all(temp).unwrap();
}

/// Resuming a `SpellTraining` checkpoint loads spell teachers alongside powers,
/// and `title_error` preserves localized user notices while hiding raw paths.
#[test]
fn resume_loads_spell_teachers_and_keeps_localized_notices() {
    let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (mut data, maps) = crate::compat::start_maps(&data_dir, None).unwrap();
    let mission = crate::mission::Start {
        campaign: true,
        campaign_rules: crate::mission::CampaignRules::SpellTraining,
        seed: Some(42),
        survivor: Some(crt_core::Survivor::new(&data)),
        ..Default::default()
    }
    .build(&data, Some(&maps))
    .unwrap();
    let bytes = crate::checkpoint::encode(&data, &Session::new(mission)).unwrap();
    let temp = std::env::temp_dir().join(format!("crt-title-teachers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    let slot_path = temp.join("slot.json");
    std::fs::write(&slot_path, bytes).unwrap();
    let mut saved = crate::checkpoint::load(&slot_path).unwrap();
    let _ = std::fs::remove_dir_all(&temp);
    saved.powers.magical_nights = true;
    saved.powers.spell_progression = true;
    saved.powers.arcana = true;
    saved.powers.spell_effects = true;
    assert!(!data.spell_teachers_enabled());
    load_resume_powers(&saved, &mut data, &data_dir, None).unwrap();
    assert!(data.spell_teachers_enabled());

    let fallback = (
        "저장 파일을 불러올 수 없습니다.",
        "Cannot load the save file.",
    );
    let empty = anyhow::anyhow!("secret /tmp/slot.json").context(crate::controls::panels::Said(
        crate::messages::Message::new(
            crate::view::marks::Tone::Warn,
            "빈 슬롯입니다.",
            "Empty slot.",
        ),
    ));
    assert_eq!(title_error(empty, Language::Ko, fallback), "빈 슬롯입니다.");
    let raw = anyhow::anyhow!("No such file /home/user/secret.sav");
    assert_eq!(
        title_error(raw, Language::En, fallback),
        "Cannot load the save file."
    );
    let notice = anyhow::Error::new(crate::compat::Notice::new("안내", "Notice text"));
    assert_eq!(title_error(notice, Language::En, fallback), "Notice text");
}
