//! The one list screen. A feature describes its list with a [`PanelDef`] in
//! its own file and adds one line to `panel_list.rs`. Keys, the mouse,
//! the filter, text entry, the map cursor, the record in the history
//! and the saved menu all come from here.

pub(crate) mod record;
#[cfg(test)]
pub(crate) mod tests;

use std::fmt;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Point, Victory};
use serde::{Deserialize, Serialize};

use super::{direction_for_key, look::Priority, Mode, Notice, Session, PANELS};
use crate::{
    messages::Message,
    view::{
        marks::Tone,
        panels::{self as data, ListPanel},
        Language,
    },
};
use record::Record;

/// Bytes that one text may have before it is encoded for the history.
pub(crate) const TEXT_LIMIT: usize = 2048;
pub(super) const FILTER_LIMIT: usize = 80;
const LABEL_LIMIT: usize = 256;
/// The filter uses the same editor. No list can name a field like this.
const FILTER: &str = "/";
/// The action of [`Session::pick`] that moves the cursor to a row and
/// decides nothing. It cannot be typed or recorded.
pub(crate) const SELECT: char = ' ';
/// The row of a menu whose chosen row left the list with its own action. No
/// row is chosen until the player moves, so a second or held Enter does not
/// act on another one.
pub(crate) const NO_ROW: u64 = 0;

/// One list. Row ids are physical or stored ids and start at 1. An action
/// without a row, for example in an empty list, gets row 0.
pub(crate) struct PanelDef {
    /// Letters, digits, '_' and '-'. Saves name it, so it can never change.
    pub id: &'static str,
    /// Only the five reserved keys: ' ` \ ( )
    pub key: Option<char>,
    pub label: (&'static str, &'static str),
    /// Asked before the list opens, before each choice and in a replay. Rules
    /// of a wave, the end of the game and a moving vehicle belong here.
    pub available: fn(&Session) -> bool,
    /// `Free` shows the list, the other steps start with a text or the map.
    pub open: fn(&Session) -> Step,
    pub content: fn(&Session, &PanelMenu, Language) -> ListPanel,
    /// Decides from the row and the deed alone and checks everything itself,
    /// also the length of a text: a replay calls it without an open screen.
    /// Wounds, hits and other feedback of the action before are cleared first.
    /// It returns `Changed` if and only if the state of the game changed. It
    /// may use `Mission::apply` and, as its last step, `Session::tell`. After
    /// an error or another step the caller puts back `mission` and `report`,
    /// so nothing else of the session may change here.
    pub choose: fn(&mut Session, row: u64, deed: &Deed) -> Result<Step>,
}

/// What the player settled on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Deed {
    Act(char),
    Text {
        field: String,
        text: String,
    },
    Square(Point),
    /// Upper left and lower right corner.
    Area(Point, Point),
}

/// What the shared code does next. Only `Changed` is recorded and committed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Changed,
    Free,
    #[cfg_attr(not(test), allow(dead_code))] // Until a list closes itself.
    Close,
    /// Ask for a text of at most `limit` bytes. The answer is `Deed::Text`.
    Text {
        field: &'static str,
        label: (&'static str, &'static str),
        text: String,
        limit: usize,
    },
    Square {
        from: Point,
    },
    Area {
        from: Point,
    },
    /// The state changed, and the list gives way to another screen. It is
    /// recorded like `Changed`.
    Then(After),
    /// Show another page of the same list. Free. 0 is not a page.
    Page(u64),
    /// Show the next page after an action that spent time, even if the
    /// survivor closes that page without making a selection.
    ChangedPage(u64),
    /// Like `Changed`, but the map shows, with the cursor on this square.
    ChangedSquare {
        from: Point,
    },
    /// Leave for the page that shows the chance of an implant. Free.
    Implant {
        item: u64,
    },
    /// Clear stacked pages and search, then open the map cursor without recording.
    ResetSquare {
        from: Point,
    },
    /// Open another panel without modifying world state or recording an action.
    Switch(&'static str),
}

impl Step {
    /// The state of the game changed, so the choice goes into the history.
    fn changed(&self) -> bool {
        matches!(
            self,
            Self::Changed | Self::Then(_) | Self::ChangedSquare { .. } | Self::ChangedPage(_)
        )
    }
}

/// The screen that follows a list which closes after a choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum After {
    Map,
    /// The trade screen with this resident.
    Trade(u32),
    /// The lessons of this resident, as the payment of this mission.
    Lessons {
        id: u32,
        quest: Option<usize>,
    },
    /// The sight of the gun in the hands.
    Aim,
    /// The list of what may stop an activity.
    Distractions,
    /// The hidden debug menu unlocked via `chat-yell`.
    Debug,
}

/// Pages that a list can stack above its first one.
const PAGE_LIMIT: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// What the page shows. The list checks it again each time.
    pub key: u64,
    /// The row that opened it, which Esc selects again. 0 for none.
    #[serde(default, skip_serializing_if = "is_no_row")]
    pub row: u64,
}

fn is_no_row(row: &u64) -> bool {
    *row == NO_ROW
}

/// V can call LOOK even when it was opened from an earlier look cursor.
/// Keep only the list's navigation state so repeated V/x cannot build up
/// a recursive panel stack in memory or in the save.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NearbyReturn {
    tab: Option<super::look::NearbyTab>,
    categories: bool,
    row: u64,
    filter: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    filters: Vec<String>,
    pages: Vec<Page>,
    origin: Option<MapCursor>,
}

impl NearbyReturn {
    fn menu(&self) -> PanelMenu {
        PanelMenu {
            id: super::look::LIST_ITEMS.id.into(),
            nearby_tab: self.tab,
            nearby_categories: self.categories,
            row: Some(self.row),
            filter: self.filter.clone(),
            nearby_filters: self.filters.clone(),
            pages: self.pages.clone(),
            return_look: self.origin,
            ..Default::default()
        }
    }
}

/// The state of the open list. It is saved like the other menus.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelMenu {
    pub id: String,
    /// Remember the active BN nearby list across its detail pages and saves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) nearby_tab: Option<super::look::NearbyTab>,
    /// Retain the category order while reading a nearby item's details.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) nearby_categories: bool,
    /// Searches to restore when leaving V detail or comparison pages.
    /// The stack starts at the first filtered page, so older saves and
    /// unfiltered lists need no entries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) nearby_filters: Vec<String>,
    /// The live filter changes on each key. Esc restores the search in
    /// effect before editing, including after reloading an unfinished draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) nearby_before_filter: Option<String>,
    /// Examine follows one creature by its spawn slot. The general animal list has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) animal_slot: Option<usize>,
    /// The vehicle plan's mend command lists faults of the examined vehicle.
    /// Older device menus keep their original scope when this is absent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) vehicle_mending: bool,
    /// LOOK can open the nearby list or an extended description temporarily.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) return_look: Option<MapCursor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) return_nearby: Option<Box<NearbyReturn>>,
    /// Read-only tab selection. The first tab is implicit in older saves.
    #[serde(default, alias = "social_tab", skip_serializing_if = "Option::is_none")]
    pub(crate) tab: Option<usize>,
    #[serde(default, skip_serializing_if = "super::zones::ZoneView::is_default")]
    pub(crate) zone_view: super::zones::ZoneView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) transfer: Option<Box<super::transfer::advanced::TransferMenu>>,
    /// The companion's proposed order stays local until Sort Armor closes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) companion_armor: Option<Box<super::layers::companion::CompanionArmor>>,
    /// What becomes of the open vessel in the hands and of its drink.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) dispose: Option<Box<super::look::Disposal>>,
    /// The chosen row. The first one is chosen when it is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<u64>,
    /// Searches every list. It is never recorded.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filter: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<Edit>,
    /// The map stays visible while this is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<MapCursor>,
    /// How often `>` was pressed to read on in the text of a list.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub read: u16,
    /// Pages opened above the first one, the last one is shown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<Page>,
    /// Presentation only, like a terminal's scrollback. The active topic
    /// and actual choices are saved separately by the simulation.
    #[serde(skip)]
    pub(crate) exchanges: Vec<super::community::Exchange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) aside: Option<super::community::DialogueAside>,
}

fn is_zero(read: &u16) -> bool {
    *read == 0
}

fn on_player_floor(dz: &i8) -> bool {
    *dz == 0
}

/// More presses than any text of the data can use.
const READ_LIMIT: u16 = 999;

/// Ends the name of a field that the examine key opened. The list behind it
/// closes with it.
pub(super) const LOOKED: &str = "-looked";

