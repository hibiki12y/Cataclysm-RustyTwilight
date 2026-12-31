//! The scenario chat menu. Only the chosen speech or order enters the log.
//! A loud sentence uses the same sound and clock as the original shout key.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    community::{NpcAction, Order},
    gates, Action, Catalog, Dose, DoseOutcome, Outcome, World, MOVES_PER_TURN,
};

use crate::{
    controls::{
        community::{
            control,
            orders::{EVERYONE_ROW, ORDERS, RULE_SLOTS},
            TALK,
        },
        panels::{After, Deed, PanelDef, Step, NO_ROW},
        CommunityMenu, PanelMenu, Session,
    },
    messages::{valid_speech, Message},
    view::{
        marks::Tone,
        panels::{self, ListPanel, PanelRow},
        Language,
    },
};

mod temporary;
#[cfg(test)]
mod tests;

pub(in crate::controls) const CHAT: PanelDef = PanelDef {
    id: "chat",
    key: None,
    label: ("대화", "Chat"),
    available: |game| {
        let world = &game.mission.world;
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && world.hp() > 0
            && world.senses_enabled()
            && (!world.has_mutation("PROF_FOODP")
                || world.worn_armor_ids().any(|id| {
                    world.instance(id).is_some_and(|it| {
                        matches!(
                            world.item_id(it.kind),
                            "foodperson_mask" | "foodperson_mask_on"
                        )
                    })
                }))
    },
    open: |_| Step::Free,
    content,
    choose,
};

pub(in crate::controls) use crate::messages::SPEECH_LENGTH;
const SENTENCE: u64 = b'b' as u64;
const MONOLOGUE: u64 = b'O' as u64;
const EMOTE: u64 = b'E' as u64;
const CLEAR: u64 = 1000;

fn prompt(row: u64) -> Option<Step> {
    let (field, label) = match row {
        SENTENCE => (
            "chat-yell",
            ("고함 지를 문장 입력", "Enter a sentence to yell"),
        ),
        MONOLOGUE => ("chat-monologue", ("모놀로그", "Monologue")),
        _ => return None,
    };
    Some(Step::Text {
        field,
        label,
        text: String::new(),
        limit: 4 * SPEECH_LENGTH,
    })
}

