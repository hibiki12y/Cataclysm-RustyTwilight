//! A list as data and the one painter that turns it into text rows. A list
//! has no Mode, text panel or drawing branch of its own.
use std::{borrow::Cow, collections::BTreeSet, ops::Range};

use serde::Serialize;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{
    actions::{key_name, ActionItem},
    fit_name,
    marks::{Mark, Shape, Tone},
    screen::{plain, unprintable, Line, Row, Span},
    Language, View, AMBER, DANGER, DIM, MINT, PALE,
};
use crate::{
    client::{Command, Input},
    controls::{
        look::Priority,
        panels::{action_letter, NO_ROW, SELECT},
        MapCursor, Mode, PanelDef, PanelMenu, Session,
    },
    mission::Mission,
    translate::{strip_markup, Tongue},
};
use crt_core::Point;

/// A list gives its title, rows, actions and marks. [`current`] adds the
/// selection, the commands, the filter and the text field.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ListPanel {
    pub id: &'static str,
    pub title: String,
    /// A resident's YESNO warning has two horizontal buttons and no filter.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub npc_confirmation: bool,
    /// A direction answers the question of a used item at once.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub direction: bool,
    /// What Esc answers here, if it does more than go back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub escape: Option<&'static str>,
    /// The row that says No, where the list starts and which Esc chooses.
    #[serde(skip)]
    refusal: Option<u64>,
    /// A tab strip that the browser can navigate with the list's actions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tabs: Option<ListTabs>,
    /// A selected V row can be shown on the map beside the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nearby: Option<super::look::NearbyPreview>,
    /// Live previous and next representatives of the selected V item.
    /// Clients send only the current row and direction, never a destination.
    #[serde(skip)]
    pub nearby_locations: [Option<u64>; 2],
    /// The blueprint belongs only to the vehicle opened through Examine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vehicle_plan: Option<crate::controls::VehiclePlan>,
    /// The inactive pane is a preview. Only active physical rows have commands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer: Option<super::transfer::TransferView>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub filter: String,
    /// Read-only choices while a web player edits an examination filter.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    filter_choices: Vec<FilterChoice>,
    pub rows: Vec<PanelRow>,
    pub actions: Vec<ActionItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<EditView>,
    /// Squares that the player chose or knows, such as those of a zone.
    pub marks: Vec<Mark>,
    /// Stands in place of the rows when the filter leaves none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub empty: Option<String>,
    /// A text above the rows. A list that has one wraps its rows and divides
    /// them into pages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passage: Option<Passage>,
    /// Figures under the rows, such as the total morale.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub foot: Vec<super::look::sheet::SheetLine>,
    /// A column beside the rows that stays the same for every choice.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub side: Vec<super::look::sheet::SheetLine>,
    /// Whether the option that this manager works for is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switched: Option<bool>,
    /// Actions that stand for the whole list, whatever row is chosen.
    #[serde(skip)]
    pub whole: Vec<char>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ListTabs {
    pub labels: Vec<&'static str>,
    pub active: usize,
}

