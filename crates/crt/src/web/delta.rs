//! Per-connection incremental `Scene` delta encoder for `crt --web`.
//!
//! Keeps `Welcome`, zone/floor/size transitions, action rollbacks, and large
//! resets as full snapshots. Scenario windows name squares that look alike
//! together, and incremental turns use compact memory triples. Incremental
//! turns also keep a stable, append-only per-connection string id table.

use std::{collections::BTreeMap, fmt};

use crt_core::{Direction, Point};
use serde::{ser, Serialize};

use crate::{
    client::{sounds::Heard, status::Status},
    controls::Mode,
    view::{
        marks::{Mark, Tone},
        panels::ListPanel,
        question::Prompt,
        scene::{
            Avatar, Below, Body, Cell, Contents, Creature, Field, Figure, Flashes, Id, MapWindow,
            Resident, Scene, Sprite, TileStyle, Trap, VehicleTile,
        },
        screen::Screen,
        snapshot::{ActionItem, Hud, LogEntry, OvermapMini, Snapshot},
        tutorial, Language,
    },
};

mod alike;
#[cfg(test)]
mod chat;
#[cfg(test)]
mod diary;
#[cfg(test)]
mod nearby;
#[cfg(test)]
mod panels;

use alike::{Lower, Remembered, Shown};

/// Upper bound on a connection's append-only id table before resetting with a
/// full snapshot so `u16` indices can never overflow in marathon sessions.
const MAX_STABLE_IDS: usize = 4096;

/// Above this many removed cells in one turn (e.g. same-zone restart or load),
/// emit a clean full snapshot instead of a long removal list.
const MAX_DELTA_REMOVALS: usize = 64;

#[derive(Debug)]
struct ExtractIdError;

impl fmt::Display for ExtractIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected u16 id")
    }
}

impl std::error::Error for ExtractIdError {}

impl ser::Error for ExtractIdError {
    fn custom<T: fmt::Display>(_msg: T) -> Self {
        Self
    }
}

struct IdExtractor;

impl ser::Serializer for IdExtractor {
    type Ok = u16;
    type Error = ExtractIdError;

    type SerializeSeq = ser::Impossible<u16, ExtractIdError>;
    type SerializeTuple = ser::Impossible<u16, ExtractIdError>;
    type SerializeTupleStruct = ser::Impossible<u16, ExtractIdError>;
    type SerializeTupleVariant = ser::Impossible<u16, ExtractIdError>;
    type SerializeMap = ser::Impossible<u16, ExtractIdError>;
    type SerializeStruct = ser::Impossible<u16, ExtractIdError>;
    type SerializeStructVariant = ser::Impossible<u16, ExtractIdError>;

    fn serialize_bool(self, _v: bool) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_i8(self, _v: i8) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_i16(self, _v: i16) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_i32(self, _v: i32) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_i64(self, _v: i64) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_u8(self, _v: u8) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_u16(self, v: u16) -> Result<u16, ExtractIdError> {
        Ok(v)
    }
    fn serialize_u32(self, _v: u32) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_u64(self, _v: u64) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_f32(self, _v: f32) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_f64(self, _v: f64) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_char(self, _v: char) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_str(self, _v: &str) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_bytes(self, _v: &[u8]) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_none(self) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_some<T: ?Sized + Serialize>(self, _value: &T) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_unit(self) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
    ) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<u16, ExtractIdError> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<u16, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, ExtractIdError> {
        Err(ExtractIdError)
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, ExtractIdError> {
        Err(ExtractIdError)
    }
}

#[inline]
pub(super) fn extract_id(id: Id) -> u16 {
    id.serialize(IdExtractor)
        .expect("view::scene::Id serializes as u16")
}

#[inline]
fn remap_id(id: Id, remap: &[u16]) -> u16 {
    remap[usize::from(extract_id(id))]
}

fn unlinked(links: &u8) -> bool {
    *links == 0
}

fn cell_at(cell: &Cell) -> Point {
    match *cell {
        Cell::Memory { at, .. } | Cell::Shown { at, .. } => at,
    }
}

enum WireHud<'a> {
    Borrowed(&'a Hud),
    Redacted(Box<Hud>),
}

impl Serialize for WireHud<'_> {
    fn serialize<S: ser::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Borrowed(hud) => hud.serialize(serializer),
            Self::Redacted(hud) => hud.serialize(serializer),
        }
    }
}

enum WireScreen<'a> {
    Borrowed(&'a Screen),
    Redacted(Box<Screen>),
}

impl Serialize for WireScreen<'_> {
    fn serialize<S: ser::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Borrowed(screen) => screen.serialize(serializer),
            Self::Redacted(screen) => screen.serialize(serializer),
        }
    }
}

fn line_has_seed(line: &[crate::view::screen::Span], tokens: &[String]) -> bool {
    line.iter()
        .any(|span| tokens.iter().any(|tok| span.text.contains(tok.as_str())))
}

fn scrub_str(text: &mut String, padded: &[String], bare: &[String]) {
    for pat in padded {
        if text.contains(pat.as_str()) {
            *text = text.replace(pat.as_str(), "");
        }
    }
    for pat in bare {
        if text.contains(pat.as_str()) {
            *text = text.replace(pat.as_str(), "");
        }
    }
}

fn scrub_line(line: &mut [crate::view::screen::Span], padded: &[String], bare: &[String]) {
    for span in line {
        scrub_str(&mut span.text, padded, bare);
    }
}