/// An open text field. Every letter is text here, also Q, P, R, '.' and '/'.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub field: String,
    /// Korean and English.
    pub label: [String; 2],
    pub text: String,
    /// Bytes, at most [`TEXT_LIMIT`].
    pub limit: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapCursor {
    pub at: Point,
    pub area: bool,
    /// The first corner of an area, once it is confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Point>,
    /// While looking across a scenario boundary, keep the last local
    /// cursor for clients that do not display neighboring areas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<[i16; 2]>,
    /// LOOK moves the viewpoint only. Old saves always view the player's floor.
    #[serde(default, skip_serializing_if = "on_player_floor")]
    pub(crate) dz: i8,
    /// The fast scroll toggle lasts only for the current LOOK session.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) fast: bool,
    /// The lines of fire of the turrets are not as BN has them at first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) other_lines: bool,
}

impl MapCursor {
    pub(crate) fn relative(self) -> [i16; 2] {
        self.edge.unwrap_or([self.at.x as i16, self.at.y as i16])
    }

    /// Move as far as the current display allows. A mouse pick is always absolute.
    pub(crate) fn scroll(
        self,
        game: &Session,
        mut at: Point,
        dir: crt_core::Direction,
        contains: impl Fn(Point) -> bool,
    ) -> Point {
        let step = if self.fast {
            game.fast_scroll_offset()
        } else {
            1
        };
        for _ in 0..step {
            let Some(next) = at.neighbor(dir).filter(|&p| contains(p)) else {
                break;
            };
            at = next;
        }
        at
    }
}

/// The list or the row is not there any more. A client asks again.
#[derive(Debug)]
pub(crate) struct Gone(&'static str);

impl fmt::Display for Gone {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Gone {}

/// The error of a choice that changed nothing and has an answer for the
/// player. The answer takes the notice row from the news of an earlier action.
#[derive(Debug)]
pub(crate) struct Said(pub Message);

impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.0.text(Language::En))
    }
}

impl std::error::Error for Said {}

/// Letters of actions. P, Q and R save, quit and restart; J, K, W and S move
/// the cursor. Enter sends '.'.
pub(crate) fn action_letter(key: char) -> bool {
    matches!(key, 'a'..='z' | '0'..='9' | '.') && !"pqrjkws".contains(key)
}

/// Lists that only another screen opens, or that only name a record.
fn hidden(id: &str) -> bool {
    id == super::vehicles::INSPECTION.id || id == super::look::POUR_OUT.id
}

/// Ids of lists and names of text fields, as they appear in the history.
pub(crate) fn plain_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

fn plain_text(text: &str, limit: usize) -> bool {
    text.len() <= limit && !text.contains(char::is_control)
}

pub(crate) fn registered(id: &str) -> Option<&'static PanelDef> {
    PANELS.iter().copied().find(|def| def.id == id)
}

/// The list that a reserved key opens on the map.
pub(super) fn bound_to(key: char) -> Option<&'static PanelDef> {
    PANELS.iter().copied().find(|def| def.key == Some(key))
}

impl Edit {
    /// A translated label is not a stable identifier. Bind submissions to
    /// the same panel, physical row and field the player saw.
    pub(crate) fn editor(&self, menu: &PanelMenu, game: &Session) -> String {
        let id = format!("{}:{}:{}", menu.id, menu.row.unwrap_or(0), self.field);
        // Otherwise a delayed blank Add form can submit to the other tab.
        if menu.rule_manager() && menu.global_rules() {
            return format!("{id}:global");
        }
        if let Some(at) = menu.examined_terminal() {
            return format!(
                "{id}:{}:{}:{}",
                game.mission.world.active_zone(),
                at.x,
                at.y
            );
        }
        let Some(panes) = &menu.transfer else {
            return id;
        };
        // A quantity or a bulk confirmation belongs to the displayed
        // route and set of items. Typing a search updates the live filter,
        // so use the filter from before this edit for its identity.
        let filter = panes.before_filter.as_deref().unwrap_or(&menu.filter);
        format!(
            "{id}:{}:{}:{}:{}:{filter}",
            game.inventory_origin(),
            panes.right,
            panes.active.key(),
            panes.other.key(),
        )
    }

    /// These editors count characters in addition to the byte limit of the record.
    pub(crate) fn char_limit(&self) -> Option<usize> {
        match self.field.as_str() {
            "chat-yell" | "chat-monologue" => Some(super::bn::SPEECH_LENGTH),
            "vehicle-name" | "vehicle-label" => Some(super::vehicles::TEXT_CHARS),
            _ => Priority::field(&self.field).map(|_| Priority::MAX_CHARS),
        }
    }

    fn valid(&self) -> bool {
        (self.field == FILTER || plain_name(&self.field))
            && self
                .label
                .iter()
                .all(|label| plain_text(label, LABEL_LIMIT))
            && self.limit <= TEXT_LIMIT
            && plain_text(&self.text, self.limit)
            && self
                .char_limit()
                .map_or(true, |limit| self.text.chars().count() <= limit)
    }

    pub(crate) fn is_filter(&self) -> bool {
        self.field == FILTER
    }
}

impl PanelMenu {
    fn valid_return_look(&self) -> bool {
        self.return_look.map_or(true, |cursor| {
            !cursor.area
                && cursor.anchor.is_none()
                && (self.id == super::look::LIST_ITEMS.id
                    || self.id == super::look::PANEL.id
                        && self.cursor.is_none()
                        && self.pages.is_empty()
                        && self.filter.is_empty()
                        && self.edit.is_none()
                        && self.row.map_or(true, |id| {
                            matches!(
                                super::look::Key::read(id),
                                Some(super::look::Key::Text(0..=2))
                            )
                        }))
        })
    }

    pub(crate) fn rule_manager(&self) -> bool {
        self.id == super::pickup_rules::PANEL.id || self.id == crate::safe_mode::PANEL.id
    }

    /// An older open manager, editor or preview has no tab and belongs to
    /// the character. A newly opened manager starts on Global.
    pub(crate) fn global_rules(&self) -> bool {
        self.tab == Some(1)
    }

    fn tabbed_panel(&self) -> bool {
        self.id == super::bn::FACTIONS.id
            || self.id == super::bn::PERKS.id
            || self.id == super::statistics::SCOREBOARD.id
            || self.id == super::options::PANEL.id
            || self.rule_manager()
    }

    fn can_change_tab(&self, game: &Session) -> bool {
        self.tabbed_panel()
            && (!self.rule_manager() || game.mission.scenario_world() && self.pages.is_empty())
    }

    fn tab_count(&self, game: &Session) -> usize {
        if self.id == super::statistics::SCOREBOARD.id {
            crate::view::statistics::SCORE_TABS.len()
        } else if self.id == super::options::PANEL.id {
            super::options::TABS.len()
        } else if self.rule_manager() {
            2
        } else {
            self.social_tab_count(game)
        }
    }

    fn valid_tab(&self, game: &Session) -> bool {
        // The rule tab remains selected behind its editor and child pages.
        if self.rule_manager() {
            return self.tab.is_none() || game.mission.scenario_world() && self.tab == Some(1);
        }
        if !self.tabbed_panel() {
            return self.tab.is_none();
        }
        self.cursor.is_none()
            && self.pages.is_empty()
            && self.edit.as_ref().map_or(true, |edit| edit.is_filter())
            && self
                .tab
                .map_or(true, |tab| tab > 0 && tab < self.tab_count(game))
    }

    /// What can be checked in a save before the game is restored.
    pub(crate) fn valid(&self) -> bool {
        registered(&self.id).is_some()
            && (self.nearby_tab.is_none() && !self.nearby_categories
                || self.id == super::look::LIST_ITEMS.id)
            && (self.nearby_filters.is_empty()
                || self.id == super::look::LIST_ITEMS.id
                    && self.nearby_filters.len() <= self.pages.len()
                    && self
                        .nearby_filters
                        .iter()
                        .all(|text| plain_text(text, FILTER_LIMIT)))
            && self.nearby_before_filter.as_ref().map_or(true, |text| {
                self.id == super::look::LIST_ITEMS.id
                    && self.edit.as_ref().is_some_and(Edit::is_filter)
                    && plain_text(text, FILTER_LIMIT)
            })
            && (self.animal_slot.is_none() || self.id == super::mobility::actions::PANEL.id)
            && self.valid_mending()
            && self.valid_return_look()
            && self.return_nearby.as_ref().map_or(true, |saved| {
                self.id == super::look::PANEL.id && saved.row != NO_ROW && saved.menu().valid()
            })
            && (self.tab.is_none() || self.tabbed_panel())
            && self.aside.as_ref().map_or(true, |aside| {
                self.id == super::community::TALK.id
                    && self.pages.is_empty()
                    && self.cursor.is_none()
                    && aside.read <= READ_LIMIT
                    && plain_text(&aside.filter, FILTER_LIMIT)
            })
            && self.read <= READ_LIMIT
            && plain_text(&self.filter, FILTER_LIMIT)
            && self.edit.as_ref().map_or(true, |edit| {
                self.cursor.is_none()
                    && edit.valid()
                    && (!edit.is_filter() || edit.text == self.filter)
                    && match Priority::field(&edit.field) {
                        Some(priority) => priority.valid_editor(self, edit),
                        None => self.id != super::look::LIST_ITEMS.id || edit.is_filter(),
                    }
            })
            && self.cursor.map_or(true, |c| c.area || c.anchor.is_none())
            && self.cursor.map_or(true, |c| {
                c.edge.is_none() && !c.fast && c.dz == 0
                    || !c.area && self.id == super::look::PANEL.id
            })
            && self.pages.len() <= PAGE_LIMIT
            && self.pages.iter().all(|page| page.key != 0)
    }

