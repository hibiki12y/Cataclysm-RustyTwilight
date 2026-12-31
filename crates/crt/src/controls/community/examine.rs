//! BN game::npc_menu. The selected resident is independent of the index in
//! the conversation picker, which intentionally excludes enemies.
#[cfg(test)]
mod tests;
mod treatment;
mod tutorial;

use super::{accost, control, CommunityMenu, Npc, Session};
use crate::{
    controls::{
        look::{Key, EXAMINE},
        panels::{After, Deed, Page, PanelMenu, Step},
    },
    messages::Message,
    view::{
        community::health,
        effects,
        marks::Tone,
        names::resident_names,
        panels::{ListPanel, PanelRow},
        Language,
    },
};
use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    community::{ResidentEffect, ResidentPart},
    BodyPart, EdgeSubject, World,
};

// Keep the NPC id and the exact action together in the transmitted row.
// Work offers and surface prompts use the lower half of JSON's safe integers.
const NPC: u64 = 1 << 52;
const SHIFT: u32 = 20;
const ACTION: u64 = (1 << SHIFT) - 1;
const ATTACK: u64 = b'a' as u64;
const DISARM: u64 = b'd' as u64;
const STEAL: u64 = b'S' as u64;
const TALK: u64 = b't' as u64;
const SWAP: u64 = b's' as u64;
const PUSH: u64 = b'p' as u64;
const ARMOR: u64 = b'r' as u64;
const HEALTH: u64 = b'w' as u64;
const ITEM: u64 = b'i' as u64;
const CONTROL: u64 = b'c' as u64;
const GUIDE: u64 = b'T' as u64;
const YES: u64 = 0x100;
const NO: u64 = 0x200;
const PART: u64 = 0x300;
const TIP: u64 = 0x400;
const BACK: u64 = 0x500;
const POCKET: u64 = 0x10000;
const LAST_POCKET: u64 = POCKET + u16::MAX as u64;

fn row(id: u32, action: u64) -> u64 {
    NPC | (u64::from(id) << SHIFT) | action
}

fn target<'a>(world: &'a World, id: u32) -> Option<&'a Npc> {
    let npc = world.npc(id)?;
    let here = world.player();
    let at = npc.position;
    (npc.alive()
        && npc.zone == world.active_zone()
        && here != at
        && here.x.abs_diff(at.x) <= 1
        && here.y.abs_diff(at.y) <= 1
        && !world.is_riding()
        && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
        && !world.mutation_powered("SHELL2")
        && !world.vehicle_wall(here, at)
        && world.can_see(at))
    .then_some(npc)
}

fn ally(world: &World, npc: &Npc) -> bool {
    world.is_player_ally(npc.id) || world.left_body() == Some(npc.id)
}

impl PanelMenu {
    pub(in crate::controls) fn examined_npc(&self) -> Option<u32> {
        if self.id != EXAMINE.id {
            return None;
        }
        let first = self.pages.first()?;
        match Key::read(first.key)? {
            Key::Npc(id) if first.row == 0 => Some(id),
            Key::EdgeNpc(_) => u32::try_from(first.row).ok(),
            _ => None,
        }
    }

