//! The one table from physical keys to commands. Both clients use it, so a
//! key has the same meaning in the terminal and in the SDL window.

use super::{Command, Input};
use crate::{
    controls::{panels::SELECT, Mode, Session, VehicleInput},
    view::panels,
};

/// Rows that PageUp and PageDown move in a list. The smallest screen shows
/// more than this.
pub(crate) const PAGE: usize = 10;

/// The key a prompt must handle itself before Back can close its screen.
pub(crate) fn prompt_exit(game: &Session) -> Option<char> {
    if game.theft.is_none() {
        if let Some(key) = game.menu.selector_back() {
            return Some(key);
        }
    }
    if game.homestead.construction_prompt()
        || game.crafting.recipe_prompt()
        || game.community.trade_query().is_some()
        || game.community.trade_info.is_some()
        || game.trade_returns_to_talk()
        || game.tactics.style_info
        || game.mobility.submenu()
        || game.stair_push.is_some()
        || game.stair_one_way.is_some()
        || game.theft.is_some()
        || game.text_field().is_some()
        || game.map_cursor().is_some()
        || game.panel().is_some_and(|menu| {
            menu.id == crate::controls::sleep::PANEL.id
                || !menu.pages.is_empty()
                || menu.return_look.is_some()
                || menu.companion_armor.is_some()
                || menu.dispose.is_some()
                || menu.aside.is_some()
        })
        || game.autodriving().is_some()
        || (game.mode == Mode::Vehicle && game.vehicle.input != VehicleInput::Drive)
    {
        Some('\u{1b}')
    } else {
        game.start_menu_visible().then_some('0')
    }
}

/// Both native clients receive a physical Tab, unlike a replay's brackets.
/// Switching panes must never insert a bracket in a search or close a detail.
pub(crate) fn trade_tab(game: &Session, backwards: bool) -> Option<Command> {
    (game.trade_window() && !game.editing() && game.community.trade_info.is_none()).then_some(
        Command::Key {
            key: if backwards { '[' } else { ']' },
        },
    )
}

/// The answer to an open question. Only Y agrees. None stands for a key
/// without an [`Input`], which cancels like any other.
pub(crate) fn answer(key: Option<Input>) -> Command {
    Command::Answer {
        yes: matches!(key, Some(Input::Char('y' | 'Y'))),
    }
}

/// A key of the player while the car drives itself. It stops the car: only the
/// front end lets the next turn pass, with `Stride`.
pub(crate) fn interrupt(game: &Session, command: Command) -> Command {
    match command {
        Command::Key { key } if game.autodrive_takes(key) => Command::Key { key: '\u{1b}' },
        command => command,
    }
}