    /// A saved look target must be in the same window as a live input.
    fn valid_look_window(&self, game: &Session) -> bool {
        use super::look::{Key, PANEL};
        let valid = |at| {
            crate::view::scene::MapWindow::for_mission(&game.mission)
                .and_then(|w| w.margin(at, &game.mission))
                .is_some()
        };
        let valid_floor = |dz: i8| {
            dz == 0
                || game.mission.scenario_world()
                    && game
                        .mission
                        .world
                        .elevation()
                        .checked_add(dz)
                        .is_some_and(|z| (-10..=10).contains(&z))
        };
        self.return_look.map_or(true, |cursor| {
            self.valid_return_look()
                && valid_floor(cursor.dz)
                && game.has_look_window()
                && game.mission.world.map().at(cursor.at).is_some()
                && cursor.edge.map_or(true, valid)
        }) && self.cursor.map_or(true, |cursor| {
            valid_floor(cursor.dz)
                && (!cursor.fast || self.id == PANEL.id && !cursor.area && game.has_look_window())
        }) && self
            .cursor
            .and_then(|cursor| cursor.edge)
            .map_or(true, |at| self.id == PANEL.id && valid(at))
            && (self.id != PANEL.id && self.id != super::look::LIST_ITEMS.id
                || self.pages.iter().all(|page| match Key::read(page.key) {
                    Some(Key::EdgeSquare(at)) => valid(at),
                    Some(key) => key.nearby_edge().map_or(true, valid),
                    None => true,
                }))
    }

    /// The rest needs the restored game.
    fn fits(&self, game: &Session) -> bool {
        let map = game.mission.world.map();
        // The question about an open vessel stands in the list of a square
        // also where this campaign cannot examine one.
        let offered = match &self.dispose {
            Some(disposal) => disposal.panel(),
            None => &self.id,
        };
        game.listed(offered).is_ok()
            && self.valid_interaction(game)
            && self.valid_animal(game)
            && self.valid_device_scope(game)
            && self.valid_terminal_scope(game)
            && self.valid_inspection(game)
            && self.valid_tab(game)
            && self.valid_zone_view(game)
            && self.valid_transfer(game)
            && self.valid_ammo_view(game)
            && self.valid_pickup_rules(game)
            && self.valid_safe_rules(game)
            && self.valid_layers(game)
            && self.valid_chat(game)
            && (self.aside.is_none() || game.mission.scenario_world() && game.mission.world.talking_to().is_some())
            && self.valid_look_window(game)
            && self.return_nearby.as_ref().map_or(true, |saved| {
                game.mission.scenario_world() && saved.menu().valid_look_window(game)
            })
            // Only a list with a text is read on.
            && (self.read == 0 || game.paged(&self.id))
            && self.cursor.map_or(true, |cursor| {
                map.at(cursor.at).is_some() && cursor.anchor.map_or(true, |at| map.at(at).is_some())
            })
    }
}

