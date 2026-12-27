# Client boundary

Each world has one player and may have read-only spectators (`?role=watch`). The standalone server (`crt --web`) hosts one world. The lobby (`crt --lobby`) hosts separate rooms in one process and binds each player connection to its account and character save.

The packages `f-client-input`, `f-client-output`, `f-client-panel` and `f-client-status` build the boundary. The pure-Rust HTTP/1.1 and RFC 6455 WebSocket front end (`crates/crt/src/web/` and `crates/crt/web/`) and the offline translation layer (`crates/crt/src/translate.rs`) use it. Before play, the server validates character choices against the active BN data. A preview cannot open a room or write a checkpoint.

## Rules for every package that touches the client

- A front end changes the game only through client::apply(Command) and shows only Snapshot, Screen and View::inspect. Code in terminal.rs, graphics/ and web/ never calls Session::key or Session::cancel and never reads World.
- Display language (`Language`, including all 13 offline PO/MO `LOCALES`) is strictly a view parameter passed into `Snapshot::new`, `View`, and `View::inspect`. All `crt-core` translation metadata is `#[serde(skip)]`, `Session::export_language` is never saved, and switching languages never changes simulation state, saves, or recorded command transcripts.
- A new screen is one PanelDef in your own file, one line in controls/panel_list.rs, the `mod` lines, and a function that returns ListPanel data. Do not add a Mode, a text panel, a Command variant or a drawing branch. An old text screen becomes a ListPanel only when your package rewrites it anyway.
- A package that registers a list has crates/crt/src/controls/panel_list.rs in its seam_files. If it is missing, correct packages.json and run plan.py check before the wave starts.
- Lists open by id. Only the five keys ' ` \ ( ) are given out, and their owners are fixed in f-client-panel. Do not take another key.
- Ask for text with Step::Text and for a square or rectangle with Step::Square or Step::Area. Do not build your own editor, encoding or map cursor.
- PanelDef.choose decides from the row id and the deed alone and checks everything itself, because replay calls it without an open screen. Return Changed only when the game state changed, also when no time passed.
- Everything clickable carries the Command to send back. Rows use physical or stored ids, never positions. A choice whose row no longer exists is refused and changes nothing.
- The physical keys P, Q and R belong to save, quit and restart. An action list shows only keys that can also be typed: persuasion is '+', while its old session key 'p' stays valid in replay files and as Key. 'r' may never be a session key: outside text input it reaches the restart code in every menu, and client::apply refuses it. 'q' has no use as a session key.
- A restart always asks (decided by the user). `Restart {}` only opens the question, and `Answer { yes: true }` is the only command that restarts. While `Snapshot.question` is set, a front end shows it over everything else and offers its answers. Save, Load, Slot and Quit close the question and do their own job; every other command only cancels it. A front end sends nothing for the repeats of a held key that answered the question. The question takes no time, is neither recorded nor saved, and `Session::key('r')` and replays never ask.
- Record a new action only through the shared record form. Never change the spelling of an existing recorded action. Test it by doing the action, saving, loading and saving to the same file again.
- Arrow keys and other navigation in lists and menus spend no game time and confirm nothing. On the map and on the vehicle drive screen the arrows are the movement and driving keys.
- Anything new on the map goes through Seen in view/sight.rs and then into Scene. Each new kind needs a test with a hidden object that must be absent from the JSON and a visible one that must be present.
- A new sign on the map is a Mark with shape, tone and glyph. The look of a new field, trap or creature is id, glyph and colour in the view tables. Neither is a match in graphics/.
- Marks of a list show only what the player chose or knows. Only the player's own cursor may lie on an unseen square.
- If a list names something on the map (creature, item, vehicle, trap), it uses the same visibility check. A core query that returns only visible things is the best place for it. If BN tells the player more, write the exception under todo.md '의도적으로 다르게 두는 규칙'.
- A one-time event such as a sound or a flash carries the action number that caused it. A front end remembers the last number it played. It plays nothing for its first snapshot.
- Old text screens use View::paint for colour and never write escape codes themselves.
- Building a Snapshot takes &Session, changes nothing, uses no random numbers and does not depend on an earlier Snapshot. Keep no 'changed since last time' data in Session or a list.
- A type that is read from JSON refuses unknown fields. Write variants without data as `Name {}`; serde ignores deny_unknown_fields for unit variants.
- Camera, zoom, animation, volume, key remapping and timers belong to the front end.
- Never send a checkpoint, a --replay report or a raw error text to a player's client or a watcher. They contain hidden state or file paths. Send the refusal code.
- Do not print to stdout during play. File locations come from the launcher, not from the current directory, HOME or SDL.
- A Session belongs to one player. Do not add player ids, shared menus or locks for several players in one world.
- Check a new screen in Korean and English at 56×21 and 80×24, and once through commands and JSON only.