    /// A border inspection remembers both the visible square and its occupant.
    /// Never substitute a different resident after a reload or use a parked
    /// position for an action on the active map.
    fn inspected_resident<'s>(&self, game: &'s Session) -> Option<&'s Npc> {
        let id = self.examined_npc()?;
        let world = &game.mission.world;
        let Key::EdgeNpc(at) = Key::read(self.pages.first()?.key)? else {
            return target(world, id);
        };
        if world.is_riding()
            || world.boarded_vehicle().is_some_and(|v| v.speed != 0)
            || world.mutation_powered("SHELL2")
            || world.peeked().is_some()
            || world.peeked_edge().is_some()
        {
            return None;
        }
        world
            .visible_edge_creatures(game.mission.scenario_maps()?)
            .into_iter()
            .find_map(|seen| match seen.subject {
                EdgeSubject::Resident(npc)
                    if seen.distance == 1 && seen.at == at && npc.id == id =>
                {
                    Some(npc)
                }
                _ => None,
            })
    }

    /// Only the warning directly beneath these NPC actions is a YESNO popup.
    /// The next page of Steal is a normal item list again.
    pub(in crate::controls) fn npc_confirmation(&self) -> Option<u64> {
        self.examined_npc()?;
        match self.pages.as_slice() {
            [_, page] if matches!(page.key & ACTION, ATTACK | DISARM | STEAL | SWAP) => {
                Some(page.key)
            }
            _ => None,
        }
    }

    /// Older saves could filter the warning down to Yes. Recover both
    /// buttons and default to No unless an unfiltered selection was saved.
    pub(in crate::controls) fn restore_npc_confirmation(&mut self) {
        if let Some(action) = self.npc_confirmation() {
            if self.row.is_none() || self.edit.is_some() || !self.filter.is_empty() {
                self.edit = None;
                self.filter.clear();
                self.row = Some(action | NO);
            }
        }
    }

    /// BN asks for one NPC action. Only an ally tutorial article returns to
    /// its topic list. Closing any other prompt finishes the examination.
    pub(in crate::controls) fn escape_closes_npc_menu(&self) -> bool {
        self.examined_npc().is_some()
            && !matches!(self.pages.as_slice(), [_, page, _] if page.key & ACTION == GUIDE)
    }

    /// Every saved submenu must be reachable from the preceding physical row.
    pub(in crate::controls) fn valid_npc_menu(&self, game: &Session) -> bool {
        if self.cursor.is_some() || self.edit.as_ref().is_some_and(|edit| !edit.is_filter()) {
            return false;
        }
        let mut menu = self.clone();
        menu.pages.truncate(1);
        for page in self.pages.iter().skip(1) {
            if page.key != page.row
                || !list(game, &menu, Language::En)
                    .rows
                    .iter()
                    .any(|r| r.id == page.row && r.enabled)
            {
                return false;
            }
            menu.pages.push(*page);
        }
        let current = list(game, self, Language::En);
        !current.rows.is_empty()
            && self
                .row
                .map_or(true, |row| current.rows.iter().any(|r| r.id == row))
    }
}

fn option(list: &mut ListPanel, id: u32, key: char, label: &str, reason: Option<&str>) {
    list.rows.push(PanelRow {
        shortcut: Some(key),
        enabled: reason.is_none(),
        detail: reason.unwrap_or_default().to_owned(),
        ..PanelRow::new(row(id, u64::from(key)), [label])
    });
}