fn seed_patterns(seed: u64, language: Language) -> (Vec<String>, Vec<String>) {
    let localized = language.text("시드", "Seed");
    let labels = [localized, "Seed", "시드"];
    let bare: Vec<String> = labels
        .iter()
        .map(|label| format!("{label} {seed}"))
        .collect();
    let padded: Vec<String> = labels
        .iter()
        .map(|label| format!("   {label} {seed}"))
        .collect();
    (padded, bare)
}

fn text_has_seed(text: &str, bare: &[String]) -> bool {
    bare.iter().any(|tok| text.contains(tok.as_str()))
}

enum WireOvermap<'a> {
    Borrowed(&'a Option<OvermapMini>),
    Redacted(Option<OvermapMini>),
}

impl Serialize for WireOvermap<'_> {
    fn serialize<S: ser::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Borrowed(mini) => mini.serialize(serializer),
            Self::Redacted(mini) => mini.serialize(serializer),
        }
    }
}

enum WireMessages<'a> {
    Borrowed(&'a [LogEntry]),
    Redacted(Vec<LogEntry>),
}

impl Serialize for WireMessages<'_> {
    fn serialize<S: ser::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Borrowed(msgs) => msgs.serialize(serializer),
            Self::Redacted(msgs) => msgs.serialize(serializer),
        }
    }
}

fn redact_overmap<'a>(
    mini: &'a Option<OvermapMini>,
    padded: &[String],
    bare: &[String],
) -> WireOvermap<'a> {
    let has_any = mini.as_ref().is_some_and(|m| {
        m.tiles
            .iter()
            .any(|t| t.label.as_deref().is_some_and(|l| text_has_seed(l, bare)))
    });
    if !has_any {
        return WireOvermap::Borrowed(mini);
    }
    let mut redacted = mini.clone();
    if let Some(m) = &mut redacted {
        for tile in &mut m.tiles {
            if let Some(label) = &mut tile.label {
                scrub_str(label, padded, bare);
            }
        }
    }
    WireOvermap::Redacted(redacted)
}

fn redact_messages<'a>(
    messages: &'a [LogEntry],
    padded: &[String],
    bare: &[String],
) -> WireMessages<'a> {
    if !messages.iter().any(|m| text_has_seed(&m.text, bare)) {
        return WireMessages::Borrowed(messages);
    }
    let mut redacted = messages.to_vec();
    for entry in &mut redacted {
        scrub_str(&mut entry.text, padded, bare);
    }
    WireMessages::Redacted(redacted)
}

fn redact_screen<'a>(screen: &'a Screen, padded: &[String], bare: &[String]) -> WireScreen<'a> {
    let has_any = line_has_seed(&screen.title, bare)
        || screen
            .objective
            .as_deref()
            .is_some_and(|l| line_has_seed(l, bare))
        || screen
            .notice
            .as_deref()
            .is_some_and(|l| line_has_seed(l, bare))
        || screen.body.iter().any(|row| line_has_seed(&row.line, bare));
    if !has_any {
        return WireScreen::Borrowed(screen);
    }
    let mut redacted = screen.clone();
    scrub_line(&mut redacted.title, padded, bare);
    if let Some(obj) = &mut redacted.objective {
        scrub_line(obj, padded, bare);
    }
    if let Some(notice) = &mut redacted.notice {
        scrub_line(notice, padded, bare);
    }
    for row in &mut redacted.body {
        scrub_line(&mut row.line, padded, bare);
    }
    WireScreen::Redacted(Box::new(redacted))
}

/// Wire snapshot matching `view::snapshot::Snapshot` JSON fields, with `scene`
/// encoded either as a full snapshot or as a per-connection incremental delta.
#[derive(Serialize)]
pub(super) struct WireSnapshot<'a> {
    language: Language,
    mode: Mode,
    action: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    question: &'a Option<Prompt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    goals: &'a Option<tutorial::GoalPanel>,
    status: std::borrow::Cow<'a, Status>,
    map: bool,
    editing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    item_action: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trade_edit: Option<&'a crate::view::panels::EditView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trade: Option<&'a crate::view::community::TradeSheet>,
    scrollable: bool,
    screen: WireScreen<'a>,
    scene: WireScene<'a>,
    hud: WireHud<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    actions: Option<&'a [ActionItem]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    suggested_actions: Option<&'a [&'static str]>,
    navigation: &'a [ActionItem],
    #[serde(skip_serializing_if = "Option::is_none")]
    list: &'a Option<ListPanel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    flames: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    healing: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    blast_toll: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trap: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vehicle: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grabbed: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    injuries_alert: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aim: &'a Option<crate::view::snapshot::AimInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    guide: &'a Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    visuals: bool,
    #[serde(skip_serializing_if = "overmap_is_none")]
    overmap_mini: WireOvermap<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    map_notes: Option<&'a crate::map_notes::NoteSheet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chart_tiles: Option<&'a crate::view::chart::ChartTiles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    look_sheet: Option<&'a crate::view::look::sheet::LookSheet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    journal: Option<&'a crate::view::community::JournalSheet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    powers: Option<&'a crate::view::power_sheet::PowerSheet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    log_now: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    nearby: &'a Vec<crate::view::snapshot::NearbyEntity>,
    #[serde(skip_serializing_if = "messages_is_empty")]
    messages: WireMessages<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    character_sheet: &'a Option<crate::view::snapshot::CharacterSheet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inventory: Option<&'a crate::view::snapshot::InventorySheet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    construction: Option<&'a crate::view::snapshot::ConstructionSheet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recipes: Option<&'a crate::view::snapshot::RecipeSheet>,
    heard: &'a Heard,
    /// Fields left out because they are those of the previous frame.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    same: Vec<&'static str>,
}