## Types

A sketch. The names are fixed because the packages are written in parallel; the bodies are not.

```rust
// ===== crates/crt/src/client.rs (f-client-input, wave 0) =====
//! Everything a front end may ask of a running game. No terminal or SDL types.
pub(crate) mod keys;     // Input, translate
pub(crate) mod pointer;  // click; aim and inspect as moved helpers
pub(crate) mod slots;    // Slots, Storage: moved from graphics/slots.rs with tests
pub(crate) mod walk;     // Walk: moved from graphics/travel.rs with tests

/// One request of the player who owns this game. Watchers never send one.
/// Variants without data are `Save {}`: serde accepts unknown fields on a unit variant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Command {
    /// Physical key. keys::translate gives it a meaning in the current state.
    Press { key: Input },
    /// Composed or pasted text without control characters. Refused unless Session::editing().
    Text { text: String },
    /// Exact session key. Lists and buttons send this. Key 'p' is Persuade as in older replays, Press 'p' is Save.
    /// 'r' and 'R' are refused outside text input.
    Key { key: char },
    /// Leave the current screen first (cancel), then Key. The same rule for 'r'.
    Open { key: char },
    /// Free cursor moves in a list.
    Scroll { rows: i32 },
    /// Own coordinates: crt_core::Point does not refuse unknown fields.
    Click { x: u16, y: u16, button: Button },
    /// Start or stop the previewed route. The front end owns the timer and sends Stride.
    Walk {}, Stride {}, Stop {},
    /// Esc: '0' in the start menu, '\u{1b}' in a submenu, quit in Move, else cancel().
    Back {},
    /// Ask whether to restart. Sent again, it cancels.
    Restart {},
    /// Answer the open question. Only a yes to it ends in Session::key('r').
    Answer { yes: bool },
    /// Select a save slot (0..=3), or leave the slot screen with None.
    Slot { index: Option<u8> },
    Save {}, Load {}, Quit {},
    // f-client-panel adds the last two variants:
    //   Panel { id: String }                              open a registered list, free, not recorded
    //   Choose { panel: String, row: u64, action: char }  act on a row of the open list
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Input { Char(char), Up, Down, Left, Right, Enter, Esc, Backspace }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Button { Primary, Secondary }

#[must_use]
pub(crate) enum Reply {
    /// The session, the slot choice or the route may have changed: take a new snapshot.
    Done,
    /// The input means nothing here. SDL may then use it itself (centre the camera).
    Ignored,
    /// The chosen slot is about to be overwritten or read. The same command again confirms.
    Confirm,
    Refused(Refusal),
    Quit,
}
/// Only `kind` may leave the process. `detail` can hold a file path.
pub(crate) struct Refusal { pub kind: Refused, pub detail: anyhow::Error }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Refused { NotNow, Unreachable, WalkStopped, Slot, Text } // f-client-panel adds Gone

/// What a front end keeps beside the session. Borrowed, so SDL keeps its own fields.
pub(crate) struct Desk<'d, 'a, 'b> {
    pub slots: &'d mut Slots,
    pub walk: &'d mut Option<Walk>,
    pub storage: &'d mut Storage<'a, 'b>,
}
/// The only function through which a front end changes a session.
pub(crate) fn apply<'a>(cmd: Command, game: &mut Session<'a>, desk: Desk<'_, 'a, '_>) -> Reply;
/// Zone, position and cursor for camera tracking, so graphics/mod.rs does not read World.
pub(crate) struct Place { pub zone: String, pub player: Point, pub focus: Option<Point> }
pub(crate) fn place(game: &Session) -> Place;

// client/keys.rs: the one table from physical keys to commands
pub(crate) fn translate(key: Input, game: &Session) -> Option<Command>;
// client/pointer.rs: today's Client::mouse and travel::interaction, without pixels
pub(crate) fn click(game: &Session, walk: Option<&Walk>, at: Point, button: Button) -> Option<Act>;
pub(crate) enum Act { Command(Command), Preview(Point), Aim(Point), Inspect(char, u64) } // internal

// Contract: a front end returns Ok(()) after Quit and also when its input ends.
// main.rs then writes --save and --autosave exactly as today.

// ===== crates/crt/src/view/screen.rs (f-client-output, wave 0) =====
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Span {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")] pub fg: Option<u8>, // xterm-256 index
    #[serde(skip_serializing_if = "Option::is_none")] pub bg: Option<u8>, // burning creatures (0.206.0)
}
pub(crate) type Line = Vec<Span>;

/// What to send when this row or button is chosen. It has the same JSON as Command,
/// because Command is written in parallel. f-client-panel replaces it with Command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub(crate) enum Pick { Key { key: char }, Open { key: char }, Scroll { rows: i32 } }

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Row { pub line: Line, pub selected: bool, pub pick: Option<Pick> }

/// One text screen by name, not by row number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Screen {
    pub cols: u16, pub rows: u16,
    pub title: Line,
    pub objective: Option<Line>, pub notice: Option<Line>, // None in the Lua start menu
    pub body: Vec<Row>,
}
impl Screen {
    /// Accepts ESC[38;5;Nm with an optional ;48;5;M, and ESC[0m. Drops all other control characters.
    pub(super) fn parse(raw: &str, game: &Session, size: (u16, u16)) -> Self;
    pub fn render(&self, color: bool) -> String;
}
impl View {
    pub(crate) fn screen(&self, game: &Session, cols: u16, rows: u16) -> Screen;
    pub fn frame(&self, game: &Session, cols: u16, rows: u16) -> String; // screen(..).render(self.color)
}

// ===== view/marks.rs =====
/// A sign on the map. It carries its look, so a painter has no branch per kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Mark { pub at: Point, pub shape: Shape, pub tone: Tone, pub glyph: Option<char> }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Shape { Dot { size: u8 }, Frame, Fill, Arrow { to: Direction } } // SDL turns Arrow in iso view
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Tone { Plain, Good, Warn, Danger, Muted }

// ===== view/sight.rs =====
/// The only way from the world to map data. The field is private to this file, so
/// scene.rs cannot ask an unfiltered question. Every method applies hidden()/can_see().
pub(super) struct Seen<'s, 'a>(&'s Session<'a>);
impl Seen<'_, '_> {
    pub fn cell(&self, at: Point) -> Option<Cell>;
    pub fn bodies(&self) -> impl Iterator<Item = Body> + '_;
    pub fn npcs(&self) -> impl Iterator<Item = Resident> + '_;
    pub fn monsters(&self) -> impl Iterator<Item = Creature> + '_;
    pub fn marks(&self) -> Vec<Mark>;   // drawing order; the guide route is filtered here
    pub fn avatar(&self) -> Avatar;
}

// ===== view/scene.rs =====
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Scene {
    pub zone: String, pub floor: i8, pub width: u16, pub height: u16,
    pub ids: Vec<String>,            // each BN id once; Id is an index into it
    pub cells: Vec<Cell>,            // row order; squares never seen are absent
    pub bodies: Vec<Body>, pub npcs: Vec<Resident>, pub monsters: Vec<Creature>,
    pub player: Avatar,              // position, female, worn ids, wielded id
    pub marks: Vec<Mark>, pub focus: Option<Point>, // aim or map cursor
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Id(u16);
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "seen", rename_all = "snake_case")]
pub(crate) enum Cell {
    Memory { at: Point, glyph: char },
    Shown { at: Point, terrain: Sprite, furniture: Option<Sprite>, contents: Option<Contents> },
}
/// None when the terrain is known but the square is out of sight.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Contents {
    pub vehicle: Option<VehicleTile>, pub item: Option<Id>, pub more_items: bool,
    pub trap: Option<Trap>, pub field: Option<Field>,
}
pub(crate) struct Sprite { pub id: Id, pub glyph: char, pub links: u8 } // links ignore hidden neighbours
pub(crate) struct Body { pub at: Point, pub id: Id, pub rises: bool }    // never the time
pub(crate) struct Resident { pub at: Point, pub seed: u32, pub hostile: bool }
pub(crate) struct Creature { pub at: Point, pub id: Id, pub glyph: char, pub burning: bool }
impl Scene { pub(super) fn new(seen: &Seen) -> Self; pub fn id(&self, id: Id) -> &str; }

// ===== view/weather.rs: one table for the picture of a field =====
pub(crate) struct Look { pub id: &'static str, pub fallback: Option<&'static str>, pub glyph: char, pub tone: Tone }
pub(crate) fn field_look(kind: FieldKind) -> Look;

// ===== view/snapshot.rs =====
/// Complete state for one viewer: a pure function of its arguments.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Snapshot {
    pub language: Language, pub mode: Mode,
    pub map: bool, pub editing: bool, pub scrollable: bool,
    pub screen: Screen,              // 84x24, without the map
    pub scene: Scene, pub hud: Hud,
    pub actions: Vec<ActionItem>,    // Language::actions: terminal F1, SDL sidebar, browser buttons
    pub navigation: Vec<ActionItem>, // [ ] j k / . from draw.rs modal()
    pub flames: Option<String>, pub trap: Option<String>, pub vehicle: Option<String>,
    pub question: Option<Prompt>,    // id, title, detail, two answers with their commands, hint
    // f-client-panel adds:  pub action: u64, pub list: Option<ListPanel>
    // f-client-status adds: pub status: Status, and `new` takes it as an argument
}
/// `key` is None for a list that opens by id only.
pub(crate) struct ActionItem { pub key: Option<char>, pub label: String, pub pick: Pick }
impl Snapshot { pub fn new(game: &Session, language: Language) -> Self; }

// view/graphical.rs until f-client-status
pub(crate) type Panel = super::snapshot::Snapshot;  // graphics/mod.rs compiles unchanged
impl View { pub(crate) fn inspect(&self, mission: &Mission, at: Point) -> String; } // visibility-checked text about one square

// ===== controls/panels.rs (f-client-panel, wave 1) =====
/// One line per feature. The table itself is in controls/panel_list.rs, the `mod` lines are in controls.rs:
///   pub(crate) const PANELS: &[&PanelDef] = &[ /* &diary::PANEL, */ ];
pub(crate) struct PanelDef {
    pub id: &'static str,
    /// Only the five reserved keys: ' ` \ ( )
    pub key: Option<char>,
    pub label: (&'static str, &'static str),
    pub available: fn(&Session) -> bool,
    /// Free: show the list. Square/Area: start with the map cursor.
    pub open: fn(&Session) -> Step,
    pub content: fn(&Session, &PanelMenu, Language) -> ListPanel,
    /// Decides from (row, deed) alone, never from the open screen: replay calls it directly.
    pub choose: fn(&mut Session, row: u64, deed: &Deed) -> anyhow::Result<Step>,
}
/// What the player settled on.
pub(crate) enum Deed { Act(char), Text { field: String, text: String }, Square(Point), Area(Point, Point) }
/// What the shared code does next. Only Changed is recorded and committed.
pub(crate) enum Step {
    Changed, Free, Close,
    Text { field: &'static str, label: (&'static str, &'static str), text: String, limit: usize }, // bytes, at most 2048
    Square { from: Point }, Area { from: Point },
}
/// The one new menu state (Mode::Panel). Saved like the other menus; omitted when default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelMenu {
    pub id: String, pub row: Option<u64>,
    pub filter: String,               // '/' searches every list; never recorded
    pub edit: Option<Edit>,           // Session::editing() knows it
    pub cursor: Option<MapCursor>,    // the map stays visible while this is set
}
pub struct Edit { pub field: String, pub text: String, pub limit: usize }
pub struct MapCursor { pub at: Point, pub area: bool, pub anchor: Option<Point> }