fn emotes<'a>(world: &'a World) -> impl Iterator<Item = (u64, &'static str)> + 'a {
    let available = world.ailments_enabled() && world.in_wave(gates::NPC_DIALOGUE_UI);
    Catalog::EMOTES
        .iter()
        .copied()
        .enumerate()
        .filter_map(move |(i, id)| {
            (available && world.map().catalog().has_emote(id)).then_some((CLEAR + 1 + i as u64, id))
        })
}

fn listeners(game: &Session, key: char) -> Vec<u32> {
    let world = &game.mission.world;
    match key {
        't' if world.community_enabled()
            && !world.boarded_vehicle().is_some_and(|v| v.speed != 0) =>
        {
            CommunityMenu::neighbors(world)
                .filter(|npc| world.left_body() != Some(npc.id) && world.can_see(npc.position))
                .chain(world.npcs().filter(|npc| {
                    (npc.zone != world.active_zone() || !world.in_talking_range(npc))
                        && world.can_chat_at_distance(npc.id)
                }))
                .map(|npc| npc.id)
                .collect()
        }
        'f' => world.commands_heard_by(Order::Follow),
        'g' | 'G' => world.followers_in_earshot(),
        'C' => world
            .followers_in_earshot()
            .into_iter()
            .filter(|&id| world.control_check(id).is_ok())
            .collect(),
        _ => Vec::new(),
    }
}

fn entry(list: &mut ListPanel, id: u64, key: Option<char>, label: impl Into<String>) {
    let mut row = PanelRow::new(id, [label]);
    row.shortcut = key;
    list.rows.push(row);
}

fn main_menu(game: &Session, lang: Language) -> ListPanel {
    let world = &game.mission.world;
    let tr = |ko, en| lang.text(ko, en);
    let mut list = ListPanel::new(
        CHAT.id,
        tr("무엇을 하시겠습니까?", "What do you want to do?"),
    );
    let mut add = |key: char, label: String| entry(&mut list, key as u64, Some(key), label);
    let named = |key, ko: &str, en: &str, suffix: &str, generic: &str| {
        let ids = listeners(game, key);
        let name = match ids.as_slice() {
            [] => return None,
            [id] => control::shown_name(world, *id, &world.npc(*id)?.name, lang),
            _ => return Some(lang.text(ko, generic).to_owned()),
        };
        let label = if lang.korean() {
            format!("{name} · {ko}")
        } else {
            format!("{en}{name}{suffix}")
        };
        Some(label)
    };
    if let Some(label) = named('t', "대화하기", "Talk to ", "", "Talk to…") {
        add('t', label);
    }
    let yell = if world.has_mutation("SHOUT2") {
        tr("비명", "Scream")
    } else if world.has_mutation("SHOUT3") {
        tr("포효", "Howl")
    } else {
        tr("외치기", "Yell")
    };
    add('a', yell.into());
    add('b', tr("고함 질러 말하기", "Yell a sentence").into());
    add('O', tr("모놀로그", "Monologue").into());
    if world.debug_menu_unlocked() {
        add('d', tr("[디버그] 디버그 메뉴", "[Debug] Debug menu").into());
    }
    if emotes(world).next().is_some() {
        add('E', tr("감정표현", "Emote").into());
    }
    if let Some(label) = named(
        'f',
        "따라오라고 하기",
        "Tell ",
        " to follow",
        "Tell someone to follow…",
    ) {
        add('f', label);
    }
    if let Some(label) = named('C', "조종하기", "Control ", "", "Control someone…") {
        add('C', label);
    }
    if let Some(label) = named(
        'g',
        "여기를 지키라고 하기",
        "Tell ",
        " to guard",
        "Tell someone to guard…",
    ) {
        add('g', label);
        if let Some(label) = named(
            'G',
            "지정한 곳으로 보내기",
            "Tell ",
            " to move to location",
            "Tell someone to move to location…",
        ) {
            add('G', label);
        }
        add(
            'w',
            tr(
                "모두에게 일어나라고 말하기",
                "Tell everyone on your team to wake up",
            )
            .into(),
        );
        add(
            'D',
            tr(
                "모두에게 위험에 대비하라고 말하기",
                "Tell everyone on your team to prepare for danger",
            )
            .into(),
        );
        add(
            'r',
            tr(
                "모두에게 휴식을 취하라고 말하기 (임시 명령 해제)",
                "Tell everyone on your team to relax (Clear Overrides)",
            )
            .into(),
        );
        add(
            'o',
            tr(
                "모두에게 일시적인 명령 내리기...",
                "Tell everyone on your team to temporarily…",
            )
            .into(),
        );
    }
    list
}

/// Keep each NPC id in its own menu's namespace so a delayed selection
/// cannot address a different order or the main menu.
fn target(key: char, id: u32) -> u64 {
    ((key as u64) << 32) | u64::from(id)
}

fn content(game: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let tr = |ko, en| lang.text(ko, en);
    let mut list = match menu.pages.last().map(|page| page.key) {
        None => main_menu(game, lang),
        Some(temporary::PAGE) => temporary::content(&game.mission.world, lang),
        Some(EMOTE) => {
            let mut list = ListPanel::new(
                CHAT.id,
                tr("어떤 상태를 감정표현할까요?", "Emote what status effect?"),
            );
            entry(&mut list, CLEAR, Some('a'), tr("해제", "Clear"));
            for (key, (row, id)) in ('b'..='z').zip(emotes(&game.mission.world)) {
                entry(&mut list, row, Some(key), lang.emote_name(id));
            }
            list
        }
        Some(page) => {
            let key = char::from_u32(page as u32).unwrap_or_default();
            let title = match key {
                't' => tr("누구에게 말을 겁니까?", "Talk to whom?"),
                'C' => tr("누구를 조종합니까?", "Who do you want to control?"),
                'f' => tr("누가 당신을 따르게 하겠습니까?", "Who should follow you?"),
                'g' => tr(
                    "누구를 여기에 경비로 세우겠습니까?",
                    "Who should guard here?",
                ),
                _ => tr("누구를 이동시킬까요?", "Who should move?"),
            };
            let mut list = ListPanel::new(CHAT.id, title);
            let world = &game.mission.world;
            let mut letters = 'a'..='z';
            for id in listeners(game, key) {
                if let Some(npc) = world.npc(id) {
                    entry(
                        &mut list,
                        target(key, id),
                        letters.next(),
                        control::shown_name(world, id, &npc.name, lang),
                    );
                }
            }
            if matches!(key, 'f' | 'g' | 'G') && list.rows.len() > 1 {
                entry(
                    &mut list,
                    target(key, 0),
                    letters.next(),
                    tr("모두", "Everyone"),
                );
            }
            list
        }
    };
    list.action('.', tr("선택", "Select"));
    list
}

impl PanelMenu {
    pub(in crate::controls) fn valid_chat(&self, game: &Session) -> bool {
        if self.id != CHAT.id {
            return true;
        }
        if self.cursor.is_some() || self.pages.len() > 1 {
            return false;
        }
        if let Some(page) = self.pages.first() {
            let valid = page.key == page.row
                && match page.key {
                    EMOTE => emotes(&game.mission.world).next().is_some(),
                    temporary::PAGE => !game.mission.world.followers_in_earshot().is_empty(),
                    n => u32::try_from(n)
                        .ok()
                        .and_then(char::from_u32)
                        .is_some_and(|key| listeners(game, key).len() > 1),
                };
            if !valid {
                return false;
            }
        }
        if let Some(edit) = self.edit.as_ref().filter(|edit| !edit.is_filter()) {
            let Some(Step::Text {
                field,
                label,
                limit,
                ..
            }) = self.row.and_then(prompt)
            else {
                return false;
            };
            return self.pages.is_empty()
                && edit.field == field
                && edit.label == [label.0, label.1]
                && edit.limit == limit
                && valid_speech(&edit.text);
        }
        self.row.map_or(true, |id| {
            id == NO_ROW
                || content(game, self, Language::En)
                    .rows
                    .iter()
                    .any(|row| row.id == id)
        })
    }
}

impl Session<'_> {
    /// Open the conversation that this speaker can have from here.
    pub(in crate::controls) fn talk_with(&mut self, id: u32) -> Result<()> {
        let world = &self.mission.world;
        let npc = world.npc(id).context("no speaker")?;
        if world.can_chat_at_distance(id) {
            return self.start_distant_talk(id);
        }
        if CommunityMenu::default().can_converse(&self.mission, npc) {
            return self.start_talk(id);
        }
        let index = CommunityMenu::neighbors(world)
            .position(|n| n.id == id)
            .context("no speaker")?;
        self.begin_community_at(index)
    }

    /// Both C and an examination across an area boundary must record the
    /// chosen resident even when they are the only speaker in sight.
    pub(in crate::controls) fn start_distant_talk(&mut self, id: u32) -> Result<()> {
        if self.mission.world.talking_to() != Some(id) {
            self.begin(CHAT.id, target('t', id), Deed::Act('.'))?;
        }
        if self.mission.world.talking_to() == Some(id) {
            self.open_panel(TALK.id)?;
        }
        Ok(())
    }

    /// Free navigation reuses the original controls for talking to one
    /// speaker, shouting, and issuing orders. Their replay keys stay intact.
    pub(in crate::controls) fn chat_choice(&mut self, row: u64) -> Result<()> {
        ensure!(
            row != 0 && (self.panel.filter.is_empty() || panels::visible(self).contains(&row)),
            "no such chat choice"
        );
        let (key, id) = match self.panel.pages.last() {
            Some(page) if matches!(page.key, EMOTE | temporary::PAGE) => {
                return self.choose(CHAT.id, row, Deed::Act('.'));
            }
            Some(page) => (
                char::from_u32(u32::try_from(page.key)?).context("invalid page")?,
                row as u32,
            ),
            None => {
                let key = char::from_u32(u32::try_from(row)?).context("invalid choice")?;
                let ids = listeners(self, key);
                if matches!(key, 'b' | 'O' | 'E' | 'd') || temporary::handles(row) || ids.len() > 1
                {
                    return self.choose(CHAT.id, row, Deed::Act('.'));
                }
                (key, ids.first().copied().unwrap_or(0))
            }
        };
        match key {
            'a' => {
                self.cancel();
                self.key('&')
            }
            't' => self.talk_with(id),
            _ => {
                let action = match key {
                    'G' => 'm',
                    'C' => control::KEY,
                    'g' | 'f' => key,
                    _ => bail!("no such order"),
                };
                let recipient = if id == 0 {
                    EVERYONE_ROW
                } else {
                    u64::from(id) * RULE_SLOTS
                };
                self.begin(ORDERS.id, recipient, Deed::Act(action))?;
                if self
                    .panel()
                    .is_some_and(|p| p.id == ORDERS.id && p.cursor.is_none())
                {
                    self.cancel();
                }
                Ok(())
            }
        }
    }
}