fn actions(list: &mut ListPanel, world: &World, npc: &Npc, lang: Language) {
    let tr = |ko, en| lang.text(ko, en);
    let id = npc.id;
    let follows = ally(world, npc);
    let old_body = world.left_body() == Some(id);
    let name = control::shown_name(world, id, &npc.name, lang);
    list.title = lang
        .text(
            &format!("{name}에게 무엇을 하시겠습니까?"),
            &format!("What to do with {name}?"),
        )
        .to_owned();
    let mut add = |key, ko, en, reason| {
        let reason = if npc.zone != world.active_zone()
            && !matches!(key, 'w' | 'T')
            && !(key == 't' && world.can_chat_at_distance(id))
        {
            Some(tr("더 가까이 다가가세요.", "Move closer to interact."))
        } else {
            reason
        };
        option(list, id, key, tr(ko, en), reason);
    };
    add(
        't',
        "대화하기",
        "Talk",
        old_body.then(|| {
            tr(
                "자신의 몸과 대화할 수 없습니다.",
                "You cannot talk to your old body.",
            )
        }),
    );
    let companion = tr(
        "깨어 있는 동료에게만 요청할 수 있습니다.",
        "Only awake allies take these orders.",
    );
    let unavailable = if follows {
        tr(
            "지금은 이 동료를 이동시킬 수 없습니다.",
            "This ally cannot be moved right now.",
        )
    } else {
        companion
    };
    add(
        's',
        "위치 바꾸기",
        "Swap positions",
        (!world.can_swap_resident(id)).then_some(unavailable),
    );
    add(
        'p',
        "밀치기",
        "Push away",
        (!world.can_push_resident(id)).then_some(unavailable),
    );
    add('w', "부상 조사하기", "Examine wounds", None);
    add('i', "물품 사용하기", "Use item on", None);
    add(
        'r',
        "보호구 정렬하기",
        "Sort armor",
        (!world.can_sort_companion_armor(id)).then_some(companion),
    );
    add(
        'a',
        "공격",
        "Attack",
        (old_body || !world.can_accost(id)).then(|| {
            tr(
                "이 대상을 공격할 수 없습니다.",
                "You cannot attack this person.",
            )
        }),
    );
    if follows {
        add(
            'c',
            "조종",
            "Control",
            world.control_check(id).err().map(|_| {
                tr(
                    "지금은 이 동료를 조종할 수 없습니다.",
                    "You cannot take control of this ally now.",
                )
            }),
        );
        add('T', "NPC 동료 튜토리얼", "NPC Ally Tutorial", None);
    } else {
        add(
            'd',
            "무장 해제",
            "Disarm",
            (!world.can_disarm(id))
                .then(|| tr("빼앗을 무기가 없습니다.", "There is no weapon to disarm.")),
        );
        add(
            'S',
            "훔치기",
            "Steal",
            if npc.hostile {
                Some(tr(
                    "적에게서 몰래 훔칠 수 없습니다.",
                    "You cannot steal from an enemy.",
                ))
            } else {
                world.steal_choices(id).is_empty().then(|| {
                    tr(
                        "훔칠 수 있는 물품이 없습니다.",
                        "There is nothing to steal.",
                    )
                })
            },
        );
    }
}

/// Match the six pools that World::give_parts materializes on the first
/// localized injury. Simply looking must leave the resident's profile alone.
fn body_rows(world: &World, npc: &Npc, lang: Language) -> [(BodyPart, Vec<String>); 6] {
    let precise = u16::from(world.skill("firstaid")) * 4 + u16::from(world.perception()) >= 20;
    let max = npc.max_hp();
    let mut pools = [ResidentPart {
        hp: max,
        max,
        broken: false,
    }; 6];
    pools[BodyPart::Torso.main_index()].hp = npc.hp;
    if let Some(parts) = npc.profile().and_then(|p| p.parts.as_ref()) {
        for (part, state) in parts.iter() {
            pools[part.main_index()] = state;
        }
    }
    let mut order = BodyPart::MAIN;
    order.swap(BodyPart::Head.main_index(), BodyPart::Torso.main_index());
    order.map(|part| {
        let state = pools[part.main_index()];
        let mut status = health(state.hp, state.max, precise);
        if state.broken {
            status.push_str(lang.text(" 골절", " broken"));
        }
        (part, vec![lang.body_part(part).to_owned(), status])
    })
}

fn effect_label(effect: &ResidentEffect, lang: Language) -> Option<String> {
    let raw = effect.name?;
    let fallback = match effect.id {
        "bleed" => lang.text("출혈", raw),
        "bite" => lang.text("물린 상처", raw),
        "infected" => lang.text("감염", raw),
        "bandaged" => lang.text("붕대 감음", raw),
        "disinfected" => lang.text("소독됨", raw),
        _ => "",
    };
    let name = match lang.lookup_inline(raw, None, None) {
        Some(found) => found.to_owned(),
        None if fallback.is_empty() => effects::data_name(lang, raw),
        None => fallback.to_owned(),
    };
    Some(if effect.single_name && effect.level > 1 {
        format!("{name} [{}]", effect.level)
    } else {
        name
    })
}