// controls/panels/record.rs: the one recorded form, ASCII without spaces
//   {diary:3:e}   {diary:3:body=ed959c}   {look:0:@12.7}   {zones:4:@12.7-15.9}
pub(crate) struct Record { pub panel: String, pub row: u64, pub deed: Deed }
/// Reads one complete record at the start of `s` and returns the rest.
pub(crate) fn read(s: &str) -> Option<(Record, &str)>;
impl Session<'_> {
    pub(crate) fn choose(&mut self, panel: &str, row: u64, deed: Deed) -> anyhow::Result<()>; // records after success
    /// Rises in commit_commands. Not saved. Load carries it over.
    pub(crate) fn action_number(&self) -> u64;
}

// ===== view/panels.rs (f-client-panel) =====
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ListPanel {
    pub id: &'static str, pub title: String,
    pub rows: Vec<PanelRow>, pub actions: Vec<ActionItem>,
    pub edit: Option<EditView>,       // label, text, limit
    pub marks: Vec<Mark>,             // e.g. the squares of a zone
}
pub(crate) struct PanelRow { pub id: u64, pub cells: Vec<String>, pub detail: String, pub enabled: bool, pub selected: bool, pub command: Command }
/// The one painter for lists. Terminal and SDL get rows; a browser may use the data instead.
pub(crate) fn rows(list: &ListPanel, cols: u16, rows: u16) -> Vec<Row>;

