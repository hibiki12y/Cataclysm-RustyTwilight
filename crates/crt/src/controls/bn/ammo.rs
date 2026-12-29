//! BN's default ammunition prompt. Rows name physical inventory items so a
//! saved choice or a replay cannot silently select another pack of the same kind.
pub(in crate::controls) mod service;
pub(in crate::controls) use service::{RELOAD, UNLOAD};

use anyhow::{ensure, Context};

use crate::{
    controls::panels::{After, Deed, PanelDef, Step},
    messages::Message,
    view::{
        gear::kind_name,
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

pub(in crate::controls) const AMMO: PanelDef = PanelDef {
    id: "default-ammo",
    key: None,
    label: ("기본 탄약", "Default ammunition"),
    available: |game| {
        let world = &game.mission.world;
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
            && world
                .firing_weapon_id()
                .is_some_and(|id| id != 0 && world.ranged_weapon(id).is_some())
    },
    open: |_| Step::Free,
    content: |game, menu, lang| {
        let world = &game.mission.world;
        let gun = world
            .weapon()
            .map_or("", |kind| kind_name(lang, world, kind));
        let mut list = ListPanel::new(
            AMMO.id,
            if lang.korean() {
                format!("{gun} 기본 탄약 선택")
            } else {
                format!("Select ammo for {gun}")
            },
        );
        for source in world.default_ammo_sources() {
            let mark = if source.selected { "* " } else { "" };
            let name = kind_name(lang, world, source.kind);
            let contents = match source.ammo {
                Some(kind) if kind != source.kind => format!(" · {}", kind_name(lang, world, kind)),
                _ => String::new(),
            };
            let place = source.bandolier.map_or_else(
                || lang.text("소지품", "Inventory"),
                |kind| kind_name(lang, world, kind),
            );
            let amount = if source.rounds == 0 {
                lang.text("비어 있음", "Empty").to_owned()
            } else {
                source.rounds.to_string()
            };
            let mut row = PanelRow::new(
                source.id,
                [format!("{mark}{name}{contents}"), amount, place.to_owned()],
            );
            row.terms.push(world.item_id(source.kind).to_owned());
            if menu.row.map_or(list.rows.is_empty(), |id| id == row.id) {
                let label = if source.selected {
                    lang.text("기본 탄약 해제", "Clear preference")
                } else {
                    lang.text("기본 탄약으로 선택", "Set as default")
                };
                list.action('.', label);
            }
            list.rows.push(row);
        }
        list.empty = Some(
            lang.text(
                "사용할 수 있는 탄약이나 탄창을 가지고 있지 않습니다.",
                "You have no compatible ammunition or magazines.",
            )
            .to_owned(),
        );
        list
    },
    choose: |game, row, deed| {
        ensure!(*deed == Deed::Act('.'), "choose ammunition");
        let world = &mut game.mission.world;
        let gun = world.weapon().context("no wielded gun")?;
        let source = world
            .default_ammo_sources()
            .into_iter()
            .find(|s| s.id == row)
            .context("unavailable ammunition")?;
        let selected = world.select_default_ammo(row)?;
        let gun_ko = kind_name(Language::Ko, world, gun);
        let gun_en = kind_name(Language::En, world, gun);
        let (ko, en) = if selected {
            let ko = kind_name(Language::Ko, world, source.kind);
            let en = kind_name(Language::En, world, source.kind);
            (
                format!("{gun_ko} 기본 탄약으로 {ko} 선택."),
                format!("Selected {en} as default ammo for {gun_en}."),
            )
        } else {
            (
                format!("{gun_ko} 기본 탄약 설정을 해제했습니다."),
                format!("Cleared ammo preferences for {gun_en}."),
            )
        };
        game.tell(Message::new(Tone::Plain, &ko, &en));
        Ok(Step::Then(After::Map))
    },
};

/// A saved menu must keep the physical row. Select it, resume the game and
/// use the marked row again to clear it, without advancing the survivor clock.
#[cfg(test)]
#[test]
fn the_default_ammo_panel_survives_a_checkpoint() {
    use crate::{
        client::tests::{assert_same, shelter},
        controls::panels::{tests::reload, SELECT},
        view::panels::current,
    };

    let mut game = shelter();
    let w = &mut game.mission.world;
    let data = w.map().catalog();
    let gun = w
        .give_starting_item(data.item_kind("remington_870").unwrap())
        .unwrap();
    w.replace_starting_weapon(gun).unwrap();
    let first = w
        .give_starting_item(data.item_kind("shot_00").unwrap())
        .unwrap();
    let second = w
        .give_starting_item(data.item_kind("shot_slug").unwrap())
        .unwrap();
    let before = w.elapsed_moves();
    let commands = game.commands().to_owned();
    game.open_panel(AMMO.id).unwrap();
    game.pick(AMMO.id, second, SELECT).unwrap();
    assert_eq!(game.commands(), commands);
    let mut restored = reload(&game);
    assert_same(&game, &restored, "default ammunition menu");
    assert_eq!(restored.panel().unwrap().row, Some(second));
    assert!(restored.pick(AMMO.id, gun, '.').is_err());
    assert_eq!(restored.commands(), commands);
    restored.pick(AMMO.id, second, '.').unwrap();
    assert!(restored.panel().is_none());
    assert_ne!(restored.commands(), commands);
    let mut chosen = reload(&restored);
    assert_same(&restored, &chosen, "preferred ammunition");
    assert_eq!(chosen.mission.world.preferred_ammo(gun), Some(second));
    chosen.open_panel(AMMO.id).unwrap();
    for lang in [Language::En, Language::Ko] {
        let list = current(&chosen, lang).unwrap();
        let marked = |id| list.rows.iter().find(|r| r.id == id).unwrap().cells[0].starts_with("* ");
        assert!(!marked(first));
        assert!(marked(second));
    }
    chosen.pick(AMMO.id, second, '.').unwrap();
    assert_eq!(chosen.mission.world.preferred_ammo(gun), None);
    assert_eq!(chosen.mission.world.elapsed_moves(), before);
}