fn monologue(text: &str) -> Message {
    let Some((prefix, body)) = text.split_once(':') else {
        return Message::new(Tone::Plain, text, text);
    };
    let tone = match prefix.to_ascii_lowercase().as_str() {
        "good" | "좋음" => Tone::Good,
        "bad" | "나쁨" => Tone::Danger,
        "mixed" | "혼합" | "warning" | "경고" => Tone::Warn,
        "info" | "정보" | "neutral" | "중립" => Tone::Plain,
        _ => return Message::new(Tone::Plain, text, text),
    };
    let body = body.strip_prefix(' ').unwrap_or(body);
    Message::new(tone, body, body)
}

fn quiet_turn(world: &mut World) -> Result<()> {
    world.advance_time(world.elapsed_cost(MOVES_PER_TURN))
}

fn emote(game: &mut Session, row: u64) -> Result<()> {
    let world = &mut game.mission.world;
    let selected = if row == CLEAR {
        ensure!(emotes(world).next().is_some(), "emotes unavailable");
        None
    } else {
        Some(
            emotes(world)
                .find(|&(n, _)| n == row)
                .context("unknown emote")?
                .1,
        )
    };
    let previous = emotes(world)
        .map(|(_, id)| id)
        .find(|&id| world.native_modifier_active(id));
    if let Some(old) = previous.filter(|&id| Some(id) != selected) {
        world.end_effect(old, None)?;
    }
    let (ko, en) = if let Some(id) = selected {
        let keep = Some(id) == previous;
        let seconds = if keep { 9999 * 86400 } else { 30 };
        let result = world.take_dose(Dose {
            id,
            seconds,
            ..Default::default()
        })?;
        ensure!(
            matches!(result, DoseOutcome::Started | DoseOutcome::Extended),
            "emote refused"
        );
        if keep {
            ("감정표현을 유지합니다.", "You will keep emoting.")
        } else {
            ("감정표현을 시작합니다.", "You start emoting.")
        }
    } else {
        ("감정표현을 끝냅니다.", "You stop emoting.")
    };
    quiet_turn(world)?;
    game.tell(Message::new(Tone::Plain, ko, en));
    Ok(())
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    match deed {
        Deed::Act('.') if temporary::handles(row) => return temporary::choose(game, row),
        Deed::Act('.') if row >> 32 == u64::from('t') => {
            game.mission
                .world
                .chat_at_distance(row as u32, NpcAction::Open)?;
        }
        Deed::Act('.') if row >= CLEAR => emote(game, row)?,
        Deed::Act('.') => {
            if row == b'd' as u64 && game.mission.world.debug_menu_unlocked() {
                return Ok(Step::Switch(crate::controls::debug_menu::PANEL.id));
            }
            if let Some(step) = prompt(row) {
                return Ok(step);
            }
            let key = char::from_u32(u32::try_from(row)?).context("invalid chat choice")?;
            ensure!(
                key == 'E' && emotes(&game.mission.world).next().is_some()
                    || listeners(game, key).len() > 1,
                "no such chat menu"
            );
            return Ok(Step::Page(row));
        }
        Deed::Text { field, text } => {
            ensure!(valid_speech(text), "invalid speech");
            match (row, field.as_str()) {
                (SENTENCE, "chat-yell") => {
                    game.mission.apply(Action::Shout);
                    ensure!(
                        matches!(game.mission.last, Some((Outcome::Shouted, _))),
                        "cannot shout"
                    );
                    if !text.is_empty() {
                        game.tell(Message::yell(text));
                    }
                    if game.mission.world.in_wave(gates::DEBUG_DREAM_MENU)
                        && text.trim() == crt_core::DEBUG_UNLOCK_PHRASE
                    {
                        game.mission.debug_unlock();
                        game.tell(Message::new(
                            Tone::Good,
                            "디버그 메뉴가 활성화되었습니다! ([C] → [d] 또는 동작 메뉴에서 열기)",
                            "Debug menu unlocked! (Open via [C] -> [d] or Actions)",
                        ));
                        return Ok(Step::Then(After::Debug));
                    }
                }
                (MONOLOGUE, "chat-monologue") => {
                    quiet_turn(&mut game.mission.world)?;
                    if !text.is_empty() {
                        game.tell(monologue(text));
                    }
                }
                _ => bail!("invalid speech prompt"),
            }
        }
        _ => bail!("no such chat choice"),
    }
    Ok(Step::Then(After::Map))
}