// ===== client/status.rs (f-client-status, wave 2) =====
/// State that belongs to the player's desk, not to the game. No paths and no Instant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Status { pub route: Option<Route>, pub slots: SlotState, pub refused: Option<Refused> }
pub(crate) struct Route { pub target: Point, pub steps: Vec<Point>, pub moving: bool }
pub(crate) struct SlotState { pub active: u8, pub selected: Option<u8>, pub pending: Option<slots::Action>, pub used: [bool; 4] }
pub(crate) fn status(slots: &Slots, walk: Option<&Walk>, last: Option<&Reply>) -> Status;
// Snapshot::new(game: &Session, status: Status, language: Language)
// Display::draw(&Client, &Snapshot, inspect: &str) and map_tile(pixel): no Session

// ===== client/sounds.rs (ui-soundpack, later) =====
/// Tagged with the action that made them. A front end plays them once, when `action` is new.
pub(crate) struct Heard { pub action: u64, pub sounds: Vec<Sound> }
```

## Status of items left for later

Implemented in v0.210.0:
- Single-session pure-Rust HTTP/1.1 + RFC 6455 WebSocket server and browser Canvas2D client (`crt --web`, `crates/crt/src/web/{mod.rs,http.rs,ws.rs,delta.rs}`, `crates/crt/web/`), with Player (`/ws?role=player`) and read-only Watcher (`/ws?role=watch`, `hud.seed` and screen seed redacted) roles, `MSX++UnDeadPeopleEdition` default tileset, strict `Host`/`Origin`/CSP/queue/timeout hardening, and explicit `--web-allow-remote` consent plus a warning for non-loopback binds.
- Incremental scene deltas between consecutive snapshots (`crates/crt/src/web/delta.rs::SceneEncoder` + browser `SceneReconstructor`).
- Both web modes use the same character creator. A lobby player must use the save ID in the URL returned by the lobby. A spectator cannot control a character or see its save ID.
- Creation requests carry the world seed as decimal text. The player's `hud.seed` is a JSON number up to `Number.MAX_SAFE_INTEGER` and a decimal string above it. Spectator snapshots omit this field.
- The optional private-world HTTPS/WSS gateway in `docker/gateway/` authenticates users, checks access on upgrade and closes expired or revoked sessions. The role query alone grants no access. Keep the backend on loopback.
- SDL title resume now runs `load_teachers` consistently with `main.rs`, and non-TTY play no longer overwrites `--save` with a fresh game.
- Graceful signal handling and save flushing (`SIGHUP` in `terminal.rs`; `SIGINT`/`SIGTERM` + `ScopeShutdown` drop guard in `web/mod.rs`).

Still left for later:
- The multi-room lobby needs its own HTTPS/WSS endpoint for remote use. The private-world gateway serves a single standalone game.
- One shared path to open or resume a game for the command line, the SDL title and the web server (main.rs, graphics/title/mod.rs).
- Machine-readable exit reasons and a file lock against two processes sharing one save.
- Turning the present text screens into lists. They stay coloured rows with clickable lines.
- The terminal map from Scene data. It stays text so that frames remain equal.
- Slot selection and interactive character creation in the terminal. The Slot command exists, but the terminal does not show it.
- Lists with two columns or tabs. Trade and moving items use one list with a column for the side or place.
- Decisions about hidden facts that both clients already show as text: attacker names in old reports, Pursuers, Unplaced, warnings about unseen charges, the enemy on the other floor in the stair prompt, and the guide time over unseen ground.
- Automatic walking stops before unseen radiation and so reveals it. An existing test requires this (graphics/travel.rs, auto_walk_stops_before_lingering_radiation).
- Sprites for remembered terrain in core saves (Web client preserves last-seen tileset sprites client-side in `memorySprites`; core checkpoints still store one remembered glyph per square).
- Licence check of the tilesets before a public internet server offers them for download.

## Known risks

- Wave 0 must start after 0.206.0 is merged into rusty-twilight. Without it f-client-input conflicts in main.rs, f-client-output conflicts in the view and SDL files, and the parser misses the background colour.
- The two wave 0 client packages meet inside the SDL client. If one changes a frozen name, each branch compiles alone and the merge fails. The integrator must build with --all-features right after the second merge.
- No branch tests commands and map data together before the wave 0 merge. A command that changes the session without a new Snapshot would leave an old map on screen. After the merge, test one case for each Command variant.
- SDL can break unseen: the wave checks do not run its tests, and xdotool is missing here, so graphics-smoke.sh runs only in CI. The client packages must run the graphics tests themselves.
- f-client-output is the hardest package. A wrong visibility rule or layer order can pass unit tests, so the pixel comparison and the hidden-object test are required. If it is not accepted in wave 0, f-client-panel and sm-field-kinds wait one wave, and so does everything after them.
- f-client-panel is still large even without the status part, and 36 packages need it directly. Text entry, the map cursor and the record form cannot be cut, because later packages build on them.
- f-client-status takes one place in wave 2. Therefore about 25 packages start one wave later, among them ui-zones (4 to 5) and ui-safe-mode (15 to 16); items-power-armor moves from 18 to 20. The total stays at 29 waves.
- Until f-client-status is merged, a front end other than SDL cannot see a route or a pending overwrite, and only a test that reads the source keeps World out of the SDL painter.
- The strict guarantee covers map data. The text rows are only as strict as today's terminal until the deferred decisions are made and f-targets-reports records who saw an attacker. A web server should not go public before that.
- Two keys change on purpose: Enter on the map no longer waits in SDL, and the arrows on the vehicle drive screen now drive in the terminal as they already do in SDL (decided by the user). The release text must say so.
- Scene covers the whole known map. With senses off, that is every square. Time and JSON size are not measured yet; the package must report them.