fn overmap_is_none(mini: &WireOvermap<'_>) -> bool {
    match mini {
        WireOvermap::Borrowed(opt) => opt.is_none(),
        WireOvermap::Redacted(opt) => opt.is_none(),
    }
}

fn messages_is_empty(msgs: &WireMessages<'_>) -> bool {
    match msgs {
        WireMessages::Borrowed(slice) => slice.is_empty(),
        WireMessages::Redacted(vec) => vec.is_empty(),
    }
}

impl<'a> WireSnapshot<'a> {
    fn from_snapshot(snapshot: &'a Snapshot, scene: WireScene<'a>, redact_seed: bool) -> Self {
        let Snapshot {
            language,
            mode,
            action,
            question,
            goals,
            status,
            map,
            editing,
            item_action,
            trade_edit,
            trade,
            scrollable,
            screen,
            scene: _,
            spectator_scene,
            hud,
            actions,
            suggested_actions,
            navigation,
            list,
            flames,
            healing,
            blast_toll,
            trap,
            vehicle,
            grabbed,
            injuries_alert,
            aim,
            guide,
            visuals,
            overmap_mini,
            public_chart,
            map_notes,
            chart_tiles,
            look_sheet,
            journal,
            powers,
            log_now,
            nearby,
            messages,
            character_sheet,
            inventory,
            construction,
            recipes,
            heard,
        } = snapshot;
        // Both list data and the text screen can echo a draft or active filter.
        // Chat's ordinary `/` menu search stays public (only its character-
        // limited speech drafts are private); on every other ListPanel, active
        // text edits and filters stay private. Personal diary and preference
        // panels stay private altogether. A V search or priority also changes
        // which items are shown or highlighted, and the selected creature's
        // a/r buttons disclose personal rules.
        let private_query = redact_seed
            && list.as_ref().is_some_and(|panel| {
                if panel.id == "chat" {
                    panel
                        .edit
                        .as_ref()
                        .is_some_and(|edit| edit.char_limit.is_some())
                } else {
                    panel.edit.is_some()
                        || !panel.filter.is_empty()
                        || panel.id == crate::safe_mode::PANEL.id
                        || panel.id == crate::view::diary::ID
                        || panel.id == crate::controls::options::PANEL.id
                        || matches!(panel.id, "auto_notes" | "distractions")
                        || panel.id == crate::controls::look::LIST_ITEMS.id
                            && (panel.actions.iter().any(|action| {
                                action.key.is_some_and(|key| {
                                    matches!(key, 'a' | 'r') && !panel.whole.contains(&key)
                                })
                            }) || panel
                                .nearby
                                .as_ref()
                                .is_some_and(|v| v.high_priority || v.low_priority))
                }
            });
        let private_panel = private_query || redact_seed && spectator_scene.is_some();
        let (screen, overmap_mini) = match public_chart {
            Some(chart) if redact_seed => (chart.screen.as_ref().unwrap_or(screen), &chart.mini),
            _ => (screen, overmap_mini),
        };
        let (wire_hud, wire_screen, wire_overmap, wire_messages) = if redact_seed {
            if let Some(seed) = hud.seed {
                let mut clean_hud = hud.clone();
                clean_hud.seed = None;
                let (padded, bare) = seed_patterns(seed, *language);
                (
                    WireHud::Redacted(Box::new(clean_hud)),
                    redact_screen(screen, &padded, &bare),
                    redact_overmap(overmap_mini, &padded, &bare),
                    redact_messages(messages, &padded, &bare),
                )
            } else {
                (
                    WireHud::Borrowed(hud),
                    WireScreen::Borrowed(screen),
                    WireOvermap::Borrowed(overmap_mini),
                    WireMessages::Borrowed(messages),
                )
            }
        } else {
            (
                WireHud::Borrowed(hud),
                WireScreen::Borrowed(screen),
                WireOvermap::Borrowed(overmap_mini),
                WireMessages::Borrowed(messages),
            )
        };
        Self {
            language: *language,
            mode: if private_panel { Mode::Move } else { *mode },
            action: *action,
            question,
            goals,
            status: if redact_seed && status.private_route {
                std::borrow::Cow::Owned(Status {
                    route: None,
                    ..status.clone()
                })
            } else {
                std::borrow::Cow::Borrowed(status)
            },
            map: private_panel || *map,
            editing: !private_panel && *editing,
            item_action: *item_action,
            trade: if redact_seed { None } else { trade.as_deref() },
            trade_edit: if redact_seed {
                None
            } else {
                trade_edit.as_ref()
            },
            scrollable: !private_panel && *scrollable,
            screen: if private_panel {
                WireScreen::Redacted(Box::new(Screen {
                    cols: screen.cols,
                    rows: screen.rows,
                    title: Vec::new(),
                    objective: None,
                    notice: None,
                    body: Vec::new(),
                }))
            } else {
                wire_screen
            },
            scene,
            hud: wire_hud,
            actions: Some(if private_panel { &[] } else { actions }),
            suggested_actions: (!redact_seed && !suggested_actions.is_empty())
                .then_some(suggested_actions),
            navigation: if private_panel { &[] } else { navigation },
            list: if private_panel { &None } else { list },
            flames,
            healing,
            blast_toll,
            trap,
            vehicle,
            grabbed,
            injuries_alert,
            aim,
            guide,
            visuals: *visuals,
            overmap_mini: wire_overmap,
            map_notes: if redact_seed {
                None
            } else {
                map_notes.as_deref()
            },
            chart_tiles: if redact_seed {
                None
            } else {
                chart_tiles.as_deref()
            },
            look_sheet: if redact_seed {
                None
            } else {
                look_sheet.as_deref()
            },
            journal: if redact_seed {
                None
            } else {
                journal.as_deref()
            },
            powers: if redact_seed { None } else { powers.as_deref() },
            log_now: log_now.filter(|_| !redact_seed),
            nearby,
            messages: wire_messages,
            character_sheet,
            inventory: if redact_seed {
                None
            } else {
                inventory.as_deref()
            },
            // The spectator keeps the existing, redacted text-only view.
            construction: if redact_seed {
                None
            } else {
                construction.as_deref()
            },
            recipes: if redact_seed {
                None
            } else {
                recipes.as_deref()
            },
            heard,
            same: Vec::new(),
        }
    }
}

