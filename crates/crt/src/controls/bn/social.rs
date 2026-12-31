//! BN's faction manager and perk browser. Tabs, filters and row selection
//! are free. A conversation or a change of control uses its ordinary deed.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Result};
use crt_core::{community::Npc, gates, Perk, World};

use crate::{
    controls::{
        community::{control, orders::DISTANT_ROW_BASE},
        panels::{Deed, PanelDef, Step},
        CommunityMenu, PanelMenu, Session,
    },
    view::{
        community::orders::companion_state,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

pub(in crate::controls) const FACTIONS: PanelDef = PanelDef {
    id: "factions",
    key: None,
    label: ("팩션", "Factions"),
    available: |game| {
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && game.mission.world.community_enabled()
    },
    open: |_| Step::Free,
    content: factions,
    choose: |game, row, deed| {
        let id = u32::try_from(row)?;
        ensure!(
            *deed == Deed::Act(control::KEY) && game.mission.world.obeys_player(id),
            "choose a follower to control"
        );
        control::choose(game, id)
    },
};

pub(in crate::controls) const PERKS: PanelDef = PanelDef {
    id: "perks",
    key: None,
    label: ("특전", "Perks"),
    available: |game| {
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && game.mission.world.in_wave(gates::LUA_PERKS)
    },
    open: |_| Step::Free,
    content: perks,
    choose: |_, _, _| bail!("perks are read-only"),
};

const FACTION_TABS: [(&str, &str); 4] = [
    ("동료", "YOUR FOLLOWERS"),
    ("기타 세력", "OTHER FACTIONS"),
    ("세계 정보", "LORE"),
    ("개체 정보", "CREATURES"),
];

impl PanelMenu {
    pub(in crate::controls) fn social_tab_count(&self, game: &Session) -> usize {
        if self.id == FACTIONS.id {
            FACTION_TABS.len()
        } else {
            perk_groups(&game.mission.world).len()
        }
    }
}

impl Session<'_> {
    pub(in crate::controls) fn talk_to_follower(&mut self, row: u64) -> Result<()> {
        let id = u32::try_from(row)?;
        ensure!(
            self.panel.tab.is_none()
                && self
                    .mission
                    .world
                    .npc(id)
                    .is_some_and(|npc| can_talk(self, npc)),
            "no follower within reach"
        );
        self.talk_with(id)
    }
}

fn factions(game: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let tab = menu.tab.unwrap_or(0);
    let mut list = ListPanel::new(FACTIONS.id, "");
    list.show_tabs(&FACTION_TABS, tab, lang);
    let world = &game.mission.world;
    let empty = match tab {
        0 => {
            followers(&mut list, game, menu, lang);
            lang.text("보유한 동료가 없습니다", "You have no followers")
        }
        1 => {
            known_factions(&mut list, world, lang);
            lang.text(
                "알고 있는 세력이 없습니다",
                "You don't know of any factions.",
            )
        }
        2 => {
            lore(&mut list, game, lang);
            lang.text(
                "세계에 대해 아직 알고 있는 것이 없습니다.",
                "You haven't learned anything about the world.",
            )
        }
        _ => {
            creatures(&mut list, world, lang);
            lang.text(
                "기록한 생물이 없습니다. 사진을 찍어 보세요.",
                "No creatures recorded. Try taking a photo.",
            )
        }
    };
    list.empty = Some(empty.to_owned());
    list
}

/// The texts that the survivor has read, in the order of their ids. BN shows
/// the id as the name of a text, which tells nothing. Its first words do.
fn lore(list: &mut ListPanel, game: &Session, lang: Language) {
    let data = game.mission.world.map().catalog();
    let texts = &game.scenario_controls.lore;
    for (id, text) in (1..).zip(texts.iter().filter_map(|id| data.snippet(id))) {
        let text = lang.written(text);
        let title: String = text
            .split_whitespace()
            .take(6)
            .collect::<Vec<_>>()
            .join(" ");
        let mut row = PanelRow::new(id, [title]);
        row.detail = text;
        list.rows.push(row);
    }
}

fn can_talk(game: &Session, npc: &Npc) -> bool {
    let world = &game.mission.world;
    world.obeys_player(npc.id)
        && world.left_body() != Some(npc.id)
        && (world.can_chat_at_distance(npc.id)
            || npc.zone == world.active_zone()
                && CommunityMenu::default().can_converse(&game.mission, npc))
}

fn followers(list: &mut ListPanel, game: &Session, menu: &PanelMenu, lang: Language) {
    let world = &game.mission.world;
    for npc in world.npcs().filter(|npc| world.obeys_player(npc.id)) {
        let mut row = PanelRow::new(
            u64::from(npc.id),
            [
                control::shown_name(world, npc.id, &npc.name, lang),
                companion_state(lang, npc, world),
            ],
        );
        let reachable = can_talk(game, npc);
        let range = if reachable {
            lang.text("상호작용 범위 안", "Within interaction range")
        } else {
            lang.text("대화 범위 밖입니다.", "Out of interaction range")
        };
        row.detail = format!(
            "{range}  {} {}/{}  {} {}  {} {}  {} {}",
            lang.text("체력", "HP"),
            npc.hp,
            npc.max_hp(),
            lang.text("허기", "Hunger"),
            npc.needs.hunger,
            lang.text("갈증", "Thirst"),
            npc.needs.thirst,
            lang.text("피로", "Fatigue"),
            npc.needs.fatigue,
        );
        if menu.row.map_or(list.rows.is_empty(), |id| id == row.id) {
            if reachable {
                list.action('.', lang.text("대화하기", "Talk"));
            }
            control::offer(list, world, npc.id, lang);
        }
        list.rows.push(row);
    }
    for npc in world.distant_followers() {
        let state = if npc.follows {
            lang.text("지역 밖 · 동행", "Away · Following")
        } else {
            lang.text("지역 밖 · 경계", "Away · Guarding")
        };
        let mut row = PanelRow::new(
            DISTANT_ROW_BASE + u64::from(npc.id as u32),
            [lang.resident_name(world, &npc.name), state],
        );
        let [x, y, z] = npc.abs;
        row.detail = format!("({x}, {y}) Z{z:+}");
        list.rows.push(row);
    }
}

fn known_factions(list: &mut ListPanel, world: &World, lang: Language) {
    let Ok(data) = world.map().catalog().community_catalog() else {
        return;
    };
    // Population and opinion tables contain factions the player has never
    // encountered. BN discovers a faction in npc::talk_to_u.
    let known: BTreeSet<_> = world
        .npcs()
        .filter(|npc| world.has_met(npc.id))
        .map(|npc| &npc.faction)
        .chain(world.rewarded_factions())
        .collect();
    for (index, (id, faction)) in data.factions().iter().enumerate() {
        if id == "your_followers" || (!faction.known_by_u && !known.contains(id)) {
            continue;
        }
        let Some(reputation) = world.reputation(id) else {
            continue;
        };
        let name = lang.faction_name(world, id);
        if name.is_empty() || name == *id {
            continue;
        }
        let mut row = PanelRow::new(index as u64 + 1, [name]);
        let strength = reputation.power.unwrap_or(faction.power);
        row.detail = format!(
            "{}  {}    {}  {strength}    {}",
            lang.text("당신에 대한 태도", "Attitude to you"),
            attitude(reputation.likes, lang),
            lang.text("세력의 힘", "Faction strength"),
            lang.creation_description("faction", &faction.description, None, false)
        );
        list.rows.push(row);
    }
}

/// BN fac_ranking_text uses likes, not respect, for the displayed attitude.
fn attitude(likes: i16, lang: Language) -> &'static str {
    let (ko, en) = match likes {
        ..=-100 => ("숙적", "Archenemy"),
        -99..=-80 => ("죽길 바람", "Wanted Dead"),
        -79..=-60 => ("모두의 적", "Enemy of the People"),
        -59..=-40 => ("지명수배자", "Wanted Criminal"),
        -39..=-20 => ("환영받지 못함", "Not Welcome"),
        -19..=-10 => ("따돌림 받음", "Pariah"),
        -9..=-5 => ("미움 받음", "Disliked"),
        -4..=4 => ("중립", "Neutral"),
        5..=9 => ("좋아함", "Liked"),
        10..=19 => ("아주 좋아함", "Well-Liked"),
        20..=39 => ("중요함", "Valued"),
        40..=59 => ("상당히 중요함", "Highly Valued"),
        60..=79 => ("소중함", "Beloved"),
        80..=99 => ("우상", "Idol"),
        100.. => ("영웅", "Hero"),
    };
    lang.text(ko, en)
}