impl ListTabs {
    fn heading(&self) -> String {
        self.labels
            .iter()
            .enumerate()
            .map(|(i, &label)| {
                if i == self.active {
                    format!("[{label}]")
                } else {
                    label.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("  ")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct Passage {
    pub paragraphs: Vec<String>,
    /// The same text with BN's marks for colours and keys, for the browser.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marked: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<DialogueLine>,
    /// How often the player read on.
    pub read: u16,
    /// What "line of the text" and "page" are called: 대사 and 쪽.
    pub words: [String; 2],
    /// The rows of each page. [`current`] works them out for the smallest
    /// screen, so they are the same everywhere.
    pub pages: Vec<Range<usize>>,
    /// Lines of the rows area on the smallest screen.
    pub height: usize,
    /// The largest useful value of `read`.
    pub last: u16,
}

impl Passage {
    /// Each line is a paragraph, because the screens drop line breaks. An
    /// empty line stays, as in the text of a `uilist`.
    /// The text may hold the marks of BN for colours, which only the browser
    /// draws.
    pub(crate) fn marked(language: Language, text: &str) -> Self {
        let plain = strip_markup(text);
        let marked = matches!(plain, Cow::Owned(_));
        Self {
            paragraphs: plain.lines().map(str::to_owned).collect(),
            marked: text.lines().filter(|_| marked).map(str::to_owned).collect(),
            words: [
                language.text("줄", "line").to_owned(),
                language.text("쪽", "page").to_owned(),
            ],
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct DialogueLine {
    pub speech: String,
    pub reply: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct PanelRow {
    #[serde(serialize_with = "crate::client::row_id::serialize")]
    pub id: u64,
    pub cells: Vec<String>,
    /// A direct choice in the examine dialog, independent of row order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<char>,
    pub detail: String,
    pub enabled: bool,
    pub selected: bool,
    /// An informational result may be coloured without requiring confirmation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    /// Only the rank is public to the item list. The matching query stays
    /// in the survivor's preferences until its own editor is opened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// Coloured text under the row, for a list that BN shows as one text.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<super::look::sheet::SheetLine>,
    /// Needs a second thought: Enter does not choose it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub danger: bool,
    /// Move the cursor here. On the chosen row it confirms like Enter.
    pub command: Command,
    /// Words that the filter finds although no row shows them, such as ids.
    #[serde(skip)]
    pub terms: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct EditView {
    pub editor: String,
    pub label: String,
    pub text: String,
    /// Maximum encoded UTF-8 length.
    pub limit: usize,
    /// Maximum Unicode scalar count, when the editor limits characters too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub char_limit: Option<usize>,
}

/// The browser may narrow or widen a query locally, including after an
/// empty result. It cannot choose an action until the server accepts it.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct FilterChoice {
    #[serde(serialize_with = "crate::client::row_id::serialize")]
    id: u64,
    cells: Vec<String>,
    shortcut: Option<char>,
    detail: String,
    enabled: bool,
    selected: bool,
    labels: BTreeSet<String>,
}

impl ListPanel {
    pub fn new(id: &'static str, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            npc_confirmation: false,
            escape: None,
            refusal: None,
            direction: false,
            tabs: None,
            nearby: None,
            nearby_locations: [None; 2],
            vehicle_plan: None,
            transfer: None,
            filter: String::new(),
            filter_choices: Vec::new(),
            rows: Vec::new(),
            actions: Vec::new(),
            edit: None,
            marks: Vec::new(),
            empty: None,
            passage: None,
            foot: Vec::new(),
            side: Vec::new(),
            switched: None,
            whole: Vec::new(),
        }
    }

    /// Ask like BN `query_yn`: the list starts on the row `no`, Esc answers
    /// with it, and the hint beside Esc says so. BN's Lua `ui.query_yn` starts
    /// on Yes, so a question of it must not call this.
    pub fn query_yn(&mut self, no: u64, language: Language) {
        self.refusal = Some(no);
        self.escape = Some(language.text("아니오", "No"));
    }

    /// Offer an action that ignores the chosen row, such as leaving.
    pub fn whole_action(&mut self, key: char, label: impl Into<String>) {
        self.action(key, label);
        self.whole.push(key);
    }

    pub(crate) fn tab_actions(&mut self, language: Language) {
        self.whole_action('b', language.text("이전 탭", "Previous tab"));
        self.whole_action('t', language.text("다음 탭", "Next tab"));
    }

    pub(crate) fn show_tabs(
        &mut self,
        names: &[(&'static str, &'static str)],
        active: usize,
        language: Language,
    ) {
        let labels: Vec<_> = names
            .iter()
            .map(|&(ko, en)| language.text(ko, en))
            .collect();
        let tabs = ListTabs { labels, active };
        self.title = tabs.heading();
        self.tabs = Some(tabs);
        self.tab_actions(language);
    }

    /// Offer an action with one of the letters of `action_letter`. Enter
    /// sends '.', which is also what a click on the chosen row does.
    pub fn action(&mut self, key: char, label: impl Into<String>) {
        debug_assert!(
            action_letter(key)
                || self.id == "talk" && crate::controls::community::Aside::key(key).is_some()
                || matches!(key, '<' | '>' | 'T' | 'r' | '+' | '-')
                    && self.id == crate::controls::look::LIST_ITEMS.id
                || matches!(key, 'r' | 's' | 'w' | 'p' | '<' | '>')
                    && self.id == "vehicle-inspection"
                || matches!(key, 'p' | 'w' | 'T' | 'G')
                    && self.id == crate::controls::look::EXAMINE.id,
            "{key:?} cannot name an action"
        );
        self.actions.push(ActionItem {
            key: Some(key),
            label: label.into(),
            pick: Command::Key { key },
        });
    }
}

impl PanelRow {
    pub fn new<T: Into<String>>(id: u64, cells: impl IntoIterator<Item = T>) -> Self {
        debug_assert!(id != 0, "row 0 stands for the whole list");
        Self {
            id,
            cells: cells.into_iter().map(Into::into).collect(),
            shortcut: None,
            detail: String::new(),
            enabled: true,
            selected: false,
            tone: None,
            priority: None,
            lines: Vec::new(),
            danger: false,
            command: Command::Stop {},
            terms: Vec::new(),
        }
    }
}

/// One panel build shared by `Snapshot`, `Screen`, `actions`, `scrollable`,
/// and `marks` so `(def.content)` runs once per input instead of five times.
pub(crate) struct PreparedPanel {
    pub list: Option<ListPanel>,
    pub marks: Vec<Mark>,
    pub has_rows: bool,
}

impl PreparedPanel {
    pub(crate) fn new(game: &Session, language: Language) -> Self {
        Self::with_edges(game, language, None)
    }

    pub(super) fn with_edges(
        game: &Session,
        language: Language,
        edges: Option<super::look::VisibleEdges>,
    ) -> Self {
        let cursor_marks = selection_marks(game);
        let (Some(menu), Some(def)) = (game.panel(), game.open_list()) else {
            return Self {
                list: None,
                marks: cursor_marks,
                has_rows: false,
            };
        };
        let (mut list, found, prebuilt_both, adjusted_menu) =
            build_panel_with_edges(def, game, menu, language, edges);
        let has_rows = !list.rows.is_empty();
        let mut marks = list.marks.clone();
        marks.extend(cursor_marks);
        let active_menu = adjusted_menu.as_ref().unwrap_or(menu);
        finalize_list(
            &mut list,
            def,
            game,
            menu,
            active_menu,
            language,
            found.as_ref(),
            prebuilt_both,
        );
        if edges.is_some()
            && def.id == crate::controls::look::EXAMINE.id
            && menu.edit.as_ref().is_some_and(|edit| edit.is_filter())
            && menu.cursor.is_none()
            && game.mission.scenario_world()
            && !list.npc_confirmation
            && list.passage.is_none()
        {
            list.filter_choices = examine_choices(def, game, menu, language);
        }
        Self {
            list: Some(list),
            marks,
            has_rows,
        }
    }
}

/// Use the same unfiltered order and translations as matched_ids and
/// finish_uilist_filter. Do not offer the location or detail as search text.
fn examine_choices(
    def: &PanelDef,
    game: &Session,
    menu: &PanelMenu,
    language: Language,
) -> Vec<FilterChoice> {
    let mut display = (def.content)(game, menu, language);
    if !display.rows.iter().any(|r| r.shortcut.is_some())
        || matches!(display.rows.as_slice(), [yes, no] if yes.shortcut == Some('y') && no.shortcut == Some('n'))
    {
        return Vec::new();
    }
    tidy(&mut display);
    let translations = [Language::Ko, Language::En, Tongue::message_korean()]
        .map(|lang| (def.content)(game, menu, lang));
    display
        .rows
        .into_iter()
        .map(|row| {
            let labels = translations
                .iter()
                .filter_map(|list| list.rows.iter().find(|r| r.id == row.id)?.cells.first())
                .cloned()
                .collect();
            FilterChoice {
                id: row.id,
                cells: row.cells,
                shortcut: row.shortcut,
                detail: row.detail,
                enabled: row.enabled,
                selected: menu.row == Some(row.id),
                labels,
            }
        })
        .collect()
}

/// The cursor and any observers must agree on the reachable rows regardless
/// of the displayed language.
fn matched_ids<const N: usize>(lists: [&ListPanel; N], wanted: &str) -> BTreeSet<u64> {
    let examine = lists.first().is_some_and(|list| list.id == "examine");
    let exact = (examine && wanted.starts_with('"') && wanted.ends_with('"'))
        .then(|| wanted.replace('"', ""));
    let wanted = wanted.to_lowercase();
    let matches = |row: &&PanelRow| {
        // BN uilist searches the entry text. A shared location such as
        // "window with closed curtains" must never match both actions.
        if examine {
            return row.cells.first().is_some_and(|label| match &exact {
                Some(text) => label == text,
                None => label.to_lowercase().contains(&wanted),
            });
        }
        row.cells
            .iter()
            .chain([&row.detail])
            .chain(&row.terms)
            .any(|text| text.to_lowercase().contains(&wanted))
    };
    lists
        .into_iter()
        .flat_map(|list| list.rows.iter().filter(matches))
        .map(|row| row.id)
        .collect()
}

fn kept_row_id(menu: &PanelMenu, list: &ListPanel) -> u64 {
    if menu.row == Some(NO_ROW) {
        return NO_ROW;
    }
    let ids = list.rows.iter().map(|row| row.id);
    chosen(menu.row, list.refusal, ids).unwrap_or(0)
}

fn filtered_panel(
    def: &PanelDef,
    game: &Session,
    menu: &PanelMenu,
    language: Language,
    found: Option<&BTreeSet<u64>>,
) -> ListPanel {
    let mut list = (def.content)(game, menu, language);
    if let Some(found) = found {
        list.rows.retain(|row| found.contains(&row.id));
    }
    list
}

type PanelBuild = (
    ListPanel,
    Option<BTreeSet<u64>>,
    Option<[ListPanel; 2]>,
    Option<PanelMenu>,
);

/// Build the filtered rows once, reusing the `Ko`/`En` lists produced for
/// filtering so paged dialogues never re-run `matches()` or `(def.content)`.
fn build_panel(def: &PanelDef, game: &Session, menu: &PanelMenu, language: Language) -> PanelBuild {
    build_panel_with_edges(def, game, menu, language, None)
}

/// A web snapshot already knows what is visible across the boundary. Reuse
/// that answer even when a filter needs both languages or changes selection.
fn build_panel_with_edges(
    def: &PanelDef,
    game: &Session,
    menu: &PanelMenu,
    language: Language,
    edges: Option<super::look::VisibleEdges>,
) -> PanelBuild {
    let content = |menu: &PanelMenu, language| {
        if let Some(edges) = edges {
            if def.id == crate::controls::look::LIST_ITEMS.id {
                return crate::controls::look::nearby_with_edges(game, menu, language, edges);
            }
            if def.id == crate::controls::look::PANEL.id {
                return super::look::list_with_edges(game, menu, language, edges);
            }
        }
        (def.content)(game, menu, language)
    };
    // The rows below a text field help to type. The filter must not hide them.
    if menu.edit.as_ref().is_some_and(|edit| !edit.is_filter())
        && def.id != crate::controls::look::LIST_ITEMS.id
    {
        return (content(menu, language), None, None, None);
    }
    // The two transfer panes apply the same BN expression matcher as inventory.
    let wanted = if menu.transfer.is_some() {
        ""
    } else {
        menu.filter.trim()
    };
    if wanted.is_empty() {
        let mut list = content(menu, language);
        let row = kept_row_id(menu, &list);
        let adjusted = (menu.row != Some(row)).then(|| PanelMenu {
            row: Some(row),
            ..menu.clone()
        });
        if let Some(adjusted) = &adjusted {
            list = content(adjusted, language);
        }
        return (list, None, None, adjusted);
    }
    let mut ko = content(menu, Language::Ko);
    let mut en = content(menu, Language::En);
    // Keep both original vocabularies. A scenario and an imported world can
    // also show Korean names from the bundled table, including custom labels
    // and item states resolved by the same row builder that the player sees.
    // A Korean name may also contain an ASCII model number, such as M70.
    let found = if let Some(ids) = crate::controls::look::item_expression(game, &en, wanted) {
        ids
    } else {
        let korean = Tongue::message_korean();
        if game.mission.scenario_world()
            || game.mission.imported_world()
            || korean != Tongue::bundled_korean()
        {
            let localized = content(menu, korean);
            matched_ids([&ko, &en, &localized], wanted)
        } else {
            matched_ids([&ko, &en], wanted)
        }
    };
    let filtered = |menu, language| {
        let mut list = content(menu, language);
        list.rows.retain(|row| found.contains(&row.id));
        list
    };
    ko.rows.retain(|row| found.contains(&row.id));
    en.rows.retain(|row| found.contains(&row.id));
    let row = kept_row_id(menu, &ko);
    let adjusted = (menu.row != Some(row)).then(|| PanelMenu {
        row: Some(row),
        ..menu.clone()
    });
    if let Some(adjusted) = &adjusted {
        ko = filtered(adjusted, Language::Ko);
        en = filtered(adjusted, Language::En);
    }
    let active = adjusted.as_ref().unwrap_or(menu);
    let (list, both) = if ko.passage.is_some() {
        let list = match language {
            Language::Ko => ko.clone(),
            Language::En => en.clone(),
            Language::Loaded(_) => filtered(active, language),
        };
        (list, Some([ko, en]))
    } else {
        let list = match language {
            Language::Ko => ko,
            Language::En => en,
            Language::Loaded(_) => filtered(active, language),
        };
        (list, None)
    };
    // When `passage` is absent, `ko`/`en` was moved into `list` above.
    (list, Some(found), both, adjusted)
}

/// The rows of a list that the filter leaves. The list sees the row under
/// the cursor, or 0 when there is none, so its actions and marks fit it.
fn content(game: &Session, language: Language) -> Option<ListPanel> {
    let (menu, def) = (game.panel()?, game.open_list()?);
    Some(build_panel(def, game, menu, language).0)
}

/// The ids of the shown rows from top to bottom.
pub(crate) fn visible(game: &Session) -> Vec<u64> {
    content(game, Language::default())
        .map(|list| list.rows.iter().map(|row| row.id).collect())
        .unwrap_or_default()
}

/// Pick the chosen row id from an already-computed list of visible ids.
pub(crate) fn chosen_id(row: Option<u64>, ids: &[u64]) -> Option<u64> {
    chosen(row, None, ids.iter().copied())
}

/// The shown rows and the chosen one, which is where the list starts when the
/// choice is gone. No choice after an action that took its own row away.
pub(crate) fn visible_choice(game: &Session) -> (Vec<u64>, Option<u64>) {
    let list = content(game, Language::default());
    let ids: Vec<_> = list.iter().flat_map(|l| &l.rows).map(|r| r.id).collect();
    let row = game.panel().and_then(|menu| menu.row);
    let refusal = list.and_then(|list| list.refusal);
    let choice = chosen(row, refusal, ids.iter().copied());
    (ids, choice)
}

pub(crate) fn selected(game: &Session) -> Option<u64> {
    visible_choice(game).1
}

fn chosen(
    row: Option<u64>,
    refusal: Option<u64>,
    ids: impl Iterator<Item = u64> + Clone,
) -> Option<u64> {
    if row == Some(NO_ROW) {
        return None;
    }
    let shown = |row: &u64| ids.clone().any(|id| id == *row);
    row.filter(shown)
        .or(refusal.filter(shown))
        .or(ids.clone().next())
}

/// The keys of a question of [`ListPanel::query_yn`]: Esc and the button beside
/// it say No, and Y and N answer even if the list has no such action. Enter says
/// No where the answers are no rows, as when armor is taken off. A list that a
/// filter narrows only closes.
pub(crate) fn answering(game: &Session, command: Command) -> Command {
    let key = match command {
        Command::Back {} => Input::Esc,
        Command::Press { key } => key,
        Command::Key { key } => Input::Char(key),
        _ => return command,
    };
    if !matches!(
        key,
        Input::Esc | Input::Enter | Input::Char('y' | 'Y' | 'n' | 'N')
    ) {
        return command;
    }
    let menu = game.panel().filter(|menu| {
        menu.edit.is_none() && menu.cursor.is_none() && menu.filter.trim().is_empty()
    });
    let asked = menu.and_then(|menu| {
        let list = content(game, Language::default())?;
        list.escape?;
        let own = |key| list.actions.iter().any(|item| item.key == Some(key));
        let (row, action) = match (list.refusal, key) {
            (Some(no), Input::Esc) => (no, '.'),
            (Some(no), Input::Char('n' | 'N')) if !own('n') => (no, '.'),
            (Some(no), Input::Char('y' | 'Y')) if !own('y') => {
                (list.rows.iter().find(|row| row.id != no)?.id, '.')
            }
            (None, Input::Enter) => (list.rows.first()?.id, 'n'),
            _ => return None,
        };
        Some(Command::Choose {
            panel: menu.id.clone(),
            row,
            action,
        })
    });
    asked.unwrap_or(command)
}

/// The open list with everything that a client shows and sends back.
pub(crate) fn current(game: &Session, language: Language) -> Option<ListPanel> {
    PreparedPanel::new(game, language).list
}

#[allow(clippy::too_many_arguments)]
fn finalize_list(
    list: &mut ListPanel,
    def: &PanelDef,
    game: &Session,
    menu: &PanelMenu,
    active_menu: &PanelMenu,
    language: Language,
    found: Option<&BTreeSet<u64>>,
    prebuilt_both: Option<[ListPanel; 2]>,
) {
    let ids = list.rows.iter().map(|row| row.id);
    let selected = chosen(menu.row, list.refusal, ids);
    if !menu.filter.trim().is_empty() {
        list.escape = None;
    }
    let id = list.id;
    if id == crate::controls::look::LIST_ITEMS.id && menu.pages.is_empty() && menu.cursor.is_none()
    {
        use crate::controls::look::Key;
        list.nearby = super::look::nearby_preview(game, menu, selected, list.whole.contains(&'o'));
        // Travel belongs to the selected physical item after filtering. The
        // signed edge location and the local stack share the preview's reticle.
        if menu.edit.is_none()
            && !menu.return_look.is_some_and(|cursor| cursor.dz != 0)
            && list
                .nearby
                .as_ref()
                .and_then(|preview| preview.at)
                .is_some()
            && matches!(
                selected.and_then(Key::read),
                Some(Key::Item(_) | Key::Body(_) | Key::EdgeItem(_) | Key::EdgeBody(_))
            )
            && list
                .rows
                .iter()
                .any(|row| row.enabled && Some(row.id) == selected)
        {
            list.action('T', language.text("물품 옆으로 이동", "Travel to item"));
        }
    }
    let choose = |row, action| Command::Choose {
        panel: id.into(),
        row,
        action,
    };
    let passage_both = list.passage.is_some().then(|| {
        let mut both = match prebuilt_both {
            Some(both) => both,
            None => {
                let ko = match language {
                    Language::Ko => list.clone(),
                    _ => filtered_panel(def, game, active_menu, Language::Ko, found),
                };
                let en = match language {
                    Language::En => list.clone(),
                    _ => filtered_panel(def, game, active_menu, Language::En, found),
                };
                [ko, en]
            }
        };
        tidy(&mut both[0]);
        tidy(&mut both[1]);
        both
    });
    // Examine letters are aliases for rows. If a filter hides a row, hide
    // its shortcut button and the command that goes with it as well.
    if id == crate::controls::look::EXAMINE.id && found.is_some() {
        list.actions.retain(|item| {
            !item.key.is_some_and(|key| list.whole.contains(&key))
                || list
                    .rows
                    .iter()
                    .any(|row| row.enabled && row.shortcut == item.key)
        });
    }
    // Enter confirms the chosen row. Without one it would do nothing.
    if selected.is_none() {
        // Searching the rules can leave no targets. Do not turn row
        // actions into whole-list commands on an empty result.
        if list.switched.is_some() && list.tabs.is_some() {
            list.actions
                .retain(|item| item.key.is_some_and(|key| list.whole.contains(&key)));
        } else {
            list.actions.retain(|item| item.key != Some('.'));
        }
    }
    let confirms = list.actions.iter().any(|item| item.key == Some('.'));
    let ejecting = menu.ejection_pair().is_some() && list.transfer.is_none() && confirms;
    tidy(list);
    for row in &mut list.rows {
        row.selected = Some(row.id) == selected;
        // A click answers the pending question, even on the other enabled row.
        if ejecting && row.enabled && !row.danger {
            row.command = choose(row.id, '.');
            continue;
        }
        if let Some(priority) = row.priority {
            let (tone, label) = match priority {
                Priority::High => (Tone::Warn, language.text("높은 우선순위", "HIGH PRIORITY")),
                Priority::Low => (Tone::Danger, language.text("낮은 우선순위", "LOW PRIORITY")),
            };
            if !row.selected {
                row.tone = Some(tone);
            }
            // Replace the heading only after filtering on the real category.
            if menu.nearby_categories {
                label.clone_into(&mut row.cells[0]);
            }
        }
        // A wait answer, examine, chat or dialogue shortcut is a direct choice. A
        // touch must address the displayed row just like its accelerator. So is
        // the Yes or No of a question ([`ListPanel::query_yn`]).
        let confirm = list.transfer.is_none()
            && (row.selected
                || id == crate::controls::sleep::PANEL.id
                || matches!(id, "wait" | "sleep")
                || list.refusal.is_some()
                || matches!(id, "examine" | "chat" | "talk") && row.shortcut.is_some())
            && row.enabled
            && confirms
            && !row.danger;
        row.command = choose(row.id, if confirm { '.' } else { SELECT });
    }
    if let Some(both) = &passage_both {
        // The rest of a long report stands above the rows and takes their
        // lines. The keys need the same pages, so count it here.
        let news = [Language::Ko, Language::En].map(|language| {
            let view = View {
                language,
                color: false,
            };
            view.report_rest(game, SMALL.0).len() as u16
        });
        paginate(list, both, SMALL.1 - news[0].max(news[1]));
    }
    // Enter does not say a dangerous reply or run a dangerous command (#543).
    if list.rows.iter().any(|row| row.selected && row.danger) {
        if list.id == "talk" {
            list.actions.retain(|item| item.key != Some('Y'));
        }
        for item in list.actions.iter_mut().filter(|a| a.key == Some('.')) {
            item.key = Some('y');
            item.label = if list.id == "talk" {
                language.text("그래도 말하기", "Say it anyway")
            } else {
                language.text("그래도 실행", "Run anyway")
            }
            .to_owned();
        }
    }
    for item in &mut list.actions {
        if let Some(key) = item.key {
            let row = selected.filter(|_| !list.whole.contains(&key));
            item.pick = choose(row.unwrap_or(0), key);
        }
    }
    list.filter.clone_from(&menu.filter);
    clean(&mut list.filter);
    if list.rows.is_empty() && !list.filter.is_empty() {
        let text = language.text("아무것도 찾지 못했습니다.", "Nothing found.");
        list.empty = Some(text.into());
    }
    list.edit = menu.edit.as_ref().map(|edit| {
        let mut text = edit.text.clone();
        clean(&mut text);
        EditView {
            editor: edit.editor(menu, game),
            label: language.text(&edit.label[0], &edit.label[1]).to_owned(),
            text,
            limit: edit.limit,
            char_limit: edit.char_limit(),
        }
    });
}

fn tidy(list: &mut ListPanel) {
    clean(&mut list.title);
    if let Some(plan) = &mut list.vehicle_plan {
        plan.tidy();
    }
    for row in &mut list.rows {
        row.cells.iter_mut().for_each(clean);
        clean(&mut row.detail);
    }
    for item in &mut list.actions {
        clean(&mut item.label);
    }
    if let Some(passage) = &mut list.passage {
        passage.paragraphs.iter_mut().for_each(clean);
        for line in &mut passage.history {
            clean(&mut line.speech);
            clean(&mut line.reply);
        }
    }
}

/// The screen 56x21 gives a list this many rows.
const SMALL: (u16, u16) = (56, 17);
/// Lines that one press of `>` reads on.
const STEP: usize = 5;

/// The lines that each part of a list with a passage needs at one width.
struct Measure {
    rows: Vec<usize>,
    detail: usize,
    text: usize,
    actions: usize,
}

fn row_lines(row: &PanelRow, cols: u16) -> Vec<String> {
    wrap(&row.cells.join(" "), usize::from(cols).saturating_sub(6))
}

/// Lines of the detail that a list shows, except the list of work.
const DETAIL_LINES: usize = 3;

fn all_detail_lines(row: &PanelRow, width: usize) -> Vec<String> {
    // A break between parts of a detail leaves some of the spaces behind.
    let lines = wrap(&row.detail, width).into_iter();
    let lines = lines.map(|line| line.trim().to_owned());
    lines.filter(|line| !line.is_empty()).collect()
}

fn detail_lines(row: &PanelRow, width: usize) -> Vec<String> {
    let mut detail = all_detail_lines(row, width);
    detail.truncate(DETAIL_LINES);
    detail
}

fn passage_lines(list: &ListPanel, cols: u16) -> Vec<String> {
    let width = usize::from(cols).saturating_sub(2);
    let passage = list.passage.iter();
    let paragraphs = passage.flat_map(|p| &p.paragraphs);
    paragraphs.flat_map(|text| wrap(text, width)).collect()
}

fn measure(list: &ListPanel, cols: u16) -> Measure {
    let width = usize::from(cols).saturating_sub(2);
    let details = list.rows.iter().map(|row| detail_lines(row, width).len());
    Measure {
        rows: list.rows.iter().map(|r| row_lines(r, cols).len()).collect(),
        detail: details.max().unwrap_or(0),
        text: passage_lines(list, cols).len(),
        actions: hints(list, false, width).len(),
    }
}

/// The larger of two measures, line by line.
fn larger(a: Measure, b: &Measure) -> Measure {
    Measure {
        rows: a
            .rows
            .iter()
            .zip(&b.rows)
            .map(|(&a, &b)| a.max(b))
            .collect(),
        detail: a.detail.max(b.detail),
        text: a.text.max(b.text),
        actions: a.actions.max(b.actions),
    }
}

/// Lines below the heading that rows and passage can share.
fn free(height: u16, below: usize, detail: usize) -> usize {
    usize::from(height).saturating_sub(1 + below + detail)
}

/// Pages of whole rows for the smallest screen in both languages, and the
/// height of the rows area there. The list has `lines` lines there.
fn pages(size: &Measure, lines: u16) -> (Vec<Range<usize>>, usize) {
    let free = free(lines, size.actions, size.detail);
    let all: usize = size.rows.iter().sum();
    // One step of reading on must not be more than the text can show.
    let least = free.saturating_sub(STEP).clamp(1, 6);
    let fit = |text: usize| all.min(free.saturating_sub(text).max(least));
    let mut height = fit(size.text);
    if size.rows.iter().any(|&row| row > height) {
        height = fit(size.text.max(STEP));
    }
    let mut pages = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (i, &row) in size.rows.iter().enumerate() {
        let row = row.min(height);
        if i > start && used + row > height {
            pages.push(start..i);
            (start, used) = (i, 0);
        }
        used += row;
    }
    if start < size.rows.len() {
        pages.push(start..size.rows.len());
    }
    (pages, height)
}

/// Lines of the highest page.
fn tallest(pages: &[Range<usize>], rows: &[usize], height: usize) -> usize {
    let sum = |page: &Range<usize>| rows[page.clone()].iter().map(|&r| r.min(height)).sum();
    let highest: usize = pages.iter().map(sum).max().unwrap_or(0);
    highest.min(height)
}

/// Divide into pages, add the whole text of a selected reply that no page can
/// hold to the passage, and find where reading on ends.
fn paginate(list: &mut ListPanel, both: &[ListPanel; 2], lines: u16) {
    let [ko, en] = both;
    let [a, b] = [ko, en].map(|list| measure(list, SMALL.0));
    let mut size = larger(a, &b);
    let (pages, height) = pages(&size, lines);
    let chosen = list.rows.iter().position(|row| row.selected);
    if let Some(i) = chosen.filter(|&i| size.rows[i] > height) {
        let width = usize::from(SMALL.0 - 2);
        let text = |list: &ListPanel| list.rows[i].cells.join(" ");
        size.text += wrap(&text(ko), width)
            .len()
            .max(wrap(&text(en), width).len());
        let text = text(list);
        if let Some(passage) = &mut list.passage {
            passage.paragraphs.push(text);
        }
    }
    // A filter without a find puts one line in the place of the rows.
    let empty = usize::from(list.rows.is_empty());
    let rest = free(lines, size.actions, size.detail)
        .saturating_sub(tallest(&pages, &size.rows, height) + empty);
    let beyond = size.text.saturating_sub(rest);
    let last = beyond.div_ceil(STEP).min(usize::from(u16::MAX)) as u16;
    if let Some(passage) = &mut list.passage {
        (passage.pages, passage.height, passage.last) = (pages, height, last);
    }
}

/// The words that stand in place of the rows, as in the browser.
fn empty_text(list: &ListPanel) -> Option<&String> {
    list.empty.as_ref().filter(|_| list.rows.is_empty())
}

/// What a list with a passage shows on one screen.
struct Layout {
    /// Lines of the passage.
    text: Range<usize>,
    page: usize,
    /// Lines of the rows area.
    height: usize,
}

/// `below` is the number of lines of the text field or the actions.
fn layout(list: &ListPanel, cols: u16, rows: u16, below: usize) -> Layout {
    let size = measure(list, cols);
    let passage = list.passage.as_ref().expect("a list with a passage");
    let empty = usize::from(empty_text(list).is_some());
    let free = free(rows, below, size.detail).saturating_sub(empty);
    let height = tallest(&passage.pages, &size.rows, passage.height).min(free.max(1));
    let room = free.saturating_sub(height);
    let first = (usize::from(passage.read) * STEP).min(size.text.saturating_sub(room));
    let chosen = list.rows.iter().position(|row| row.selected);
    let page = chosen.and_then(|i| passage.pages.iter().position(|p| p.contains(&i)));
    Layout {
        text: first..(first + room).min(size.text),
        page: page.unwrap_or(0),
        height,
    }
}

/// The first row of the page after or before the chosen one. The chosen row
/// itself on the last or first page.
pub(crate) fn page_row(game: &Session, forward: bool) -> Option<u64> {
    let list = current(game, Language::default())?;
    let pages = &list.passage.as_ref()?.pages;
    let chosen = list.rows.iter().position(|row| row.selected).unwrap_or(0);
    let page = pages.iter().position(|p| p.contains(&chosen))?;
    let next = if forward {
        Some(page + 1).filter(|&next| next < pages.len())
    } else {
        page.checked_sub(1)
    };
    let row = next.map_or(chosen, |next| pages[next].start);
    list.rows.get(row).map(|row| row.id)
}

/// How often `>` can be pressed in the open list, if it has a passage.
pub(crate) fn last_read(game: &Session) -> Option<u16> {
    Some(current(game, Language::default())?.passage?.last)
}

/// The names of the actions, on as few lines as they need.
fn hints(list: &ListPanel, refused: bool, width: usize) -> Vec<String> {
    let offered = list.actions.iter();
    let offered = offered.filter(|item| !(refused && item.key == Some('.')));
    let hints = offered.map(|item| match item.key {
        Some('.') => format!("Enter {}", item.label),
        Some('<') if list.id == crate::controls::look::LIST_ITEMS.id => format!("← {}", item.label),
        Some('>') if list.id == crate::controls::look::LIST_ITEMS.id => format!("→ {}", item.label),
        Some(key) => format!("{} {}", key_name(key, &list.actions), item.label),
        None => item.label.clone(),
    });
    // Never break an action in the middle. F1 lists all of them.
    let mut lines = vec![String::new()];
    for hint in hints {
        let line = lines.last_mut().expect("at least one line");
        if line.is_empty() {
            *line = fit_name(&hint, width);
        } else if line.width() + 3 + hint.width() <= width {
            line.push_str("   ");
            line.push_str(&hint);
        } else {
            lines.push(fit_name(&hint, width));
        }
    }
    lines.truncate(2);
    lines
}

/// The text field, or the actions.
fn below(list: &ListPanel, width: usize) -> Vec<Row> {
    let indent = |text: String| format!(" {text}");
    let lines: Vec<Line> = if let Some(edit) = &list.edit {
        // The end of a long text is where the player types.
        let text = wrap(&format!("{}_", edit.text), width);
        let used = if list.id == crate::controls::look::LIST_ITEMS.id {
            if let Some(limit) = edit.char_limit {
                format!("{}/{limit}", edit.text.chars().count())
            } else {
                format!("{}/{}", edit.text.len(), edit.limit)
            }
        } else {
            format!("{}/{}", edit.text.len(), edit.limit)
        };
        let mut label = wrap(&edit.label, width.saturating_sub(used.width() + 3));
        if let Some(first) = label.first_mut() {
            *first = format!("{first}   {used}");
        }
        label
            .into_iter()
            .chain(text.iter().skip(text.len().saturating_sub(3)).cloned())
            .map(|text| line(indent(text), Some(MINT)))
            .collect()
    } else {
        // A refused row cannot be confirmed. Its detail says why.
        let refused = list.rows.iter().any(|row| row.selected && !row.enabled);
        hints(list, refused, width)
            .into_iter()
            .map(|text| line(indent(text), Some(PALE)))
            .collect()
    };
    lines.into_iter().map(plain_row).collect()
}

/// A line that cannot be clicked.
pub(super) fn plain_row(line: Line) -> Row {
    Row {
        line,
        selected: false,
        pick: None,
    }
}

/// A list with a passage: the text, then one page of rows that wrap.
fn paged_rows(list: &ListPanel, passage: &Passage, cols: u16, height: u16) -> Vec<Row> {
    let width = usize::from(cols).saturating_sub(2);
    let indent = |text: &str| format!(" {text}");
    let below = below(list, width);
    let at = layout(list, cols, height, below.len());
    let text = passage_lines(list, cols);
    let [line_word, page_word] = &passage.words;
    let mut place = String::new();
    if list.id == "talk" && list.whole.contains(&'L') && !passage.pages.is_empty() {
        place += &format!("   < {page_word} {}/{} >", at.page + 1, passage.pages.len());
    } else if passage.pages.len() > 1 {
        place += &format!("   {page_word} {}/{}", at.page + 1, passage.pages.len());
    }
    if at.text.len() < text.len() && !at.text.is_empty() {
        let (first, end) = (at.text.start + 1, at.text.end);
        place += &format!("   {line_word} {first}-{end}/{}", text.len());
    }
    let mut out = vec![plain_row(heading(list, width, &place))];
    let key = if at.text.end < text.len() {
        Some('>')
    } else {
        (at.text.start > 0).then_some('<')
    };
    let key = key.filter(|_| list.edit.is_none());
    out.extend(text[at.text.clone()].iter().map(|words| Row {
        line: line(indent(words), Some(MINT)),
        selected: false,
        pick: key.map(|key| Command::Key { key }),
    }));
    let empty = empty_text(list).into_iter();
    out.extend(empty.map(|text| plain_row(line(format!("    {text}"), Some(DIM)))));
    let page = passage.pages.get(at.page).cloned().unwrap_or(0..0);
    let mut room = at.height;
    for row in &list.rows[page] {
        let mut words = row_lines(row, cols);
        if words.len() > passage.height {
            words.truncate(passage.height);
            if let Some(last) = words.last_mut() {
                while last.width() + 1 > width.saturating_sub(4) {
                    last.pop();
                }
                last.push('…');
            }
        }
        let color = match (row.enabled, row.danger, row.selected) {
            (false, ..) => Some(DIM),
            (true, true, _) => Some(DANGER),
            (true, false, true) => Some(PALE),
            (true, false, false) => None,
        };
        for (i, words) in words.into_iter().enumerate().take(room) {
            let mark = match i {
                0 => format!(
                    "{} {} ",
                    if row.danger { '!' } else { ' ' },
                    if row.selected { '>' } else { ' ' }
                ),
                _ => "    ".to_owned(),
            };
            room -= 1;
            out.push(Row {
                line: line(format!("{mark}{words}"), color),
                selected: row.selected,
                pick: list.edit.is_none().then(|| row.command.clone()),
            });
        }
    }
    let chosen = list.rows.iter().find(|row| row.selected);
    let detail = chosen.map_or(Vec::new(), |row| detail_lines(row, width));
    out.extend(
        detail
            .into_iter()
            .map(|d| plain_row(line(indent(&d), Some(DIM)))),
    );
    out.extend(below);
    out
}

/// A name from a mod can contain anything.
fn clean(text: &mut String) {
    text.retain(|ch| !unprintable(ch));
}

/// Destination marker shown on the map while auto-driving.
pub(crate) fn autodrive_mark(game: &Session) -> Option<Mark> {
    let id = game.autodriving()?;
    let (zone, at) = game.mission.world.vehicle_autodrive_destination(id)?;
    (zone == game.mission.world.active_zone() && at != game.mission.world.player()).then_some(
        Mark {
            at,
            shape: Shape::Frame,
            tone: Tone::Good,
            glyph: None,
        },
    )
}

/// The marks of the open list and its cursor, in drawing order.
pub(crate) fn signs(game: &Session) -> Vec<Mark> {
    let list = content(game, Language::default());
    let mut marks = list.map(|list| list.marks).unwrap_or_default();
    if let Some(mark) = autodrive_mark(game) {
        marks.push(mark);
    }
    marks.extend(goal_mark(game));
    marks.extend(selection_marks(game));
    marks
}

/// The square of the current goal, once the player has tried for a while.
pub(super) fn goal_mark(game: &Session) -> Option<Mark> {
    let goals = super::tutorial::GoalPanel::new(game, Language::default(), false)?;
    Some(Mark {
        at: goals.lit()?,
        shape: Shape::Fill,
        tone: Tone::Warn,
        glyph: None,
    })
}

pub(super) fn target_mark(at: Point) -> Mark {
    Mark {
        at,
        shape: Shape::Fill,
        tone: Tone::Good,
        glyph: None,
    }
}

/// Keep highlighted squares and automatic selection in agreement. The
/// player's square should not look selected unless it too is a candidate.
fn selection_marks(game: &Session) -> Vec<Mark> {
    if game.choosing_adjacent() {
        return game
            .adjacent_targets()
            .into_iter()
            .map(target_mark)
            .collect();
    }
    if matches!(game.mode, Mode::Open | Mode::Close) && game.mission.scenario_world() {
        return game
            .door_targets(game.mode == Mode::Open)
            .into_iter()
            .map(target_mark)
            .collect();
    }
    game.map_cursor().map(cursor_marks).unwrap_or_default()
}

/// The outline of the area and the cursor itself, which comes last. They say
/// nothing about the squares, so they may lie where nothing is in sight.
fn cursor_marks(cursor: MapCursor) -> Vec<Mark> {
    let MapCursor { at, anchor, .. } = cursor;
    let mark = |at, shape| Mark {
        at,
        shape,
        tone: Tone::Warn,
        glyph: None,
    };
    let from = anchor.unwrap_or(at);
    let (left, right) = (from.x.min(at.x), from.x.max(at.x));
    let (top, bottom) = (from.y.min(at.y), from.y.max(at.y));
    let edge = move |x: u16, y: u16| x == left || x == right || y == top || y == bottom;
    (top..=bottom)
        .flat_map(|y| (left..=right).map(move |x| (x, y)))
        .filter(|&(x, y)| edge(x, y))
        .map(|(x, y)| Point { x, y })
        .filter(|&square| square != at)
        .map(|square| mark(square, Shape::Fill))
        .chain([mark(at, Shape::Frame)])
        .collect()
}

/// Break a text into lines of at most `width` columns, at spaces if possible.
pub(crate) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for ch in text.chars() {
        let line = lines.last_mut().expect("at least one line");
        line.push(ch);
        // A sign can make the one before it wider, so measure the whole line.
        if line.width() <= width {
            continue;
        }
        let last = line.len() - ch.len_utf8();
        let next = match line[..last].rfind(' ') {
            _ if ch == ' ' => {
                line.pop();
                String::new()
            }
            Some(space) => {
                let next = line.split_off(space + 1);
                line.pop();
                next
            }
            // Keep a sign without a width together with its letter.
            None => {
                let mut signs = line.char_indices().rev();
                let letter = signs.find(|(_, ch)| ch.width().unwrap_or(0) > 0);
                line.split_off(letter.map_or(last, |(at, _)| at))
            }
        };
        lines.push(next);
    }
    lines
}

/// One width per column. The widest column gives way when they do not fit.
fn columns(rows: &[PanelRow], width: usize) -> Vec<usize> {
    let count = rows.iter().map(|row| row.cells.len()).max().unwrap_or(0);
    let mut sizes: Vec<_> = (0..count)
        .map(|i| {
            let cells = rows.iter().filter_map(|row| row.cells.get(i));
            cells.map(|cell| cell.width()).max().unwrap_or(0)
        })
        .collect();
    let room = width.saturating_sub(2 * count.saturating_sub(1));
    while sizes.iter().sum::<usize>() > room {
        let widest = sizes.iter_mut().max().expect("a column");
        *widest -= 1;
    }
    sizes
}

pub(super) fn line(text: impl Into<String>, fg: Option<u8>) -> Line {
    vec![Span {
        text: text.into(),
        fg,
        bg: None,
    }]
}

/// The words of a question that its heading cuts off, on lines of their own.
/// Without them the player cannot tell what Yes means.
fn whole_question(list: &ListPanel, width: usize) -> Vec<String> {
    let title = plain(&heading(list, width, ""));
    if list.id != "interrupted" || title.contains(&list.title) {
        return Vec::new();
    }
    wrap(&list.title, width)
}

fn heading(list: &ListPanel, width: usize, place_in_text: &str) -> Line {
    let place = list.rows.iter().position(|row| row.selected);
    let place = place.map_or(0, |index| index + 1);
    let mut end = format!("   {place}/{}{place_in_text}", list.rows.len());
    if !list.filter.is_empty() {
        end.push_str(&format!("   / {}", fit_name(&list.filter, width / 3)));
    }
    let title = fit_name(&list.title, width.saturating_sub(end.width()));
    vec![
        Span {
            text: format!(" {title}"),
            fg: Some(AMBER),
            bg: None,
        },
        Span {
            text: end,
            fg: None,
            bg: None,
        },
    ]
}

/// The text rows of a list: title, rows around the chosen one, its detail,
/// and then the text field or the actions. The first two columns of a row
/// say which one is chosen, so it can be seen without colour.
pub(crate) fn rows(list: &ListPanel, cols: u16, rows: u16) -> Vec<Row> {
    if let Some(passage) = &list.passage {
        return paged_rows(list, passage, cols, rows);
    }
    let width = usize::from(cols).saturating_sub(2);
    let text_row = plain_row;
    let indent = |text: String| format!(" {text}");
    let chosen = list.rows.iter().position(|row| row.selected);
    let sizes = columns(&list.rows, width.saturating_sub(4));
    let mut detail = chosen.map_or(Vec::new(), |i| all_detail_lines(&list.rows[i], width));
    // The detail of a work has its price, its note and up to two warnings.
    let most = if list.id == "work" {
        DETAIL_LINES + 2
    } else {
        DETAIL_LINES
    };
    // A chosen row that is cut is written out again, so that similar names
    // can be told apart, unless the lines of its detail show all that is cut.
    let full = chosen.filter(|&i| {
        let row = &list.rows[i];
        let shown = detail.len() <= most;
        let mut both = row.cells.iter().zip(&sizes);
        both.any(|(cell, &size)| cell.width() > size && !(shown && row.detail.contains(cell)))
    });
    let full = full.map_or(Vec::new(), |i| {
        let cells = list.rows[i].cells.iter().filter(|cell| !cell.is_empty());
        wrap(
            &cells.map(String::as_str).collect::<Vec<_>>().join(" · "),
            width,
        )
    });
    detail.truncate(most);
    let below = below(list, width);
    let asked = whole_question(list, width);
    // The pane that the keys move is marked.
    let panes = list.transfer.iter().flat_map(|panes| {
        panes.heads.iter().enumerate().map(|(i, head)| {
            let (mark, color) = if i == panes.active {
                ('>', PALE)
            } else {
                (' ', DIM)
            };
            let head = fit_name(&format!(" {mark} {head}"), usize::from(cols));
            text_row(line(head, Some(color)))
        })
    });
    let mut panes: Vec<_> = panes.collect();
    // A rule manager heading carries the option state, so its two
    // tabs need their own line even on a narrow terminal.
    if list.switched.is_some() {
        if let Some(tabs) = &list.tabs {
            let title = tabs.heading();
            panes.push(text_row(line(indent(title), Some(PALE))));
        }
    }
    let room = usize::from(rows)
        .saturating_sub(1.max(asked.len()) + panes.len() + full.len() + detail.len() + below.len())
        .max(1);
    let start = chosen
        .unwrap_or(0)
        .saturating_sub(room / 2)
        .min(list.rows.len().saturating_sub(room));
    let entry = |row: &PanelRow| {
        let mut text = match (list.id, row.shortcut) {
            ("fire" | "reload-item", Some(key)) => {
                format!("{} {key} ", if row.selected { '>' } else { ' ' })
            }
            _ => String::from(if row.selected { "  > " } else { "    " }),
        };
        for (cell, &size) in row.cells.iter().zip(&sizes) {
            let cell = fit_name(cell, size);
            let gap = size.saturating_sub(cell.width()) + 2;
            text.push_str(&cell);
            text.extend(std::iter::repeat(' ').take(gap));
        }
        text.truncate(text.trim_end().len());
        let color = match (row.enabled, row.selected) {
            (false, _) => Some(DIM),
            (true, selected) => row.tone.map(Tone::ink).or(selected.then_some(PALE)),
        };
        Row {
            line: line(text, color),
            selected: row.selected,
            // While a text is open, a click must not throw it away.
            pick: list.edit.is_none().then(|| row.command.clone()),
        }
    };
    let entries = list.rows.iter().skip(start).take(room).map(entry);
    let empty = empty_text(list)
        .into_iter()
        .flat_map(|text| text.lines())
        .flat_map(|text| wrap(text, width.saturating_sub(4)))
        .map(|text| text_row(line(format!("    {text}"), Some(DIM))));
    let title = if asked.is_empty() {
        vec![text_row(heading(list, width, ""))]
    } else {
        let lines = asked.into_iter();
        lines
            .map(|text| text_row(line(indent(text), Some(AMBER))))
            .collect()
    };
    title
        .into_iter()
        .chain(panes)
        .chain(empty)
        .chain(entries)
        .chain(
            full.into_iter()
                .map(|d| text_row(line(indent(d), Some(PALE)))),
        )
        .chain(
            detail
                .into_iter()
                .map(|d| text_row(line(indent(d), Some(DIM)))),
        )
        .chain(below)
        .collect()
}

impl View {
    /// The text of a line with its colours, for the older text screens.
    pub(super) fn painted(&self, line: &Line) -> String {
        if self.color {
            line.iter().map(Span::escaped).collect()
        } else {
            plain(line)
        }
    }

    /// The rows of an already-prepared open list, or `unavailable` when `list` is `None`.
    pub(super) fn list_rows_from(
        &self,
        game: &Session,
        list: Option<&ListPanel>,
        cols: u16,
        height: u16,
    ) -> Vec<Row> {
        let Some(list) = list else {
            let text = self.language.text(
                " 이 목록은 지금 볼 수 없습니다.",
                " This list is not available.",
            );
            return vec![Row {
                line: line(text, None),
                selected: false,
                pick: None,
            }];
        };
        let news = self.report_rest(game, cols).into_iter().map(|mut text| {
            clean(&mut text);
            Row {
                line: line(format!(" {text}"), None),
                selected: false,
                pick: None,
            }
        });
        let mut shown: Vec<_> = news.collect();
        // Three lines above and one line of keys below belong to the screen.
        let room = height.saturating_sub(4 + shown.len() as u16);
        shown.extend(rows(list, cols, room));
        shown
    }

    /// The rows of the open list. None while the player uses the map.
    pub(super) fn list_rows(&self, game: &Session, cols: u16, height: u16) -> Option<Vec<Row>> {
        if game.mode != Mode::Panel || game.map_cursor().is_some() {
            return None;
        }
        let list = current(game, self.language);
        Some(self.list_rows_from(game, list.as_ref(), cols, height))
    }

    pub(super) fn list_keys(&self, game: &Session) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let keys = if game.confirming_npc_action() {
            tr(
                " ←→ 선택   Enter 확인   대문자 Y/N   Esc 취소",
                " ←→ select   Enter confirm   Y/N uppercase   Esc cancel",
            )
        } else if game.text_field().is_some() {
            tr(
                " Enter 완료   Backspace 한 글자 삭제   Esc 취소",
                " Enter done   Backspace erase   Esc cancel",
            )
        } else if game
            .panel()
            .is_some_and(|menu| menu.id == crate::view::help::PANEL.id)
        {
            if game.panel().is_some_and(|menu| !menu.pages.is_empty()) {
                tr(" Esc 뒤로", " Esc back")
            } else {
                tr(
                    " ↑↓ a-r/1-5  / 검색  F1 행동  Esc 닫기",
                    " ↑↓ a-r/1-5  / filter  F1 menu  Esc close",
                )
            }
        } else if game
            .panel()
            .is_some_and(|menu| menu.id == crate::controls::sleep::PANEL.id)
        {
            tr(
                " ↑↓ PgUp/Dn  / 검색   F1 행동   P 저장   Esc 일어나기",
                " ↑↓ PgUp/Dn  / filter  F1 menu  P save  Esc Get up",
            )
        } else if game.paged_list() {
            tr(
                " ↑↓ 선택  ←→ 쪽  < > 대사  F1 행동  P 저장  Esc 닫기",
                " ↑↓ pick  ←→ page  < > line  F1 menu  P save  Esc close",
            )
        } else {
            tr(
                " ↑↓ PgUp/Dn  / 검색   F1 행동   P 저장   Esc 닫기",
                " ↑↓ PgUp/Dn  / filter  F1 menu  P save  Esc close",
            )
        };
        // Omit P Save after death since manual saves are refused (#358).
        let keys = if game.mission.phase == crate::mission::Phase::Dead {
            keys.replace("   P 저장", "")
                .replace("  P 저장", "")
                .replace("  P save", "")
        } else {
            keys.to_owned()
        };
        // Esc answers a question instead of closing the list.
        match current(game, self.language).and_then(|list| list.escape) {
            Some(answer) => keys.replace(tr("Esc 닫기", "Esc close"), &format!("Esc {answer}")),
            None => keys,
        }
    }

    /// What the survivor sees or remembers at the cursor.
    pub(super) fn cursor_hint(&self, mission: &Mission, at: Point, cols: u16) -> String {
        let text = format!(" ({},{})  {}", at.x, at.y, self.inspect(mission, at));
        fit_name(&text, usize::from(cols.saturating_sub(1)))
    }

    pub(super) fn cursor_task(&self, game: &Session, cursor: MapCursor, cols: u16) -> String {
        let title = current(game, self.language).map_or(String::new(), |list| list.title);
        if game.choosing_adjacent() {
            return fit_name(&title, usize::from(cols.saturating_sub(1)));
        }
        let task = match (cursor.area, cursor.anchor) {
            (false, _) => self.language.text("칸을 고르세요.", "Choose a square."),
            (true, None) => self
                .language
                .text("첫 모서리를 고르세요.", "Choose the first corner."),
            (true, Some(_)) => self
                .language
                .text("반대쪽 모서리를 고르세요.", "Choose the opposite corner."),
        };
        let room = usize::from(cols).saturating_sub(task.width() + 5);
        format!("{}   {task}", fit_name(&title, room))
    }

    pub(super) fn cursor_keys(&self, game: &Session) -> [String; 2] {
        let tr = |ko, en| self.language.text(ko, en).to_owned();
        if game.choosing_adjacent() {
            let keys = if game
                .panel()
                .is_some_and(|m| matches!(m.id.as_str(), "peek" | "jump"))
            {
                tr(
                    " 방향키로 옆 칸 선택   Esc 취소",
                    " Arrows choose a neighbor   Esc cancel",
                )
            } else {
                tr(
                    " 방향키로 선택   5/Enter 현재 칸   Esc 취소",
                    " Arrows choose   5/Enter here   Esc cancel",
                )
            };
            return [
                keys,
                tr(
                    " 인접한 칸을 클릭해도 됩니다.",
                    " You can also click an adjacent square.",
                ),
            ];
        }
        [
            tr(
                " 방향키 커서 이동   Enter 선택   Esc 취소",
                " Arrows move   Enter choose   Esc cancel",
            ),
            tr(
                " 고르는 동안 시간은 멈춥니다.   P 저장   Q 종료",
                " Time is paused while you choose.   P save   Q quit",
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two names that differ only at the end look the same once they are cut.
    /// The chosen row is then written out under the list. A row that fits is
    /// not repeated.
    #[test]
    fn a_cut_row_is_written_out_in_full() {
        let text = |name: &str| {
            let mut list = ListPanel::new("sample", "Sample");
            let mut row = PanelRow::new(1, ["A creature with a long name", name]);
            row.selected = true;
            list.rows.push(row);
            let shown = rows(&list, 56, 17);
            shown
                .iter()
                .map(|row| plain(&row.line))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let long = "Attach leash: #4 short rope of hemp";
        let cut = text(long);
        assert!(cut.contains('…'), "{cut}");
        let joined = cut.replace("\n ", " ");
        assert!(joined.contains(long), "{cut}");
        assert_eq!(text("Play").matches("Play").count(), 1);
    }

    /// What: the question whether to stop a wait is whole on a small screen,
    /// with its four answers. Why: Korean puts the verb last, so a heading
    /// that is cut does not say whether Yes stops or goes on. How: lay out
    /// the question for 56x21, and for 80x24, where one line is enough.
    #[test]
    fn a_question_that_does_not_fit_wraps() {
        let mut list = ListPanel::new(
            "interrupted",
            "좀비(이)가 위험할 정도로 가깝습니다! 대기(을)를 멈춥니까?",
        );
        for id in 1..=4 {
            list.rows.push(PanelRow::new(id, ["Y", "Answer"]));
        }
        for (cols, height, titles) in [(56, 17, 2), (80, 20, 1)] {
            let shown = rows(&list, cols, height);
            let shown: Vec<_> = shown.iter().map(|row| plain(&row.line)).collect();
            assert!(shown[titles - 1].contains("멈춥니까?"), "{shown:?}");
            assert!(shown.len() <= height.into(), "{shown:?}");
            let answers = shown.iter().filter(|text| text.contains("Answer"));
            assert_eq!(answers.count(), 4, "{shown:?}");
            let widest = shown.iter().map(|text| text.width()).max();
            assert!(widest.unwrap() <= cols.into(), "{shown:?}");
        }
    }

    /// A list of one-line actions above rows of two 30-letter words, with a
    /// passage of `text` lines.
    fn paged(text: usize, tall: Option<(usize, usize)>) -> ListPanel {
        let mut list = ListPanel::new("sample", "Sample");
        list.action('.', "Say it");
        list.passage = Some(Passage {
            paragraphs: vec!["x".into(); text],
            words: ["Line".into(), "Page".into()],
            ..Passage::default()
        });
        for id in 1..=12 {
            let words = match tall {
                Some((row, words)) if row == id => vec!["y".repeat(48); words],
                _ => vec!["z".repeat(30); 2],
            };
            list.rows.push(PanelRow::new(id as u64, [words.join(" ")]));
        }
        list
    }

    fn firsts(list: &mut ListPanel, cols: u16, height: u16) -> Vec<usize> {
        let last = list.passage.as_ref().unwrap().last;
        (0..=last)
            .map(|read| {
                list.passage.as_mut().unwrap().read = read;
                layout(list, cols, height, 1).text.start
            })
            .collect()
    }

    /// The pages are worked out for 56x21 and are the same on a wider screen,
    /// where only the passage gets more room. Each step of `>` reads 5 lines
    /// on. Sizes are calculated by hand: 17 lines less heading and actions
    /// leave 15, and a page keeps at least 6 of them for rows.
    #[test]
    fn pages_and_the_passage_share_the_screen() {
        let mut list = paged(28, None);
        list.rows[0].selected = true;
        let both = [list.clone(), list.clone()];
        paginate(&mut list, &both, SMALL.1);
        let passage = list.passage.clone().unwrap();
        assert_eq!(passage.pages, [0..3, 3..6, 6..9, 9..12]);
        assert_eq!((passage.height, passage.last), (6, 4));
        assert_eq!(firsts(&mut list, 56, 17), [0, 5, 10, 15, 19]);
        assert_eq!(firsts(&mut list, 80, 20), [0, 5, 10, 13, 13]);

        let mut list = paged(1, None);
        list.rows[0].selected = true;
        let both = [list.clone(), list.clone()];
        paginate(&mut list, &both, SMALL.1);
        assert_eq!(list.passage.as_ref().unwrap().pages, [0..7, 7..12]);
        assert_eq!(list.passage.as_ref().unwrap().last, 0);
    }

    /// The files of a language can make a row longer, but `[` and `]` do not
    /// know the language of the screen. How: the shown list has a tall row that
    /// the Korean and English lists do not have, and the pages stay theirs.
    #[test]
    fn a_loaded_language_does_not_move_the_pages() {
        let both = [paged(1, None), paged(1, None)];
        let mut list = paged(1, Some((2, 20)));
        paginate(&mut list, &both, SMALL.1);
        assert_eq!(list.passage.unwrap().pages, [0..7, 7..12]);
    }

    /// A reply that is taller than a page has a page of its own, ends with an
    /// ellipsis and, while it is chosen, is written out in the passage, where
    /// reading on reaches every word of it.
    #[test]
    fn a_reply_taller_than_a_page_can_be_read() {
        let mut list = paged(1, Some((1, 20)));
        list.rows[0].selected = true;
        let both = [list.clone(), list.clone()];
        paginate(&mut list, &both, SMALL.1);
        let passage = list.passage.clone().unwrap();
        assert_eq!(passage.pages, [0..1, 1..6, 6..11, 11..12]);
        assert_eq!((passage.height, passage.last), (10, 4));
        assert_eq!(passage.paragraphs.len(), 2);
        for (cols, height) in [(56, 17), (80, 20)] {
            let mut words = 0;
            let mut seen = BTreeSet::new();
            for read in 0..=passage.last {
                list.passage.as_mut().unwrap().read = read;
                let shown = rows(&list, cols, height);
                let text: Vec<_> = shown.iter().map(|r| plain(&r.line)).collect();
                assert!(text.iter().any(|l| l.ends_with('…')), "{text:?}");
                let at = layout(&list, cols, height, 1).text;
                seen.extend(at);
                words = words.max(passage_lines(&list, cols).len());
            }
            assert_eq!(seen.len(), words, "{cols}x{height}");
        }
    }

    /// Building and finalizing a panel must call `(def.content)` once when
    /// unfiltered, and only twice (`Ko` + `En`) when filtered and paged,
    /// reusing the same lists for `matches()` and `paginate()`.
    /// Why: `Snapshot::new` previously rebuilt lists 5x-60x per input.
    /// How: instrument a counting `PanelDef` through `build_panel` + `finalize_list`.
    #[test]
    fn build_and_finalize_minimizes_content_calls() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn count_plain(_: &Session, _: &PanelMenu, language: Language) -> ListPanel {
            CALLS.fetch_add(1, Ordering::Relaxed);
            let mut list = ListPanel::new("count", "Count");
            list.action('.', language.text("확인", "Confirm"));
            list.rows.push(PanelRow::new(1, ["alpha"]));
            list.rows.push(PanelRow::new(2, ["beta"]));
            list
        }
        fn count_paged(_: &Session, _: &PanelMenu, language: Language) -> ListPanel {
            CALLS.fetch_add(1, Ordering::Relaxed);
            let mut list = ListPanel::new("count", "Count");
            list.action('.', language.text("확인", "Confirm"));
            list.passage = Some(Passage {
                paragraphs: vec!["Hello".into()],
                words: ["Line".into(), "Page".into()],
                ..Passage::default()
            });
            list.rows.push(PanelRow::new(1, ["alpha"]));
            list.rows.push(PanelRow::new(2, ["beta"]));
            list
        }
        fn stub_available(_: &Session) -> bool {
            true
        }
        fn stub_open(_: &Session) -> crate::controls::panels::Step {
            crate::controls::panels::Step::Free
        }
        fn stub_choose(
            _: &mut Session,
            _: u64,
            _: &crate::controls::panels::Deed,
        ) -> anyhow::Result<crate::controls::panels::Step> {
            Ok(crate::controls::panels::Step::Free)
        }

        let game = crate::controls::panels::tests::game();
        let plain_def = PanelDef {
            id: "count",
            key: None,
            label: ("셈", "Count"),
            available: stub_available,
            open: stub_open,
            content: count_plain,
            choose: stub_choose,
        };
        let paged_def = PanelDef {
            content: count_paged,
            ..plain_def
        };

        let run = |def: &PanelDef, menu: &PanelMenu| {
            CALLS.store(0, Ordering::Relaxed);
            let (mut list, found, prebuilt, adjusted) = build_panel(def, &game, menu, Language::En);
            let active = adjusted.as_ref().unwrap_or(menu);
            finalize_list(
                &mut list,
                def,
                &game,
                menu,
                active,
                Language::En,
                found.as_ref(),
                prebuilt,
            );
            (list, CALLS.load(Ordering::Relaxed))
        };

        let unfiltered = PanelMenu {
            id: "count".into(),
            row: Some(1),
            ..PanelMenu::default()
        };
        assert_eq!(run(&plain_def, &unfiltered).1, 1);

        let filtered = PanelMenu {
            filter: "alpha".into(),
            ..unfiltered.clone()
        };
        let (list, calls) = run(&plain_def, &filtered);
        assert_eq!(list.rows.len(), 1);
        assert_eq!(calls, 2);

        let (list, calls) = run(&paged_def, &filtered);
        assert_eq!(list.rows.len(), 1);
        assert!(list.passage.is_some());
        assert_eq!(calls, 2);
    }

    /// The direct `Mode::Panel` screen path in `View::assemble` produces the
    /// exact same `Screen` (spans, colours, selections, picks) as serializing
    /// `list_rows` through `frame_content` and reparsing with `Screen::parse`,
    /// in both languages and sizes, including refusal banners and filtered lists.
    /// Why: bypassing the ANSI round-trip must stay 100% byte-identical.
    /// How: compare `screen` and `screen_without_map_with` against the legacy
    /// `frame_content` + `Screen::parse` pipeline.
    #[test]
    fn direct_panel_screen_matches_parsed_frame_byte_for_byte() {
        for filter in ["", "zzzz-missing"] {
            let mut game = crate::controls::panels::tests::game();
            game.open_panel("diary").unwrap();
            if !filter.is_empty() {
                game.key('/').unwrap();
                for ch in filter.chars() {
                    game.key(ch).unwrap();
                }
                game.key('\n').unwrap();
            }
            for refused in [None, Some(Some(crate::client::Refused::NotNow))] {
                game.refused = refused;
                for language in [Language::Ko, Language::En] {
                    let prepared = PreparedPanel::new(&game, language);
                    for (cols, rows) in [(56, 21), (80, 24)] {
                        let view = View {
                            language,
                            color: true,
                        };
                        let fast = view.screen_without_map_with(&game, cols, rows, &prepared);
                        let raw = view.frame_content(&game, cols, rows, false);
                        let mut slow =
                            super::super::screen::Screen::parse(&raw, &game, (cols, rows));
                        if let Some(Some(kind)) = game.refused {
                            let (tone, text) = view.refusal(kind);
                            let painted =
                                view.paint(tone.ink(), fit_name(&text, usize::from(cols)));
                            let parsed = super::super::screen::Screen::parse(
                                &format!("\n\n{painted}"),
                                &game,
                                (cols, rows),
                            );
                            slow.notice = parsed.notice;
                        }
                        if let Some(made) = view.list_rows(&game, cols, rows) {
                            for (row, made) in slow.body.iter_mut().zip(made) {
                                (row.selected, row.pick) = (made.selected, made.pick);
                            }
                        }
                        assert_eq!(fast, slow, "{language:?} {cols}x{rows} filter={filter:?}");
                        assert_eq!(fast.render(true), slow.render(true));
                        assert_eq!(fast.render(false), slow.render(false));
                    }
                }
            }
        }
    }

    /// Unicode bidi overrides and line separators must be rejected on text
    /// input and stripped from `list.filter`, `list.edit.text`, and `report_rest`
    /// before they can reach `Screen.body`.
    /// Why: bypassing `Screen::parse` must not expose raw unprintable characters.
    /// How: test `edit_key` rejection and pass injected bidi characters through
    /// `finalize_list` and `list_rows_from`.
    #[test]
    fn unprintable_bidi_chars_are_rejected_and_cleaned() {
        let mut game = crate::controls::panels::tests::game();
        game.open_panel("diary").unwrap();
        game.key('/').unwrap();
        for ch in [
            '\u{202e}', '\u{2066}', '\u{200e}', '\u{200f}', '\u{061c}', '\u{2028}', '\u{2029}',
        ] {
            assert!(game.key(ch).is_err(), "accepted {ch:?}");
        }
        game.key('\u{1b}').unwrap();

        let dirty = "ab\u{202e}cd\u{2066}ef\u{2028}gh";
        let menu = PanelMenu {
            id: "count".into(),
            filter: dirty.into(),
            edit: Some(crate::controls::panels::Edit {
                field: "filter".into(),
                label: ["검색".into(), "Filter".into()],
                text: dirty.into(),
                limit: 64,
            }),
            ..PanelMenu::default()
        };
        fn stub_content(_: &Session, _: &PanelMenu, _: Language) -> ListPanel {
            ListPanel::new("count", "Count")
        }
        fn stub_available(_: &Session) -> bool {
            true
        }
        fn stub_open(_: &Session) -> crate::controls::panels::Step {
            crate::controls::panels::Step::Free
        }
        fn stub_choose(
            _: &mut Session,
            _: u64,
            _: &crate::controls::panels::Deed,
        ) -> anyhow::Result<crate::controls::panels::Step> {
            Ok(crate::controls::panels::Step::Free)
        }
        let def = PanelDef {
            id: "count",
            key: None,
            label: ("셈", "Count"),
            available: stub_available,
            open: stub_open,
            content: stub_content,
            choose: stub_choose,
        };
        let mut list = stub_content(&game, &menu, Language::En);
        finalize_list(
            &mut list,
            &def,
            &game,
            &menu,
            &menu,
            Language::En,
            None,
            None,
        );
        assert_eq!(list.filter, "abcdefgh");
        assert_eq!(list.edit.as_ref().unwrap().text, "abcdefgh");
        assert!(list
            .filter
            .chars()
            .all(|c| !super::super::screen::unprintable(c)));
        let view = View {
            language: Language::En,
            color: false,
        };
        let rendered = view.list_rows_from(&game, Some(&list), 80, 24);
        assert!(rendered
            .iter()
            .flat_map(|row| row.line.iter())
            .flat_map(|span| span.text.chars())
            .all(|c| !super::super::screen::unprintable(c)));
    }

    /// What: the shared list footer hides `P save` / `P 저장` once the
    /// survivor is dead while keeping it for living sessions. Why: #358 showed
    /// an unusable save shortcut on the dead victory summary. How: call
    /// `View::list_keys` on the default panel game before and after setting
    /// `Phase::Dead`.
    #[test]
    fn dead_list_footer_omits_save_shortcut() {
        let mut game = crate::controls::panels::tests::game();
        for (language, save_hint, close_hint) in [
            (Language::En, "P save", "Esc close"),
            (Language::Ko, "P 저장", "Esc 닫기"),
        ] {
            let view = View {
                language,
                color: false,
            };
            game.mission.phase = crate::mission::Phase::Exploring;
            let alive = view.list_keys(&game);
            assert!(alive.contains(save_hint), "{alive}");
            assert!(alive.contains(close_hint), "{alive}");

            game.mission.phase = crate::mission::Phase::Dead;
            let dead = view.list_keys(&game);
            assert!(!dead.contains(save_hint), "{dead}");
            assert!(dead.contains(close_hint), "{dead}");
        }
    }

    /// What: dangerous `[Y]` confirmation actions show `"그래도 말하기"` /
    /// `"Say it anyway"` only in dialogue (`talk`), and `"그래도 실행"` /
    /// `"Run anyway"` on terminals and other panels (#543).
    /// Why: `view/panels.rs` previously rewrote every panel's dangerous `.`
    /// action to dialogue phrasing, including missile silo `miss_disarm`.
    /// How: call `finalize_list` on stub `talk` and `terminal` lists carrying
    /// a selected `danger` row in both languages.
    #[test]
    fn danger_confirm_label_matches_panel_kind() {
        let game = crate::controls::panels::tests::game();
        let menu = PanelMenu::default();
        let stub = |id: &'static str| {
            let mut list = ListPanel::new(id, id);
            let mut row = PanelRow::new(1, ["danger"]);
            row.selected = true;
            row.danger = true;
            list.rows.push(row);
            list.actions.push(ActionItem {
                key: Some('.'),
                label: "Confirm".to_owned(),
                pick: Command::Key { key: '.' },
            });
            list
        };
        let def = PanelDef {
            id: "stub",
            key: None,
            label: ("stub", "stub"),
            available: |_| true,
            open: |_| crate::controls::panels::Step::Free,
            content: |_, _, _| ListPanel::new("stub", "stub"),
            choose: |_, _, _| Ok(crate::controls::panels::Step::Free),
        };
        for (lang, talk_want, term_want) in [
            (Language::En, "Say it anyway", "Run anyway"),
            (Language::Ko, "그래도 말하기", "그래도 실행"),
        ] {
            let mut talk = stub("talk");
            finalize_list(&mut talk, &def, &game, &menu, &menu, lang, None, None);
            assert_eq!(talk.actions[0].key, Some('y'));
            assert_eq!(talk.actions[0].label, talk_want);

            let mut terminal = stub("terminal");
            finalize_list(&mut terminal, &def, &game, &menu, &menu, lang, None, None);
            assert_eq!(terminal.actions[0].key, Some('y'));
            assert_eq!(terminal.actions[0].label, term_want);
        }
    }
}