fn tile_styles<'a>(scene: &'a Scene, ids: &[String]) -> BTreeMap<&'a str, &'a TileStyle> {
    ids.iter()
        .filter_map(|id| scene.looks.get_key_value(id))
        .map(|(id, style)| (id.as_str(), style))
        .collect()
}

#[derive(Serialize)]
struct WireScene<'a> {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    delta: bool,
    zone: &'a str,
    floor: i8,
    width: u16,
    height: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<MapWindow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ids: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ids_append: Vec<String>,
    /// Only for the ids that this frame names for the first time.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    looks: BTreeMap<&'a str, &'a TileStyle>,
    cells: Vec<Shown>,
    /// Compact entries for remembered squares.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mem: Vec<Remembered>,
    /// Compact `[x, y]` entries for cells that became unseen in delta frames.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    removed: Vec<(u16, u16)>,
    bodies: Vec<WireBody>,
    npcs: Vec<WireResident>,
    /// In delta frames only what changed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    below: Vec<Lower>,
    /// Squares, counted as in `Shown::Alike`, that no longer show a lower
    /// floor.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    below_removed: Vec<i64>,
    monsters: Vec<WireCreature>,
    player: WireAvatar,
    marks: &'a [Mark],
    guided: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    focus: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    flashes: Option<&'a Flashes>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "seen", rename_all = "snake_case")]