fn wounds(list: &mut ListPanel, world: &World, npc: &Npc, lang: Language) {
    let name = control::shown_name(world, npc.id, &npc.name, lang);
    list.title = lang
        .text(&format!("{name}의 부상 상태"), &format!("Limbs of: {name}"))
        .to_owned();
    for (_, cells) in body_rows(world, npc, lang) {
        list.rows.push(PanelRow::new(
            row(npc.id, PART + list.rows.len() as u64),
            cells,
        ));
    }
    for effect in world.resident_effects(npc.id) {
        let Some(name) = effect_label(&effect, lang) else {
            continue;
        };
        let part = BodyPart::from_id(effect.part)
            .map_or(lang.text("전신", "Body"), |bp| lang.body_part(bp));
        list.rows.push(PanelRow::new(
            row(npc.id, PART + list.rows.len() as u64),
            [part.to_owned(), name],
        ));
    }
}

pub(in crate::controls) fn list(game: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let world = &game.mission.world;
    let mut list = ListPanel::new(EXAMINE.id, lang.text("조사", "Examine"));
    let Some(npc) = menu.inspected_resident(game) else {
        return list;
    };
    let id = npc.id;
    let tr = |ko, en| lang.text(ko, en);
    let page = |p: &Page| p.key & ACTION;
    if npc.zone != world.active_zone()
        && menu
            .pages
            .get(1)
            .is_some_and(|p| !matches!(page(p), HEALTH | GUIDE))
    {
        return list;
    }
    let mut confirm = tr("선택", "Select");
    match &menu.pages[1..] {
        [] => actions(&mut list, world, npc, lang),
        [p] if p.key == row(id, ITEM) => treatment::items(&mut list, world, npc, lang),
        [p, q] if p.key == row(id, ITEM) => {
            treatment::parts(&mut list, world, npc, q.key, lang);
        }
        [p] if page(p) == HEALTH => {
            wounds(&mut list, world, npc, lang);
            confirm = tr("닫기", "Close");
        }
        [p] if (matches!(page(p), ATTACK | DISARM | STEAL) && !npc.hostile)
            || (page(p) == SWAP && world.resident_swap_danger(id)) =>
        {
            list.npc_confirmation = true;
            list.title = if page(p) == SWAP {
                tr(
                    "위험한 곳입니다. 그래도 자리를 바꾸시겠습니까?",
                    "Swap positions despite the danger?",
                )
            } else {
                tr(
                    "공격받을 수 있습니다! 계속 진행합니까?",
                    "You may be attacked!  Proceed?",
                )
            }
            .into();
            for (key, answer, label) in [('Y', YES, tr("예", "Yes")), ('N', NO, tr("아니오", "No"))]
            {
                list.rows.push(PanelRow {
                    shortcut: Some(key),
                    ..PanelRow::new(row(id, page(p) | answer), [label])
                });
            }
        }
        [p, q] if page(p) == STEAL && page(q) == STEAL | YES => {
            list.title = tr("무엇을 훔치시겠습니까?", "Steal which item?").into();
            for (index, item) in world
                .steal_choices(id)
                .into_iter()
                .take(usize::from(u16::MAX) + 1)
                .enumerate()
            {
                list.rows.push(PanelRow {
                    shortcut: "abcdefghilmnotuvxyz".chars().nth(index),
                    ..PanelRow::new(
                        row(id, POCKET + index as u64),
                        [
                            lang.item_name_of(world, item.kind).to_owned(),
                            format!("×{}", item.count),
                        ],
                    )
                });
            }
        }
        [p] if page(p) == GUIDE && ally(world, npc) => tutorial::topics(&mut list, id, lang),
        [p, q] if page(p) == GUIDE && ally(world, npc) => {
            tutorial::read(&mut list, id, page(q), lang);
            confirm = tr("뒤로", "Back");
        }
        _ => return list,
    }
    if !list.rows.is_empty() {
        list.action('.', confirm);
    }
    list
}