/// None means that the key does nothing in this state. P, Q and R belong to
/// save, quit and restart unless they are letters of a text or an answer.
pub(crate) fn translate(key: Input, game: &Session) -> Option<Command> {
    if game.question.is_some() {
        return Some(answer(Some(key)));
    }
    // These questions show no choice. BN starts both on No.
    if key == Input::Enter
        && (game.stair_push.is_some() || game.stair_one_way.is_some() || game.theft.is_some())
    {
        return Some(Command::Key { key: 'n' });
    }
    // A Lua hook asks this one, and BN's `ui.query_yn` starts on Yes.
    if key == Input::Enter && game.conversation_prompt() {
        return Some(Command::Key { key: 'y' });
    }
    // V uses left/right within an item's visible locations, never as tabs.
    // The command names the same physical row as a click on the offered hint.
    if matches!(key, Input::Left | Input::Right)
        && game.panel().is_some_and(|menu| {
            menu.id == crate::controls::look::LIST_ITEMS.id && menu.pages.is_empty()
        })
    {
        let action = if key == Input::Left { '<' } else { '>' };
        return panels::current(game, Default::default())?
            .actions
            .into_iter()
            .find(|item| item.key == Some(action))
            .map(|item| item.pick);
    }
    // The warning is not a scrollable list. A typed period, Home or a
    // page jump must never select or confirm the first button.
    if game.confirming_npc_action() {
        match key {
            Input::Left => return Some(Command::Key { key: 'h' }),
            Input::Right => return Some(Command::Key { key: 'l' }),
            Input::Char('.') | Input::Home | Input::End | Input::PageUp | Input::PageDown => {
                return None
            }
            _ => {}
        }
    }
    let key = match key {
        Input::Esc => return Some(Command::Back {}),
        Input::Char(key) if game.editing() => key,
        // BN's Help menu opens topics directly by letter or digit (`a`-`r`,
        // `A`-`R`, `1`-`5`), including `p`, `q`, `r`, `j`, and `k`. Never let
        // `q`, `p`, or `r` quit, save, or restart from Help, even when a
        // filter hides a topic or while reading a topic page.
        Input::Char(key)
            if key.is_ascii_alphanumeric()
                && game
                    .panel()
                    .is_some_and(|menu| menu.id == crate::view::help::PANEL.id) =>
        {
            let row = crate::view::help::shortcut(game, key)?;
            return Some(Command::Choose {
                panel: crate::view::help::PANEL.id.into(),
                row,
                action: '.',
            });
        }
        // V gives f to the item filter or the selected creature's aim.
        // Only lowercase a/r edit a creature rule. R resets the item
        // filter and must never restart, including on a detail page.
        Input::Char(key @ ('f' | 'F' | 'a' | 'A' | 'r' | 'R' | '+' | '-'))
            if game
                .panel()
                .is_some_and(|menu| menu.id == crate::controls::look::LIST_ITEMS.id) =>
        {
            let list = panels::current(game, Default::default())?;
            let action = match key {
                'f' | 'F' if list.whole.contains(&'o') => return Some(Command::Key { key: '/' }),
                'f' | '+' | '-' | 'a' | 'r' => key,
                'R' if list.whole.contains(&'r') => 'r',
                _ => return None,
            };
            return list
                .actions
                .into_iter()
                .find(|item| item.key == Some(action))
                .map(|item| item.pick);
        }
        // Vehicle controls popup offers `q` (let go) and `s` (stop driving)
        // directly; never let `q` quit the game while this popup is open.
        Input::Char(
            key @ ('q' | 'Q' | 's' | 'S' | 'e' | 'h' | 'l' | 'c' | 'a' | 'd' | 't' | 'f' | 'v'
            | 'm'),
        ) if game
            .panel()
            .is_some_and(|menu| menu.id == crate::controls::CONTROLS.id) =>
        {
            let lower = key.to_ascii_lowercase();
            let row = panels::current(game, Default::default()).and_then(|list| {
                list.rows
                    .into_iter()
                    .find(|row| row.shortcut == Some(lower))
            });
            return match row {
                Some(row) if lower == 'q' => row.enabled.then(|| Command::Choose {
                    panel: crate::controls::CONTROLS.id.into(),
                    row: row.id,
                    action: '.',
                }),
                Some(row) => Some(Command::Choose {
                    panel: crate::controls::CONTROLS.id.into(),
                    row: row.id,
                    action: '.',
                }),
                None if lower == 'q' => Some(Command::Back {}),
                None => None,
            };
        }
        // Only the offered work may use the keys of save, restart, scrolling
        // or stairs on a vehicle plan. Submenus keep normal list navigation.
        Input::Char(action @ ('r' | 's' | 'w' | 'p' | '<' | '>'))
            if game.panel().is_some_and(|menu| {
                menu.id == crate::controls::INSPECTION.id && menu.pages.len() == 1
            }) =>
        {
            return panels::current(game, Default::default())?
                .actions
                .into_iter()
                .find(|item| item.key == Some(action))
                .map(|item| item.pick);
        }
        // In a scenario's trading window R clears only the active search.
        Input::Char('r' | 'R')
            if game.mission.scenario_world() && game.community.drafting(&game.mission.world) =>
        {
            '!'
        }
        // The BN item submenu distinguishes Read from Reload. Neither is a restart.
        Input::Char('R') if game.menu.detail_cursor().is_some() => 'b',
        Input::Char('r')
            if game.menu.detail_cursor().is_some() || game.item_action() == Some("reload_item") =>
        {
            ':'
        }
        // In BN's curtain menu only lowercase p peeks. P can still save.
        Input::Char('p') if game.examine_peek_available() => 'p',
        // A disabled or filtered shortcut must not start a save, restart or
        // quit. The NPC body window can still offer q as an explicit choice.
        Input::Char(key @ ('p' | 'r' | 'q' | 'Q' | 's' | ' '))
            if game.panel().is_some_and(|menu| {
                menu.id == crate::controls::look::EXAMINE.id && menu.cursor.is_none()
            }) =>
        {
            let row = game.examine_shortcut(key)?;
            return row.enabled.then(|| Command::Choose {
                panel: crate::controls::look::EXAMINE.id.into(),
                row: row.id,
                action: '.',
            });
        }
        Input::Char(mark @ ('E' | 'P' | 'c'))
            if game.mode == Mode::Overmap && game.mission.scenario_world() =>
        {
            use crate::map_notes::NoteAction;
            return Some(Command::MapNote {
                at: game.overmap_center(),
                action: match mark {
                    'E' => NoteAction::ToggleExplored {},
                    'P' => NoteAction::TogglePath {},
                    _ => NoteAction::ToggleWaypoint {},
                },
            });
        }
        // The keys that the warning of the safe mode names.
        Input::Char(key @ ('!' | '\''))
            if game.mode == crate::controls::Mode::Move && game.safe_mode_warns() =>
        {
            let id = if key == '!' {
                "safemode"
            } else {
                "ignore_enemy"
            };
            return Some(Command::Action { id: id.into() });
        }
        Input::Char('q' | 'Q') => return Some(Command::Quit {}),
        Input::Char('p' | 'P') => return Some(Command::Save {}),
        Input::Char('r' | 'R') => return Some(Command::Restart {}),
        Input::Char(key) => key,
        // '.' is a letter in the text of a list, so Enter has its own key.
        Input::Enter
            if game.text_field().is_some()
                || game.menu.editing_selector()
                || game.community.trade_query().is_some()
                || game.crafting.browsing() && game.crafting.editing
                || game.homestead.browsing() && game.homestead.editing =>
        {
            '\n'
        }
        Input::Enter => confirms(game).then_some('.')?,
        Input::Backspace => erases(game).then_some('\u{8}')?,
        // Wait uses `k` for a duration/alarm shortcut, so physical Up/Down
        // arrows select rows directly instead of mapping through `k`/`j`.
        Input::Up | Input::Down
            if game.panel().is_some_and(|menu| {
                menu.id == crate::controls::rest::WAIT.id
                    && menu.edit.is_none()
                    && menu.cursor.is_none()
            }) =>
        {
            return move_selection(key == Input::Down, game);
        }
        Input::Up | Input::Down | Input::Left | Input::Right => arrow(key, game)?,
        Input::PageUp | Input::PageDown | Input::Home | Input::End => return jump(key, game),
    };
    Some(Command::Key { key })
}