enum WireCell {
    Memory {
        at: Point,
        glyph: char,
        #[serde(skip_serializing_if = "Option::is_none")]
        terrain: Option<WireSprite>,
        #[serde(skip_serializing_if = "Option::is_none")]
        furniture: Option<WireSprite>,
        #[serde(skip_serializing_if = "Option::is_none")]
        vehicle: Option<Box<WireVehicleTile>>,
    },
    Shown {
        at: Point,
        terrain: WireSprite,
        #[serde(skip_serializing_if = "Option::is_none")]
        furniture: Option<WireSprite>,
        #[serde(skip_serializing_if = "Option::is_none")]
        contents: Option<Box<WireContents>>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        dim: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct WireSprite {
    id: u16,
    glyph: char,
    #[serde(skip_serializing_if = "unlinked")]
    links: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
struct WireContents {
    #[serde(skip_serializing_if = "Option::is_none")]
    vehicle: Option<WireVehicleTile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    item: Option<u16>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    more_items: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    trap: Option<WireTrap>,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<WireField>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct WireVehicleTile {
    facing: Direction,
    part: u16,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    looks: Vec<u16>,
    glyph: char,
    color: u8,
    seed: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    laden: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    moving: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    broken: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct WireTrap {
    id: u16,
    glyph: char,
    dangerous: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct WireField {
    id: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    fallback: Option<u16>,
    glyph: char,
    tone: Tone,
    level: u8,
    #[serde(skip_serializing_if = "unlinked")]
    links: u8,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    covers: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct WireBelow {
    at: Point,
    depth: u8,
    terrain: WireSprite,
    #[serde(skip_serializing_if = "Option::is_none")]
    furniture: Option<WireSprite>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vehicle: Option<WireVehicleTile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    item: Option<u16>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    more_items: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<WireBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    npc: Option<WireResident>,
    #[serde(skip_serializing_if = "Option::is_none")]
    monster: Option<WireCreature>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct WireBody {
    at: Point,
    id: u16,
    rises: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct WireCreature {
    at: Point,
    id: u16,
    seed: u32,
    glyph: char,
    burning: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct WireResident {
    at: Point,
    seed: u32,
    hostile: bool,
    #[serde(flatten)]
    figure: Figure<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct WireAvatar {
    at: Point,
    #[serde(skip_serializing_if = "Option::is_none")]
    facing: Option<Direction>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    face_left: bool,
    #[serde(flatten)]
    figure: Figure<u16>,
}

fn map_sprite(s: &Sprite, remap: &[u16]) -> WireSprite {
    WireSprite {
        id: remap_id(s.id, remap),
        glyph: s.glyph,
        links: s.links,
    }
}

fn map_vehicle(v: &VehicleTile, remap: &[u16]) -> WireVehicleTile {
    WireVehicleTile {
        facing: v.facing,
        part: remap_id(v.part, remap),
        looks: v.looks.iter().map(|&id| remap_id(id, remap)).collect(),
        glyph: v.glyph,
        color: v.color,
        seed: v.seed,
        laden: v.laden,
        moving: v.moving,
        broken: v.broken,
        open: v.open,
    }
}

fn map_trap(t: &Trap, remap: &[u16]) -> WireTrap {
    WireTrap {
        id: remap_id(t.id, remap),
        glyph: t.glyph,
        dangerous: t.dangerous,
    }
}

fn map_field(f: &Field, remap: &[u16]) -> WireField {
    WireField {
        id: remap_id(f.id, remap),
        fallback: f.fallback.map(|id| remap_id(id, remap)),
        glyph: f.glyph,
        tone: f.tone,
        level: f.level,
        links: f.links,
        covers: f.covers,
    }
}

fn map_contents(c: &Contents, remap: &[u16]) -> WireContents {
    WireContents {
        vehicle: c.vehicle.as_ref().map(|v| map_vehicle(v, remap)),
        item: c.item.map(|id| remap_id(id, remap)),
        more_items: c.more_items,
        trap: c.trap.as_ref().map(|t| map_trap(t, remap)),
        field: c.field.as_ref().map(|f| map_field(f, remap)),
    }
}

fn map_cell(cell: &Cell, remap: &[u16]) -> WireCell {
    match cell {
        Cell::Memory {
            at,
            glyph,
            terrain,
            furniture,
            vehicle,
        } => WireCell::Memory {
            at: *at,
            glyph: *glyph,
            terrain: terrain.as_ref().map(|t| map_sprite(t, remap)),
            furniture: furniture.as_ref().map(|f| map_sprite(f, remap)),
            vehicle: vehicle.as_ref().map(|v| Box::new(map_vehicle(v, remap))),
        },
        Cell::Shown {
            at,
            terrain,
            furniture,
            contents,
            dim,
        } => WireCell::Shown {
            at: *at,
            dim: *dim,
            terrain: map_sprite(terrain, remap),
            furniture: furniture.as_ref().map(|f| map_sprite(f, remap)),
            contents: contents.as_ref().map(|c| Box::new(map_contents(c, remap))),
        },
    }
}

fn map_body(b: &Body, remap: &[u16]) -> WireBody {
    WireBody {
        at: b.at,
        id: remap_id(b.id, remap),
        rises: b.rises,
    }
}

fn map_creature(c: &Creature, remap: &[u16]) -> WireCreature {
    WireCreature {
        at: c.at,
        id: remap_id(c.id, remap),
        seed: c.seed,
        glyph: c.glyph,
        burning: c.burning,
    }
}

fn map_avatar(a: &Avatar, remap: &[u16]) -> WireAvatar {
    WireAvatar {
        at: a.at,
        facing: a.facing,
        face_left: a.face_left,
        figure: a.figure.map(|id| remap_id(id, remap)),
    }
}

fn map_npc(n: &Resident, remap: &[u16]) -> WireResident {
    WireResident {
        at: n.at,
        seed: n.seed,
        hostile: n.hostile,
        figure: n.figure.map(|id| remap_id(id, remap)),
    }
}

fn map_below(b: &Below, remap: &[u16]) -> WireBelow {
    WireBelow {
        at: b.at,
        depth: b.depth,
        terrain: map_sprite(&b.terrain, remap),
        furniture: b.furniture.as_ref().map(|f| map_sprite(f, remap)),
        vehicle: b.vehicle.as_ref().map(|v| map_vehicle(v, remap)),
        item: b.item.map(|id| remap_id(id, remap)),
        more_items: b.more_items,
        body: b.body.as_ref().map(|body| map_body(body, remap)),
        npc: b.npc.as_ref().map(|n| map_npc(n, remap)),
        monster: b.monster.as_ref().map(|m| map_creature(m, remap)),
    }
}

fn sprite_matches(prev: &WireSprite, next: &Sprite, remap: &[u16]) -> bool {
    prev.id == remap_id(next.id, remap) && prev.glyph == next.glyph && prev.links == next.links
}

fn opt_sprite_matches(prev: Option<&WireSprite>, next: Option<&Sprite>, remap: &[u16]) -> bool {
    match (prev, next) {
        (None, None) => true,
        (Some(a), Some(b)) => sprite_matches(a, b, remap),
        _ => false,
    }
}

/// The part decides its looks, letter and color, but a letter also turns.
fn vehicle_matches(prev: &WireVehicleTile, next: &VehicleTile, remap: &[u16]) -> bool {
    prev.part == remap_id(next.part, remap)
        && prev.facing == next.facing
        && prev.glyph == next.glyph
        && prev.seed == next.seed
        && prev.laden == next.laden
        && prev.moving == next.moving
        && prev.broken == next.broken
        && prev.open == next.open
}

fn contents_matches(prev: &WireContents, next: &Contents, remap: &[u16]) -> bool {
    prev.more_items == next.more_items
        && prev.item == next.item.map(|id| remap_id(id, remap))
        && match (prev.trap, next.trap) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.id == remap_id(b.id, remap) && a.glyph == b.glyph && a.dangerous == b.dangerous
            }
            _ => false,
        }
        && match (prev.field, next.field) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.id == remap_id(b.id, remap)
                    && a.fallback == b.fallback.map(|id| remap_id(id, remap))
                    && a.glyph == b.glyph
                    && a.tone == b.tone
                    && a.level == b.level
                    && a.links == b.links
                    && a.covers == b.covers
            }
            _ => false,
        }
        && match (prev.vehicle.as_ref(), next.vehicle.as_ref()) {
            (None, None) => true,
            (Some(a), Some(b)) => vehicle_matches(a, b, remap),
            _ => false,
        }
}

/// Allocation-free equality check between a previously transmitted `WireCell`
/// and a newly produced `Cell` under `remap`.
fn cell_matches(prev: &WireCell, next: &Cell, remap: &[u16]) -> bool {
    match (prev, next) {
        (
            WireCell::Memory {
                at: a,
                glyph: g_prev,
                terrain: t_prev,
                furniture: f_prev,
                vehicle: v_prev,
            },
            Cell::Memory {
                at: b,
                glyph: g_next,
                terrain: t_next,
                furniture: f_next,
                vehicle: v_next,
            },
        ) => {
            a == b
                && g_prev == g_next
                && opt_sprite_matches(t_prev.as_ref(), t_next.as_ref(), remap)
                && opt_sprite_matches(f_prev.as_ref(), f_next.as_ref(), remap)
                && match (v_prev.as_deref(), v_next.as_ref()) {
                    (None, None) => true,
                    (Some(va), Some(vb)) => vehicle_matches(va, vb, remap),
                    _ => false,
                }
        }
        (
            WireCell::Shown {
                at: a,
                terrain: t_prev,
                furniture: f_prev,
                contents: c_prev,
                dim: d_prev,
            },
            Cell::Shown {
                at: b,
                terrain: t_next,
                furniture: f_next,
                contents: c_next,
                dim: d_next,
            },
        ) => {
            a == b
                && d_prev == d_next
                && sprite_matches(t_prev, t_next, remap)
                && opt_sprite_matches(f_prev.as_ref(), f_next.as_ref(), remap)
                && match (c_prev.as_deref(), c_next.as_ref()) {
                    (None, None) => true,
                    (Some(ca), Some(cb)) => contents_matches(ca, cb, remap),
                    _ => false,
                }
        }
        _ => false,
    }
}

/// Name the squares of one look together on the wide maps of BN worlds. The
/// small maps of the older modes keep an entry for each square.
fn shown_entries(cells: Vec<WireCell>, scene: &Scene) -> Vec<Shown> {
    if scene.window.is_some() {
        alike::group_shown(cells, scene.width)
    } else {
        cells.into_iter().map(Shown::One).collect()
    }
}

fn lower_entries(below: Vec<WireBelow>, scene: &Scene) -> Vec<Lower> {
    if scene.window.is_some() {
        alike::group_lower(below, scene.width)
    } else {
        below.into_iter().map(Lower::One).collect()
    }
}

impl WireCell {
    /// The ground and the furniture, as far as this cell names them.
    fn kind(&self) -> (Option<WireSprite>, Option<WireSprite>) {
        match *self {
            Self::Memory {
                terrain, furniture, ..
            } => (terrain, furniture),
            Self::Shown {
                terrain, furniture, ..
            } => (Some(terrain), furniture),
        }
    }
}

fn memory_entries(mem: Vec<(WireCell, bool)>, scene: &Scene) -> Vec<Remembered> {
    alike::group_memory(mem, scene.width, scene.window.is_some())
}

/// Per-connection scene state that produces full snapshots on initial connect
/// and zone/floor/reset transitions, and compact cell deltas on incremental turns.
pub(super) struct SceneEncoder {
    zone: String,
    floor: i8,
    width: u16,
    height: u16,
    last_action: u64,
    ids: Vec<String>,
    id_index: BTreeMap<String, u16>,
    cells: Vec<Option<WireCell>>,
    /// The squares of lower floors, by row and column.
    below: BTreeMap<(u16, u16), WireBelow>,
    has_state: bool,
    /// Generation of the last encoded `Scene` for the O(1) unchanged-scene fast path.
    last_scene_gen: Option<u64>,
    last_remap: Vec<u16>,
    last_focus: Option<Point>,
    last_marks: Vec<Mark>,
    /// The bulky parts that rarely change, as this connection last got them.
    actions: Vec<ActionItem>,
    overmap: Option<OvermapMini>,
}

impl SceneEncoder {
    pub(super) fn new() -> Self {
        Self {
            zone: String::new(),
            floor: 0,
            width: 0,
            height: 0,
            last_action: 0,
            ids: Vec::new(),
            id_index: BTreeMap::new(),
            cells: Vec::new(),
            below: BTreeMap::new(),
            has_state: false,
            last_scene_gen: None,
            last_remap: Vec::new(),
            last_focus: None,
            last_marks: Vec::new(),
            actions: Vec::new(),
            overmap: None,
        }
    }

    /// Encodes `snapshot` for a `Player` connection, updating internal baseline
    /// state and preserving all fields verbatim.
    #[cfg(test)]
    pub(super) fn encode<'a>(&mut self, snapshot: &'a Snapshot) -> WireSnapshot<'a> {
        self.encode_for_role(snapshot, false)
    }

    /// Encodes `snapshot` for this connection, redacting world/PRNG seed data
    /// when `redact_seed` is `true` (`?role=watch` spectators).
    pub(super) fn encode_for_role<'a>(
        &mut self,
        snapshot: &'a Snapshot,
        redact_seed: bool,
    ) -> WireSnapshot<'a> {
        let scene = snapshot.web_scene(redact_seed);
        let total = usize::from(scene.width).checked_mul(usize::from(scene.height));
        let same_frame = self.has_state
            && total.is_some()
            && self.zone == scene.zone
            && self.floor == scene.floor
            && self.width == scene.width
            && self.height == scene.height
            && snapshot.action >= self.last_action;

        if same_frame {
            if let Some(delta_scene) = self.try_encode_delta(scene, snapshot.action, total.unwrap())
            {
                let mut wire = WireSnapshot::from_snapshot(snapshot, delta_scene, redact_seed);
                self.leave_out_repeats(&mut wire);
                return wire;
            }
        }

        let full_scene = self.encode_full(scene, snapshot.action, total);
        let mut wire = WireSnapshot::from_snapshot(snapshot, full_scene, redact_seed);
        // A full frame stands alone.
        self.actions.clear();
        self.overmap = None;
        self.leave_out_repeats(&mut wire);
        wire
    }

    /// The action buttons and the overview map are two thirds of the frame
    /// that answers a step, and a step seldom changes them. Compare what this
    /// connection would get, after any redaction, with what it got last.
    fn leave_out_repeats(&mut self, wire: &mut WireSnapshot<'_>) {
        if let Some(actions) = wire.actions {
            if !actions.is_empty() && self.actions == actions {
                wire.actions = None;
                wire.same.push("actions");
            } else {
                self.actions = actions.to_vec();
            }
        }
        let overmap = match &wire.overmap_mini {
            WireOvermap::Borrowed(mini) => mini.as_ref(),
            WireOvermap::Redacted(mini) => mini.as_ref(),
        };
        if overmap.is_none() || self.overmap.as_ref() != overmap {
            self.overmap = overmap.cloned();
        } else {
            wire.overmap_mini = WireOvermap::Redacted(None);
            wire.same.push("overmap_mini");
        }
    }

    fn try_encode_delta<'a>(
        &mut self,
        scene: &'a Scene,
        action: u64,
        total: usize,
    ) -> Option<WireScene<'a>> {
        if self.cells.len() != total {
            return None;
        }
        if scene.gen != 0
            && self.last_scene_gen == Some(scene.gen)
            && self.last_remap.len() == scene.ids.len()
        {
            self.last_action = action;
            self.last_focus = scene.focus;
            if self.last_marks != scene.marks {
                self.last_marks = scene.marks.clone();
            }
            let remap = &self.last_remap;
            return Some(WireScene {
                delta: true,
                zone: &scene.zone,
                floor: scene.floor,
                width: scene.width,
                height: scene.height,
                window: scene.window,
                ids: None,
                looks: BTreeMap::new(),
                ids_append: Vec::new(),
                cells: Vec::new(),
                mem: Vec::new(),
                removed: Vec::new(),
                bodies: scene.bodies.iter().map(|b| map_body(b, remap)).collect(),
                npcs: scene.npcs.iter().map(|n| map_npc(n, remap)).collect(),
                below: Vec::new(),
                below_removed: Vec::new(),
                monsters: scene
                    .monsters
                    .iter()
                    .map(|m| map_creature(m, remap))
                    .collect(),
                player: map_avatar(&scene.player, remap),
                marks: &scene.marks,
                guided: scene.guided,
                focus: scene.focus,
                flashes: scene.flashes.as_ref(),
            });
        }
        let mut remap = Vec::with_capacity(scene.ids.len());
        let mut ids_append = Vec::new();
        let mut pending: BTreeMap<&str, u16> = BTreeMap::new();
        for name in &scene.ids {
            if let Some(&existing) = self.id_index.get(name.as_str()) {
                remap.push(existing);
            } else if let Some(&staged) = pending.get(name.as_str()) {
                remap.push(staged);
            } else {
                let next_idx = self.ids.len().checked_add(ids_append.len())?;
                if next_idx >= MAX_STABLE_IDS {
                    return None;
                }
                let next_u16 = u16::try_from(next_idx).ok()?;
                pending.insert(name.as_str(), next_u16);
                ids_append.push(name.clone());
                remap.push(next_u16);
            }
        }

        let width_usize = usize::from(scene.width);
        let mut present = vec![false; total];
        let mut changed: Vec<(usize, WireCell)> = Vec::new();
        for cell in &scene.cells {
            let at = cell_at(cell);
            let idx = usize::from(at.y) * width_usize + usize::from(at.x);
            if idx >= total {
                return None;
            }
            present[idx] = true;
            let unchanged = self.cells[idx]
                .as_ref()
                .is_some_and(|prev| cell_matches(prev, cell, &remap));
            if !unchanged {
                changed.push((idx, map_cell(cell, &remap)));
            }
        }

        let mut removed: Vec<(usize, (u16, u16))> = Vec::new();
        for (idx, &seen_now) in present.iter().enumerate() {
            if !seen_now && self.cells[idx].is_some() {
                let x = (idx % width_usize) as u16;
                let y = (idx / width_usize) as u16;
                removed.push((idx, (x, y)));
            }
        }

        // A step can move an entire row of the sight radius off the window.
        // Keep those removals incremental on large continuous maps.
        let limit = if scene.window.is_some() {
            total / 16
        } else {
            MAX_DELTA_REMOVALS
        };
        if removed.len() > limit {
            return None;
        }
        if !scene.cells.is_empty()
            && changed.len().saturating_add(removed.len()) >= scene.cells.len()
        {
            return None;
        }

        for name in &ids_append {
            let id = self.ids.len() as u16;
            self.ids.push(name.clone());
            self.id_index.insert(name.clone(), id);
        }
        let mut changed_shown = Vec::new();
        let mut changed_mem = Vec::new();
        for (idx, wire_cell) in changed {
            let old = self.cells[idx].replace(wire_cell.clone());
            match wire_cell {
                memory @ WireCell::Memory { .. } => {
                    let kept = old.is_some_and(|old| {
                        old.kind() == memory.kind()
                            && matches!(&memory, WireCell::Memory { vehicle: None, .. })
                            && matches!(
                                old,
                                WireCell::Memory { vehicle: None, .. } | WireCell::Shown { .. }
                            )
                    });
                    changed_mem.push((memory, kept));
                }
                shown => changed_shown.push(shown),
            }
        }
        for (idx, _) in &removed {
            self.cells[*idx] = None;
        }
        self.last_action = action;
        let below: BTreeMap<_, _> = scene
            .below
            .iter()
            .map(|b| ((b.at.y, b.at.x), map_below(b, &remap)))
            .collect();
        let mut hidden: Vec<_> = self
            .below
            .keys()
            .filter(|key| !below.contains_key(key))
            .map(|&(y, x)| Point { x, y })
            .collect();
        let lower = below
            .iter()
            .filter(|(key, b)| self.below.get(key) != Some(b))
            .map(|(_, b)| b.clone())
            .collect();
        self.below = below;
        self.last_scene_gen = (scene.gen != 0).then_some(scene.gen);
        self.last_remap = remap.clone();
        self.last_focus = scene.focus;
        self.last_marks = scene.marks.clone();

        Some(WireScene {
            delta: true,
            zone: &scene.zone,
            floor: scene.floor,
            width: scene.width,
            height: scene.height,
            window: scene.window,
            ids: None,
            looks: tile_styles(scene, &ids_append),
            ids_append,
            cells: shown_entries(changed_shown, scene),
            mem: memory_entries(changed_mem, scene),
            removed: removed.into_iter().map(|(_, pt)| pt).collect(),
            bodies: scene.bodies.iter().map(|b| map_body(b, &remap)).collect(),
            npcs: scene.npcs.iter().map(|n| map_npc(n, &remap)).collect(),
            below: lower_entries(lower, scene),
            below_removed: alike::squares(&mut hidden, scene.width),
            monsters: scene
                .monsters
                .iter()
                .map(|m| map_creature(m, &remap))
                .collect(),
            player: map_avatar(&scene.player, &remap),
            marks: &scene.marks,
            guided: scene.guided,
            focus: scene.focus,
            flashes: scene.flashes.as_ref(),
        })
    }

    fn encode_full<'a>(
        &mut self,
        scene: &'a Scene,
        action: u64,
        total: Option<usize>,
    ) -> WireScene<'a> {
        let remap: Vec<u16> = (0..scene.ids.len())
            .map(|i| u16::try_from(i).expect("scene ids fit in u16"))
            .collect();
        let mut cells: Vec<WireCell> = scene.cells.iter().map(|c| map_cell(c, &remap)).collect();