/// A photograph records a species. Never enumerate live monsters or photos
/// from objects on the ground when opening the creature index.
fn creatures(list: &mut ListPanel, world: &World, lang: Language) {
    let catalog = world.map().catalog();
    let mut species = BTreeMap::<String, u8>::new();
    for photo in world
        .instances()
        .filter(|it| it.position.is_none())
        .flat_map(|it| world.camera_photos(it.id))
    {
        for id in photo.monsters {
            let quality = species.entry(id).or_default();
            *quality = (*quality).max(photo.quality);
        }
    }
    for (index, (id, quality)) in species.iter().enumerate() {
        let Some(def) = catalog.monster_definition(id) else {
            continue;
        };
        let mut row = PanelRow::new(
            index as u64 + 1,
            [def.symbol.as_str(), lang.monster_name(def)],
        );
        row.detail = format!("{}  {quality}/5", lang.text("사진 품질", "Photo quality"));
        list.rows.push(row);
    }
}

fn perk_groups<'a>(world: &'a World<'_>) -> BTreeMap<&'a str, Vec<&'a Perk>> {
    let mut groups = BTreeMap::<&str, Vec<&Perk>>::new();
    if let Ok(catalog) = world.map().catalog().perk_catalog() {
        for perk in world
            .perks()
            .filter_map(|id| catalog.get(id))
            .filter(|p| !p.hidden)
        {
            groups
                .entry(perk.category.as_deref().unwrap_or("Other"))
                .or_default()
                .push(perk);
        }
    }
    groups
}