/// Move selection by one row in a non-wrapping list without sending `k`/`j`.
fn move_selection(down: bool, game: &Session) -> Option<Command> {
    let menu = game.panel()?;
    let (ids, selected) = panels::visible_choice(game);
    let index = ids.iter().position(|&id| Some(id) == selected);
    let next = index.map_or(0, |index| {
        if down {
            (index + 1).min(ids.len().saturating_sub(1))
        } else {
            index.saturating_sub(1)
        }
    });
    Some(Command::Choose {
        panel: menu.id.clone(),
        row: *ids.get(next)?,
        action: SELECT,
    })
}

/// Move the cursor of a list far. Like a click on a row, this only selects it.
/// Without a chosen row it starts at the first one.
fn jump(key: Input, game: &Session) -> Option<Command> {
    if game.look_cursor().is_some() && matches!(key, Input::PageUp | Input::PageDown) {
        let key = if key == Input::PageUp { '<' } else { '>' };
        return Some(Command::Key { key });
    }
    if game.menu.pickup.is_some() || game.item_action().is_some_and(|id| id != "inventory_item") {
        let key = match key {
            Input::PageUp => '[',
            Input::PageDown => ']',
            Input::Home => '{',
            Input::End => '}',
            _ => return None,
        };
        return Some(Command::Key { key });
    }
    if game.trade_window() && !game.editing() && matches!(key, Input::PageUp | Input::PageDown) {
        let key = if key == Input::PageUp { '<' } else { '>' };
        return Some(Command::Key { key });
    }
    let menu = game.panel()?;
    if menu.edit.is_some() || menu.cursor.is_some() {
        return None;
    }
    // BN's initial examine choices use UILIST, whose scrolling ignores
    // Home and End. Keep both keys in nested pickers such as NPC treatment.
    if game.mission.scenario_world()
        && menu.id == crate::controls::look::EXAMINE.id
        && menu.pages.len() == 1
        && matches!(key, Input::Home | Input::End)
    {
        return None;
    }
    // BN turns the pages of a conversation with these keys.
    if game.paged_list() && matches!(key, Input::PageUp | Input::PageDown) {
        let key = if key == Input::PageUp { '[' } else { ']' };
        return Some(Command::Key { key });
    }
    if game.mission.scenario_world()
        && matches!(menu.id.as_str(), "examine" | "chat")
        && matches!(key, Input::PageUp | Input::PageDown)
    {
        // BN pages overlap by one row. In a two-choice menu that leaves a
        // single step, which wraps just like an arrow. A longer jump stops
        // at the edge and then skips disabled actions in the same direction.
        let list = panels::current(game, crate::view::Language::default())?;
        let rows = &list.rows;
        if matches!(rows.as_slice(), [yes, no] if yes.shortcut == Some('y') && no.shortcut == Some('n'))
        {
            return None;
        }
        let count = rows.len();
        let last = count.checked_sub(1)?;
        let step = last.min(PAGE);
        let start = rows.iter().position(|r| r.selected).unwrap_or(0);
        let down = key == Input::PageDown;
        let target = match (down, step) {
            (true, 1) => (start + 1) % count,
            (false, 1) => (start + last) % count,
            (true, _) => (start + step).min(last),
            (false, _) => start.saturating_sub(step),
        };
        let row = if down {
            rows[target..]
                .iter()
                .chain(&rows[..target])
                .find(|r| r.enabled)
        } else {
            rows[target + 1..]
                .iter()
                .chain(&rows[..=target])
                .rfind(|r| r.enabled)
        }?;
        return Some(Command::Choose {
            panel: menu.id.clone(),
            row: row.id,
            action: SELECT,
        });
    }
    let ids = panels::visible(game);
    let last = ids.len().checked_sub(1)?;
    let selected = panels::selected(game);
    let at = ids.iter().position(|&id| Some(id) == selected);
    let to = match (key, at) {
        (Input::End, _) => last,
        (Input::PageUp, Some(at)) => at.saturating_sub(PAGE),
        (Input::PageDown, Some(at)) => (at + PAGE).min(last),
        _ => 0,
    };
    Some(Command::Choose {
        panel: menu.id.clone(),
        row: ids[to],
        action: SELECT,
    })
}

/// Enter chooses something in a list or prompt. On the map it does nothing,
/// because '.' there waits a turn or lets a vehicle coast.
fn confirms(game: &Session) -> bool {
    #[cfg(feature = "lua")]
    if game.lua_skill_selection().is_some() {
        return true;
    }
    game.mobility.submenu()
        || game.mode.item_list()
        || matches!(
            game.mode,
            Mode::Aim
                | Mode::Panel
                | Mode::Crafting
                | Mode::Homestead
                | Mode::Tactics
                | Mode::Vehicle
                | Mode::Powers
                | Mode::Community
        )
}