        self.zone.clear();
        self.zone.push_str(&scene.zone);
        self.floor = scene.floor;
        self.width = scene.width;
        self.height = scene.height;
        self.last_action = action;
        self.ids = scene.ids.clone();
        self.id_index.clear();
        for (i, name) in self.ids.iter().enumerate() {
            self.id_index.insert(name.clone(), i as u16);
        }
        if let Some(total) = total {
            let width_usize = usize::from(scene.width);
            self.cells.clear();
            self.cells.resize(total, None);
            let mut valid = true;
            for cell in &cells {
                let at = match *cell {
                    WireCell::Memory { at, .. } | WireCell::Shown { at, .. } => at,
                };
                let idx = usize::from(at.y) * width_usize + usize::from(at.x);
                if idx < total {
                    self.cells[idx] = Some(cell.clone());
                } else {
                    valid = false;
                }
            }
            self.has_state = valid;
        } else {
            self.cells.clear();
            self.has_state = false;
        }

        let below: Vec<_> = scene.below.iter().map(|b| map_below(b, &remap)).collect();
        self.below = below
            .iter()
            .map(|b| ((b.at.y, b.at.x), b.clone()))
            .collect();
        self.last_scene_gen = (self.has_state && scene.gen != 0).then_some(scene.gen);
        self.last_remap = remap.clone();
        self.last_focus = scene.focus;
        self.last_marks = scene.marks.clone();

