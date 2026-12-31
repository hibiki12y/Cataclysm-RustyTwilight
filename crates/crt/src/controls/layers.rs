//! The armor layers list: move a worn piece outward or inward, which changes
//! the order in which the pieces take a blow. A move takes no game time, as in
//! BN's screen.

pub(in crate::controls) mod companion;
#[cfg(test)]
mod scenario_tests;
mod sort;

use anyhow::{ensure, Result};

use super::{
    panels::{Deed, Step},
    Notice, PanelDef, Session,
};
use crate::{
    messages::Message,
    view::{layers as data, marks::Tone},
};

const ID: &str = "armor-layers";

pub(crate) const PANEL: PanelDef = PanelDef {
    id: ID,
    key: None,
    label: ("옷 겹침 순서", "Armor layers"),
    available: |session| {
        let game = &session.mission;
        !game.phase.finished()
            && game.world.armor_order_enabled()
            && (game.scenario_world() || game.world.worn_armor_ids().nth(1).is_some())
    },
    open: |_| Step::Free,
    content: |session, menu, lang| {
        if session.mission.scenario_world() {
            sort::list(session, menu, lang)
        } else {
            data::armor_list(&session.mission.world, ID, lang)
        }
    },
    choose,
};

fn choose(session: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if let Deed::Text { field, text } = deed {
        if matches!(
            field.as_str(),
            companion::FIELD | companion::REMOVE | companion::WEAR
        ) {
            return companion::apply(session, row, field, text);
        }
    }
    // Keep old histories which recorded direct outward and inward moves.
    if session.mission.scenario_world() && !matches!(deed, Deed::Act('u' | 'd')) {
        return sort::choose(session, row, deed);
    }
    let outward = match deed {
        Deed::Act('u') => true,
        Deed::Act('d') => false,
        _ => return Ok(Step::Free),
    };
    let world = &mut session.mission.world;
    ensure!(
        world.worn_armor_ids().any(|id| id == row),
        "no such worn item"
    );
    Ok(if world.move_armor(row, outward) {
        Step::Changed
    } else {
        Step::Free
    })
}

impl Session<'_> {
    /// Say why BN keeps the selected item off or on. False if nothing does.
    pub(super) fn tell_wear_denial(&mut self, id: u64) -> bool {
        let why = self.mission.world.wear_denial(id);
        if let Some(why) = why {
            let (ko, en) = data::wear_denial_words(why);
            // A report would only show on the map, and this is an item page.
            self.notice = Some(Notice::Kept(Message::new(Tone::Warn, ko, en)));
        }
        why.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint,
        client::{
            tests::{checkout, encode, Table},
            Input,
        },
        controls::panels::SELECT,
        mission::{CampaignRules, Start},
        view::{Language, View},
    };
    use crt_core::{Action, Survivor, Wave};
    use unicode_width::UnicodeWidthStr;

    fn game(rules: CampaignRules, items: &[&str]) -> (Session<'static>, Vec<u64>) {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let ids = items
            .iter()
            .map(|id| {
                let world = &mut game.mission.world;
                let kind = world.map().catalog().item_kind(id).unwrap();
                world.give_starting_item(kind).unwrap()
            })
            .collect();
        (game, ids)
    }

    /// Every line fits and the frame has `shown`, in both languages and sizes.
    fn check_frames(game: &Session, shown: impl Fn(Language) -> &'static str) {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                for line in frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
                }
                let packed = |text: &str| text.split_whitespace().collect::<String>();
                assert!(packed(&frame).contains(&packed(shown(language))), "{frame}");
            }
        }
    }

    /// What: the armor layers list moves a piece, records it and keeps it over
    /// a save. Why: the order decides which garment takes a blow first. How:
    /// wear two, move the outer one in, replay and reload.
    #[test]
    fn the_list_moves_a_piece_and_the_order_is_saved() {
        let rules = CampaignRules::default();
        let (mut game, ids) = self::game(rules, &["tshirt", "jacket_leather"]);
        for &id in &ids {
            let world = &mut game.mission.world;
            if !world.instance(id).unwrap().equipped {
                world.apply(Action::ToggleInstance(id));
            }
        }
        let (mut copy, _) = self::game(rules, &["tshirt", "jacket_leather"]);
        for &id in &ids {
            let world = &mut copy.mission.world;
            if !world.instance(id).unwrap().equipped {
                world.apply(Action::ToggleInstance(id));
            }
        }
        assert_eq!(game.mission.world.armor_order(), ids);
        game.open_panel(PANEL.id).unwrap();
        check_frames(&game, |language| {
            language.text("옷 겹침 순서", "Armor layers")
        });
        game.pick(PANEL.id, ids[1], SELECT).unwrap();
        game.pick(PANEL.id, ids[1], 'd').unwrap();
        assert_eq!(game.mission.world.armor_order(), [ids[1], ids[0]]);
        copy.replay(game.commands()).unwrap();
        assert_eq!(copy.mission.world.armor_order(), [ids[1], ids[0]]);
        let (data, maps) = checkout();
        let loaded = checkpoint::decode_with_maps(&encode(&game), data, maps).unwrap();
        assert_eq!(loaded.mission.world.armor_order(), [ids[1], ids[0]]);
    }

    /// What: an older campaign has no list. Why: it saves as before. How: ask
    /// for it in a campaign of 0.209.0.
    #[test]
    fn an_earlier_campaign_has_no_layers_list() {
        let older = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
        let (mut game, _) = self::game(older, &["tshirt", "jacket_leather"]);
        assert!(game.lists().all(|def| def.id != PANEL.id));
        assert!(game.open_panel(PANEL.id).is_err());
    }

    /// What: the inventory says why BN keeps a power armor part off. Why: a
    /// bare refusal does not help. How: ask for a helmet without a suit.
    #[test]
    fn a_refused_part_says_why() {
        let (mut game, ids) = self::game(CampaignRules::default(), &["power_armor_helmet_basic"]);
        assert!(game.tell_wear_denial(ids[0]));
        check_frames(&game, |language| language.text("파워 아머", "power armor"));
    }

    /// What: the inventory says why a plate stays off, and why a carrier with a
    /// plate stays on. Why: BN names the cause each time. How: ask for the plate
    /// alone, for a second one and for the carrier.
    #[test]
    fn plates_and_their_carrier_say_why() {
        let rules = CampaignRules::default;
        let items = [
            "ceramic_ballistic_plate",
            "ballistic_vest_esapi",
            "hard_ballistic_plate",
        ];
        let (mut game, ids) = self::game(rules(), &items);
        assert!(game.tell_wear_denial(ids[0]));
        check_frames(&game, |l| l.text("호환되는 장비", "without a compatible"));
        for id in [ids[1], ids[0]] {
            game.mission.world.apply(Action::ToggleInstance(id));
            assert!(game.mission.world.instance(id).unwrap().equipped);
        }
        // The page of the item shows the reason to the player.
        let mut desk = Table::new(&game);
        for (id, ko, en) in [
            (ids[2], "더 많이 착용", "more mounted armor"),
            (ids[1], "플레이트 캐리어", "take off a plate carrier"),
        ] {
            desk.type_keys(&format!(";{id}e"), &mut game);
            check_frames(&game, |l| l.text(ko, en));
            desk.press(Input::Esc, &mut game);
        }
    }
}