fn erases(game: &Session) -> bool {
    game.mobility.pet_name.is_some()
        || game.community.trade_query().is_some()
        || game.mobility.stash.is_some()
        || game.mobility.typing_minutes()
        || game.text_field().is_some()
        || game.mode.item_list()
        || matches!(
            game.mode,
            Mode::Crafting | Mode::Homestead | Mode::Vehicle | Mode::Powers
        )
}

/// Site directions are keypad inputs. WASD would select wiring, sowing or
/// construction details instead of moving the target cursor.
fn arrow(key: Input, game: &Session) -> Option<char> {
    if game.editing() {
        return None;
    }
    if game.menu.pickup.is_some() {
        return match key {
            Input::Up => Some('k'),
            Input::Down => Some('j'),
            Input::Left => Some('h'),
            Input::Right => Some('l'),
            _ => None,
        };
    }
    if let Some(action) = game.item_action() {
        return match key {
            Input::Up => Some('k'),
            Input::Down => Some('j'),
            Input::Left if action == "inventory_item" => Some('<'),
            Input::Right if action == "inventory" => Some('.'),
            Input::Left => Some('h'),
            Input::Right if action != "inventory_item" => Some('l'),
            _ => None,
        };
    }
    if game.mode.item_list() && key == Input::Left {
        return game.menu.item_left_arrow();
    }
    let (up, left, down, right) = match game.mode {
        Mode::Community if game.community.field && game.mission.choosing_cat_direction() => {
            ('8', '4', '2', '6')
        }
        Mode::Mobility if game.mobility.arrows_cycle_rows() => ('[', '[', ']', ']'),
        Mode::Homestead | Mode::Mobility => ('8', '4', '2', '6'),
        Mode::Open | Mode::Close if game.mission.scenario_world() => ('8', '4', '2', '6'),
        // `w` toggles visible weather on Wave 18+ (`UI_OVERMAP_OVERLAYS`).
        Mode::Overmap => ('8', '4', '2', '6'),
        // Left and right would leave the resident and drop the draft.
        Mode::Community if game.community.drafting(&game.mission.world) => ('k', 'h', 'j', 'l'),
        // The arrows drive, as on the map. K would switch every freezer.
        Mode::Vehicle if game.vehicle.input == VehicleInput::Drive => ('w', 'a', 's', 'd'),
        Mode::Tactics | Mode::Community | Mode::Vehicle | Mode::Powers => ('k', '[', 'j', ']'),
        Mode::Panel if game.map_cursor().is_some() => ('8', '4', '2', '6'),
        // Letters are actions in a list, so left and right must not send one.
        Mode::Panel => match key {
            Input::Up => return Some('k'),
            Input::Down => return Some('j'),
            // A list with pages turns them.
            Input::Left if game.paged_list() => return Some('['),
            Input::Right if game.paged_list() => return Some(']'),
            _ => return None,
        },
        _ => ('w', 'a', 's', 'd'),
    };
    match key {
        Input::Up => Some(up),
        Input::Left => Some(left),
        Input::Down => Some(down),
        Input::Right => Some(right),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{campaign, checkout, encode, shelter, Table};
    #[cfg(feature = "lua")]
    use super::super::Refused;
    use super::super::Reply;
    use super::*;
    use crate::{
        controls::{AimCursor, CompanionChoice, PowerMode},
        mission::{CampaignRules, Start},
    };
    use crt_core::BnSave;
    use serde_json::json;

    type Setup = fn(&mut Session);

    fn mobility(game: &mut Session) {
        game.mode = Mode::Mobility;
    }

    fn list(game: &mut Session) {
        game.mode = Mode::Carried;
    }

    fn companion(game: &mut Session, choice: CompanionChoice) {
        mobility(game);
        game.mobility.companion = Some(choice);
    }

    /// Some submenus are private to the controls. A checkpoint can name them.
    fn saved<T: serde::de::DeserializeOwned>(menu: serde_json::Value) -> Option<T> {
        Some(serde_json::from_value(menu).unwrap())
    }

    /// Up, left, down, right, Enter and Backspace of one state. '-' means
    /// that the key does nothing and '<' is the Backspace of a session.
    const TABLE: &[(&str, &str, Setup)] = &[
        ("move", "wasd--", |g| g.mode = Mode::Move),
        ("rest", "wasd--", |g| g.mode = Mode::Rest),
        ("character", "wasd--", |g| g.mode = Mode::Character),
        ("weather", "wasd--", |g| g.mode = Mode::Weather),
        ("open", "wasd--", |g| g.mode = Mode::Open),
        ("close", "wasd--", |g| g.mode = Mode::Close),
        ("reach", "wasd--", |g| g.mode = Mode::Reach),
        ("treat", "wasd--", |g| g.mode = Mode::Treat),
        ("combat", "wasd--", |g| g.mode = Mode::Combat),
        ("overmap", "8426--", |g| g.mode = Mode::Overmap),
        ("inventory", "wasd--", |g| g.mode = Mode::Inventory),
        ("aim", "wasd.-", |g| {
            g.mode = Mode::Aim;
            g.aim = Some(AimCursor {
                target: g.mission.world.player(),
                thrown: None,
                reach: false,
                offset: None,
            });
        }),
        ("crafting", "wasd.<", |g| g.mode = Mode::Crafting),
        ("homestead", "8426.<", |g| g.mode = Mode::Homestead),
        ("tactics", "k[j].-", |g| g.mode = Mode::Tactics),
        ("powers", "k[j].<", |g| g.mode = Mode::Powers),
        ("community", "k[j].-", |g| g.mode = Mode::Community),
        // Left and right choose amounts and never leave the resident.
        ("trade list", "khjl.-", |g| {
            g.mode = Mode::Community;
            g.community.input = crate::controls::CommunityInput::Sell;
        }),
        ("field talk", "k[j].-", |g| {
            g.mode = Mode::Community;
            g.community.field = true;
        }),
        ("nearby", "w-sd.<", |g| g.mode = Mode::Nearby),
        ("carried", "w-sd.<", list),
        ("drop square", "wasd.<", |g| {
            list(g);
            g.menu.aiming = true;
        }),
        ("robot square", "wasd.<", |g| {
            list(g);
            g.menu.deploying = true;
        }),
        ("gun service", "wasd.<", |g| {
            list(g);
            g.menu.maintenance = saved(json!({"method": "mend_fault_gun_dirt_clean", "offset": 0}));
        }),
        ("gun parts", "w-sd.<", |g| {
            list(g);
            g.menu.gun_mods = true;
        }),
        ("pouring", "w-sd.<", |g| {
            list(g);
            g.menu.pour_from = Some(1);
        }),
        ("charging", "w-sd.<", |g| {
            list(g);
            g.menu.power = Some(PowerMode::Charge);
        }),
        ("mobility", "8426--", mobility),
        ("play", "8426.-", |g| {
            mobility(g);
            g.mobility.play = true;
        }),
        ("train", "8426.-", |g| {
            mobility(g);
            g.mobility.train = true;
        }),
        ("pet bag", "8426.-", |g| {
            mobility(g);
            g.mobility.bag = saved(json!({"action": null, "inspect": null}));
        }),
        ("pet armor", "8426.-", |g| {
            mobility(g);
            g.mobility.armor = saved(json!({ "action": null }));
        }),
        ("pet food", "8426.-", |g| {
            mobility(g);
            g.mobility.feed = saved(json!({"food": null, "confirm": false}));
        }),
        ("stash activity", "8426.-", |g| {
            mobility(g);
            g.mobility.stash_activity = true;
        }),
        ("pet stash", "[[]].<", |g| {
            mobility(g);
            g.mobility.stash_activity = true;
            g.mobility.stash = saved(json!({"cursor": 1, "selected": [], "typing": false}));
        }),
        ("milk", "[[]].-", |g| {
            companion(g, CompanionChoice::Milk { vessel: None });
        }),
        ("shear", "[[]].-", |g| companion(g, CompanionChoice::Shear)),
        ("battery", "[[]].-", |g| {
            companion(g, CompanionChoice::Battery { action: None });
        }),
        ("card", "[[]].-", |g| companion(g, CompanionChoice::Card)),
        ("deactivate", "[[]].-", |g| {
            companion(g, CompanionChoice::Deactivate);
        }),
        ("reload", "[[]].-", |g| {
            companion(g, CompanionChoice::Reload { pick: None });
        }),
        ("unload", "[[]].-", |g| {
            companion(g, CompanionChoice::Unload { pick: (0, 0) });
        }),
        ("pay", "[[]].<", |g| {
            companion(g, CompanionChoice::Pay { minutes: None });
        }),
        ("pour milk", "8426.-", |g| {
            companion(
                g,
                CompanionChoice::PourMilk {
                    vessel: None,
                    direction: None,
                    charges: 1,
                },
            );
        }),
        ("drive", "wasd.<", |g| g.mode = Mode::Vehicle),
        ("list", "k-j-.-", |g| g.mode = Mode::Panel),
    ];

    const TABS: [VehicleInput; 15] = [
        VehicleInput::Coolers,
        VehicleInput::Store,
        VehicleInput::Take,
        VehicleInput::Refuel,
        VehicleInput::Tanks,
        VehicleInput::Charge,
        VehicleInput::Discharge,
        VehicleInput::Cables,
        VehicleInput::Repair,
        VehicleInput::Remove,
        VehicleInput::Install,
        VehicleInput::Build,
        VehicleInput::Extend,
        VehicleInput::Fold,
        VehicleInput::Unfold,
    ];

    /// In a text field every letter is text and the arrows do nothing.
    const FIELDS: &[(&str, Setup)] = &[
        ("item filter", |g| {
            list(g);
            g.menu.editing = true;
        }),
        ("recipe filter", |g| {
            g.mode = Mode::Crafting;
            g.crafting.editing = true;
        }),
        ("building filter", |g| {
            g.mode = Mode::Homestead;
            g.homestead.editing = true;
        }),
        ("part filter", |g| {
            g.mode = Mode::Vehicle;
            g.vehicle.input = VehicleInput::Install;
            g.vehicle.editing = true;
        }),
        ("pet name", |g| {
            mobility(g);
            g.mobility.pet_name = Some(String::new());
        }),
    ];

    const SPECIAL: [Input; 6] = [
        Input::Up,
        Input::Left,
        Input::Down,
        Input::Right,
        Input::Enter,
        Input::Backspace,
    ];

    fn check(label: &str, row: &str, game: &Session) {
        for (key, expected) in SPECIAL.into_iter().zip(row.chars()) {
            let expected = match expected {
                '-' => None,
                '<' => Some('\u{8}'),
                ch => Some(ch),
            };
            assert_eq!(
                translate(key, game),
                expected.map(|key| Command::Key { key }),
                "{label}: {key:?}"
            );
        }
        assert_eq!(translate(Input::Esc, game), Some(Command::Back {}));
        for key in (' '..='~').chain(['한', '\u{1b}']) {
            let expected = match key {
                _ if game.editing() => Command::Key { key },
                'q' | 'Q' => Command::Quit {},
                'p' | 'P' => Command::Save {},
                'r' | 'R' => Command::Restart {},
                _ => Command::Key { key },
            };
            assert_eq!(
                translate(Input::Char(key), game),
                Some(expected),
                "{label}: {key}"
            );
        }
    }

    /// Both clients read this one function. The table names the session key
    /// of each special key in every mode and submenu, so a change for one
    /// screen cannot silently change another. All letters are checked too.
    #[test]
    fn every_screen_has_one_meaning_for_each_key() {
        let start = campaign(CampaignRules::default(), None).initial;
        let mut modes = std::collections::HashSet::new();
        for &(label, row, setup) in TABLE {
            let mut game = Session::new(start.clone());
            setup(&mut game);
            modes.insert(format!("{:?}", game.mode));
            check(label, row, &game);
        }
        assert_eq!(modes.len(), super::super::tests::MODES.len());
        for input in TABS {
            let mut game = Session::new(start.clone());
            game.mode = Mode::Vehicle;
            game.vehicle.input = input;
            check(&format!("{input:?}"), "k[j].<", &game);
        }
        for &(label, setup) in FIELDS {
            let mut game = Session::new(start.clone());
            setup(&mut game);
            assert!(game.editing(), "{label}");
            check(label, "----.<", &game);
        }
    }

    /// Ride a dog to stairs with a zombie beside the landing. The crossing
    /// asks for consent. Esc and Enter only decline, and time does not pass.
    #[test]
    fn esc_declines_a_stair_push_without_leaving_the_game() {
        let (data, maps) = checkout();
        let effect =
            |id: &str| json!({"12":{"bp":"num_bp","eff_type":id,"duration":1,"intensity":1}});
        let save = json!({"turn":43200,"player":{
            "id":1,"name":"Explorer","abs_pos":[2,2,0],
            "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
            "mounted_creature":0,"effects":{"riding":effect("riding")},
            "skills":{"survival":4},"mutations":{"SMALL2":{}}},
            "active_monsters":[
                {"typeid":"mon_dog","friendly":-1,"pos_abs":[2,2,0],"hp":20,"speed":150,
                "unique_name":"Pip","mounted_player_id":1,
                "effects":{"pet":effect("pet"),"ridden":effect("ridden"),
                    "monster_saddled":effect("monster_saddled")},
                "tack_item":{"typeid":"horse_tack"}},
                {"typeid":"mon_zombie","pos_abs":[3,2,1],"speed":1,"hp":10}]});
        let dir = std::env::temp_dir().join(format!("crt-client-stairs-{}", std::process::id()));
        for (z, terrain) in [
            (
                0,
                json!([
                    ["t_floor", 26],
                    "t_stairs_up",
                    "t_floor",
                    "t_rock",
                    ["t_floor", 115]
                ]),
            ),
            (
                1,
                json!([["t_floor", 27], "t_stairs_down", ["t_floor", 116]]),
            ),
        ] {
            let folder = dir.join(format!("maps/0.0.{z}"));
            std::fs::create_dir_all(&folder).unwrap();
            let map = json!([{"version":30,"coordinates":[0,0,z],"terrain":terrain}]);
            std::fs::write(folder.join(format!("0.0.{z}.map")), map.to_string()).unwrap();
        }
        let path = dir.join("test.sav");
        std::fs::write(&path, format!("# version 30\n{save}")).unwrap();
        let save = BnSave::load_world(&path, data);
        std::fs::remove_dir_all(dir).unwrap();
        let save = save.unwrap();
        let mut mission = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        }
        .prepare(data, Some(maps))
        .unwrap();
        let setup = crate::compat::Options::default()
            .setup(data, None, Some(save))
            .unwrap();
        crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
        mission.activate_start().unwrap();
        let mut game = Session::new(mission);
        let mut table = Table::new(&game);
        let before = encode(&game);
        table.type_keys("]", &mut game);
        assert!(game.stair_push.is_some());
        check("stair push", "wasdn-", &game);
        // A click elsewhere on the map is no answer to the question.
        let here = game.mission.world.player();
        assert!(matches!(
            table.click(here, super::super::Button::Primary, &mut game),
            Reply::Ignored
        ));
        // R does not belong to this prompt, so no second question covers it.
        table.refused(
            Command::Restart {},
            &mut game,
            super::super::Refused::NotNow,
        );
        assert!(game.stair_push.is_some() && game.question.is_none());
        for no in [Input::Esc, Input::Enter] {
            table.press(no, &mut game);
            assert!(game.stair_push.is_none());
            assert!(encode(&game) == before);
            table.type_keys("]", &mut game);
        }
        table.press(Input::Esc, &mut game);
        table.type_keys("]y", &mut game);
        assert_eq!(game.commands(), "]y");
    }

    /// A mod can ask a question before the game starts and add its own row
    /// to the skills. Esc answers 0 there instead of leaving the game, and
    /// Enter raises the selected skill, which it does on no other page.
    #[cfg(feature = "lua")]
    #[test]
    fn lua_prompts_have_their_own_enter_and_esc() {
        let mods = ["skills_through_kills", "npc_lua_hook_test"];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let loaded = crt_core::mods::ModIndex::discover(&root)
            .unwrap()
            .resolve_existing(&mods)
            .unwrap()
            .load_with_start_maps()
            .unwrap();
        let (data, maps) = Box::leak(Box::new(loaded));
        let mut mission = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(crt_core::Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        mission
            .world
            .enable_lua(&data.start_lua(&mods).unwrap())
            .unwrap();
        let mut game = Session::new(mission);
        let mut table = Table::new(&game);
        assert!(game.start_menu_visible());
        check("start menu", "wasd--", &game);
        table.refused(Command::Key { key: 'r' }, &mut game, Refused::NotNow);
        table.press(Input::Esc, &mut game);
        assert!(!game.start_menu_visible());
        assert_eq!(game.commands(), "0");
        game.mode = Mode::Character;
        check("character", "wasd--", &game);
        game.character_page = 1;
        assert!(game.lua_skill_selection().is_some());
        check("mod skills", "wasd.-", &game);
    }

    /// What: every displayed Help topic hotkey (`a`-`r`, `A`-`R`, `1`-`5`)
    /// opens that topic instead of quitting, saving, restarting, moving the
    /// cursor, or refusing the key, and `Esc` returns to the topic list and
    /// then exits Help cleanly.
    /// Why: `keys::translate` previously mapped `q`/`p`/`r` unconditionally to
    /// Quit/Save/Restart and never dispatched Help shortcuts, so pressing `q`
    /// for Survival tips immediately exited the terminal client (#172).
    /// How: open the Help panel on a real scenario session, drive all 23
    /// displayed topics (including uppercase letters) through `translate` and
    /// `Table::send`, verify both EN and KO titles plus zero elapsed moves,
    /// then press `Esc` twice to exit Help.
    #[test]
    fn help_topic_hotkeys_open_topics_without_quitting_saving_or_restarting() {
        use crate::view::Language;

        let mut game = shelter();
        let mut table = Table::new(&game);
        let before = encode(&game);
        table.done(
            Command::Panel {
                id: crate::view::help::PANEL.id.into(),
            },
            &mut game,
        );
        let topics_en = panels::current(&game, Language::En).unwrap();
        let topics_ko = panels::current(&game, Language::Ko).unwrap();
        assert_eq!(topics_en.rows.len(), 23);

        for (row_en, row_ko) in topics_en.rows.iter().zip(&topics_ko.rows) {
            let key = row_en.cells[0].chars().next().unwrap();
            let mut variants = vec![key];
            if key.is_ascii_alphabetic() {
                variants.push(key.to_ascii_uppercase());
            }
            for ch in variants {
                assert_eq!(
                    translate(Input::Char(ch), &game),
                    Some(Command::Choose {
                        panel: crate::view::help::PANEL.id.into(),
                        row: row_en.id,
                        action: '.',
                    }),
                    "help hotkey {ch:?} ({})",
                    row_en.cells[1]
                );
                let reply = table.send(
                    Command::Press {
                        key: Input::Char(ch),
                    },
                    &mut game,
                );
                assert!(
                    matches!(reply, Reply::Done),
                    "help hotkey {ch:?} returned {reply:?}"
                );
                assert!(game.notice.is_none(), "unexpected notice for {ch:?}");
                assert!(game.question.is_none(), "unexpected question for {ch:?}");
                let page_en = panels::current(&game, Language::En).unwrap();
                let page_ko = panels::current(&game, Language::Ko).unwrap();
                assert_eq!(page_en.title, row_en.cells[1], "EN topic for {ch:?}");
                assert_eq!(page_ko.title, row_ko.cells[1], "KO topic for {ch:?}");
                assert!(page_en.passage.is_some(), "passage missing for {ch:?}");

                // Esc closes the topic and returns to the Help topic list.
                table.press(Input::Esc, &mut game);
                let back = panels::current(&game, Language::En).unwrap();
                assert_eq!(back.id, crate::view::help::PANEL.id);
                assert!(back.passage.is_none());
                assert_eq!(back.rows.len(), 23);
            }
        }

        // Second Esc closes Help and leaves the game untouched.
        table.press(Input::Esc, &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.commands(), "");
        assert!(encode(&game) == before);
    }

    /// What: Help protects topic pages, active filters, filter editing, arrow
    /// navigation, and terminal footer hints against `q`/`p`/`r` leaks and
    /// `j`/`k` collisions.
    /// Why: opening a topic, filtering topics, or pressing arrows/unbound keys
    /// in Help must never quit, save, restart, or jump to the wrong topic.
    /// How: test `q`/`p`/`r` inside an open topic page, type `qpr` in the `/`
    /// filter editor, test visible vs. hidden hotkeys under a filter, move the
    /// cursor with `Up`/`Down` arrows + `Enter`, and check `View::frame` in
    /// both languages at 56x21 and 80x24.
    #[test]
    fn help_panel_protects_topic_pages_filters_and_arrows() {
        use crate::view::{Language, View, MIN_COLS, MIN_ROWS};
        use unicode_width::UnicodeWidthStr;

        let mut game = shelter();
        let mut table = Table::new(&game);
        table.done(
            Command::Panel {
                id: crate::view::help::PANEL.id.into(),
            },
            &mut game,
        );

        // Unbound letters and digits on Help are ignored instead of quitting or refusing.
        for key in ['s', 'S', 'z', 'Z', '0', '6', '9'] {
            assert_eq!(translate(Input::Char(key), &game), None, "unbound {key:?}");
            assert!(matches!(
                table.send(
                    Command::Press {
                        key: Input::Char(key)
                    },
                    &mut game
                ),
                Reply::Ignored
            ));
        }

        // Up/Down arrows navigate the list rather than opening `k` (Bionics) or `j`.
        table.press(Input::Down, &mut game);
        assert_eq!(panels::selected(&game), Some(2));
        assert!(game.panel().unwrap().pages.is_empty());
        table.press(Input::Up, &mut game);
        assert_eq!(panels::selected(&game), Some(1));
        assert!(game.panel().unwrap().pages.is_empty());
        // Enter opens the currently highlighted topic (`Introduction`).
        table.press(Input::Enter, &mut game);
        assert_eq!(
            panels::current(&game, Language::En).unwrap().title,
            "Introduction"
        );

        // Inside an open topic page, q/p/r/a/1 must never quit, save, or restart.
        for key in ['q', 'Q', 'p', 'P', 'r', 'R', 'a', '1'] {
            assert_eq!(
                translate(Input::Char(key), &game),
                None,
                "inside topic {key:?}"
            );
            assert!(matches!(
                table.send(
                    Command::Press {
                        key: Input::Char(key)
                    },
                    &mut game
                ),
                Reply::Ignored
            ));
            assert!(game.notice.is_none());
            assert!(game.question.is_none());
        }

        // Footer on both topic page and topic list fits 56x21 and 80x24 without `P save`.
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            for language in [Language::En, Language::Ko] {
                let view = View {
                    language,
                    color: false,
                };
                let page_frame = view.frame(&game, cols, rows);
                assert!(!page_frame.contains("P save") && !page_frame.contains("P 저장"));
                for line in page_frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line}");
                }
            }
        }
        table.press(Input::Esc, &mut game);
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            for language in [Language::En, Language::Ko] {
                let view = View {
                    language,
                    color: false,
                };
                let list_frame = view.frame(&game, cols, rows);
                assert!(!list_frame.contains("P save") && !list_frame.contains("P 저장"));
                for line in list_frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line}");
                }
            }
        }

        // Typing into the filter editor accepts `q`, `p`, `r`, and digits as text.
        table.press(Input::Char('/'), &mut game);
        for ch in "survival".chars() {
            table.press(Input::Char(ch), &mut game);
        }
        assert_eq!(game.text_field().unwrap().text, "survival");
        table.press(Input::Enter, &mut game);
        assert_eq!(panels::visible(&game), vec![17]);
        // Hidden `a`, `p`, and `r` are ignored; visible `q` opens `Survival tips`.
        for hidden in ['a', 'p', 'P', 'r', 'R'] {
            assert_eq!(translate(Input::Char(hidden), &game), None);
        }
        table.press(Input::Char('q'), &mut game);
        assert_eq!(
            panels::current(&game, Language::En).unwrap().title,
            "Survival tips"
        );
        table.press(Input::Esc, &mut game);

        // When a filter hides `q` (Survival tips), pressing `q` must still never quit.
        table.press(Input::Char('/'), &mut game);
        for ch in "introduction".chars() {
            table.press(Input::Char(ch), &mut game);
        }
        table.press(Input::Enter, &mut game);
        assert_eq!(panels::visible(&game), vec![1]);
        for key in ['q', 'Q', 'p', 'P', 'r', 'R'] {
            assert_eq!(translate(Input::Char(key), &game), None);
        }
    }

    /// What: non-Help panels keep `q`/`Q` -> Quit, `p`/`P` -> Save, and
    /// `r`/`R` -> Restart.
    /// Why: Help hotkey handling must not change global keys on other panels.
    /// How: open `messages` and `diary` panels on a real scenario session and
    /// verify `translate` still returns Quit, Save, and Restart.
    #[test]
    fn non_help_panels_keep_quit_save_and_restart_keys() {
        let mut game = shelter();
        for panel_id in ["messages", "diary"] {
            game.open_panel(panel_id).unwrap();
            for ch in ['q', 'Q'] {
                assert_eq!(translate(Input::Char(ch), &game), Some(Command::Quit {}));
            }
            for ch in ['p', 'P'] {
                assert_eq!(translate(Input::Char(ch), &game), Some(Command::Save {}));
            }
            for ch in ['r', 'R'] {
                assert_eq!(translate(Input::Char(ch), &game), Some(Command::Restart {}));
            }
            game.cancel();
        }
    }
}