        // Build the baseline from every cell before compacting the wire
        // copy, so the next step can hide, reveal or remove any memory.
        let mut mem = Vec::new();
        if scene.window.is_some() {
            (cells, mem) = cells
                .into_iter()
                .partition(|cell| matches!(cell, WireCell::Shown { .. }));
        }
        WireScene {
            delta: false,
            zone: &scene.zone,
            floor: scene.floor,
            width: scene.width,
            height: scene.height,
            window: scene.window,
            ids: Some(&scene.ids),
            looks: tile_styles(scene, &scene.ids),
            ids_append: Vec::new(),
            cells: shown_entries(cells, scene),
            mem: memory_entries(mem.into_iter().map(|cell| (cell, false)).collect(), scene),
            removed: Vec::new(),
            bodies: scene.bodies.iter().map(|b| map_body(b, &remap)).collect(),
            npcs: scene.npcs.iter().map(|n| map_npc(n, &remap)).collect(),
            below: lower_entries(below, scene),
            below_removed: Vec::new(),
            monsters: scene
                .monsters
                .iter()
                .map(|m| map_creature(m, &remap))
                .collect(),
            player: map_avatar(&scene.player, &remap),
            marks: &scene.marks,
            guided: scene.guided,
            focus: scene.focus,
            flashes: scene.flashes.as_ref(),
        }
    }
}