impl Session<'_> {
    pub(crate) fn restore_panel(&mut self, mut menu: PanelMenu) -> Result<()> {
        menu.open_transfer(self);
        ensure!(menu.fits(self), "invalid list selection");
        menu.restore_npc_confirmation();
        self.panel = menu;
        Ok(())
    }

    /// None unless a list is open.
    pub(crate) fn panel(&self) -> Option<&PanelMenu> {
        (self.mode == Mode::Panel).then_some(&self.panel)
    }

    /// In BN a peek lasts through LOOK and the pages opened from it. Earlier
    /// campaigns keep the corner until the next action, as in their replays.
    pub(crate) fn finish_inactive_peek(&mut self) {
        if (self.mission.world.peeked().is_some() || self.mission.world.peeked_edge().is_some())
            && self.mission.scenario_world()
            && !self.panel().is_some_and(|menu| {
                menu.id == super::look::PANEL.id
                    || menu.id == super::look::LIST_ITEMS.id && menu.return_look.is_some()
            })
        {
            self.mission.world.end_peek();
        }
    }

    /// The text field of the open list.
    pub(crate) fn text_field(&self) -> Option<&Edit> {
        self.panel()?.edit.as_ref()
    }

    /// Replace an entire field without exposing or recording a half-erased
    /// value. A search uses the same live filter as individual key presses.
    pub(crate) fn replace_panel_text(&mut self, text: &str) -> Result<()> {
        let edit = self.panel.edit.as_mut().context("no open editor")?;
        ensure!(
            text.len() <= edit.limit
                && edit
                    .char_limit()
                    .map_or(true, |limit| text.chars().count() <= limit),
            "this text is full"
        );
        text.clone_into(&mut edit.text);
        if edit.is_filter() {
            text.clone_into(&mut self.panel.filter);
        }
        Ok(())
    }

    /// The square that the player is choosing for the open list.
    pub(crate) fn map_cursor(&self) -> Option<MapCursor> {
        self.panel()?.cursor
    }

    /// The definition of the open list, as long as it is available.
    pub(crate) fn open_list(&self) -> Option<&'static PanelDef> {
        self.listed(&self.panel()?.id).ok()
    }

    /// Lists of this game for the buttons and F1.
    pub(crate) fn lists(&self) -> impl Iterator<Item = &'static PanelDef> + '_ {
        PANELS
            .iter()
            .copied()
            .filter(|def| !hidden(def.id) && self.listed(def.id).is_ok())
    }

    fn listed(&self, id: &str) -> Result<&'static PanelDef> {
        let world = &self.mission.world;
        ensure!(!self.start_menu_visible(), "answer the question first");
        ensure!(
            world.animal_work().is_none()
                && (world.pet_stash_activity().is_none() || id == super::interrupt::PANEL.id),
            "finish or cancel the current work first"
        );
        let def = registered(id).ok_or(Gone("no such list"))?;
        if !(def.available)(self) {
            bail!(Gone("this list is not available"));
        }
        Ok(def)
    }

    /// Show a list. This takes no time and is not recorded.
    pub(crate) fn open_panel(&mut self, id: &str) -> Result<()> {
        ensure!(!hidden(id), "examine a vehicle first");
        self.open_panel_with_return(id, None)
    }

    pub(super) fn open_panel_with_return(
        &mut self,
        id: &str,
        return_look: Option<MapCursor>,
    ) -> Result<()> {
        let def = self.listed(id)?;
        // Match BN `src/game.cpp:12463`: keep the player on the live map when
        // opening Butcher with no corpses in reach (#411).
        if def.id == crate::view::butchery::PANEL.id && !crate::view::butchery::has_bodies(self) {
            self.observe_message(crate::messages::Message::new(
                crate::view::marks::Tone::Warn,
                "이곳에는 해체할 시체가 없습니다.",
                "There are no corpses here to butcher.",
            ));
            return Ok(());
        }
        let step = (def.open)(self);
        ensure!(
            !step.changed() && !matches!(step, Step::Close | Step::Page(_)),
            "a list cannot act when it opens"
        );
        self.check(&step)?;
        self.reset_controls();
        self.mode = Mode::Panel;
        self.panel = PanelMenu {
            id: def.id.into(),
            return_look,
            ..Default::default()
        };
        if self.panel.rule_manager() && self.mission.scenario_world() {
            self.panel.tab = Some(1);
        }
        if id == super::transfer::PANEL.id && self.mission.scenario_world() {
            self.panel.transfer = Some(Box::default());
        }
        self.follow(step);
        self.finish_inactive_peek();
        Ok(())
    }

    /// Refuse a step that could not be shown or saved.
    fn check(&self, step: &Step) -> Result<()> {
        match step {
            Step::Text {
                field,
                label,
                text,
                limit,
            } => ensure!(
                plain_name(field)
                    && [label.0, label.1]
                        .iter()
                        .all(|l| plain_text(l, LABEL_LIMIT))
                    && *limit <= TEXT_LIMIT
                    && plain_text(text, *limit),
                "invalid text field {field}"
            ),
            Step::Square { from }
            | Step::Area { from }
            | Step::ChangedSquare { from }
            | Step::ResetSquare { from } => ensure!(
                self.mission.world.map().at(*from).is_some(),
                "the cursor starts outside the map"
            ),
            Step::Page(key) | Step::ChangedPage(key) => ensure!(*key != 0, "no such page"),
            Step::Switch(id) => ensure!(registered(id).is_some(), "no such list"),
            Step::Changed | Step::Then(_) | Step::Free | Step::Close | Step::Implant { .. } => {}
        }
        Ok(())
    }

    fn follow(&mut self, step: Step) {
        self.panel.edit = None;
        self.panel.cursor = None;
        let cursor = |at, area| MapCursor {
            at,
            area,
            anchor: None,
            edge: None,
            dz: 0,
            fast: false,
            other_lines: false,
        };
        // The line on screen is another one now.
        if step.changed() || matches!(step, Step::Page(_) | Step::ResetSquare { .. }) {
            self.panel.read = 0;
        }
        match step {
            Step::Changed | Step::Free | Step::Then(_) | Step::Switch(_) => {}
            Step::Close => self.cancel(),
            Step::Implant { item } => self.open_implant(item),
            Step::Text {
                field,
                label: (ko, en),
                text,
                limit,
            } => {
                self.panel.edit = Some(Edit {
                    field: field.into(),
                    label: [ko.into(), en.into()],
                    text,
                    limit,
                });
            }
            Step::Square { from } => self.panel.cursor = Some(cursor(from, false)),
            Step::Area { from } => self.panel.cursor = Some(cursor(from, true)),
            Step::Page(key) | Step::ChangedPage(key) => {
                // A page chosen on the map is the only one above the list.
                let row = self.panel.row.take().unwrap_or(NO_ROW);
                self.panel.pages.push(Page { key, row });
                if self.panel.id == super::look::LIST_ITEMS.id
                    && (!self.panel.filter.is_empty() || !self.panel.nearby_filters.is_empty())
                {
                    self.panel
                        .nearby_filters
                        .push(std::mem::take(&mut self.panel.filter));
                } else {
                    self.panel.filter.clear();
                }
            }
            Step::ChangedSquare { from } | Step::ResetSquare { from } => {
                self.panel.pages.clear();
                self.panel.nearby_filters.clear();
                self.panel.row = None;
                self.panel.filter.clear();
                self.panel.cursor = Some(cursor(from, false));
            }
        }
    }

    /// Act on a row of the open list, or only move the cursor there with
    /// [`SELECT`]. A client may send this late, so everything is checked.
    pub(crate) fn pick(&mut self, panel: &str, row: u64, action: char) -> Result<()> {
        if panel == super::look::LIST_ITEMS.id && matches!(action, '+' | '-') && row != NO_ROW {
            bail!(Gone("priorities apply to the entire item list"));
        }
        let (def, initial_enabled, built) = self.shown_list(panel, row)?;
        let menu = &self.panel;
        ensure!(
            menu.edit.is_none() && menu.cursor.is_none(),
            "finish the text or the square first"
        );
        if action == SELECT {
            if row == 0 || !data::visible(self).contains(&row) {
                bail!(Gone("the filter hides this row"));
            }
            self.panel.row = Some(row);
            return Ok(());
        }
        if menu.rule_manager()
            && row != NO_ROW
            && !menu.filter.is_empty()
            && !data::visible(self).contains(&row)
        {
            bail!(Gone("the filter hides this rule"));
        }
        if panel == super::bn::FIRE.id
            && !menu.filter.is_empty()
            && !data::visible(self).contains(&row)
        {
            bail!(Gone("the filter hides this weapon"));
        }
        if panel == super::community::TALK.id && super::community::Aside::key(action).is_some() {
            // A stale Y button must never confirm a warning, or yell after a
            // dangerous response has taken over the key.
            let offered = data::current(self, Language::default())
                .is_some_and(|list| list.actions.iter().any(|item| item.key == Some(action)));
            if row != NO_ROW || !offered {
                bail!(Gone("this dialogue shortcut is no longer available"));
            }
            return self.dialogue_aside(row, action);
        }
        if panel == super::community::TALK.id && self.mission.scenario_world() && row != NO_ROW {
            if !menu.filter.is_empty() && !data::visible(self).contains(&row) {
                bail!(Gone("the filter hides this reply"));
            }
            ensure!(
                action != 'y' || data::selected(self) == Some(row),
                "select this reply first"
            );
        }
        if menu.examined_terminal().is_some() && data::selected(self) != Some(row) {
            bail!(Gone("the selected terminal command has changed"));
        }
        // A delayed click or a whole-list shortcut may name a choice the
        // filter has since hidden. Resolve it against the live visible rows.
        if panel == super::look::EXAMINE.id && !menu.filter.trim().is_empty() {
            let list =
                data::current(self, Language::default()).ok_or(Gone("this list is closed"))?;
            let choice = list
                .rows
                .iter()
                .find(|r| {
                    if action == '.' {
                        r.id == row
                    } else {
                        list.whole.contains(&action) && r.shortcut == Some(action)
                    }
                })
                .ok_or(Gone("the filter hides this row"))?;
            ensure!(choice.enabled, "this row cannot be chosen now");
            return self.examine_choice(choice.id, '.');
        }
        // The actions of the row that the command names, not of the cursor.
        let list = match built {
            Some(list) if menu.row == Some(row) => list,
            _ => {
                let named = PanelMenu {
                    row: Some(row),
                    ..menu.clone()
                };
                (def.content)(self, &named, Language::default())
            }
        };
        // In V only the item filter uses a whole-list r. Never turn a
        // delayed request to remove a creature rule into a filter reset.
        if panel == super::look::LIST_ITEMS.id
            && action == 'r'
            && list.whole.contains(&'r')
            && row != NO_ROW
        {
            bail!(Gone("reset requires the entire item list"));
        }
        // An action for the whole list does not depend on the chosen row.
        let row = if list.whole.contains(&action) { 0 } else { row };
        let sleep_answer = panel == super::sleep::PANEL.id;
        if sleep_answer && !menu.filter.is_empty() && !data::visible(self).contains(&row) {
            bail!(Gone("the filter hides this answer"));
        }
        // Earlier clients sent 'a'. Check the current confirm action but
        // keep the actual key in the recording.
        let offered = if sleep_answer && action == 'a' {
            '.'
        } else {
            action
        };
        let danger = list.rows.iter().any(|r| r.id == row && r.danger);
        ensure!(!(danger && offered == '.'), "confirm this reply with Y");
        ensure!(
            danger && action == 'y' || list.actions.iter().any(|item| item.key == Some(offered)),
            "no such action in this list"
        );
        let enabled = row == 0 || initial_enabled;
        if enabled && action == '.' && self.spills_to_draw(row) {
            self.ask_to_dispose(super::look::Next::Draw(panel.into(), row));
            return Ok(());
        }
        if enabled && menu.transfer.is_some() {
            return self.transfer_action(row, action);
        }
        if enabled && panel == super::layers::PANEL.id && self.mission.scenario_world() {
            return self.layer_action(row, action);
        }
        if enabled && panel == super::look::EXAMINE.id {
            return self.examine_choice(row, action);
        }
        if enabled && panel == super::look::JUMP.id {
            return self.jump_choice(row, action);
        }
        if enabled && panel == super::vehicles::INSPECTION.id {
            ensure!(
                data::selected(self) == Some(row),
                "the selected mount has changed"
            );
            return self.vehicle_inspection_choice(row, action);
        }
        if enabled && panel == super::vehicles::CONTROLS.id {
            return self.vehicle_controls_choice(row, action);
        }
        if panel == super::look::LIST_ITEMS.id {
            if matches!(action, 'a' | 'r') && !list.whole.contains(&action) {
                if row == NO_ROW
                    || !enabled
                    || !menu.pages.is_empty()
                    || data::selected(self) != Some(row)
                {
                    bail!(Gone("the selected creature has changed"));
                }
                let change = list
                    .rows
                    .iter()
                    .find(|r| r.id == row)
                    .and_then(|r| self.nearby_rule(r))
                    .filter(|rule| rule.key() == action)
                    .ok_or(Gone("the safe mode rule has changed"))?;
                let (index, deed) = change.record();
                self.perform(&crate::safe_mode::PANEL, index, deed)?;
                return Ok(());
            }
            // A delayed creature shortcut belongs to the selected row of
            // the direct V list. Never retarget it after a filter or a move.
            if matches!(action, 'x' | 'f') {
                ensure!(
                    enabled
                        && menu.pages.is_empty()
                        && menu.return_look.is_none()
                        && data::selected(self) == Some(row),
                    "the selected creature has changed"
                );
                if action == 'x' {
                    return self.look_from_nearby(row);
                }
                let at = self
                    .nearby_aim_target(row)
                    .context("cannot aim at this creature")?;
                self.begin_aim(None)?;
                self.aim.as_mut().context("missing aiming cursor")?.target = at;
                return Ok(());
            }
            if enabled && matches!(action, '<' | '>') {
                // A stale arrow must not move a different selection, even
                // if the previous row remains visible after filtering.
                if data::selected(self) != Some(row) {
                    bail!(Gone("the selected item has changed"));
                }
                let at = list.nearby_locations[usize::from(action == '>')]
                    .ok_or(Gone("this item has no further location"))?;
                self.panel.row = Some(at);
                self.panel.read = 0;
                return Ok(());
            }
            if row != NO_ROW
                && !menu.filter.trim().is_empty()
                && !data::visible(self).contains(&row)
            {
                bail!(Gone("the filter hides this nearby row"));
            }
            if enabled && action == 'm' {
                return self.look_from_nearby(row);
            }
            if let Some(priority) = Priority::action(action) {
                self.panel.edit = Some(priority.edit(&self.scenario_controls));
                return Ok(());
            }
            if action == 'r' {
                // Only the items tab offers a whole-list reset. A search
                // with no matches still has this action, with row zero.
                self.panel.filter.clear();
                self.panel.row = None;
                self.panel.read = 0;
                return Ok(());
            }
            if action == 'o' {
                self.panel.nearby_categories = !self.panel.nearby_categories;
                self.panel.row = None;
                self.panel.read = 0;
                return Ok(());
            }
            if matches!(action, 't' | 'b') {
                return self.change_nearby_tab(action == 't');
            }
        }
        if menu.can_change_tab(self) {
            let (next, previous) = if panel == crate::safe_mode::PANEL.id {
                (crate::safe_mode::NEXT_TAB, crate::safe_mode::PREV_TAB)
            } else {
                ('t', 'b')
            };
            if action == next || action == previous {
                return self.change_tab(action == next);
            }
        }
        if enabled && panel == super::community::TALK.id && menu.aside.is_some() {
            return self.dialogue_aside(row, action);
        }
        if enabled && panel == super::bn::CHAT.id && action == '.' {
            return self.chat_choice(row);
        }
        if enabled && panel == super::bn::FACTIONS.id && action == '.' {
            return self.talk_to_follower(row);
        }
        if enabled && panel == super::zones::PANEL.id && self.mission.scenario_world() {
            return self.zone_action(row, action);
        }
        if !enabled {
            // Old news would look like the answer to this key.
            self.notice = Some(Notice::Kept(Message::new(
                Tone::Warn,
                "지금은 할 수 없습니다.",
                "You cannot do that now.",
            )));
        }
        if enabled && panel == super::bn::RELOAD.id && action == '.' && self.ask_to_eject(row)? {
            return Ok(());
        }
        let chosen = self.choose(panel, row, Deed::Act(action));
        if panel == super::uses::PANEL.id && super::tool_uses::owns(row) {
            return self.back_to_map(chosen);
        }
        chosen
    }

    /// A nearby row points into the displayed map, never into a different
    /// zone at the same local coordinates. Use the full LOOK control path.
    fn look_from_nearby(&mut self, row: u64) -> Result<()> {
        use super::look::{place, Key, PANEL};
        let key = Key::read(row).context("missing nearby row")?;
        let (at, edge) = match key.nearby_edge() {
            Some(pos) => (self.mission.world.player(), Some(pos)),
            None => (
                place(&self.mission.world, key).context("it has no square")?,
                None,
            ),
        };
        let saved = NearbyReturn {
            tab: self.panel.nearby_tab,
            categories: self.panel.nearby_categories,
            row,
            filter: self.panel.filter.clone(),
            filters: self.panel.nearby_filters.clone(),
            pages: self.panel.pages.clone(),
            origin: self.panel.return_look,
        };
        self.open_panel(PANEL.id)?;
        let cursor = self.panel.cursor.as_mut().context("missing look cursor")?;
        cursor.at = at;
        cursor.edge = edge;
        self.panel.return_nearby = Some(Box::new(saved));
        Ok(())
    }

    fn close_or_restore_nearby(&mut self) {
        if let Some(saved) = self.panel.return_nearby.take() {
            self.panel = saved.menu();
        } else {
            self.cancel();
        }
    }

    /// The list is still open and the row is still in it. The second value
    /// says whether the row can act; the third reuses the built panel.
    fn shown_list(
        &self,
        panel: &str,
        row: u64,
    ) -> Result<(
        &'static PanelDef,
        bool,
        Option<crate::view::panels::ListPanel>,
    )> {
        let def = self.listed(panel)?;
        let menu = self.panel().filter(|menu| menu.id == panel);
        let menu = menu.ok_or(Gone("this list is closed"))?;
        if row == 0 {
            return Ok((def, true, None));
        }
        let list = (def.content)(self, menu, Language::default());
        let enabled = list
            .rows
            .iter()
            .find(|r| r.id == row)
            .ok_or(Gone("this row is gone"))?
            .enabled;
        Ok((def, enabled, Some(list)))
    }

    /// The list is still open and the row is still in it. The second value
    /// says whether the row can act.
    fn shown(&self, panel: &str, row: u64) -> Result<(&'static PanelDef, bool)> {
        let (def, enabled, _) = self.shown_list(panel, row)?;
        Ok((def, enabled))
    }

    /// Settle something in the open list. It is recorded only after success.
    pub(crate) fn choose(&mut self, panel: &str, row: u64, deed: Deed) -> Result<()> {
        let (def, enabled) = self.shown(panel, row)?;
        ensure!(enabled, "this row cannot be chosen now");
        let adding = self.panel.adding_zone() && self.mission.scenario_world();
        let deed = if adding {
            let Some(deed) = self.zone_creation(deed)? else {
                return Ok(());
            };
            deed
        } else {
            deed
        };
        let from_map = matches!(deed, Deed::Square(_));
        let mut deed = deed;
        let pickup = panel == super::pickup_rules::PANEL.id && self.mission.scenario_world();
        let safety = panel == crate::safe_mode::PANEL.id && self.mission.scenario_world();
        let move_rule = pickup && matches!(deed, Deed::Act(super::pickup_rules::MOVE))
            || safety && matches!(deed, Deed::Act(crate::safe_mode::MOVE));
        let next_row = if pickup {
            self.panel.scope_pickup_deed(row, &mut deed);
            super::pickup_rules::next_row(&self.mission.world, row, &deed)
        } else if safety {
            self.panel.scope_safe_deed(&mut deed);
            crate::safe_mode::next_row(&self.safe_mode, row, &deed)
        } else if panel == crate::view::diary::ID {
            super::diary::next_row(&self.mission.diary, &self.panel, row, &deed)
        } else {
            row
        };
        let exchange = (panel == super::community::TALK.id)
            .then(|| self.pending_exchange(row))
            .flatten();
        let won = self.mission.world.victory();
        let step = self.perform(def, row, deed)?;
        if self.show_victory(won) {
            return Ok(());
        }
        if step == Step::Changed {
            if move_rule {
                self.change_tab(true)?;
            }
            if let Some(exchange) = exchange {
                // A reply filter belongs to the previous topic only.
                self.panel.filter.clear();
                if self.panel.exchanges.len() == 16 {
                    self.panel.exchanges.remove(0);
                }
                self.panel.exchanges.push(exchange);
            }
        }
        if adding && step.changed() {
            self.panel.pages.clear();
            self.panel.filter.clear();
            self.panel.zone_view.clear_name();
        }
        if matches!(step, Step::Page(_)) {
            if from_map {
                self.panel.pages.clear();
                self.panel.nearby_filters.clear();
                self.panel.row = None;
            } else {
                ensure!(self.panel.pages.len() < PAGE_LIMIT, "too many pages");
                self.panel.row = Some(row).filter(|&row| row != 0);
            }
            self.follow(step);
            return Ok(());
        }
        self.settle_step(panel, next_row, step);
        Ok(())
    }

    /// Open a list and settle one choice in it, from a screen that is not a
    /// list. A row need not be shown, only the deed must be allowed.
    pub(super) fn begin(&mut self, panel: &str, row: u64, deed: Deed) -> Result<()> {
        let def = self.listed(panel)?;
        let before = (self.mode, self.community.clone(), self.panel.clone());
        self.cancel();
        self.mode = Mode::Panel;
        self.panel = PanelMenu {
            id: def.id.into(),
            ..Default::default()
        };
        let won = self.mission.world.victory();
        match self.perform(def, row, deed) {
            Ok(_) if self.show_victory(won) => Ok(()),
            Ok(step) => {
                self.settle_step(panel, row, step);
                Ok(())
            }
            Err(error) => {
                (self.mode, self.community, self.panel) = before;
                Err(error)
            }
        }
    }

    /// Whether the choice ended the invasion. The window about it then takes
    /// the place of every other screen, also after a sacrifice.
    fn show_victory(&mut self, before: Option<Victory>) -> bool {
        self.mission.world.victory() != before
            && self.open_panel(crate::view::victory::PANEL.id).is_ok()
    }

    /// What the list does after a choice that was performed.
    fn settle_step(&mut self, panel: &str, row: u64, step: Step) {
        if let Step::Switch(id) = step {
            let _ = self.open_panel(id);
            return;
        }
        let finished = self.panel().is_none();
        if let Step::Then(after) = step {
            // Settling the choice may have replaced this list with a new
            // question, for example after half an hour of trying to sleep.
            if !finished && self.panel.id == panel && !self.mission.phase.finished() {
                self.cancel();
                self.show_after(after);
                if after == After::Map {
                    self.ask_interrupted();
                }
            }
            return;
        }
        if self.interrupted() {
            self.cancel();
            self.ask_interrupted();
            return;
        }
        if finished
            || step.changed()
                && (self.listed(panel).is_err() || !self.panel.terminal_still_present(self))
        {
            self.cancel();
            return;
        }
        // Keep trying opened a fresh question during settle(). Like BN's
        // new uilist, it starts on Get up instead of the answer just given.
        if step == Step::Changed && panel == super::sleep::PANEL.id && self.panel.id == panel {
            return;
        }
        // A curtain or peephole can also be used from the work list. Only
        // a completed peek sets the viewpoint, never an interrupted job.
        if step == Step::Changed && self.mission.scenario_world() {
            let world = &self.mission.world;
            let edge = world.peeked_edge();
            if let Some(from) = world.peeked().or_else(|| edge.map(|_| world.player())) {
                self.panel = PanelMenu {
                    id: super::look::PANEL.id.into(),
                    ..Default::default()
                };
                self.follow(Step::ChangedSquare { from });
                if let Some(cursor) = &mut self.panel.cursor {
                    cursor.edge = edge;
                }
                return;
            }
        }
        // A finished use leads back to the map, as in BN. The list of a
        // campaign stays open.
        let used = self.mission.scenario_world()
            && self.panel.pages.is_empty()
            && [super::uses::PANEL.id, super::uses::actions::PANEL.id]
                .contains(&self.panel.id.as_str());
        if step == Step::Changed && (used || self.panel.follows_item_choice()) {
            self.cancel();
            return;
        }
        let chosen = Some(row).filter(|&row| row != 0);
        // A text or a square for the whole list must not reach an older row.
        let pending = matches!(
            step,
            Step::Text { .. } | Step::Square { .. } | Step::Area { .. }
        );
        self.panel.row = chosen.or(self.panel.row.filter(|_| !pending));
        let changed = step == Step::Changed;
        if matches!(step, Step::ChangedSquare { .. } | Step::ResetSquare { .. }) {
            self.follow(step);
            // The felled tree asks for a direction with the same axe.
            if super::tool_uses::owns(row) {
                self.panel.row = chosen;
            }
            return;
        }
        self.follow(step);
        let gone = |row| !data::visible(self).contains(&row);
        if changed && self.panel.row.is_some_and(gone) {
            // BN chooses the first reply of each new topic of a talk.
            self.panel.row = (!self.paged_list()).then_some(NO_ROW);
        }
    }

    /// The part that live play and a replay share.
    pub(super) fn perform(&mut self, def: &PanelDef, row: u64, deed: Deed) -> Result<Step> {
        ensure!(deed.valid(), "invalid choice");
        if let Deed::Square(a) | Deed::Area(a, _) = deed {
            let b = if let Deed::Area(_, b) = deed { b } else { a };
            let map = self.mission.world.map();
            ensure!(
                map.at(a).is_some() && map.at(b).is_some(),
                "outside the map"
            );
        }
        if def.id == super::interrupt::PANEL.id {
            if let Some(answered) = self.answer_list(row, &deed) {
                return answered;
            }
        }
        // The reports of the campaign go with the world: a wheel contact
        // without its drive report could not be loaded.
        let earlier = match super::transfer::bags::joins_drop(&self.mission.world, &deed) {
            Some(at) => self.earlier_drop(at),
            None => None,
        };
        let before = (self.mission.clone(), self.report.take(), self.notice.take());
        self.mission.last = None;
        // A choice that takes no time must not show the wounds or the wheel
        // contact of the action before it.
        self.mission.world.clear_action_feedback();
        let step = (def.choose)(self, row, &deed).and_then(|step| {
            self.check(&step)?;
            Ok(step)
        });
        if !step.as_ref().is_ok_and(Step::changed) {
            (self.mission, self.report, self.notice) = before;
            if let Some(Said(answer)) = step.as_ref().err().and_then(|e| e.downcast_ref()) {
                self.notice = Some(Notice::Kept(answer.clone()));
            }
            return step;
        }
        self.join_drop(earlier);
        // Work that goes on after a question has told of itself.
        let told =
            def.id == super::interrupt::PANEL.id && !self.mission.same_work_reports(&before.0);
        if self.report.is_none() && self.mission.last.is_none() && !told {
            // Nothing to say about this change. Old news would mislead.
            self.mission.clear_work_reports();
        }
        let report = self.report.take();
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        let record = Record {
            panel: def.id.into(),
            row,
            deed,
        };
        self.commands.push_str(&record.to_string());
        self.commit_commands();
        self.report = report;
        self.settle()?;
        if self.mission.world.hp() == 0 {
            self.mission.phase = crate::mission::Phase::Dead;
            self.cancel();
        }
        step
    }

    /// Repeat one recorded choice. No list is open afterwards, as after any
    /// other recorded action.
    pub(super) fn replay_record(&mut self, text: &str) -> Result<()> {
        let result = self.replay_choice(text);
        self.replay_stops_wait = false;
        result
    }

    fn replay_choice(&mut self, text: &str) -> Result<()> {
        let (record, rest) = record::read(text).context("invalid record of a list")?;
        ensure!(rest.is_empty(), "invalid record of a list");
        let def = self.listed(&record.panel)?;
        self.cancel();
        let step = self.perform(def, record.row, record.deed)?;
        ensure!(step.changed(), "the recorded choice changed nothing");
        self.finish_inactive_peek();
        Ok(())
    }

    /// Switching tabs never runs the action of the previously selected row.
    fn change_tab(&mut self, forward: bool) -> Result<()> {
        let total = self.panel.tab_count(self);
        ensure!(total > 1, "no other tab");
        let active = self.panel.tab.unwrap_or(0);
        let next = (active + if forward { 1 } else { total - 1 }) % total;
        self.panel.tab = (next != 0).then_some(next);
        self.panel.row = None;
        self.panel.filter.clear();
        self.panel.read = 0;
        Ok(())
    }

    /// BN uilist::scrollby wraps one step at either end and skips disabled
    /// entries. Start at the displayed row, even after a filter or a click
    /// on a disabled action to read its explanation.
    fn cycle_uilist_choice(&mut self, down: bool) -> bool {
        let Some(list) = data::current(self, Language::default()) else {
            return false;
        };
        let rows = &list.rows;
        // A wound report or tutorial article is read-only. The separate
        // yes/no prompt must also keep its default No at the lower edge.
        let report = self.panel.examined_npc().is_some()
            && (list.passage.is_some()
                || self.panel.pages.len() == 2 && rows.iter().all(|r| r.shortcut.is_none()));
        let confirmation = matches!(rows.as_slice(), [yes, no] if yes.shortcut == Some('y') && no.shortcut == Some('n'));
        if report || confirmation {
            return false;
        }
        let next = match rows.iter().position(|row| row.selected) {
            Some(i) if down => rows[i + 1..].iter().chain(&rows[..=i]).find(|r| r.enabled),
            Some(i) => rows[i..].iter().chain(&rows[..i]).rfind(|r| r.enabled),
            None => rows.iter().find(|r| r.enabled),
        };
        if let Some(row) = next {
            self.panel.row = Some(row.id);
        }
        true
    }

    /// Return the visible enabled row whose displayed shortcut matches `key`
    /// while no text editor or map cursor is active.
    pub(in crate::controls) fn panel_shortcut(
        &self,
        key: char,
    ) -> Option<crate::view::panels::PanelRow> {
        let menu = self.panel()?;
        if menu.edit.is_some() || menu.cursor.is_some() {
            return None;
        }
        data::current(self, Language::default())?
            .rows
            .into_iter()
            .find(|row| row.enabled && row.shortcut == Some(key))
    }

    pub(super) fn panel_key(&mut self, key: char) -> Result<()> {
        if self.panel.edit.is_some() {
            return self.edit_key(key);
        }
        if let Some(cursor) = self.panel.cursor {
            return self.cursor_key(cursor, key);
        }
        if self.panel.id == super::layers::PANEL.id
            && self.mission.scenario_world()
            && matches!(key, 'j' | 'k' | 'w' | 's' | '\u{1b}')
        {
            return self.layer_key(key);
        }
        if self.panel.id == super::look::PANEL.id && self.panel.return_look.is_some() {
            if matches!(key, '.' | '\u{1b}') {
                self.panel.cursor = self.panel.return_look.take();
                self.panel.row = None;
            } else {
                let index = "cft".find(key).context("choose a description")?;
                self.panel.row = Some(super::look::Key::Text(index as u16).id());
            }
            return Ok(());
        }
        if let Some(row) = self.vehicle_controls_shortcut(key) {
            return self.pick(super::vehicles::CONTROLS.id, row.id, '.');
        }
        match key {
            '\u{1b}' if self.panel.aside.is_some() => return self.dialogue_aside(0, 'x'),
            '\u{1b}' if self.panel.dispose.is_some() => self.leave_disposal()?,
            '\u{1b}' if self.panel.issuing_temporary_orders() => {
                return self.finish_temporary_orders()
            }
            '\u{1b}' if self.panel.escape_closes_npc_menu() => self.cancel(),
            '\u{1b}' if self.panel.ejection_pair().is_some() => return self.cancel_ejection(),
            '\u{1b}' if self.panel.follows_item_choice() => self.cancel(),
            // The page of a single use has no list of BN behind it.
            '\u{1b}'
                if self.mission.scenario_world()
                    && self.panel.id == super::uses::PANEL.id
                    && self.panel.pages.len() == 1 =>
            {
                self.cancel()
            }
            '\u{1b}' if self.panel.edge_vehicle_page().is_some() => self.cancel(),
            '\u{1b}' if self.cancel_interior_menu() => return Ok(()),
            '\u{1b}' if self.cancel_fireplace_menu() => return Ok(()),
            '\u{1b}' if self.cancel_portal_menu() => return Ok(()),
            '\u{1b}' => match self.panel.pages.pop() {
                Some(page)
                    if matches!(
                        self.panel.id.as_str(),
                        "look"
                            | "examine"
                            | "jump"
                            | "terminal"
                            | "vehicle-devices"
                            | "vehicle-inspection"
                    ) && page.row == NO_ROW
                        && self.panel.pages.is_empty() =>
                {
                    self.close_or_restore_nearby();
                }
                Some(page) => {
                    self.panel.row = Some(page.row).filter(|&row| row != NO_ROW);
                    if self.panel.id == super::look::LIST_ITEMS.id {
                        self.panel.filter = self.panel.nearby_filters.pop().unwrap_or_default();
                    } else if self.panel.transfer.is_none() {
                        self.panel.filter.clear();
                    }
                    self.panel.read = 0;
                }
                None if self.panel.return_look.is_some() => {
                    let cursor = self.panel.return_look;
                    self.open_panel(super::look::PANEL.id)?;
                    self.panel.cursor = cursor;
                }
                // BN treats Escape as Get up, even when a filter hides it.
                // Use the same choice so saves and replays also end the attempt.
                None if self.panel.id == super::sleep::PANEL.id => {
                    return self.choose(
                        super::sleep::PANEL.id,
                        super::sleep::GET_UP,
                        Deed::Act('.'),
                    );
                }
                None => self.cancel(),
            },
            '/' => {
                if let Some(panes) = &mut self.panel.transfer {
                    ensure!(self.panel.pages.is_empty(), "close item details first");
                    panes.before_filter = Some(self.panel.filter.clone());
                } else if self.panel.id == super::look::LIST_ITEMS.id
                    && !self.panel.filter.is_empty()
                {
                    self.panel.nearby_before_filter = Some(self.panel.filter.clone());
                }
                self.panel.edit = Some(Edit {
                    field: FILTER.into(),
                    label: ["검색".into(), "Filter".into()],
                    text: self.panel.filter.clone(),
                    limit: FILTER_LIMIT,
                });
            }
            '0'..='9'
                if self.panel.id == super::bn::FIRE.id || self.panel.ejection_pair().is_some() =>
            {
                // Record the physical row and the same deed as Enter.
                let list = data::current(self, Language::default()).context("no open list")?;
                let choice = list
                    .rows
                    .iter()
                    .find(|row| row.shortcut == Some(key))
                    .context("no such choice in this list")?;
                return self.pick(list.id, choice.id, '.');
            }
            'w' if self.examine_fixture_available() => {
                return self.pick(super::look::EXAMINE.id, NO_ROW, key);
            }
            '+' | '-' if self.panel.id == super::look::LIST_ITEMS.id => {
                return self.pick(super::look::LIST_ITEMS.id, NO_ROW, key);
            }
            'k' | 'w' | 'j' | 's' => {
                let down = matches!(key, 'j' | 's');
                if (self.panel.id == super::look::EXAMINE.id
                    || self.panel.id == super::bn::CHAT.id
                    || self.panel.ejection_pair().is_some())
                    && self.cycle_uilist_choice(down)
                {
                    return Ok(());
                }
                let (ids, row) = data::visible_choice(self);
                let index = ids.iter().position(|&id| Some(id) == row);
                let dialogue = self.panel.id == super::community::TALK.id
                    && self.mission.scenario_world()
                    && self.paged_list();
                let wrap = dialogue
                    || self.panel.id == super::look::LIST_ITEMS.id && self.panel.pages.is_empty();
                // Without a chosen row, the first move chooses the first one.
                // On a terminal, Down skips the disabled title so login moves
                // straight to an enabled command when one exists (#467).
                let next_row =
                    if self.panel.id == super::console::PANEL.id && down && index.is_none() {
                        data::current(self, Language::default())
                            .and_then(|list| {
                                list.rows
                                    .iter()
                                    .find(|r| r.enabled && ids.contains(&r.id))
                                    .map(|r| r.id)
                            })
                            .or_else(|| ids.first().copied())
                    } else {
                        let next = index.map_or(0, |index| {
                            if wrap && down && index + 1 == ids.len() {
                                0
                            } else if wrap && !down && index == 0 {
                                ids.len() - 1
                            } else if down {
                                (index + 1).min(ids.len().saturating_sub(1))
                            } else {
                                index.saturating_sub(1)
                            }
                        });
                        ids.get(next).copied()
                    };
                self.panel.row = next_row;
            }
            '~' if self.panel.id == crate::safe_mode::PANEL.id => {
                return self.pick(
                    crate::safe_mode::PANEL.id,
                    NO_ROW,
                    crate::safe_mode::DEFAULTS,
                );
            }
            '[' | ']' if self.panel.can_change_tab(self) => return self.change_tab(key == ']'),
            '[' | ']' => {
                let row = data::page_row(self, key == ']').context("this list has no pages")?;
                self.panel.row = Some(row);
            }
            '<' | '>'
                if self.panel.id == super::look::LIST_ITEMS.id && self.panel.pages.is_empty() =>
            {
                if let Some(list) = data::current(self, Language::default()) {
                    if let Some(row) = list.nearby_locations[usize::from(key == '>')] {
                        self.panel.row = Some(row);
                        self.panel.read = 0;
                    }
                }
            }
            '<' | '>' => {
                let last = data::last_read(self).context("this list has no text")?;
                self.panel.read = if key == '>' {
                    self.panel.read.min(last).saturating_add(1).min(last)
                } else {
                    self.panel.read.min(last).saturating_sub(1)
                };
            }
            key if self.panel.id == super::debug_menu::PANEL.id && action_letter(key) => {
                if let Some(row) = data::current(self, Language::default()).and_then(|list| {
                    list.rows
                        .into_iter()
                        .find(|r| r.enabled && r.shortcut == Some(key))
                }) {
                    return self.pick(super::debug_menu::PANEL.id, row.id, '.');
                }
                let row = data::selected(self).unwrap_or(0);
                let id = self.panel.id.clone();
                return self.pick(&id, row, key);
            }
            key if action_letter(key) || key == 'p' && self.panel.id == super::look::EXAMINE.id => {
                let row = data::selected(self).unwrap_or(0);
                let id = self.panel.id.clone();
                return self.pick(&id, row, key);
            }
            _ => bail!("no such action in this list"),
        }
        Ok(())
    }

    /// BN uilist::filterlist keeps the enabled selection or looks forward
    /// from its old position, then falls back to the first remaining row.
    /// Do this on submit only. A later tap can still show a disabled reason.
    fn finish_uilist_filter(&mut self) {
        let Some(def) = self.open_list() else {
            return;
        };
        let visible = data::visible(self);
        let shown: std::collections::BTreeSet<_> = visible.iter().copied().collect();
        let list = (def.content)(self, &self.panel, Language::default());
        let start = list
            .rows
            .iter()
            .position(|r| Some(r.id) == self.panel.row)
            .unwrap_or(0);
        self.panel.row = list.rows[start..]
            .iter()
            .find(|r| r.enabled && shown.contains(&r.id))
            .map(|r| r.id)
            .or_else(|| visible.first().copied());
    }

    fn edit_key(&mut self, key: char) -> Result<()> {
        let menu = &mut self.panel;
        let edit = menu.edit.as_mut().context("no text field is open")?;
        let filter = edit.is_filter();
        match key {
            '\u{1b}' if edit.field.ends_with(LOOKED) => {
                self.cancel();
                return Ok(());
            }
            // BN has no list behind the question of a used item.
            '\u{1b}'
                if !filter && self.mission.scenario_world() && menu.id == super::uses::PANEL.id =>
            {
                self.cancel();
                return Ok(());
            }
            '\u{1b}' => {
                menu.edit = None;
                if filter {
                    menu.filter = menu
                        .transfer
                        .as_mut()
                        .and_then(|p| p.before_filter.take())
                        .or_else(|| menu.nearby_before_filter.take())
                        .unwrap_or_default();
                }
                return Ok(());
            }
            '\u{15}' if menu.id == super::look::LIST_ITEMS.id => edit.text.clear(),
            '\n' if filter => {
                menu.nearby_before_filter = None;
                if let Some(panes) = &mut menu.transfer {
                    panes.before_filter = None;
                }
                menu.edit = None;
                if menu.id == super::look::EXAMINE.id || menu.id == super::bn::CHAT.id {
                    self.finish_uilist_filter();
                }
                return Ok(());
            }
            '\n' if menu.dispose.is_some() => {
                let text = edit.text.clone();
                return self.dispose_amount(&text);
            }
            '\n' if menu.id == super::look::LIST_ITEMS.id => {
                let priority = Priority::field(&edit.field).context("unknown priority field")?;
                priority.commit(&mut self.scenario_controls, &edit.text);
                menu.edit = None;
                menu.read = 0;
                return Ok(());
            }
            '\n' => {
                let looked = edit.field.strip_suffix(LOOKED);
                let deed = Deed::Text {
                    field: looked.unwrap_or(&edit.field).into(),
                    text: edit.text.clone(),
                };
                let looked = looked.is_some();
                let (id, row) = (menu.id.clone(), menu.row.unwrap_or(0));
                // A refused text stays open, so the player can correct it.
                let result = if menu.transfer.is_some() {
                    self.transfer_entry(row, deed)
                } else {
                    self.choose(&id, row, deed)
                };
                if looked && result.is_ok() && self.panel().is_some_and(|m| m.edit.is_none()) {
                    self.cancel();
                }
                // A choice that says why keeps its own words.
                if result.as_ref().is_err_and(|error| !error.is::<Said>()) {
                    self.notice = Some(Notice::Kept(Message::new(
                        Tone::Warn,
                        "이 값은 받을 수 없습니다. 고쳐 쓰세요.",
                        "That entry is not accepted. Change it.",
                    )));
                }
                return result;
            }
            '\u{8}' => {
                edit.text.pop();
            }
            key => {
                ensure!(
                    !crate::view::screen::unprintable(key),
                    "control characters are not text"
                );
                ensure!(
                    edit.text.len() + key.len_utf8() <= edit.limit
                        && edit
                            .char_limit()
                            .map_or(true, |limit| edit.text.chars().count() < limit),
                    "this text is full"
                );
                edit.text.push(key);
            }
        }
        if filter {
            menu.filter.clone_from(&edit.text);
        }
        Ok(())
    }

    fn cursor_key(&mut self, cursor: MapCursor, key: char) -> Result<()> {
        let MapCursor {
            at,
            area,
            anchor,
            edge,
            ..
        } = cursor;
        if self.choosing_adjacent() {
            return self.adjacent_key(key);
        }
        if self.sheet_cursor().is_some() {
            let extended = self.look_cursor().is_some();
            if let Some(row) = self.vehicle_controls_shortcut(key) {
                return self.pick(super::vehicles::CONTROLS.id, row.id, '.');
            }
            match key {
                '0' => {
                    let world = &self.mission.world;
                    self.panel.cursor = Some(MapCursor {
                        at: world.peeked().unwrap_or_else(|| world.player()),
                        edge: world.peeked_edge(),
                        dz: 0,
                        ..cursor
                    });
                    return Ok(());
                }
                '<' | '>' if extended => {
                    let z = self.mission.world.elevation();
                    let step = if key == '<' { 1 } else { -1 };
                    let floor = (z + cursor.dz + step).clamp(-10, 10);
                    self.panel.cursor = Some(MapCursor {
                        dz: floor - z,
                        ..cursor
                    });
                    return Ok(());
                }
                'f' => {
                    self.panel.cursor = Some(MapCursor {
                        fast: !cursor.fast,
                        ..cursor
                    });
                    return Ok(());
                }
                'v' if extended && self.panel.pages.is_empty() => {
                    if self.panel.return_nearby.is_some() {
                        self.close_or_restore_nearby();
                        return Ok(());
                    }
                    return self.open_panel_with_return(super::look::LIST_ITEMS.id, Some(cursor));
                }
                // A remote floor has no local square for the normal details
                // page. Enter uses the same filtered subjects as e.
                'e' | '.' if key == 'e' || cursor.dz != 0 => {
                    self.panel = PanelMenu {
                        id: super::look::PANEL.id.into(),
                        return_look: Some(cursor),
                        return_nearby: self.panel.return_nearby.take(),
                        ..Default::default()
                    };
                    return Ok(());
                }
                _ => {}
            }
        }
        if key == 't' && self.panel.id == super::turrets::PANEL.id {
            self.panel.cursor = Some(MapCursor {
                other_lines: !cursor.other_lines,
                ..cursor
            });
            return Ok(());
        }
        if let Some(dir) = direction_for_key(key) {
            let next = cursor.scroll(self, at, dir, |p| self.mission.world.map().at(p).is_some());
            return self.move_cursor(next);
        }
        if let ('.', Some(point)) = (key, edge) {
            ensure!(self.look_cursor().is_some(), "not a look cursor");
            self.panel.pages.clear();
            self.panel.row = None;
            self.follow(Step::Page(super::look::Key::EdgeSquare(point).id()));
            return Ok(());
        }
        match (key, anchor) {
            ('\u{1b}', _) if self.panel.id == "look" && self.panel.pages.is_empty() => {
                self.close_or_restore_nearby();
            }
            ('\u{1b}', _) => {
                self.panel.cursor = None;
                self.panel.zone_view.clear_name();
            }
            ('v', None) if self.panel.id == "look" && self.panel.pages.is_empty() => {
                self.panel.cursor = None;
            }
            ('.', None) if area => {
                self.panel.cursor = Some(MapCursor {
                    anchor: Some(at),
                    ..cursor
                });
            }
            ('.', _) => {
                let deed = anchor.map_or(Deed::Square(at), |from| {
                    let corner = |pick: fn(u16, u16) -> u16| Point {
                        x: pick(from.x, at.x),
                        y: pick(from.y, at.y),
                    };
                    Deed::Area(corner(u16::min), corner(u16::max))
                });
                let (id, row) = (self.panel.id.clone(), self.panel.row.unwrap_or(0));
                return self.choose(&id, row, deed);
            }
            _ => bail!("move the cursor and confirm the square"),
        }
        Ok(())
    }

    /// A map of BN, drawn here or loaded from its save, has the look window.
    fn has_look_window(&self) -> bool {
        self.mission.scenario_world() || self.mission.bn_world().is_some()
    }

    /// The square that the look window describes. An imported map has no
    /// extended window, so its cursor stays on the local squares.
    pub(crate) fn sheet_cursor(&self) -> Option<MapCursor> {
        let menu = self.panel()?;
        let cursor = menu.cursor?;
        (menu.id == super::look::PANEL.id && !cursor.area && self.has_look_window())
            .then_some(cursor)
    }

    /// Only the read-only look screen can inspect the extended window.
    /// Aiming, selecting zones and adjacent actions require a local square.
    pub(crate) fn look_cursor(&self) -> Option<MapCursor> {
        self.sheet_cursor()
            .filter(|_| self.mission.scenario_world())
    }

    pub(crate) fn move_look_cursor(&mut self, at: Point) -> Result<()> {
        use crate::view::scene::MapWindow;
        let mut cursor = self.look_cursor().context("no look cursor")?;
        let window = MapWindow::for_mission(&self.mission).context("missing view")?;
        ensure!(window.contains(at, &self.mission), "outside the view");
        if let Some(local) = window.local(at, &self.mission) {
            return self.move_cursor(local);
        }
        cursor.edge = Some(window.relative(at).context("outside the view")?);
        self.panel.cursor = Some(cursor);
        Ok(())
    }

    /// Put the cursor of the open list on a square. This takes no time.
    pub(crate) fn move_cursor(&mut self, at: Point) -> Result<()> {
        ensure!(
            self.mission.world.map().at(at).is_some(),
            "target outside the map"
        );
        self.map_cursor().context("no cursor on the map")?;
        ensure!(!self.choosing_adjacent(), "choose a direction");
        if let Some(cursor) = &mut self.panel.cursor {
            cursor.at = at;
            cursor.edge = None;
        }
        Ok(())
    }
}

impl Deed {
    /// Only what the record can hold. The list checks the meaning.
    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Act(key) => action_letter(*key),
            Self::Text { field, text } => plain_name(field) && plain_text(text, TEXT_LIMIT),
            Self::Square(_) => true,
            Self::Area(a, b) => a.x <= b.x && a.y <= b.y,
        }
    }
}
