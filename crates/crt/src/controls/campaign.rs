//! A route uses ordinary steps, including opening doors. Stop at the
//! boundary so a second, explicit movement key selects the destination.

pub(crate) mod route;

use anyhow::{ensure, Context, Result};
use crt_core::{Action, Direction, Outcome};

use super::{direction_for_key, step_key, Notice, Session};
use crate::map_notes::MapSearch;

impl Session<'_> {
    /// Inspection uses absolute overmap coordinates, independent of local movement.
    pub(crate) fn overmap_center(&self) -> [i32; 3] {
        self.overmap_search
            .as_deref()
            .and_then(MapSearch::current)
            .or(self.overmap_cursor)
            .unwrap_or_else(|| self.overmap_player())
    }

    /// Browsing a private result leaves the public chart where it was.
    pub(crate) fn spectator_overmap_center(&self) -> [i32; 3] {
        self.public_overmap_center
            .or(self.overmap_cursor)
            .unwrap_or_else(|| self.overmap_player())
    }

    fn select_private_square(&mut self, at: [i32; 3]) {
        self.public_overmap_center = Some(self.spectator_overmap_center());
        self.overmap_cursor = Some(at);
    }

    /// One odd, cursor-centered grid per BN zoom level. The browser can clip
    /// the edges, but pointer input must refer to the same chart it received.
    pub(crate) fn web_overmap_grid(&self) -> [u16; 2] {
        match self.overmap_zoom {
            4 => [255, 119],
            8 => [127, 59],
            32 => [31, 15],
            64 => [15, 7],
            _ => [63, 29],
        }
    }

    pub(crate) fn overmap_player(&self) -> [i32; 3] {
        let world = &self.mission.world;
        let [x, y] = world.atlas_position();
        [x, y, i32::from(world.elevation())]
    }

    /// BN's fast scroll applies to horizontal movement, never to floor changes.
    pub(crate) fn overmap_step(&self) -> i32 {
        if !self.overmap_fast {
            return 1;
        }
        self.fast_scroll_offset()
    }

    /// LOOK and OVERMAP share the same BN option.
    pub(crate) fn fast_scroll_offset(&self) -> i32 {
        self.mission
            .world
            .map()
            .catalog()
            .options()
            .int("FAST_SCROLL_OFFSET")
            .unwrap_or(5)
            .clamp(1, 50) as i32
    }

    pub(super) fn pan_overmap(&mut self, key: char) -> Result<()> {
        use Direction::*;
        let [x, y, z] = self.overmap_center();
        match key {
            '0' => {
                self.overmap_cursor = None;
                self.public_overmap_center = None;
            }
            '.' => {
                self.overmap_surface = !self.overmap_surface;
                let floor = if self.overmap_surface {
                    0
                } else {
                    i32::from(self.mission.world.elevation())
                };
                self.overmap_cursor = Some([x, y, floor]);
            }
            'z' if self.overmap_zoom == 64 => self.overmap_zoom = 4,
            'z' => self.overmap_zoom *= 2,
            'Z' if self.overmap_zoom == 4 => self.overmap_zoom = 64,
            'Z' => self.overmap_zoom /= 2,
            'f' => self.overmap_fast = !self.overmap_fast,
            'O' | 'A' | 'C' | 'T' => {
                self.scenario_controls.map_view.toggle(key);
            }
            'H' | 'w'
                if self
                    .mission
                    .world
                    .in_wave(crt_core::gates::UI_OVERMAP_OVERLAYS) =>
            {
                self.scenario_controls.map_view.toggle(key);
            }
            '<' => self.overmap_cursor = Some([x, y, (z + 1).min(10)]),
            '>' => self.overmap_cursor = Some([x, y, (z - 1).max(-10)]),
            _ => {
                let (dx, dy) =
                    match direction_for_key(key).context("expected an overmap direction")? {
                        North => (0, -1),
                        NorthEast => (1, -1),
                        East => (1, 0),
                        SouthEast => (1, 1),
                        South => (0, 1),
                        SouthWest => (-1, 1),
                        West => (-1, 0),
                        NorthWest => (-1, -1),
                    };
                let step = self.overmap_step();
                self.overmap_cursor =
                    Some([x.saturating_add(dx * step), y.saturating_add(dy * step), z]);
            }
        }
        Ok(())
    }

    /// Only a live scenario chart accepts private marks and walking routes.
    pub(crate) fn scenario_chart_open(&self) -> bool {
        self.mode == super::Mode::Overmap
            && self.mission.scenario_world()
            && !self.mission.phase.finished()
            && self
                .mission
                .world
                .in_wave(crt_core::gates::UI_OVERMAP_TRAVEL)
    }

    /// A second W asks only if the cursor still points at the preview.
    pub(crate) fn at_travel_destination(&self) -> bool {
        self.map_travel.path.last() == Some(&self.overmap_center())
            && self.map_travel.error.is_none()
    }

    /// Use the same note storage as older campaigns. Only the active map
    /// may be edited, and locating a note never reveals its terrain.
    pub(crate) fn map_note_action(
        &mut self,
        at: [i32; 3],
        action: crate::map_notes::NoteAction,
    ) -> Result<Option<crate::client::walk::Walk>> {
        use crate::map_notes::NoteAction;
        ensure!(self.scenario_chart_open(), "open the overmap first");
        let center = self.overmap_center();
        if action.is_search() {
            ensure!(at == center, "overmap cursor moved");
        } else {
            ensure!(self.overmap_search.is_none(), "finish the map search first");
        }
        if action.is_travel() {
            ensure!(at == center, "overmap cursor moved");
            return crate::client::walk::Walk::request_travel(self, at, action);
        }
        let changes_path = matches!(
            action,
            NoteAction::TogglePath {} | NoteAction::Danger { .. } | NoteAction::Remove { .. }
        );
        let old = self.map_notes.at(at);
        let unchanged = |previous: &str, radius: Option<u8>| {
            at == center && old.is_some_and(|n| n.text == previous && n.danger_radius == radius)
        };
        match action {
            NoteAction::Travel { .. } | NoteAction::TravelAnswer { .. } => unreachable!(),
            NoteAction::Inspect { center, size } => {
                ensure!(
                    center == self.overmap_center()
                        && size == self.web_overmap_grid()
                        && at[2] == center[2]
                        && at[0].abs_diff(center[0]) <= u32::from(size[0] / 2)
                        && at[1].abs_diff(center[1]) <= u32::from(size[1] / 2),
                    "overmap selection outside the current view"
                );
                self.overmap_cursor = Some(at);
            }
            NoteAction::Locate {} => {
                ensure!(old.is_some(), "no note at this position");
                self.select_private_square(at);
            }
            NoteAction::Search { term } => {
                ensure!(
                    self.overmap_search
                        .as_deref()
                        .and_then(MapSearch::current)
                        .is_none(),
                    "finish the map search first"
                );
                self.overmap_search = Some(MapSearch::new(self, &term)?);
            }
            NoteAction::SearchNext { ref term, index }
            | NoteAction::SearchPrev { ref term, index }
            | NoteAction::SearchConfirm { ref term, index }
            | NoteAction::SearchCancel { ref term, index } => {
                let search = self
                    .overmap_search
                    .as_deref_mut()
                    .context("no map search open")?;
                search.check(term, index)?;
                match action {
                    NoteAction::SearchConfirm { .. } => {
                        let selected = search.current().context("no map search results")?;
                        self.select_private_square(selected);
                        self.overmap_search = None;
                    }
                    NoteAction::SearchCancel { .. } => self.overmap_search = None,
                    _ => search.advance(matches!(action, NoteAction::SearchPrev { .. }))?,
                }
            }
            NoteAction::ToggleExplored {} => {
                ensure!(at == self.overmap_center(), "overmap cursor changed");
                self.map_notes.toggle_explored(at);
            }
            NoteAction::TogglePath {} => {
                ensure!(at == self.overmap_center(), "overmap cursor changed");
                self.map_notes.toggle_path(at);
            }
            NoteAction::ToggleWaypoint {} => {
                ensure!(at == self.overmap_center(), "overmap cursor changed");
                // A second press clears the current target from any cursor.
                self.overmap_waypoint = self.overmap_waypoint.is_none().then_some(at);
            }
            NoteAction::Set { previous, text } => {
                ensure!(
                    at == self.overmap_center()
                        && previous.as_deref() == old.map(|n| n.text.as_str()),
                    "note changed"
                );
                self.map_notes.write(at, text)?;
            }
            NoteAction::Remove {
                previous,
                previous_radius,
            } => {
                ensure!(unchanged(&previous, previous_radius), "note changed");
                self.map_notes.remove_at(at);
            }
            NoteAction::Danger {
                previous,
                previous_radius,
                radius,
            } => {
                ensure!(unchanged(&previous, previous_radius), "note changed");
                self.map_notes.mark_danger(at, radius)?;
            }
        }
        if changes_path {
            self.map_travel.clear();
        } else {
            self.map_travel.error = None;
        }
        Ok(None)
    }

    pub(super) fn next_exit(&mut self) {
        use Direction::*;
        if self.mission.native_driver() {
            return;
        }
        if self.mission.world.elevation() != 0 {
            if self.mission.stair_guide_enabled() && !self.mission.phase.finished() {
                let next = self.known_stairs().find(|p| {
                    self.guide_stair
                        .map_or(true, |at| (p.y, p.x) > (at.y, at.x))
                });
                self.guide_stair = next;
                self.guide = next.is_some();
            }
            return;
        }
        let order = [East, South, West, North];
        let start = self
            .guide_exit
            .and_then(|d| order.iter().position(|&e| d == e))
            .map_or(0, |i| i + 1);
        self.guide_exit = order
            .into_iter()
            .skip(start)
            .find(|&dir| self.mission.region_exit(dir).is_some());
        self.guide = self.guide_exit.is_some();
    }

    pub(super) fn approach_exit(&mut self) -> Result<()> {
        if self.mission.phase.finished() {
            return Ok(());
        }
        let (target, error) = if self.mission.stair_guide_enabled() {
            let at = self
                .guide_stair
                .filter(|&p| self.known_stair(p))
                .context("choose stairs with g first")?;
            (at, "no walking route to stairs")
        } else {
            let dir = self.guide_exit.context("choose an exit with g first")?;
            (
                self.mission.region_exit(dir).context("no exit here")?,
                "no walking route to exit",
            )
        };
        let route = self.mission.world.walking_route(target).context(error)?;
        for step in route.steps {
            // Respect safe mode before each auto-walk step, matching manual steps.
            if self.safe_mode_stops_step() {
                break;
            }
            // Never spend an entire trip fighting an unseen enemy or
            // walking while hit. Resolve the first collision and stop.
            self.act(step_key(step), Action::Step(step));
            // Finish each step like the single key that the record keeps.
            let slept = self.settle()?;
            let game = &self.mission;
            if slept
                || game.phase.finished()
                || game.world.trap_alert()
                || game.world.damage_taken() > 0
                || game.world.last_hit_part().is_some()
                || !matches!(game.last, Some((Outcome::Moved | Outcome::Opened, _)))
            {
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn cross_boundary(&mut self, dir: Direction) -> Result<()> {
        ensure!(self.mission.campaign.is_some(), "no campaign");
        let before = self.mission.world.elapsed_moves();
        if let Err(error) = self.mission.cross_boundary(dir) {
            if !self.mission.world.active_explosives().is_empty() {
                self.notice = Some(Notice::FuseHolds);
            }
            return Err(error);
        }
        let outcome = self.mission.last.map_or(Outcome::Moved, |last| last.0);
        let dragged =
            crate::controls::vehicles::furniture::report(&mut self.mission.world, outcome);
        if self.mission.world.elapsed_moves() > before {
            if self.guide_stair.take().is_some() {
                self.guide = false;
            }
            if self
                .guide_exit
                .is_some_and(|d| self.mission.region_exit(d).is_none())
            {
                self.guide = false;
                self.guide_exit = None;
            }
            self.legacy_pickup = None;
            self.commands.truncate(self.committed);
            self.commands.push(step_key(dir));
            self.commit_commands();
            if let Some(message) = dragged {
                self.tell(message);
            }
            self.count_elapsed();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{assert_same, checkout, Table},
            Command, Input, Refused,
        },
        controls::{vehicles::handling, Mode},
        mission::{InjuryStart, Start},
        view::Language,
    };
    use crt_core::{character::CharacterOptions, Survivor};

    /// `G` takes hold of a cart from the list, but lets go of it at once, as
    /// in BN. Play both, and the older way through the list, and replay them.
    #[test]
    fn grab_key_lets_go_of_a_held_cart_without_a_list() {
        let (data, maps) = checkout();
        let options = CharacterOptions {
            name: Some("Lee".into()),
            map_start: true,
            location: Some("sloc_shelter".into()),
            ..Default::default()
        };
        let mut mission = Start {
            campaign: true,
            scenario_world: true,
            frontier_spawns: Some(false),
            seed: Some(42),
            character: Some(&options),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let world = &mut mission.world;
        let here = world.player();
        assert!(Direction::ALL
            .into_iter()
            .filter_map(|d| here.neighbor(d))
            .any(|at| world
                .spawn_vehicle("shopping_cart", at, Direction::East, 0)
                .is_ok()));
        let mut game = Session::new(mission.clone());
        let mut table = Table::new(&game);
        let mut old = Session::new(mission.clone());
        table.type_keys("G.", &mut game);
        // As in BN, the next key already pushes or pulls (#177).
        assert_eq!(game.mode, Mode::Move);
        assert!(game.mission.world.vehicle_grab().is_some());
        old.replay(game.commands()).unwrap();

        let when = game.mission.world.elapsed_moves();
        table.press(Input::Char('G'), &mut game);
        assert!(game.mission.world.vehicle_grab().is_none());
        assert_eq!(game.mode, Mode::Move);
        assert!(game.panel().is_none());
        assert_eq!(game.mission.world.elapsed_moves(), when);
        for (lang, text) in [
            (Language::En, "You release the Shopping Cart."),
            (Language::Ko, "(을)를 손에서 놓습니다."),
        ] {
            assert!(game
                .visible_messages()
                .any(|(_, entry)| entry.message.text(lang).contains(text)));
        }

        old.open_panel(handling::PANEL.id).unwrap();
        old.key('.').unwrap();
        old.cancel();
        assert_same(&game, &old, "the list lets go as well");
        assert_eq!(game.commands(), old.commands());
        let mut again = Session::new(mission);
        again.replay(game.commands()).unwrap();
        assert_same(&game, &again, "replayed grab and release");

        table.press(Input::Char('G'), &mut game);
        assert_eq!(game.panel().unwrap().id, handling::PANEL.id);
    }

    /// A web survivor can inspect items and missions without taking a
    /// turn. Compare both stair keys with the recorded commands so an
    /// unavailable stair cannot fall back to walking to an exit.
    #[test]
    fn scenario_controls_distinguish_pickup_grab_and_stairs() {
        let (data, maps) = checkout();
        let options = CharacterOptions {
            name: Some("Lee".into()),
            map_start: true,
            location: Some("sloc_shelter".into()),
            ..Default::default()
        };
        let mut mission = Start {
            campaign: true,
            scenario_world: true,
            frontier_spawns: Some(false),
            seed: Some(42),
            character: Some(&options),
            survivor: Some(Survivor::new(data)),
            injury_start: Some(InjuryStart::default()),
            combat: true,
            ranged: true,
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        // Nothing to grab stands around the survivor.
        let (zone, here) = (
            mission.world.active_zone().to_owned(),
            mission.world.player(),
        );
        for at in Direction::ALL.into_iter().filter_map(|d| here.neighbor(d)) {
            let world = &mut mission.world;
            world.place_test_terrain(&zone, at, "t_floor").unwrap();
        }
        let mut game = Session::new(mission.clone());
        let mut table = Table::new(&game);
        // The starting square has no stair and nothing to grab. Web and
        // direct bindings must explain the missing action without a turn.
        for (key, reason) in [
            ('G', Refused::NothingToGrab),
            ('>', Refused::NoWayDown),
            ('[', Refused::NoWayDown),
            ('<', Refused::NoWayUp),
            (']', Refused::NoWayUp),
        ] {
            table.refused(
                Command::Press {
                    key: Input::Char(key),
                },
                &mut game,
                reason,
            );
        }
        // A stale panel request still gets the normal list refusal.
        table.refused(
            Command::Panel {
                id: handling::PANEL.id.into(),
            },
            &mut game,
            Refused::Gone,
        );
        assert_same(
            &game,
            &Session::new(mission.clone()),
            "unavailable map keys",
        );
        game.key('g').unwrap();
        assert_eq!(game.mode, Mode::Nearby);
        game.cancel();
        game.key('X').unwrap();
        assert!(game.choosing_adjacent());
        assert_eq!(game.panel().unwrap().id, "smash");
        game.cancel();
        let can_grab = (handling::PANEL.available)(&game);
        assert_eq!(game.key('G').is_ok(), can_grab);
        if can_grab {
            assert_eq!(game.panel().unwrap().id, handling::PANEL.id);
            game.cancel();
        }
        game.key('m').unwrap();
        assert_eq!(game.mode, Mode::Overmap);
        for key in ['g', 'G'] {
            assert!(game.key(key).is_err());
            assert_eq!(game.mode, Mode::Overmap);
        }
        game.key('M').unwrap();
        assert_eq!(game.mode, Mode::Community);
        assert!(!game.guide && game.guide_exit.is_none() && game.guide_stair.is_none());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert!(game.commands().is_empty());
        for (key, recorded) in [('>', '['), ('<', ']')] {
            let mut direct = Session::new(mission.clone());
            let mut replay = Session::new(mission.clone());
            assert_eq!(
                direct.key(key).map_err(|err| err.to_string()),
                replay.key(recorded).map_err(|err| err.to_string())
            );
            assert_same(&direct, &replay, key);
        }
    }
}