impl Session<'_> {
    pub(crate) fn confirming_npc_action(&self) -> bool {
        self.panel().and_then(PanelMenu::npc_confirmation).is_some()
    }

    /// BN's query_yn uses left/right and accepts only capital answers by
    /// default. The transport key for Enter is '.', never a typed period.
    pub(in crate::controls) fn npc_confirmation_key(
        &mut self,
        action: u64,
        key: char,
    ) -> Result<()> {
        let selected = self.panel.row.unwrap_or(action | NO);
        match key {
            'h' | 'l' | '4' | '6' => {
                self.panel.row = Some(if selected == action | YES {
                    action | NO
                } else {
                    action | YES
                });
            }
            'Y' => return self.pick(EXAMINE.id, action | YES, '.'),
            'N' => return self.pick(EXAMINE.id, action | NO, '.'),
            '.' => return self.pick(EXAMINE.id, selected, '.'),
            '\u{1b}' => self.cancel(),
            _ => {}
        }
        Ok(())
    }

    pub(in crate::controls) fn examine_npc(&mut self, id: u32) -> Result<()> {
        target(&self.mission.world, id).context("that resident is out of reach")?;
        self.panel.cursor = None;
        self.panel.pages.push(Page {
            key: Key::Npc(id).id(),
            row: 0,
        });
        self.panel.row = Some(row(id, TALK));
        Ok(())
    }

    /// The caller resolved this resident from the current sight pass.
    pub(in crate::controls) fn examine_edge_npc(&mut self, at: [i16; 2], id: u32) {
        self.panel.cursor = None;
        self.panel.pages.push(Page {
            key: Key::EdgeNpc(at).id(),
            row: u64::from(id),
        });
        self.panel.row = Some(row(
            id,
            if self.mission.world.can_chat_at_distance(id) {
                TALK
            } else {
                HEALTH
            },
        ));
    }

    fn npc_page(&mut self, row: u64, selected: Option<u64>) {
        self.panel.pages.push(Page { key: row, row });
        self.panel.filter.clear();
        self.panel.row = selected;
        self.panel.read = 0;
    }

    fn talk_to_examined(&mut self, id: u32) -> Result<()> {
        let world = &self.mission.world;
        let npc = target(world, id).context("that resident is gone")?;
        if npc.hostile {
            let [name_ko, name] = resident_names(world, &npc.name);
            let text = Message::new(
                Tone::Warn,
                &format!("{name_ko}은(는) 적대적입니다!"),
                &format!("{name} is hostile!"),
            );
            self.cancel();
            self.observe_message(text);
            return Ok(());
        }
        if CommunityMenu::default().can_converse(&self.mission, npc) {
            return self.start_talk(id);
        }
        let index = CommunityMenu::neighbors(world)
            .position(|other| other.id == id)
            .context("this resident cannot talk")?;
        self.begin_community_at(index)
    }

    pub(in crate::controls) fn npc_choice(&mut self, selected: u64, action: char) -> Result<()> {
        ensure!(action == '.', "choose an NPC action");
        let id = self.panel.examined_npc().context("choose an NPC first")?;
        let npc = self
            .panel
            .inspected_resident(self)
            .context("that resident is gone")?;
        if npc.zone != self.mission.world.active_zone() {
            if self.panel.pages.len() == 1 && selected == row(id, TALK) {
                return self.start_distant_talk(id);
            }
            let section = self.panel.pages.get(1).map_or(selected, |page| page.key);
            ensure!(
                section == row(id, HEALTH)
                    || section == row(id, GUIDE) && ally(&self.mission.world, npc),
                "move closer to interact"
            );
        }
        if self
            .panel
            .pages
            .get(1)
            .is_some_and(|p| p.key == row(id, ITEM))
        {
            return treatment::choose(self, id, selected);
        }
        let choice = selected & ACTION;
        ensure!(row(id, choice) == selected, "that resident has changed");
        // Session::pick already matched the row and its enabled flag on this page.
        match self.panel.pages.len() {
            1 => match choice {
                TALK => return self.talk_to_examined(id),
                ITEM => treatment::open(self, id),
                ARMOR => return self.open_companion_armor(id),
                HEALTH | GUIDE => self.npc_page(selected, None),
                SWAP if self.mission.world.resident_swap_danger(id) => {
                    self.npc_page(selected, Some(row(id, choice | NO)));
                }
                ATTACK | DISARM | STEAL if !npc.hostile => {
                    self.npc_page(selected, Some(row(id, choice | NO)));
                }
                SWAP | PUSH | ATTACK | DISARM | CONTROL => {
                    return self.begin(EXAMINE.id, selected, Deed::Act('n'))
                }
                _ => bail!("unknown NPC action"),
            },
            2 => match self.panel.pages[1].key & ACTION {
                HEALTH => self.cancel(),
                GUIDE => self.npc_page(selected, None),
                _ if choice & NO != 0 => self.cancel(),
                STEAL => self.npc_page(selected, None),
                SWAP | ATTACK | DISARM => return self.begin(EXAMINE.id, selected, Deed::Act('n')),
                _ => bail!("unknown NPC page"),
            },
            3 if self.panel.pages[1].key & ACTION == GUIDE => return self.panel_key('\u{1b}'),
            3 if self.panel.pages[1].key & ACTION == STEAL => {
                return self.begin(EXAMINE.id, selected, Deed::Act('n'))
            }
            _ => bail!("unknown NPC page"),
        }
        Ok(())
    }
}