fn perks(game: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let mut list = ListPanel::new(PERKS.id, lang.text("특전", "Perks"));
    let groups = perk_groups(&game.mission.world);
    let tab = menu.tab.unwrap_or(0);
    let Some((category, perks)) = groups.iter().nth(tab) else {
        list.empty = Some(
            lang.text("살펴볼 특전이 없습니다.", "You have no perks to examine")
                .into(),
        );
        return list;
    };
    let ko = match *category {
        "Profession" => Some("직업"),
        "Other" => Some("기타"),
        _ => None,
    };
    let heading = lang.translate_inline_owned(category, None, None, ko);
    list.title.push_str(&format!("  [{heading}]"));
    if groups.len() > 1 {
        list.tab_actions(lang);
    }
    for (index, perk) in perks.iter().enumerate() {
        let mut row = PanelRow::new(index as u64 + 1, [lang.perk_name(perk)]);
        if let Some(description) = &perk.description {
            row.detail = lang.creation_description("perk", description, None, false);
        }
        if perk.flags.contains("NO_READING_COMPLEXITY_PENALTY") {
            let benefit = lang.text(
                "어려운 책을 읽을 때도 추가 시간이 들지 않습니다.",
                "Complex books take no extra time to read.",
            );
            if lang.korean() && perk.description.as_deref() == Some(&row.detail) {
                row.detail.clear();
            }
            if !row.detail.is_empty() {
                row.detail.push_str("  ");
            }
            row.detail.push_str(benefit);
        }
        list.rows.push(row);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::tests::{assert_same, checkout},
        controls::panels::{tests::reload, SELECT},
        mission::Start,
        safe_mode::{RuleAttitude, SafeMode},
        view::{names::resident_names, panels::current, View},
    };
    use crt_core::{character::CharacterOptions, community::NpcAction, Direction, Survivor};
    use unicode_width::UnicodeWidthStr;

    fn session(scenario: &str, profession: &str) -> Session<'static> {
        let (data, maps) = checkout();
        let character = CharacterOptions {
            name: Some("Alex".into()),
            scenario: scenario.into(),
            profession: profession.into(),
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            scenario_world: true,
            frontier_spawns: Some(false),
            seed: Some(42),
            character: Some(&character),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    fn place_npc(game: &mut Session, template: &str) -> u32 {
        let world = &mut game.mission.world;
        let here = world.player();
        Direction::ALL
            .into_iter()
            .filter_map(|d| here.neighbor(d))
            .find_map(|at| world.spawn_npc(template, at).ok())
            .unwrap()
    }

    /// Start with an empty roster, switch tabs with the keyboard and buttons,
    /// then restore the saved tab without changing the game clock or replay.
    #[test]
    fn faction_tabs_are_free_and_validate_the_selected_page() {
        let mut game = session("evacuee", "unemployed");
        let before = game.mission.world.elapsed_moves();
        let commands = game.commands().to_owned();
        game.open_panel(FACTIONS.id).unwrap();
        assert!(current(&game, Language::En).unwrap().rows.is_empty());
        for (index, (ko, en)) in FACTION_TABS.into_iter().enumerate() {
            for language in [Language::Ko, Language::En] {
                let tab = current(&game, language).unwrap();
                assert!(tab.title.contains(&format!("[{}]", language.text(ko, en))));
                assert!(tab.rows.is_empty());
                assert!(tab.empty.is_some());
                let view = View {
                    language,
                    color: false,
                };
                for (w, h) in [(56, 21), (80, 24)] {
                    let frame = view.frame(&game, w, h);
                    assert!(
                        frame.lines().all(|s| s.width() <= usize::from(w)),
                        "{frame}"
                    );
                }
            }
            if index == 1 {
                let restored = reload(&game);
                assert_same(&game, &restored, "faction tab");
                let mut invalid = game.panel().unwrap().clone();
                invalid.tab = Some(FACTION_TABS.len());
                assert!(game.restore_panel(invalid).is_err());
            }
            game.pick(FACTIONS.id, 0, 't').unwrap();
        }
        assert!(game.panel().unwrap().tab.is_none());
        game.key('[').unwrap();
        assert_eq!(game.panel().unwrap().tab, Some(3));
        game.key(']').unwrap();
        assert!(game.panel().unwrap().tab.is_none());
        game.open_panel(PERKS.id).unwrap();
        assert!(current(&game, Language::En).unwrap().rows.is_empty());
        let mut invalid = game.panel().unwrap().clone();
        invalid.tab = Some(1);
        assert!(game.restore_panel(invalid).is_err());
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(game.commands(), commands);
    }

    /// A nearby merchant is not a follower and their faction is unknown until
    /// the survivor actually speaks to them. Unrelated factions stay private.
    #[test]
    fn meeting_a_merchant_reveals_only_their_faction() {
        let mut game = session("evacuee", "unemployed");
        let id = place_npc(&mut game, "evac_merchant");
        game.open_panel(FACTIONS.id).unwrap();
        assert!(game.pick(FACTIONS.id, u64::from(id), '.').is_err());
        game.key(']').unwrap();
        assert!(current(&game, Language::En).unwrap().rows.is_empty());
        game.cancel();
        game.mission
            .world
            .interact_npc(id, NpcAction::Open)
            .unwrap();
        assert!(game.mission.world.has_met(id));
        game.open_panel(FACTIONS.id).unwrap();
        game.key(']').unwrap();
        let list = current(&game, Language::En).unwrap();
        assert_eq!(list.rows.len(), 1);
        assert_eq!(list.rows[0].cells, ["The Free Merchants"]);
        assert!(list.rows[0].detail.contains("Valued"));
        assert!(list.rows[0].detail.contains("100"));
        assert!(!list.rows[0].detail.contains("free_merchants"));
    }

    /// BN rolls the name of a teammate in the language of the player. A world
    /// here has one English name for all, and a Korean one that only Korean
    /// screens and Korean lines of the log show. Start with teammates, and look
    /// for one name and not the other in the list and in the whole window.
    /// A rule of safe mode finds the person by either.
    #[test]
    fn korean_screens_show_the_korean_names_of_teammates() {
        let mut game = session("evacuee", "frat");
        let world = &game.mission.world;
        let npc = world
            .npcs()
            .find(|npc| world.is_player_ally(npc.id))
            .unwrap();
        let (id, en) = (npc.id, npc.name.clone());
        let ko = world.korean_resident_name(&en).to_owned();
        assert!(en.is_ascii() && !ko.is_ascii(), "{en} {ko}");
        assert_eq!(resident_names(world, &en), [ko.clone(), en.clone()]);

        game.open_panel(FACTIONS.id).unwrap();
        for (language, name, other) in [(Language::Ko, &ko, &en), (Language::En, &en, &ko)] {
            let list = current(&game, language).unwrap();
            let row = list
                .rows
                .iter()
                .find(|row| row.id == u64::from(id))
                .unwrap();
            assert!(
                row.cells.iter().any(|cell| cell.contains(name)),
                "{:?}",
                row.cells
            );
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(&game, 120, 40);
            assert!(frame.contains(name) && !frame.contains(other), "{frame}");
        }

        // A rule of safe mode names the person as the own screen does.
        for name in [&ko, &en] {
            let mut mode = SafeMode::default();
            assert!(!mode
                .visible_threats(&game.mission)
                .any(|threat| threat.resident));
            mode.add_rule(name, RuleAttitude::Any, 0, false).unwrap();
            let seen: Vec<_> = mode.visible_threats(&game.mission).collect();
            assert!(seen
                .iter()
                .any(|threat| threat.name == [ko.clone(), en.clone()]));
        }
    }

    /// Clicking a follower selects them for free. Confirming that person uses
    /// the normal conversation command and its cost, not another resident.
    #[test]
    fn selecting_a_follower_can_start_their_conversation() {
        let mut game = session("evacuee", "unemployed");
        let id = place_npc(&mut game, "mi-go_prisoner");
        let world = &mut game.mission.world;
        world.interact_npc(id, NpcAction::Open).unwrap();
        world.interact_npc(id, NpcAction::Reply(0)).unwrap();
        assert!(world.is_player_ally(id));
        let row = u64::from(id);
        let before = game.mission.world.elapsed_moves();
        game.open_panel(FACTIONS.id).unwrap();
        game.pick(FACTIONS.id, row, SELECT).unwrap();
        let list = current(&game, Language::En).unwrap();
        assert!(list
            .rows
            .iter()
            .any(|r| r.id == row && r.selected && r.detail.contains("HP")));
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert!(list.actions.iter().any(|item| item.key == Some('.')));
        game.pick(FACTIONS.id, row, '.').unwrap();
        assert!(game.commands().ends_with(&format!("{{talk:{id}:.}}")));
    }

    /// Only owned, catalogued perks are shown. The selected profession and
    /// its reading benefit survive a checkpoint without leaking a mod id.
    #[test]
    fn profession_perks_use_display_names_and_descriptions() {
        let mut game = session("infected", "game_master");
        game.open_panel(PERKS.id).unwrap();
        let list = current(&game, Language::En).unwrap();
        assert!(list.title.contains("[Profession]"));
        assert_eq!(list.rows.len(), 1);
        assert_eq!(list.rows[0].cells, ["Dungeon Master"]);
        assert!(list.rows[0].detail.contains("no extra time"));
        let list = current(&game, Language::Ko).unwrap();
        assert!(list.title.contains("[직업]"));
        assert!(list.rows[0].detail.contains("추가 시간"));
        game.pick(PERKS.id, list.rows[0].id, SELECT).unwrap();
        assert_same(&game, &reload(&game), "profession perk");
        game.mission.world.grant_perk("unknown_mod_perk").unwrap();
        assert_eq!(current(&game, Language::En).unwrap().rows.len(), 1);
    }
}