/// A replay has no open panel. Recheck reach, allegiance, held weapon and
/// inventory from the world before applying the exact confirmed choice.
pub(in crate::controls) fn apply(game: &mut Session, selected: u64, deed: &Deed) -> Result<Step> {
    if let Deed::Text { field, text } = deed {
        if field == "treat" {
            return treatment::apply(game, selected, text);
        }
    }
    ensure!(*deed == Deed::Act('n'), "choose an adjacent square");
    let id = u32::try_from((selected & !NPC) >> SHIFT)?;
    let action = selected & ACTION;
    ensure!(selected == row(id, action), "invalid NPC action");
    let world = &mut game.mission.world;
    let npc = target(world, id).context("that resident is out of reach")?;
    if action == CONTROL {
        ensure!(ally(world, npc), "only allies can be controlled");
        return control::choose(game, id);
    }
    let name = resident_names(world, &npc.name);
    let [name_ko, name_en] = &name;
    if action == PUSH || action == SWAP || action == (SWAP | YES) {
        let (tone, ko, en) = if action == PUSH {
            if world.push_resident(id)? {
                (
                    Tone::Plain,
                    format!("{name_ko}이(가) 비켜섭니다."),
                    format!("{name_en} moves out of the way."),
                )
            } else {
                (
                    Tone::Warn,
                    format!("{name_ko}이(가) 비켜설 곳이 없습니다!"),
                    format!("{name_en} has nowhere to go!"),
                )
            }
        } else {
            ensure!(
                world.resident_swap_danger(id) == (action & YES != 0),
                "confirm the dangerous square"
            );
            world.swap_resident(id)?;
            (
                Tone::Plain,
                format!("{name_ko}와(과) 자리를 바꿨습니다."),
                format!("You swap places with {name_en}."),
            )
        };
        game.tell(Message::new(tone, &ko, &en));
        return Ok(Step::Then(After::Map));
    }
    ensure!(world.left_body() != Some(id), "cannot harm your old body");
    let hostile = npc.hostile;
    let confirmation = if hostile { 0 } else { YES };
    let before = world.elapsed_moves();
    let message = match action {
        POCKET..=LAST_POCKET if !hostile && !ally(world, npc) => {
            let result = world.steal_from_resident(id, (action - POCKET) as usize)?;
            Some(accost::steal_message(result, &name))
        }
        key if key == (ATTACK | confirmation) => {
            let outcome = world.attack_resident(id)?;
            let spent = world.elapsed_moves() - before;
            game.mission.clear_work_reports();
            game.mission.last = Some((outcome, spent));
            None
        }
        key if key == (DISARM | confirmation) => {
            ensure!(!ally(world, npc), "cannot disarm an ally");
            Some(accost::disarm_message(world.disarm_resident(id)?, &name))
        }
        _ => bail!("invalid NPC action"),
    };
    if let Some(message) = message {
        game.tell(message);
    }
    Ok(Step::Then(After::Map))
}
