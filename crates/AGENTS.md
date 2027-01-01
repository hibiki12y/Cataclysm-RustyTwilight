# Rusty Twilight development

- CRT rewrites BN's C++ in idiomatic Rust; it is not a transliteration.
  Read the archived BN revision in `tests/data/bn/README.md` for behaviour, numbers and save contents, then put
  the rule in the right `crt-core` domain module. Do not copy BN's
  function shapes, flags, globals or control flow, and do not add layers
  named after work packages. Match accidental BN behaviour only where
  saves depend on it; otherwise pick the clean rule and list it under
  todo.md "의도적으로 다르게 두는 규칙" and in `crates/README.md`.
- When planning a walk for a swimmer who will sink, verify both a dry
  detour and an unavoidable crossing. Follow the eastern guide on seed
  212 with full shelter supplies, escapes from grabs and a return trip.
- Compare imported border steps with an ordinary step after reloading at
  the edge. Check the road under the departing skater, deep water at the
  landing and the last running step before stamina recovers.

- For a checkpoint test with an imported character, call `Start::prepare`,
  `compat::activate` with the parsed save and `activate_start`. Otherwise the
  checkpoint lacks the import it needs to rebuild the same starting world.
- Run `cargo fmt --all`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and
  `cargo test --workspace --locked` from the repository root for Rust changes.
- Keep helper functions in the parent module and one re-export per line in both
  `crt-core` exports files. Git merges these lists
  with `merge=union`. Check the exported paths and aliases before and after splitting
  a group, then run `outputs/crt-port/tests/prepare_trunk_test.py` to exercise a merge.
- Those commands leave out the optional features. After a change in a file such as
  `world/lua.rs`, run Clippy again with `--features cataclysm-rusty-twilight/lua`.
- A file `crates/crt-core/tests/NAME.rs` is a module of one suite in `tests/suites/`. For a new
  file, add `#[path = "../NAME.rs"]` and `mod NAME;` to the suite whose first comment fits, in
  alphabetical order. Do not add a `[[test]]` entry: each executable compiles and links by itself.
  Run one file with `cargo test --locked --workspace --test SUITE NAME::`, for example
  `--test fighting reach::`. This keeps the workspace's `test-fixtures` feature
  so Cargo can reuse the engine. `--test suites` fails when a file is in no suite or in two.
  The files of a suite share one process, so give temporary directories the name of the file.
- Reading or writing a type with serde_json is generic code, which each test crate and the client
  would compile again. `crt-core/src/save_formats.rs` compiles it once for the save types. Add a
  large type there when many test files read or write it.
- Keep BN map rules in `crt-core`. Keep terminal I/O, controls and the relay scenario in `crt`.
- Keep `crates/crt/src/web` in the Rust image build. Serve `crates/crt/web`
  from the runtime layer. Test a CSS-only edit with the same version and
  features and check that Docker reuses the compilation step.
- Check lobby menu changes with `crates/scripts/check-web-layout.mjs` in both languages.
  Keep the title, menu and footer in place through Esc. Try the last choice on a
  small phone. At 568×320, check that the last menu row is visible before
  changing focus. The solo start page shares the styles and has its own Continue row.
- Check the seed 42 conversation in `crates/scripts/web-bn-dialogue.mjs`.
  Keep speaker names and quotes in the shared view, leaving actions and
  narration unquoted. Test the Y confirmation separately from a real yell.
  Return from an aside to the same filtered reply, including after reload.
- Exercise a changed wait prompt in `crates/scripts/web-bn-wait.mjs`.
  Check the clock when the question opens and again after the answer.
- Test the documented gateway setup with disposable certificates. Check that a failed
  directory creation or a wrong issuer stops setup. Duplicate invites and failed
  cancellations must leave the active access file and permissions unchanged.
- Announce gateway readiness only after binding. Hold a port open to check
  failed startup, then send an immediate HTTPS request without a retry.
- When changing the guest asset query, check the private gateway's
  `browserAssetQuery` as well. Request the creation and play pages through
  the gateway and load the modules they reference with a real browser.
- For gateway browser tests, wait for a visible canvas with distinct pixels.
  The welcome message can hide the banner before the first frame. Check that
  a delayed frame passes in WebKit and a permanently blank frame times out.
- A reconnecting player's welcome follows the disconnect flush. Synchronize
  web save tests on that event, then check the saved actions and file bytes.
  Restart the lobby and resume a character with an unoptimized debug binary
  as well. Its request worker decodes the whole checkpoint on its own stack.
  Compare the HUD and the public place name for a roof start at (1,0).
  A fixed wait for a file can race a successful slow sync.
  On reconnect, synchronize with lobby WebSocket notifications. Repeated
  HTTP status requests can block the same worker that accepts a connection.
- Revoke a gateway session while a browser write is blocked and while a delivered frame
  is returning from the TLS writer. Check the game disconnect and explicit close code.
  A static retry must recheck access without restarting the overall request deadline.
- Keep the first successful start layout stable. Exercise exhausted layout rolls in
  both modes (lab 104, 161, 297 and plant 397), including stairs and snapshot restore.
- Check `thread_local!` initializers with both the minimum and current Rust versions.
  Rust 1.75 accepts the macro's `const { ... }` form. Verify that turn overrides
  restore nested settings and leave batch workers and other threads unchanged.
- Use the campaign's mount rotation for the vehicle, its decks, route planning and wrecks.
  A diagonal shear must be undone in reverse order. Check the F-35 nose at 135 degrees,
  the RV's outer corner at 45 degrees and an off-axis seat after reloading an older game.
- When changing autopilot, check the boarded, nearby and remote cases after
  reload. Run Clippy on 1.75 as well as stable. Its default errors differ.
- When changing trade stock, sell one of two differently printed copies.
  Check its text in the shop, reload the offer and buy that exact copy back.
  Replay a pre-0.285 sale against the per-kind count.
- Check vehicle tracking with `K` at a parked wheel and in the driving menu. Lowercase
  `k` moves the cursor. Cross an overmap boundary and verify that only the player
  receives the new marker.
- With cruise on, `w` changes the target without advancing time. Replay
  `w.` to drive one turn. In the browser, `5` drives and Space brakes.
  Check the speed and target before and after the first turn.
  Give an imported bike that should hold speed both its BN velocity and
  cruise target. Test a puncture and a return across the boundary with the
  turn that follows the speed key, including the full reverse load of the motor.
  After idle fuel is spent, check both sides of the next steady step's fuel
  requirement. A moving vehicle may have enough to cruise but not to accelerate.
  Reload both outcomes and retain the peak reserve check of older saves.
- For non-surface starts, check `projected_start_maps` and the actual floor, travel in both
  directions, and resume an older checkpoint. Keep the ordinary basement count independent
  of buildings. Run `all_linked_starts` and `all_expedition_locations` with `--ignored`.
- Resume fresh multi-floor campaigns in a new process, including seed 66 of the lab
  concourse. Roll loot with the installed factory parts on parked floors and in cargo.
  Check both converted calibers and the base gun. Keep the invalid-magazine rejection.
  Match cargo to a mount on the same deck. Verify that stowing puts liquid
  ammunition in the right tank. Compare a catalog from before the cargo ship.
  After adding mapgen records, compare the projected IDs with the earlier
  catalog and run `projected_mapgen_id_sweep` with `--ignored`.
  For shared map palettes, compare every rotation of an unchanged floor with
  the prior release. Only the floors using a repaired room should need its gate.
- Exercise gateway changes with disposable certificates and two independent saves. Check
  revocation on idle sockets, denied reconnects and the last accepted turn. A recovery
  test must write to a new path and compare both input files after the process exits.
  Check the whole private image for media. Both `data/json` and `data/mods` include
  sprite sheets outside `gfx`. Verify the local image still has its full assets separately.
- Keep new lobby accounts private until the account file has been replaced.
  Check a failed write and a retry, and delay the first account sync during
  both lobby tests. Wait for the registration response without repeating it.
- Test guest saves across a real room exit and restart. Compare the autosave commands
  before and after another turn. The client action counter restarts on restore.
  Check that a spectator and a lobby tab cannot keep temporary files alive.
  Exercise slow first launches separately from the post-join idle deadline.
  The browser cannot connect until generation and the first save finish.
  Keep the test temporary directory outside any checkout or copied image context.
  A nearby `gfx` and `data/json` pair is a valid asset root for the bounded path search.
  Scope Unix permission changes to the Unix block. Check guest storage for warnings
  on both Windows and macOS targets as well as Linux.
- Check the guest Compose mounts separately from the private image. Only
  `gfx` and `sound` may be bind-mounted, both read-only. Guest saves stay
  on tmpfs and the private image itself must contain no media.
- Use `http::serve_json_status` for successful POST replies. `serve_json` accepts
  only GET and HEAD. Exercise character preview, launch and resume over HTTP.
- For a new web game, verify the overmap, adjacent terrain, starting floor,
  residents and routes as well as the character menu. Rusty Twilight names
  the release. A BN start must never overlay a legacy demonstration region.
  Resume a pre-change web save with the same character and seed to check both paths.
  Check that NC_NONE draws a common class at a new shelter and that an older
  shelter still restores its scavenger. At seed 27, check bridge shapes after
  placing special driveways. For the seed 42 east curtain and wall use the
  0.238.0 shelter (`window_shelter` in client tests). Starting with 0.239,
  the same seed puts the survivor on a bench in `shelter_2`. Check the dark
  side of the wall, open and close the curtain and remove it only once.
  Keep new-rule tests on the current map. In the Korean browser tests,
  seed 181 has the east curtain and a resident northwest. Step south,
  open the curtain and window, and climb northeast before heading east.
  In English Play Now, seed 214 starts on an empty floor with the curtain
  east and the resident southwest. Check both ends of the last nearby item
  row for touch input after rotating the phone.
  Count the four nail charges, take two and verify the two left after saving.
  Delay the reply to Apply in the pickup quantity dialog. Press Enter,
  Escape and Down once its controls are disabled. Only the quantity command
  may be sent. Check the keys again after the dialog closes.
  After `merge_rounds` combines physical stacks, count `loose_rounds` on
  the surviving ids. Check both ammunition and stones, including a reload.
  Walk over a stack before picking it up. New web starts leave it in place
  unless the player enables auto pickup and adds an include rule. Reload
  the setting, check the original carry limits and test an older automatic save.
  In the auto pickup manager, move a disabled copy between tabs and
  test it there. Reload a character exception to a global include and
  check the actual step. The inventory shortcuts edit character rules only.
  Interrupt a pickup from the next map after the first item and answer Yes.
  The remaining items must stay on that map and the debt of moves on the
  survivor's map. Save at the question, answer No and replay the commands.
  Keep few `Session` values in one test function. An unoptimized build
  overflows the 2 MB stack of a test thread, which `test-parallel.py` raises.
  Reproduce free examination messages separately when comparing a
  replay with a checkpoint. They are saved but do not record a key.
  Repeat with two items underfoot and a split stack before a neighboring
  pickup. Replay only the items taken before the interruption.
  In the safe mode manager, resume an older rule editor on Character.
  Test a name against the full monster catalog, change the category and
  move it across tabs. Replay the old single default and the new pair.
  For a blocked safe-mode step, check the enemy name and both current keys
  on the map and in P. A new survivor without language files must see the
  same Korean name in the warning and the nearby list. Reload before moving.
  For a monster's attitude toward the survivor use `World::monster_attitude`.
  Compare a gracken with and without Being Watched, including the nearby
  mark, a friendly import and the first step before an attack. Enable names
  with `Languages::enable_names_of` when checking Korean on a BN import.
  Verify the browser notice and history, since the terminal action row
  alone does not appear on the web map.
  Check zero, one and multiple adjacent targets with automatic selection on
  and off. Compare clicks and keys across an area boundary and inspect the
  exact stack, action time and original square after crossing back.
  Dismantle a shelter sheet and mark the rags and thread. Check the
  clock and remaining charges for full and partial selections, then replay
  an older save that collected each rag individually. To fill the bag after
  disassembly, take off the second sheet. Starting gear requires turn zero.
  With the knife in hand, request nine rags plus the thread, then ten
  plus the thread from the same save. Only the second request asks about
  the rags. Cancel either question and check the thread is already stored.
  After a swap, drop the whole pile and split it again. Compare the charges,
  mass and volume and replay an older command that took just nine.
  Cycle z and Z on the map, in look mode and while aiming. Repeat keydown
  before keyup to check held zoom. Hold a prompt key through dismissal, then
  check the position and action count on the next reply. Test wheel and
  pinch limits and cancel a touch before a one-finger pan. Open and close
  the menu during a pinch, both with and without moving a finger. Check
  that the zoom and center stay fixed until a new touch starts. Verify
  small badges against the projected tile, including isometric diamonds.
  At a map edge, check that population changes neither the clock nor a
  pending mission. Place an operable door as the only visible crossing,
  open it, walk through and reload. Check a solid wall separately.
  Keep bn_save assertions about English game messages in tests.rs or a
  tests directory. The import translation check reads other files as warnings.
  Use a fresh scenario for each mapgen fixture. Clones share previews
  by origin. Test a lone boarded peephole and a covered window separately.
  Pay for the view, reload and verify the blocked step remains blocked.
  Inspecting the map or adding a spectator must never populate an area.
  Delay the LOOK hover reply until a click has left the preview. The reply
  can precede the cursor snapshot for the same tile and turn. Check the
  displayed description after that snapshot and before opening details.
  Zoom over a new LOOK square, then point back at the original square
  before its reply. Test e, T and a reverse zoom separately. Deliver the
  older reply first and check the reticle and camera after each frame.
  Switch languages over a preview and check e on that square. In free
  LOOK, Enter and a left mouse click should exit. A touch must still
  position the cursor, including after resuming across the map edge.
  When inspecting a different floor, pick against the rendered floor
  and cancel a button held through the change. In V, follow a filtered
  creature with x and restore the chosen row and original camera on Esc.
  In a curtain menu, try both uppercase T and a filtered-out lowercase t
  before testing removal. Confirm that neither can remove the curtain.
  Try End followed by Enter on Peek. Stand in a double door and try both
  halves. Opening a fitting underfoot must refresh visibility as well.
  Select Tear down, filter for "closed", and press Enter twice. Only Peek
  should run. Compare the live preview with the submitted rows and try a
  disabled shortcut before tapping the row to read the reason.
  Pan before LOOK, change zoom and return to the original view. Search V
  across a boundary and check the results again after losing sight.
  Open details and comparison on a filtered V result and verify the row
  and filter on return. Read localized labels from the DOM in Firefox.
  Reopen the item filter with f, change it and cancel. Check the original
  location. After T, deliver a delayed reset or tab command from the old
  list and verify the route survives. With two adjacent terminals, restore
  a search in both languages and compare the editor identity and text.
  Check its translated label separately.
  After Esc in the V search editor, verify the original filter even when
  it hid every row. Use r or R before searching for a different name.
  Set both V priorities and cancel an edit on the second item location.
  Check the original order after clearing both rules, including on mobile.
  In V, try r on a filtered item and on a creature with a custom rule.
  Replay the rule edit and check an older selection cannot change it.
  At a fireplace, keep one empty and one charged lighter. Replay the
  ignition and check which copy was used. Test missing fuel separately.
  Compare e then t and C then t across a map edge. Cut sight without a
  turn, reload and make sure the old answer cannot reopen the exchange.
  Test a free look at a boarded door menu separately from the paid peek.
  For a portable table, test t, T and a filtered-out T on both sides.
  Reload with an item on the tile and check its physical id after folding.
  While the owner searches the overmap with a private waypoint, compare
  the spectator's chart and mini map against their original positions.
  Reopen the map from a door prompt and check those positions again.
  Preview a W route, cancel the question and send a stale answer. Start a
  walk across a boundary, stop it and send a delayed stride. Reload and
  compare the position, clock and recorded steps with manual movement.
  Watchers must not receive the preview or the upcoming steps.
  During a W walk, decline a stop and press Esc again before moving.
  Send the first answer again. The new question must stay open, and a
  queued stride must leave the position and clock unchanged.
  In `web-bn-walking.mjs`, check that Esc keeps the pending route.
  Advance the browser clock one stride at a time until two replies arrive.
  Release delayed strides after the player confirms the stop.
  In a terminal, compare the save at a W question with the save on the
  same open chart. The mode persists, the preview and question do not.
  Compare the final timed walk with a manual trip, including a narrow
  terminal and a held answer key.
  Tap E, P and c on a 320×568 display with an active danger note.
  Wrap past both ends with the arrows and skip disabled rows. A literal
  period must not confirm a highlighted item. Compare a right click on
  the same tile with e and a direction. Recompute its position when the
  mobile HUD returns and changes the height of the map. Test a click
  between resizing the canvas and painting the next frame. A delayed
  direction must not move the player after examining the floor. Send a
  second map click before TARGET opens and verify it cannot fire.
  Verify both sides of an inventory transfer before submitting a quantity.
  Reopen the same stack with another destination, then deliver the old
  form. Recheck the active filter, trade partner and pickup source too.
  When changing an editor, check its complete JSON in the list snapshot,
  including the panel, physical row and field used for stale submissions.
  Confirm that CENTER during a peek uses the window and leaves the body
  in place. Recheck the camera after moving the pointer and changing floors.
  In Korean, open the lighter and inspect both its text and materials,
  then search V for the nails from a dismantled curtain and switch to English.
  Press Page Down twice in the curtain menu, then compare the wheel's
  clamped movement. Do not let a filter select a disabled first hit when
  a later enabled row is available. Hold a direction through reconnect.
  Resume an NPC treatment with two copies of the same remedy. Check the
  chosen copy and limb after replay. Restore a companion's pending armor
  order and verify that exiting pays once and preserves the player's order.
  Remove and re-equip a damaged garment, then reload after auto pickup.
  Check the physical copy, its damage, and the order of same-layer items.
  When changing outfit containers, reload the mercenary's worn sheath
  and its single knife. Replay older equipment with the original item ids.
  Exercise both the dialogue mission and the trade chain through restore.
  Keep both trade cursors and filters separate. Select only visible goods
  in a category and record the deal in the original unfiltered row order.
  Check exact change and an insufficient offer against real quotes, then
  tap a price and the trade controls in both phone orientations.
  Test real Tab and Shift+Tab events in both native clients. Typing
  replay brackets alone cannot check the physical key mapping.
  For a test survivor without pockets, collect a pack before equipping it.
  A successful supply grant may leave that pack on the ground.
  Close a peek and verify that an item behind the curtain disappears
  from both the live map and V. Reopen a save made during the peek too.
  In TARGET, compare wheel input and Page Up/Down with multiple targets.
  Pick the center while following a target and while moving the view.
  Two left clicks must spend no ammo. A right click fires one shot.
  Keep a moving test target away from other adjacent actors it could hit.
  Check that the same monster moves during paid aim and that the cursor
  leaves the vacated square. Check hostile NPCs, neutral residents and pets.
  With the toolbar open, check that a direction prompt and all adjacent
  squares remain clickable. Resize V with the last item selected and
  select it again after the footer has wrapped.
  Compare isometric movement with the screen direction and leave list
  navigation and overmap directions unchanged.
  When aiming with the toolbar open at 568×300, tap the map center and
  the tile above it. Check the actual cursor, ammunition and both ends of
  the firing controls. A nearby button can receive a touch outside its box.
  Check all nine touch targets in the direction prompt at 568×300 and
  320×568 in Korean and English. With the toolbar open at 64 px zoom,
  tap the diagonal next to the pad on each side and verify the actual
  movement. Check that the pad leaves the examine filter reachable.
  Check a bat with STR 9, DEX 11, PER 9, throwing 3 and no worn gear.
  Compare its base moves with the survivor's moves. Keep the armor and
  Rapid Strike cases separate and verify that reading a card takes no turn.
  Rotate with a carried item selected and tap Examine. Keep both the pad
  and its restore button clear of the card, then check their state on the map.
  Select Resume with End, rotate to portrait and landscape, then tap it.
  Both the menu and its last row must clear the mobile dock.
  For the newest message, select Run in the movement menu. Wait for the
  translated line and the end of the log scroll after F2. Hit-test that
  line on both phone layouts with the toolbar open and closed.
  At 1280×800 check all crafting tabs with and without Arcana. Select a
  recipe to show its speed and check the actual filter and counters in both
  languages. Rotate a phone with the last category selected and open Filter.
  Keep the crafting filter guide in sync with the parser. Test its examples
  through the editor. At 568×300 scroll to the last hint with room left for
  the live results, then cancel and check the previous filter.
- Check the basket, name editor and Close button on both phone layouts in
  `crates/scripts/web-bn-vehicle-layout.mjs`. Keep its routed assets in sync
  with the app imports. The direction pad must return on the map.
  Compare the first tap on a survivor's
  wound entry with w and read a disabled row's reason without acting.
  With a damaged bicycle, check both the saddle and the pedals. A working
  part on the selected mount can still provide controls.
  Blindfold tests need the web catalog's implant rules before creation.
  Use the catalog and maps from the same `Catalog::load_with_start_maps`
  call when enabling implants in a scenario test. To put a second copy
  under the survivor, drop a carried item. `place_single_by_id` excludes
  the survivor's own square.
  Run rustfmt in each destination checkout after applying shared changes.
  Guest-only re-exports can change the sort order of a shared type.
  Register new modules after adding their dependencies. Rebuild the final
  sources together when a shared core API changed during a running build.
  In WebKit open M on a different floor from the notes list, then reconnect
  and check the danger radius. The previous sheet can redraw before Locate.
  Check M for missions and C for chat. Compare C then t with e on the
  same resident. Check response letters before and after filtering, the
  visible history after F2, and the separate Y confirmation for danger.
  Walk out of reach and verify both a safe reply and a locked trade.
  Check C then o with two followers and a posted guard. Reopen a full
  128-character draft, replace it in one command and reject stale edits.
  Paste a final emoji in speech, vehicle names and nearby priority rules.
  Count it as one character and reject an extra character without truncating
  the draft to the HTML input's UTF-16 limit.
  Inspect both full and incremental watcher frames for unsent speech.
  Restart a solo container with both slots present and verify it offers
  Continue before loading either one.
- Edit test terrain with `World::place_test_terrain` so the saved map and
  its fingerprint change together. Check a boundary door before opening,
  between the opening and the step, and after reloading on the far side.
  Register each saved vehicle-system field with its own validation row.
  Save a renamed cart during a mount label edit and replay both changes.
- At a scenario boundary, check both sides before and after a crossing,
  reload and compare the visible terrain with memory on each floor.
  Exercise the browser keys and action menu against the same BN bindings.
  Reconnect to a fully explored window under the browser message limit.
  Compare the reconstructed cells, including compact memories, on both sides.
  Move the look cursor across each boundary by keyboard and pointer, then
  compare the reticle, tooltip and detail page before and after a reload.
  Keep action prompts local. Check menu selection again after resizing.
  Check both --web and --lobby over WebSocket. Inspect the player's
  displayed square as player and spectator, click an adjacent square,
  then move the look cursor across an active boundary in a hosted room.
  Pan and zoom with a note on another floor. Check the cursor and clock,
  resume the note and ensure the spectator receives neither text nor position.
  Try E, P and c on the same scenario overmap with both web keymaps.
  On a phone, scroll the legend past a danger note, tap all three marks
  and pan with the map buttons in portrait and landscape. Keep the floating
  pad available when the map has no pan buttons.
  In CRT, P saves and all three keys must leave the BN marks unchanged.
  Select inventory rows after a category switch using the new order. Compare
  Korean and English category filters, including excluded terms, on the same ids.
  Check both replay and checkpoint validation after changing training.
  To place an item under the survivor in a test, give it and then drop it.
  Record dynamic monster births and reload both before and after a kill.
- Compare the New Game keys with `src/main_menu.cpp` and `src/newcharacter.cpp`
  in the [archived BN source](https://github.com/hibiki12y/Cataclysm-RustyTwilight/tree/6643f8feb1c2df3940a4a09cd73f92aafa76dd69).
  In both lobbies, accept the world with `#wd-next` after R or U. R then opens
  the rolled character for editing. D and O enter play directly when the slot
  is empty. Cancel a delayed roll and check an existing save in both lobbies.
  The public guest service must start without a login. An unsigned player in
  the account lobby must confirm after login.
  Check that a fifth guest character cannot replace any of the first four.
  Make sure the browser can resume those characters and delete the session.
  Previews omit the name. Check it in the overview and the first checkpoint.
  Cancel a draft discard after a delayed preview rebuilds the selected trait.
  Check that the replacement row receives keyboard focus.
  Check the sixth row (Continue) at 320×568 and use the keyboard to reach
  every choice in a landscape window only 300 pixels tall.
- Compare the full decimal value of `u64::MAX` in the creation form, the
  player's toolbar and the checkpoint. Keep it out of spectator frames.
  Paste an overlong seed and a 33-character name with surrogate pairs.
  Check that the form reports each error without trimming away digits.
- Sign in from a private watch link as the world owner. Preserve the
  read-only role across login and expiry without accepting a redirect URL.
- After restoring a zone owned by a different faction, check earlier reports in
  both the web sidebar and the message log. Keep the player's own reports visible.
- Limit the bundled Korean survivor vocabulary to character creation and its games.
  Check the original terminal names and search results as well as the browser.
  After reconnecting, compare the world clock and saved commands. The WebSocket
  action counter begins at zero for a new session.
- Check starting mission names with multi-ID overmap terrains that inherit
  from an abstract parent, including the mansion and military helipad.
- Test pilot starts by reloading a real outfit. A flag on the charged
  headset group applies to the outer earmuffs. Use the same sensory armor
  rules when dressing a new survivor and when checking a snapshot.
- Check seed 42 of the Sheltered rancher in the empty LMOE shelter. Keep
  the surface stairs clear and verify all three cows on the actual starting
  floor before play, after a turn and after reloading.
- Check the Bionic Lab-tech in the Lab Patient scenario with seed 42.
  The chemistry set starts with its battery inside. In older saves the loose
  battery must reach the underground floor without occupying the surface stairs.
- When testing a hunt with a kill by another creature, enable a source of
  non-player deaths before the first turn and restore the parked target map.
  Open the journal at the hunt and again beyond it. Check both objectives
  and their directions without requiring an extra field action. Spend a turn
  before crossing regions in a test. Arrival at turn zero is world setup.
- Compare the heist crew's actual rifle, inserted drum and rounds after
  reloading. A magazine can be the first item in a nested weapon group.
- Test the Police Officer's first f and Enter before handling any items.
  Reload before and after drawing. The original holster, gun and magazine
  ids must survive, and an older save must keep its loose pistol.
  Find the carried radio, flashlight and tazer by position and type. The map
  can have other copies. Check that each device contains a 300-charge cell.
  Turn on the flashlight after loading and check all three charge levels.
  Older saves keep their loose cells even when both magazines are pouched.
  Check that draw numbers are visible in the desktop menu and still
  select the same guns after filtering. The menu hides its cursor.
- Wield a gun as the Bionic Gangster before testing the Shotgun Arm's
  empty-hand check. Account for all 20 shells across firing and resume.
- For the Police Sniper, check the M24's five loaded rounds and the
  separate 20-round pack before drawing. Fire once, reload and reopen the
  save. An older save must keep its empty M24 and both loose packs.
  Check that the hip holster precedes the back holster on a new survivor.
  Enter and 1 draw the USP. Filtering to the M24 keeps 2. An earlier
  checkpoint keeps the order in which its holsters were worn.
- Check both outfits for each profession with `all_scenario_outfits_match_bn_and_reload`.
  The Survivor starts empty-handed. The shower victim holds the issued
  soap, and a second bar cannot assume its identity in a save.
- Count free locked traits against each 12-point limit. Check the Lab
  Patient and Davy Jones before rolling additional traits at random.
- Compare normal and surrounded starts in the same school. Check both
  sides of the five-tile radius behind glass and the forty-tile open path.
- Compare the available point modes, age range, starting resident and
  city restrictions with the actual save and the startup notices about
  unsupported options. Keep the last valid choice across mod overrides.
  At zero points, roll a paid start that can refund stats. At 1,000
  points per pool, check the English preview indicator at 320 pixels.
- During gateway tests, wait for the initial preview to finish before
  revoking a draft's access. Keep endpoint diagnostics free of credentials.
  Hold a launch past the status interval and block the first checkpoint.
  Stop the owner's poll during launch and resume it after a failed write.
- Compare the profession preview and the live survivor sheet. Check a
  timed addiction, a reading perk and an infected limb in both languages.
  Compare the sheet’s dodge to a real roll before and after a spent dodge,
  empty-hand damage under gloves, and trait colors before translation.
  Leave a companion guarding a starting floor and inspect Orders from
  another floor or region. Check the same name and elevation as the HUD.
- Compare the final level in skill selection, the preview and the trained
  character. The Blackbelt starts at nine in unarmed combat and the World's
  Greatest Athlete starts at the swimming cap.
- Change from Temporal Anomaly to Infected in the browser. Restore the
  default profession and the bionics tab even if the old job is still allowed.
  Select a location explicitly before asserting a particular starting map.
  Check translations for scenario-only implants as well as ordinary starters.
- Check the keyboard path after a search or list choice replaces the focused
  element. Cycle between seven and eight steps, reroll and switch languages.
  Include bundled bionic switches and both directions of a trait conflict.
- Check a real folded drone, including turning after a reload and refusing a
  link with broken rotors. Keep the test vehicle systems consistent with
  remote vehicles that can move without wheels.
- Use the Bionic Surgeon's battery to check the local charger hint on a
  school start. Keep it independent of the fixed shelter charger.
- Change accounts in another tab before sending chat or starting a game.
  Measure the reconnect window from the player disconnect, even after a
  long pause. Spectator connections must not extend it.
  After changing characters, expect 404 on the previous player's status
  and WebSocket links. Keep save keys out of spectator links.
- Verify the first checkpoint before the first WebSocket connection. Retry
  after a failed write and preserve the draft. Check that reselecting an
  unchanged alternate slot keeps both backups and resumes that slot.
  Restart a solo game without `--load`, cancel replacement, compare both
  files, then press L. Test confirmed replacement and its backups as well.
  Repeat with identical bytes, a tied timestamp and a clock rollback.
  After loading slot one, pressing P must also select it for resume if
  the server stops before the next automatic save.
  Repeat the same 60 turns from slot one with one and two worker threads.
  Stop after the periodic save and check the resume choice and backup
  with both a normal clock and a manual file dated five minutes ahead.
  Navigate between saved presets by keyboard and switch languages.
  In the account lobby, change accounts from another tab and wait through
  a lobby refresh before signing back in as the original player.
- When the lobby acknowledges play, verify a checkpoint already exists.
  Resume an autosave from slot 2, fail Save and quit once, and compare
  both manual files after retrying.
- In the lobby, queue HTTP 101 and the welcome message before the first update. Check
  spectator refusal with a valid key command and account for other users joining.
  Keep the default `crt-lobby/` directory out of Git and Docker build contexts.
- Run client tests with `cargo test --locked --test checkpoint` or `--bin crt`.
  The Cargo package name is `cataclysm-rusty-twilight`.
- Check CLI defaults against `--help` when combining modes. For example, `--overmap` uses seed 0
  on its own and seed 42 with `--survival`. An explicit `--seed` takes precedence in both modes.
- Check both languages at 56×21 and 80×24 after sidebar changes. At the minimum size only
  14 map rows are visible, so assert that key hints appear as well as checking line widths.
- Test saves with a separate data directory. The catalog scans every .json and .jsonc file under its root,
  so keep checkpoints outside it and check explicit autosave paths before entering the terminal.
- Check data-dependent assumptions against the checkout. In particular, passability and
  transparency are independent. An open cardboard door is passable and still blocks sight.
  For reach attacks, check the occupant of a passable square before testing whether its
  opacity hides the next square. Test both the destination and an intermediate door.
- In import fixtures, select the save's wave before enabling repair outcomes.
  The workshop records its recipe rules at setup. Run the firearm comparison in
  `compare_bn` to check that gun maintenance uses those same rules.
- Match each new assignment to its original BN goal in `compare_bn`.
  A named monster hunt and an NPC assassination use different predicates.
- Put indexed BN activity fields such as `ACT_TRAIN.values[0]` in code
  spans. Check the generated Rust documentation with warnings denied.
- Count both `.json` and `.jsonc` records, including `extend`. State
  whether a count refers to source declarations or resolved monsters.
  The feral human gun attacks are in `monsters/feral_humans.jsonc`.
- For incoming fire, compare the projectile paths and HP at the end of
  the firing action. `damage_taken` covers only the last action. A wound can
  still bleed after the weapon is empty. Split a turn across short actions
  and resume halfway to check the timing independently of input length.
- In the seed 10 lab escape, switch to running immediately after the
  stairs. Verify the guard is aiming before the reader. A missing-card
  test must specifically fail for the card, since combat can end a walk.
- Keep upgrade history tests inside their temporary repositories. Check merges
  on a terminal with `GIT_EDITOR=false` and with a separate Git index inherited
  from the caller. The tests must not prompt or change that index.
- When updating BN, investigate changed counts and replay results before adjusting tests.
  Keep the baseline and any deliberate differences in `crates/README.md` up to date.
- Read the cost of a strike before applying it. Stamina may change during the strike, so
  the post-action preview prices the next one. Test a low-stamina route and reload mid-turn.
  A breaking blow still spends the weapon's time and stamina. Verify the next attack
  is unarmed and a stowed spare keeps its own damage, even on the death screen.
- `Map::step_cost` gives the raw terrain cost. Use `World::walking_route` for player paths.
  A floor diagonal costs 142 on the map, 141 walking and 70 running in survival mode.
  Check for an automatic return to walking after charging a step and before turn recovery.
- Save BN item ids and resolved weapon eligibility, including inherited fields. Catalog
  indexes can shift when another id is added. A missing volume and an explicit 1 ml
  volume can display identically but produce different equipment rules.
- Record successful zero-cost drops in checkpoints. Verify by dropping a wielded item,
  waiting and resuming in a different process. Preserve spaces inside inventory searches.
- Select a partial stack on the first row and sort again before dropping it. The chosen
  quantity must stay with its physical id, even after reloading.
  For loose charges, check the partial mark and quantity in the terminal and browser.
  Drop one of two curtain nails with Right and Enter separately. Replay an older
  `*1.` command and verify that it still drops a whole pack. Save with P
  before confirmation too. Restore a legacy full mark and a new partial mark twice.
- Check loose `NO_DROP` items in manual survival as well as automatic pickup. Without
  a container, `bio_laser_gun` can permanently occupy the jacket's entire storage.
- Test pickup, drop, movement and explicit open separately. In BN a locked safe
  (`f_safe_l`) stays locked, while `f_safe_c` allows explicit opening and ignores bumps.
  After a battery drop, check the guide, overmap and legend both before and after recovery.
- Check raw action cost against elapsed time with a heavy load. The anvil lowers speed
  to 95 at strength 8. Apply speed once for time and use raw moves for stamina.
- In manual survival, carry both water kit vessels in the leather jacket. Pouring once
  raises storage use from 550 to 800 ml. A second pour must leave time and contents
  unchanged until the bottle is dropped. Check both vessel and liquid ids on reload.
- When an item conversion changes whether food spoils, reload the
  result after cooling. Stable items cannot carry pre-import rot or a
  temperature correction, even when their former contents were perishable.
- Test BN rot in both the core and the checkpoint CLI. A perishable can
  start at `-1`. Use a value below `i32::MIN` to check that a rejected
  import leaves a previous save intact.
- Compare a rigid bottle's remaining capacity directly when the other vessel is empty.
  A failed pour from an empty source says nothing about the receiving bottle.
- Check v0.13.0 saves against their original rule fields. After saving again, verify
  that changes to the mission's container or liquid definitions prevent a reload.
- Replay a pre-v0.13.3 save with a custom `REDUCED_BASHING` weapon before and after
  upgrading it. Legacy missions keep raw bashing. New missions halve it even with wear off.
- Resume an old manual save that ends with a failed glove or shield pickup. After
  saving again, check that the item stays on the ground and the storage warning remains.
  A previous hit, weapon wear or automatic stop must stay cleared. Retry at strength 1
  with a bat in hand to check the current two-handed weapon warning.
- Check `item::covers(part)` before `get_coverage(part)` in BN. A shield's template
  coverage includes the other side. Keep hand coverage separate from the seven hit weights.
- Test both orders of equipping a shield and a two-handed weapon. At strength 8,
  adding liquid to a wielded container can take it across the 3,729,000 mg threshold.
- Try seed 54 in survival with `--shelter-item large_storage_battery`. The automatic
  route and guide should avoid the two 150 kg batteries. Walking north directly must
  still collect them, and the guide can then cross the empty square.
- Check hand-crank work with a loose cell, a rechargeable tool and a charger.
  Only the charger offers the job in new campaigns. Resume an older save
  with the cell as the work target and compare its next charge with replay.
- Check battery levels with more cells than fit on one inventory line. Keep the
  individual levels accessible through `;` even after the mission ends. Reject both
  new and restored charge prompts after death, timeout or transmission.
- Keep large objects such as `broken_uafv_xm246e1` collectible. Its bashing value is
  positive but its swing exceeds the move limit. Only legacy weapon fixtures may omit
  both dimensions and still be wielded.
- For mapgen comparisons in that separate BN checkout, set `disable_mapgen = false` after `clear_all_state()` with
  `restore_on_out_of_scope`. Otherwise the Catch runner substitutes a grass field for every id.
  In native captures call `use_real_mapgen()` instead. It first finishes the map border that
  workers load in the background, or a late job could put a real lake beside the test field.
- Check mapgen ranges against both `jmapgen_int` constructors. A one-element coordinate array
  is fixed, while a one-element array for a defaulted field retains its default upper endpoint.
- Check placement markers against the underlying furniture and terrain glyphs. For example,
  `lab_escape_cells` uses `&` for furniture as well as for overlapping placements in the overlay.
- Mission data sets may contain mining loot in terrain files without the referenced items.
  Use `Catalog::load_for_mission` for play. Keep all group checks in previews and data audits.
- Check `chance` against the relevant BN class. It defaults to 1% for `items`, 100% for
  `place_loot`, and one in N for `monsters`. Probe monster passability before regional replacement.
- Catch resets the clock to turn zero. For deterministic monster group comparisons, restore the
  clock on scope exit and set it to eight hours after the cataclysm for the sample.
- For a BN data check in the separate reference checkout, run
  `just run tiles --userdir PATH --check-mods`. The game
  treats arguments after `--check-mods` as mod IDs. Catch2 spells its option `--user-dir=PATH`.
- Give each concrete `GENERIC` item in BN comparison data its own `name`, including
  children that use `copy-from` with a named abstract parent.
- Check adjacent detection before applying night vision. At seed 42 in
  `retirement_community_park_2`, the brainless zombie can strike after two waits
  even with zero night vision. A 3d0 attack by `mon_dragonfly_mega` deals no damage.
- In encounters, reserve only valid monster anchors. Check aquatic and deep water
  restrictions at spawn and on each step. Count unplaced pack members separately
  from kills. Keep wall overflow within two visible tiles and preserve sealed storage.
- Replay a prison save before the killing blow and while selecting item 25. Include
  the actual loot draw in the rules check and test histories longer than 64 KiB.
  Use the hand armor rules for v0.13.4 saves when upgrading the checkpoint format.
- With injuries enabled, test a broken leg on seed 42 (leg_r:bash:84) as well as
  a treatable cut (leg_l:cut:18). A fatal automatic route must not block manual
  play or a reload. Confirm the picker survives a save and that an untreated
  v0.14.0 session still uses the shared HP bar.
- Check that a thrown weapon lands at least two squares away. A normal drop
  must still reject that square. Verify the inventory and identity at impact,
  since a successful combat report alone does not prove the item moved.
  Compare the launch damage with the item card before grading the hit.
  A bat at strength 9 and throwing 3 has integer speed 4 and 36 bash.
  Keep a wave 77 replay for its old 44 bash and undiscounted move cost.
- For an overloaded shooter, compare reload and shot previews with
  `elapsed_cost` before the action. At strength 20 even the ATGM launcher
  and its ammunition can exceed the normal carrying limit.
- Give cross-process tests a manifest-relative `--data-dir` when running
  from a temporary working directory. Cargo can place the executable
  outside the checkout. Keep the standalone map sample separate from the
  expansion when counting areas where an encounter can start.
- Bind snapshot fingerprints to the enabled rules. Change a zombie's dodge
  and a garment material independently. A detailed combat save must reject
  the changes, while a shared-HP mission can still finish.
- When checking a resumed shot, read the inserted magazine number and rounds
  from the gun. It becomes a separate inventory row only after unloading.
- Check both spare magazines of a new Police Officer in the worn leg
  pouch. Fire once, reload from the second row and resume. Compare the
  three magazine ids and round counts with earlier loose and packed saves.
  Check space for the old magazine before removing the spare. Compare
  Esc in the source list and at ejection. For a full-bag restore test,
  enable manual pickup after equipping the character and set the same
  rule on a fresh, unplayed world for restore. Two .45 ACP packs cover
  35 rounds, since each pack holds 30.
- While testing a return trip, distinguish a crossing from a step. Stepping
  onto a dropped weapon collects it in automatic mode. Crossing directly
  onto the same tile leaves the weapon there for deliberate pickup.
- Use the actual campaign commands in help examples. On seed 42 the first
  attempt to reach the eastern exit stops in combat near the shelter.
- Check both access and placement when adding shelter supplies. On seed 42
  the northeast wall is in reach but does not accept a pile. Verify the
  actual items on the north floor after starting in all four rotations.
- Compare finalized food slots with BN even if an item changed type.
  The AMMO record fungal_seeds still inherits the four servings and
  UNSAFE_CONSUME flag from its COMESTIBLE parent.
- Test sleep against a thrown grenade beyond fragment range. The fuse
  must wake the player on time even if the attack deals no damage.
- Register new input in both the live controls and the saved action
  allowlist. Reopen the slot in another process and save to the same path
  again. A first write alone does not exercise the overwrite check.
- A starting profession can already wield a loaded rifle. With an explicit
  ranged kit, verify both guns, the original magazine id and the exact
  remaining rounds after reload. Record only the explicitly selected kit.
- Verify location matchers against the available map ids. For PREFIX,
  `cemetery_4square` matches `cemetery_4square_00`, while `cemetery_small`
  alone cannot match the identical token. Some starts use hardcoded mapgen.
- Check explicit disassembly rows against the finalized item table.
  The old `xlsurvivor_suit` and `xlhsurvivor_suit` rows have migrations and
  no concrete item. Compare generated book recipes separately by volume.
- Read embedded `book_data` even on GENERIC martial manuals. For a
  freshly cooked meal, check that drinking first can cause five minutes
  of fullness. A refused portion must stay available for the next attempt.
- Keep lumber on the mirrored shelter bench. On seed 42, walking north
  and drinking with `w;14!` should cost 350 moves. Putting the whole
  workshop on that square takes the survivor above 45 kg after pickup.
- When testing purification, fill a six-portion canteen after a smaller
  bottle already holds raw water. The recipe must leave the first bottle
  alone if consuming it would block storage of the six clean portions.
- Keep the main doorway and the adjacent diagonal floor clear when adding
  shelter fixtures. On seed 42 the northwest step takes 141 moves, and
  the eastern auto-walk first stops on the apron at (102,82).
- Check a zero-move weather save in both system initialization orders.
  When resetting observed terrain, clear the recorded-tile cache as well
  as map memory. A reload must not reveal a single extra square.
- Use a warm sowing day when testing a complete harvest. With 14-day
  seasons, seed 42 is too cold on day offset 15. Check both that refusal
  and a successful planting on day offset 18.
- A BN heavy stick and splinter both use `stackable`. Spend one fuel
  portion through the same allocation path as crafting. Check that the
  other physical ids remain live and a second ignition is refused.
- Check the actual building perimeter on both sides of a crossing. The
  hospital has walls on its east and south edges. The exit guide must
  skip these directions and never promise entry from a neighboring map.
  Starting on another floor must leave no memory of the staging maps.
  Compare physical ids and locations across a trip, then check food age
  separately. A two-second detour must add two seconds even to water.
- Validate restored menu rows against the saved mode before publishing
  the session. Resume halfway through buying, selling and donating actual
  items. A field on the same tile as a survivor must remain visible.
- Save before leaving the water tower shaft. The unobserved ground
  floor needs its population record even when it has no residents.
  For new quest supplies, check that searching for a lab ID still
  selects the real card after all the earlier item numbers change.
- Put a closer meal behind a wall and a second one along a clear route.
  Foragers must bring only the accessible portions back to camp and
  finish the assignment even when an inaccessible stack remains.
- Route west through a closed door to column zero. The bump opens the
  door without advancing the player. Compare both dry land and a final
  swim with the price of the actual steps. Check NPC occupancy at both
  ends of a vault, push or pull before committing the action.
- Initialize residents and vehicles on every staged floor, including the
  water tower surface. Save before the first ascent. At a road crossing
  check the driver, passenger and cargo on both sides, with the same
  population order as an arrival on foot. Do not allow a vehicle to be
  displaced by a vault or furniture or to block a forager indefinitely.
- Check monster lifecycle against other occupants. A corpse cannot rise
  under an NPC or any vehicle mount. A lab turret dismissed by a reader
  belongs to the settlement record alone. Restore it without a kill,
  corpse or reusable spawn number, and reject conflicting histories.
  Test martial knockback against a parked vehicle and a resident too.
- Use World::sees for a line between two creatures, including a spell
  impact or target shared with an ally. A working opaque vehicle panel
  between them blocks the line even on transparent terrain.
- Check field missions on the live return route. The inbound path from
  the dairy can trigger a grab off the walking line. Escape before the
  next step and send a trained fighter for a marked bandit in the cabin.
- Check a rescue both as the opening job and as an offer from a resident
  met during another mission. Take both ramps to Barry, report to Chris
  and reload the repaired cabin while Carlos still awaits his report.
- When a workspace version matches a dependency version, update only
  the three workspace package records (`crt-core`, `crt-kernel`, `crt`)
  in Cargo.lock. Keep SDL and its bindings at the versions resolved by
  the feature manifest.
- In a surgery campaign, walk onto the Autodoc shelf in automatic pickup mode
  and save there. Check that the 120 kg machine and 100 kg couch stay on the
  map, the kit and flask move into inventory, and the station still works.
- Initialize trap layouts for every preloaded BN floor. Survey only the
  starting location and check the first save before taking the stairs.
- Check a covered pit and a filled pit on the same saved floor. Cross the
  plank safely, then compare the first step after uncovering with uninterrupted
  play. A wait can rediscover a lost trap and hide a missing warning.
- Test the full u64 seed as a field in the title. At 80 columns a
  complete action hint can follow it. Check both widths in the live UI
  and parse the seed separately from the F1 hint in `--overmap` output.
- Imported BN vehicles on the map start unfolded. Restore a physical
  vehicle with cargo and compare the cargo ids and mounts after restart.
  A held cart can have the grip on the frame and the items in the basket.
  Check the part numbers separately, then release the cart and reload again.
- Link each isolated verification tree directly to the checkout data.
  Moving or retiring an earlier worktree must not hide inputs mid-test.
- Keep named field targets on their assigned map. Ordinary actors in
  the same group may pursue the survivor into an adjacent zone.
- Validate rally and incapacitation timers even if all attack cooldowns
  and the grip have expired. Lua timers have a separate validation path.
- On the seed 42 road return, a valley zombie can now wait in town. Save
  inside the grab, verify its original spawn slot, then break free and
  pick up the bat on the western gate before crossing.
- Position a test drink on a free neighboring square. Item placement
  rejects the survivor's own square, even before the first turn. A QUICK
  survivor can also take the first action before an implant upkeep tick.
- Check stair landings and start squares after the final positions of
  every scattered monster and relocated item are known. Seed 104 in the
  ordinary laboratory catches a group that scatters onto the descent.
- Import both native trait lists. Ignore debug entries in either list.
  Upgrade NIGHTVISION with FEL_EYE still present, then reload. The
  prerequisite remains in the history after promotion. Removing it
  entirely from a checkpoint must fail.
- Test an ordinary shelter drink as well as a kit injection when changing
  mutation messages. The kit enables progression and uses a different
  selection path. After purification and reload, only new acquisitions
  should add lines to the log.
- Compare the same dose count across rule versions when adding active
  branches to the mutation pool. With seed 42 the first ALPHA threshold
  is dose six under v0.50 rules and dose four with active branches.
  Test an imported light source through activation and purification too.
- Spawn a Lua drone while tactical combat is enabled. A freshly created
  drone has no captured equipment. Verify the held items and loot seed
  independently when rebuilding the same drone after a reload.
- Test native field streams with multiple types on one square, metadata
  after an unsupported id, a fuelled fire with negative age and a mature
  cloud. Check the live grid before and after reloading two partly charged
  banks. Mapgen placement age is separate from a native field's saved age.
- Keep the real `gfx` folder accessible beside `data` in an isolated
  workspace. The SDL tests load all shipped tile manifests from that root.
- Compare imported radiation against a non-diagonal BN submap square.
  Its runs are alternating strength and length in row order. Check both
  the first measurement and the next dose after resuming a partial second.
- An imported hazmat suit has no pockets. Carry a separate pack when
  checking powered tools and price actions at the actual survivor speed.
- Test a real BN hazmat suit both in the pack and worn. Its hands, feet
  and mouth do not add extra melee targets or prevent wearing the suit.
  Select gear rules before importing the survivor and gate legacy saves.
- When testing spells that add melee damage, deploy and retract a real
  implant as well as wielding a physical weapon. BN reads the default
  attack amount. Do not apply weapon penetration to the spell or invent
  an inventory instance to represent a deployed implant.
- Check the leading and trailing axles separately on a map boundary.
  Save after the front wheel hits a persistent trap and reload before
  driving the rear wheel over it. Compare cargo, rider health and speed.
- Restore an unmodified BN multi-floor snapshot at move zero before
  testing tampering. Legacy floors store a single energy total. New
  circuits store individual charges and can drain a parked floor whose
  local clock has never advanced. Check both representations separately.
- Load CRT Expansion when changing mutation costs. Vampire and Wendigo
  serum both reduce fatigue. Keep all four IV costs signed and check
  the needs bounds after injecting and restoring a rested survivor.
  Exercise the signed cost preview in the client as well as the core.
- Test linked devices from both ends of a saved map transition. Keep
  original monsters in the restore template when checking an obstructed
  landing. Measure grid output on complete five-minute boundaries.
- Place a deployable beside the survivor in test maps. The carried or
  adjacent source item and the deployment square are different locations.
  Confirm a basement destination after crossing the generated staircase.
- Exercise wiring and trap installation in the same homestead menu. Keep
  the water extinguishing hint visible in both languages. Test floor
  hazards with both loose tools and ground radiation in the import helper.
- Use `Catalog::load` when a combat test spawns a real monster with a death
  drop group. `Catalog::load_for_mission` omits the group even if the test
  stops before the killing blow. Restore into the initial world at zero
  moves, before equipping the weapon with a paid action.
- When adding martial technique details, check that requirements, attack
  cost, weighting and the quit key remain visible together at 56×21.
- Compare hazard replays after the same final command. The damage report
  covers that command only. Check limb HP, corrosion, field age and
  radiation across partial seconds, including after leaving the field.
- When changing a damage channel, check every hit part in the CLI
  report as well as total HP. Repeat the action from an earlier save
  and confirm that restarting it still follows the older rules.
- Exercise native sprinklers and Tesla traps on the circuit at the
  trigger, including a separate unpowered tile. Use explicit approval
  for the BN trap script and reject saves without that same source.
- Distinguish an imported tool without a charge count from a newly
  spawned tool. Verify that an empty reader rejects the scan and that a
  charged one pays ten units per book just once across a restart.
- When adding a field, reopen a save made by the preceding release.
  Keep new field data out of older campaign fingerprints and verify
  that campaigns using the new field still reject changed rules.
- For invalid BN imports, include valid JSON with an array or scalar at
  the root. Check the normal error exit code and the original bytes in
  both slots. A panic also produces stderr and a nonzero exit code.
- When extending the BN world report, restore a pre-feature save and
  compare the set of keys, including counts that would default to zero.
- Check RPG protection in both climate models. Detailed field contact
  rolls per body part. Compare a single torso hit with the same seed and
  time, and verify the absorbed amount after reloading the selected trait.
- Combine a deployed sleeping mat and Tireless Worker on the same save.
  Compare fatigue separately from sleep deprivation after five minutes.
- For food temperature changes, compare a split wait and an uninterrupted
  wait across both a circuit transition and a parked-map save. Keep the
  survivor's terrain lookup in the thermal and physiology paths separate
  from the food's location. Verify that a preserving jar retains its
  imported rot through its first transfer into a partly filled bottle.
- Place test food on a neighboring ground square. To compare a carried
  serving with a frozen one, pick up just one vessel and include the
  pickup's actual elapsed moves in the expected rot.
- Test actual arrow events on a homestead tile and a number ending
  in zero in Lua menus. Preserve P for saving and try both 0Y and
  legacy 0p for the targeted purifier.
- On a field assignment near a resident, keep J and K out of the hidden
  dialogue. Verify an affected save still reopens after resaving.
- When testing a full mana bar, clear its saved remainder. A full
  reserve with fractional regeneration is invalid.
- Test cancellation after a numeric choice on both a short Lua menu
  and a list with ten or more entries. Check the on-screen hint, then
  enter row 10 and cancel without committing a command or spending time.
- Test water collection with an empty or partly filled vessel at the
  source. In combat, check the actual elapsed time after waiting before
  assuming the survivor can drink again. Give cookware to the survivor
  or place it on an adjacent tile when building a test kitchen.
- Compare a funnel's first serving with a later top-up. Sampling
  contamination must not alter the rain volume or reroll existing water.
- Interrupt an actual repair after combat. Check that the unfinished
  work spends no supplies until the attempt completes. After reloading,
  compare remaining moves and the outcome under the same seed. Reject
  edits to the attempt count even with a fresh outer checksum.
- Put a web and a trap on one tile. Resolve escape, teleportation
  and death before applying contact at the actor's final location.
  Look monsters up by spawn id after a trap can change the actor list.
- In BN, check is_field_alive() after contact. A spent web can still
  report intensity one until field cleanup. Compare two separate contacts
  of strength two and one. The second replaces the resident's web level.
  A pause, an adjacent attack and a position swap leave the effect intact.
  An attempted move costs 100 even if it frees the resident.
- Load a magazine after interrupting its disassembly. Check the
  pending job while it is inside the gun, after unloading, and after
  finishing only the remaining work. Account for every loose round.
- Let imported blindness expire while standing still. Even with no
  change of light or position, compare known tiles immediately, after
  saving and after a fresh process reloads the same map.
- Compare a refrigerated compartment with ordinary cargo on the same
  vehicle. Split a wait immediately before the battery runs out. Compare
  every food age and joule on an inactive map and check the electric
  drive reserve after reloading a truck crossing a map boundary.
- Check reverse acceleration with and without an enabled electric motor.
  Keep the motor upstairs and the battery below in a multi-deck test.
  The `bike_border` import spends 3,000 J on three squares in reverse.
- Compare a loose VARSIZE item and a newly crafted one. Preserve the
  fit of recovered segmented clothing such as a T-shirt, even when the
  armor portions cannot yet be worn. Reinforcement protects the garment
  and must not raise its wearer's damage resistance.
- Load the full catalog for combat tests with real death drops. Restore the
  same starting monsters before replaying the next guard and damage rolls.
- Load the data of the game once in a test process. Unit tests share
  `catalog::checkout`, client tests `client::tests::checkout`. Take recipes,
  vehicles, residents, sites and professions from the loaded `Catalog`
  instead of reading the directory again.
- Decode only the members of a record that a catalog uses, through
  `catalog::records`. A typed reader may give up on an unusual form, but the
  general decoder then has to report the error. `catalog::optional` compares
  both ways for all files.
  Use such a reader only on a record that the scanner has checked
  (`Row::checked`), as `serde_json` skips damaged values without an error.
- Always pass a `MapLibrary` the `Catalog` that was loaded with it. The
  library checks a map on the first request and keeps the answer.
- Test saved BN shield sides on both wooden shields and on a newer shield.
  Count direct interception and its passive sleeve coverage separately. An
  item that breaks while parrying still protects against that last blow.
- Check GetHit before the guard budget, then Block and the counter before
  recording the incoming hit. Test a counter that kills the attacker while
  another monster occupies the next slot. Direct special attacks skip this
  path. Test spell impact and projectile interception separately from traps.
- At 56 columns, break a shield on an incoming hit and check the map
  summary for the item number, prevented damage, body part and breakage.
  Check both sides of a pair of arm guards and the single-sided straps
  separately when adding BLOCK_WHILE_WORN items to the BN reference.
- Use a fresh survivor for each turn-zero loadout. After advancing time
  to reset the block budget, the survivor can no longer receive starting
  items. Check the equipped guard and its removal for every variant.
- After changing combat, follow the campaign path all the way to the
  radio tower. A nonlethal hit on the second zombie can consume another
  northeast step. Check the return stairs as well as the floor and kills.
- Restore a battery edited in a vehicle test into a fresh world with
  the same cooling options. After storing food, the original world has
  already spent time. Keep a second unit of the same type switched off
  and compare both ages just before and after a parked power outage.
- Cooking and disassembly can transfer different ages. Check both the
  most spoiled fraction and each recovered ingredient. In a world
  without interruptible movement, cap the last paid interval at the
  remaining work even when the caller supplies an unlimited budget.
- Check both an omitted monster material and an inherited one. BN's optional
  flags reader clears the constructor's flesh default on a base definition.
  Compare the elapsed rot on the body at the end of butchery with each cut.
  For parked maps, validate the time of death against the last visit and the
  accumulated rot against global time. Resume a warm map and a frozen one.
- Resolve carried item ids separately for `--import-bn` and `--import-bn-world`.
  The valley and a native map can assign different ids to the same imported
  pack. Check the selected id again after saving and removing the BN files.
  In inventory tests, filter by name and read the carried instance id
  from the live world before comparing a dose preview with its result.
- Verify fit and size independently on both copies of a garment. The
  loincloth keeps OVERSIZE even after fitting. Its zero encumbrance
  prevents a size multiplier from being applied or displayed.
- For gun modifiers check Aftershock and its Exotic Ammo dependency.
  Compare a numeric barrel damage bonus with its derived variant as
  well as the typed damage units used by the unmodified game.
- For imported effects, check the last move of a dose and the first
  move of its follow-up. A later dose must not extend the time shown
  before that dose starts. Inspect the last page of conditions at 56×21
  and reopen a checkpoint while the user is selecting a condition.
- With an imported start in the middle of a minute, compare live and
  restored weather just before and after the first calendar boundary.
  Check exposure separately across the first 60 seconds of play.
- Test a mount with only its native monster_saddled effect and with
  only its tack_item. Remove both when checking an unsaddled horse.
- Compare both the animal and rider scent immediately after mounting
  and dismounting with a reload at that same instant. Include a partial
  turn, since a silent step can move the rider without a footstep event.
- Place test equipment on an accessible neighboring square before pickup.
  Initial item placement rejects the survivor’s square.
  Use the shelter from `web::creation::tests::travel` for capacity prompts.
  The shelter in `client::tests` starts with automatic pickup. Check both
  question stages before and after a save, including the item in hand.
  Compare physical terminal `g` with the browser's `pickup` action in a
  manual scenario. Check a typed quantity and a saved mark separately
  from the comma list and from old `g` replays that use physical ids.
- When testing mission rewards, reject a second hand-in and compare
  the saved bytes as well as the report. Activate combat before hazard
  fields in tests that ride an animal received as a mission reward.
- For timed symptoms, check the last active second before expiry,
  then compare the first second of the follow-up after a partial save.
  Keep earlier saves on their original modifier fingerprint. Check
  parasite treatment pain separately for tapeworms and brainworms.
- Build legacy import fixtures from the fields present in that revision.
  Removing illness or survivor effects also removes the later modifier
  table. Verify that a mixed revision is rejected before using the fixture.
- Compare --import-bn and --import-bn-world using the same timed
  symptom and seed. A native map skips the valley setup that seeds
  combat. Verify both the suppressed and unsuppressed event on replay.
- Use the same seed to initialize both worlds before restoring a zero-move
  BN save. Check that a different seed fails the initial symptom check.
  After firing, compare the actual chamber state, ammunition and elapsed time.
- For BN firearm references, distinguish a gun introduced by TEST_DATA from a base
  gun it extends. Glock 19 keeps its base identity when the last source adds a
  test magazine. Check all 331 gun ids and both accepted and rejected fits.
- When adding a floor-generation switch, also build the Hub and the collapsed
  tower. They use partial site plans with campaign-specific geometry. Verify
  that the new security rooms appear only on their intended floors.
- Exercise mission turn-ins with a real pickup from an adjacent free
  square. The tower template must enter inventory before the intercom
  report, including on returning from a previously visited headquarters.
- Resolve magazine capacity and count once in the shared item slot.
  Check both dischargeable batteries and ordinary ammunition magazines
  with a relative child followed by a proportional grandchild. A direct
  assignment alone cannot detect the same operation being applied twice.
- When comparing replay reports between the MSRV and stable, compare the
  serialized values too. An empty floating-point sum can change the sign
  of zero even when the parsed values compare equal. Test the neutral case
  as well as bonuses and penalties after restoring a checkpoint.
- Report a physical mission item both with a backpack and without pockets.
  Picking up a single document can put it in the survivor's hand. Check
  readiness, payment, the cleared hand and a fresh reload before repeating
  the report. Keep ordinary sales separate from deliberate hand-ins.
- For a conversation across a barrier, test the active target's identity,
  floor, line of sight and range. Verify both action menus and a restored
  selection. A distant greeting must not authorize trade, recruitment,
  acceptance or payment.
- Check the follow-up chain from the campaign's resolved definitions.
  Include automatic return visits, ignore the end marker and stop at the
  first repeated offer. Test a hand-in with the document in the survivor's
  hand as well as with a spare copy in the pack.
- Check native gear on a resident, in cargo and on a different floor
  before equipping the survivor. Cover fitted clothing and a modified,
  loaded weapon. Reopen the original and the resumed save without the
  BN files and compare the instance ids with the first import.
- For a vehicle saved in motion, compare the original seat flags and
  occupant ids with the actors' absolute positions. Use BN's
  `vehicles::cmps_per_tile` in `vehicle_move.cpp` to check speeds on
  both sides of ±89/90 cm/s. Verify that a passenger can leave the seat
  without gaining control after a reload.
- Check coasting and accelerating separately. Braking from speed three
  moves the bicycle one tile without drawing power from its battery.
- For native mission supplies, compare the offered, accepted and reported
  inventory against the source. Check both with and without pockets and
  keep the original USB separate from the new empty drive.
- Compare paid and unpaid replies from the same saved mission. A declined
  payment must preserve the existing balance and the actual reward.
  Check both the report and the resident's opinion on a second reload.
- Use an explicit #[path] when a test file tests/foo.rs loads helpers from
  tests/foo/. Run the tests of that file: `--test SUITE foo::`.
- Check the active slot in both forms of the mission report. Native
  assignments expose the selected UID in `community.quest`. For an
  ordinary shelter job use `npcs` to verify its status, even with an
  open community menu. Confirm both choices from the same save.
- Visit the refurbished camp after meeting the broker in the shelter.
  Keep one issuer for the whole chain. Check that other camp residents
  still spawn and the broker cannot offer an already completed stage.
- Check the concrete items behind every alternative in a mission.
  A missing bow_saw must not hide a valid saw or misc_repairkit.
- Compare ACT_TRAIN on whole BN ticks, including its last partial award.
  Split at 30 seconds, interrupt on the final tick with a nearby hostile,
  then resume. Check both the instructor's next offer and the student's
  experience. No credit or repeat report should appear on resumption.
- Check new menu shortcuts through Session::key and both live clients.
  R asks for a restart even in a conversation. Save with a reward selected,
  then use Z to resume the lesson and verify that R and Y still restart.
- Compare elapsed time and completed work separately for long lessons.
  A lightly dressed student can lose speed in the cold. Verify both the
  partial progress and the last tick through the normal campaign controls.
- Place test donations on an accessible neighboring square. Initial
  item placement rejects the player's square. Pick up the physical item
  before donating it and verify the recipient's faction after loading.
- After changing faction standing, check a zero-value job in both
  the campaign and the separate-process checkpoint tests. Return the
  borrowed duffelbag and twenty stalks, then verify all three faction
  scores, the seven portions of jelly and the recipe after reopening.
- Check the complete route after selecting a job by giver and by ID.
  The drive-belt delivery reserves the occupied mill before the merchant
  site. Verify both region coordinates and the primary site on reload.
- Compare the process-level quest route with both the full map and
  the sector used by the BN update. The prospectus route starts at
  `ranch_camp`. Only the original update refers to `ranch_camp_67`.
- Supply the required inventory array even for an unarmed BN resident.
  Resume a lesson with a different active job and some prior practice.
  Both the original exercise and the new award must survive reloading.
- Supply a valid absolute deadline for an active timed mission. In a
  synthetic BN world, check its playable UID and status after a reload.
  A zero deadline leaves timed assignments in the source journal only.
- Set both `likes_u` and `respects_u` on every test faction, including
  `your_followers` and `no_faction`. Compare a temporary escort with a
  permanent recruit before and after a change of duty.
- Follow the greeting to the topic that actually offers training.
  Foodperson starts at `TALK_TRUE_FOODPERSON` and offers both replies
  in `TALK_FOODPERSON_MAIN`. Check a first request, a prior success
  and a prior refusal against the loaded dialogue.
- Read `trial.mod` as weights in a dialogue check. Only apply an
  opinion change if it appears in the outcome. Check both results and
  reload between asking a teacher for permission and selecting a lesson.
- Compare the XP award, final level and exercise separately. A level
  zero student's first 100 XP raise the skill to level one and reset
  exercise to zero. Check all three before buying another lesson.
- In the import smoke test keep the initial and remaining key strings
  separate from lesson state. Compare the combined replay and both
  checkpoint files, including the example's final turn.
- Compare an imported spell course before and after the student learns
  from another source. Preserve the original activity's multiplier and
  work when re-enrolling, charge for the current spellbook and count the
  last XP award even at the level cap. An existing class must not restore
  forgotten bonus spells.
- An active ACT_STUDY_SPELL has no saved book id and cannot be suspended.
  Record exact work including the final partial turn. Test darkness and
  a time-free implant toggle before reading as well as an action taking
  time. Keep any paused teacher's class separate and verify its price
  after the book is finished.
- For a reading at night, try a bright outdoor square and a roofed one.
  Compare an uncovered lamp, the covered form and a time-free flashlight
  toggle from the same save. Check the player's light and the spell award.
- After expanding a mission site, replay all earlier routes that visit
  it, including a later job's destination. Recheck both ends of gates,
  the exact item number and the objectives after reopening.
- For BN spell practice, keep the saved spell XP separate from the
  session total. Compare a dark finish, an unrelated wait, a disabled
  skill and an above-cap timed session. Rebuild the core and the CLI
  from the same source tree when adding a new import query.
- Compare exercise before and after loading a BN skill at its limit.
  The opening experience already includes saved exercise. With a
  disabled or capped skill, keep that total and the original focus.
- Compare the work in each saved period with the selected duration and
  the elapsed moves with the action report. A reader can slow down in
  the cold. Include the final partial turn in the work total.
- Check native fleet features inside the BN save validation block.
  Keep this separate from the rules for starting with a hazard. Test a
  new map, a BN import and a checkpoint from before cables were added.
- In a Cargo integration test, give a child module in a subdirectory an
  explicit #[path] relative to the file that names it. Check with rustc or
  cargo test because rustfmt alone can accept the wrong layout.

- When an action adds a permanent monster, reopen the checkpoint made
  after the action. Check living and dead slots, loot and the kill count
  against the regenerated source map. Run the example with its original
  BN files unavailable and compare the final report and checkpoint bytes.
- Verify repeated gas exposure, overlapping imported effects and the
  final active turn with the same input split before a second boundary.
  A whole-body hit adds pain once for all six main parts.
- Check the first cough at full stamina, simultaneous fungal spasm and
  vomiting, and the remaining nausea after the first decay. Compare a
  multi-second action with the same elapsed time split across a save.
- With a gas mask selected in the carried list, press Left in both
  clients and compare saves. The filter must stay idle. A or the filter
  action prepares it, and Left after D still drops it to the west.
- Check the toxic gas walk with the mask idle, prepared in a pack and
  prepared on the face. Count the return step as well as the wait.
  Replay the command from both guides when the activation rules change.
- For imported respirators, prepare the weather rules before fitting
  equipment. Verify eye and mouth protection independently with the
  original worn items, including head coverage on a sealed suit.
  For layered filters, check each charge count and the base protection
  of an empty mask that remains worn. Test a cowl's final activation
  charge across the next whole second, including a turn in clean air.
- In `terminal-smoke.py`, match translated vehicle part names in both
  languages. Replay the same cat rescue keys as `import-smoke.py` and
  still check the cage, blocked release, mission reward and turn cost.
  Keep a single key file for a guide and its import check. For Daisy,
  check Eddie's position after the fight and the new cow's direction
  before riding to the east exit.
- Test vehicle arrows by sending real terminal keys. On the drive screen
  the arrows send W, A, S and D and never change the freezer or power
  settings. A drive takes time. An arrow is refused without time only
  when the survivor is not aboard or the engine is off. In a component
  list both vertical arrows still select rows.
- With water quality disabled, try both transfer directions with poison
  at each end. Keep a clean bottle available and verify refused transfers
  preserve the liquid quantities and clock.
- For a BN import round trip through a screen, prepare the mission,
  activate the imported compatibility data and then activate the start
  before creating the session. The checkpoint needs the original input.
- For each `restore_snapshot` in a test, build or clone a fresh initial
  world with the same rules. A world that has spent moves cannot load
  the next checkpoint, even when it produced the first one.
- Test an imported power network by changing a cable endpoint and a
  single joule of the initial battery state. Reload must reject each edit
  even if the current network can still supply the same consumers.
- For tank spoilage, split a wait at a minute when the temperature
  changes. Compare with a single wait, reject a rolled-back rot clock
  and preserve the native zero rot timestamp on stable fuel.
- Include a concrete terrain, item, monster or furnishing in small
  `Catalog::from_json` fixtures. Load a valid control first so a rejection
  test cannot pass just because the catalog is empty.
- For a disputed kill, test the last missing kill and the completed
  counter separately. After a successful bluff and after getting
  caught, restore the exact reply, opinion, reward and living targets.
  Check both before and after the target map is first visited.
- Confirm an imported assignment can be accepted in the selected
  slot before offering an action. Keep the narrative readable if the
  original save does not contain the target.
- When comparing two snapshots of the same package version, give each
  source tree its own Cargo target directory. Copied files can keep old
  timestamps, causing Cargo to reuse a client from the other tree. Check
  the changed behavior in the actual binary before trusting replay results.
- Give a build with other features its own target directory as well, and
  build nothing there while its tests run. The client tests start
  `debug/crt`; a second build replaced it with one without `graphics`, and
  a sound test failed.
- Accepting the tracker’s badge job makes the recruit follow immediately.
  Report to the original giver before handing over the badge, then check
  both jobs and the next unused mission ID after restarting.
- Kill an untagged monster with the same name and type as the leader
  before the assigned one. Reload between those attacks. In a deferred
  submap spawn, distinguish the saved center from a member's final square.
  Check the original mission UID on that member after entering the map.
- `Vehicle::mount_at` converts a square to an offset even on another
  vehicle. Put a rider on a second parked vehicle when testing who
  moves with a vehicle that turns or advances.
- Test a native monster in an intact vehicle aisle, then on a broken
  aisle and on a bare frame. The SWAT truck can contain a living zombie
  when importing an unrelated mission on a different map.
- Test a mount that reaches a parked vehicle across a saved area border.
  Keep the neighbor in place and check a collision within one area separately.
- At 56 columns, verify the last digit of the mission counter in the
  52-cell journal row and the 54-cell chart with signed overmap coordinates.
- Check BN prefix matches with the complete base id, a suffixed id and
  an unrelated longer word. For a house search, house and house_33_west
  qualify, while houseboat does not.
- Each package has one gate in `crt-core/src/world/gates.rs`, which separates
  its rules from those of earlier releases. Ask
  `world.in_wave(gates::ITS_PACKAGE)`, or the same of a `BnSave`. Never write
  a wave number or `gates::OPEN` in a rule, and never add a flag, a
  `CampaignRules` variant or a `Revision` for one. Only a release changes
  gates: it gives the finished ones their number, raises `OPEN`, names there the last commit of the old release, raises the
  workspace version in `Cargo.toml` and `Cargo.lock` and appends one row to
  `RELEASES` in `crt-core/src/world/rules.rs`. Keep state that a new rule
  needs out of the snapshot while it is empty.
- What the rest of `crt-core` or another crate uses at the top of `world` or
  of the crate is one line in `world/exports.rs` or `exports.rs`. These, the
  gates and the lists of the client have one entry on each line, and Git
  keeps the lines of both branches (`.gitattributes`). Run `cargo fmt` after
  a merge, and never put logic or an attribute in such a file.
- Give each new kind of state its one shared home instead of a new table:
  a monster in the slots of `world/actor_state.rs`, a resident in a row of
  `FEATURES` with the same name as its field in `Features`, a physical item
  in `NativeItemState`, and a whole subsystem with one state per game in a
  line of `world/features.rs`. Each row brings its own wave and restore check.
- A special attack without a `SpecialAttack` is one line in `NAMED` of
  `world/tactics/named/table.rs`; the header of `named.rs` explains the parts
  and its test has an example. Its cooldown, memory, save and notice need no other code. Read what
  a species is like from the groups of `MonsterDefinition::traits`.
- A creature that appears during play, a change of a body's species and a
  revival need a cause in `BIRTHS` or `BODIES` in `lifecycle/births.rs`.
  Spawn number ranges live only in `RANGES` there and may never move.
- Work on a neighbouring square and any other act that takes long is one
  `Job` with its row in a `JOBS` table. `world/work.rs` lists the tables and
  the promises of the engine. Do not write another menu, clock, record of
  progress or interruption for it.
- A conjured item is in `Magic::creations` when a spell of this game made it
  and in `NativeItemState::conjured` when BN did. Ask `conjured_seconds`. When
  a save is checked, the item may be gone: ask `conjuration_ended` of the
  initial world, which also knows what the imported monsters carry.
- Before you count an imported item variable as special, compare it with
  `ItemDefinition::item_vars`: BN copies those into every item of the type.
  An item with a record cannot be sold, because stock is a count.
- Append new field kinds to `field_kinds!`; saves, checksums and random
  streams depend on the order. Place one by id with `World::place_field`.
  Kinds that move or strike within a second belong in `restless_fields`,
  or a wait notices their damage only after a minute.
- Read a mod option through `Catalog::options` and add its name to
  `APPLIED` together with the rule. Do not refuse a loosely typed row:
  older modded saves hold them. List a newly applied option that tolerates
  old rows in `a_wrong_type_of_a_rule_is_named_as_such` as well.
- Check `ALWAYS_SHOW_MANA` with a data-only `--mods MagicalNights` campaign
  (0/0) and a magic-enabled survivor with no spells (a full pool). A later
  false override hides both until the survivor spends mana or knows a mana
  spell. Loading an older game must leave its powers and commands unchanged.
- A new warning in `crt-core/src/world/bn_save` needs its Korean text in
  `crt/src/compat/warnings.rs`. Never reword an old one: saves keep it.
  When an import starts handling the value, move the old warning to
  `RETIRED` and run the client tests in `compat::warnings`.
- Give a refusal that a player can cause a type in `crt-core`, such as
  `Misfit` or `OptionMisfit`, and explain it in both languages in
  `crt/src/compat/notice.rs`. Say what to do about it.
- A restore check that counts past deaths needs the species that died, not
  the present one: a revived body can evolve before the save.
- A rule that starts to use `Mutation::traits` calls
  `Catalog::check_mutation_traits` when it is enabled and binds the fields
  it reads to its own fingerprint. A spell effect opens with its wave in
  `Rite::since` and its rule below `world/magic/rites.rs`.
- `Snapshot::new` takes a `Status` (`crt/src/client/status.rs`): route, save
  slots and the code of the last refusal. Pass the last reply that was not
  `Ignored` to `client::status::status`; a test without a front end passes
  `Status::default()`. The SDL painter gets no `Session`.
- For messages during a long wait or sleep, compare the event times with
  individual turns and a reload in between. Keep the end time on the action
  result and use the event times when merging repeated messages.
- A recorded action that takes no time and leaves `mission.last` alone calls
  `commit_setting`. Otherwise the message log writes the old result again.
- An action for an animal or a robot is an `AnimalAction` and an entry in
  `ACTIONS` (`crt/src/controls/mobility/companions.rs`). Its number is part of
  every recorded row: take a new one from 21 on (255 is a test), never reuse
  or swap one, and add it to `recorded_numbers_never_change`.
- A use of an item is a `Rule` in `RULES` (`world/items/uses.rs`). A record
  that holds an item id and a type checks the type with `World::can_become`,
  not with `==`, because a use changes the type and keeps the id.
- Start an effect with `World::take_dose` and end it with `end_effect`. Do not
  write `needs.effect_symptoms` yourself. Give a mood through
  `World::add_morale`; it takes at most 1000 points and refuses the types that
  have rules of their own.
- A new table by item id also belongs in `OwnState`
  (`world/items/crafting/own_state.rs`), or an abandoned craft returns a
  different item.
- Read signs, consoles, pumps and vehicle requests through
  `World::annotated_map()`; `Map` itself has no gate. `populate_vehicles`
  already places `VehicleSource::Section`, and the wrecks of the convoy site,
  which are `Nested`, are placed as well. Do not place either twice.
- Start an event with `World::schedule_event`. The head of
  `world/timed_events.rs` says how to add a kind.
- A vehicle feature is a row in `SYSTEMS` (`world/vehicles/systems.rs`), with
  its state in `VehicleSystems` or `PartSystems`. Damage a part through
  `damage_vehicle_part`: during a vehicle action the blow waits for its end.
  A hook must not remove a part, because queued blows name parts by index.
- An attack between a new pair of fighters needs a line in `possible_pair`
  (`world/snapshot/combat.rs`), or the save after it is refused.
- One module owns each dialogue variable, see `KEPT` in
  `world/community/talk/variables.rs`. An unknown condition or effect locks a
  reply; pin new unsupported names in `crt-core/tests/dialogue_topics.rs`.
- A tile that a collapse opens in a storey nobody visited is kept as
  `Overhead` (`world/settlement/overhead.rs`) and applied on the first visit.
- A new optional member of a BN submap is a field of `Rows` in
  `bn_save/nearby/extras.rs`. Word a refusal of a damaged save as a
  `SaveFault` and give its Korean text in `crt/src/compat/notice.rs`.
- When a map changes its size or entrance, replay the recorded paths in
  `crates/docs/*.keys` and the guide examples that visit it. Tests
  (`crt/tests/checkpoint/guides.rs`) read only some of them. The whole
  Tacoma ranch broke the garage path this way.
- A front end changes a session only through `client::apply` and draws from
  `Snapshot`. Map data goes through `Seen` in `crt/src/view/sight.rs`. Add a
  sign as a `Mark` there, not as a branch in `graphics/terrain.rs`. Read
  `outputs/crt-port/client-boundary.md` before you change either client.
- A new list screen is a `PanelDef` in its own file, its `mod` line and one
  line in `crt/src/controls/panel_list.rs`. Do not add a `Mode`, a command
  or a drawing branch. `choose` checks everything itself, because a replay
  calls it without an open list, and returns `Step::Changed` only when the
  game changed. Report with `Session::tell` and never with a new `Notice`.
  An older action that shows a `Notice` calls `Session::announce` after it is
  recorded, so that a save keeps the words.
  Its row ids start at 1. `crt/src/controls/panels/tests.rs` has an example.
- A restart needs two commands: `Restart` opens the question and only
  `Answer { yes: true }` restarts. While it is open, every key except Y only
  cancels and must not act. `Session::question` belongs to `client::apply`.
  `Session::key('r')` and `--replay` never ask.
  Each front end also drops the repeats of a held key that answered: SDL by
  its repeat flag, the terminal by the time between presses.
- Never use `p`, `q` or `r` as the key of a menu action: outside text input
  they save, quit and restart. Where a replay file already uses such a
  letter, keep it there and add another key for play (selective
  purification `y`, persuasion `+`).
- Test frames drawn with `sized_frame` also check that the text survives
  `Screen`. A new colour code that `Screen::parse` does not know fails there.
- Build an older import with `older::rewind(&mut value, "0.205.0")` from
  `crt-core/tests/common/older.rs`, or with `checkpoint::imported_by` in
  the client. Name a single flag only to build an invalid mixed revision.
- For imported daylight, compare the 3×3 tiles on the floor above.
  In the dog rescue fixture the survivor on t_floor is outside in the rain.
  Walk 384 squares east, wait eight turns, then return without a detour.
  Test a tent canopy and a sealed roof without importing their occupants.
- Give a test survivor enough storage for a whistle before checking its
  action. A dropped whistle cannot change the orders of friendly dogs.
- A BN upgrade group may return the same species. Check that its deadline
  advances and that reloading the first checkpoint does not apply an
  archived monster's initial catch-up twice. Compare a pet and a friendly
  animal across midnight and keep old saves free of new clock fields.
- Check a full chicken cage with a hacksaw and an empty spare. Try the
  occupied cage both on the floor and in the pack. Dismantling the spare
  must leave the cat and its physical carrier intact after a reload.
- Include a cage's occupant when equipping the initial survivor and when
  restoring a shield. A carrier can cross the two-hand limit during play.
  Try a spare and release the animal before equipping the shield again.
- Check release coordinates against the giver's local position. Starting
  at Claire's cabin shifts the map origin by one overmap tile. Test a
  blocked release to the west and a free square to the east in both
  starting locations. Only an escaped capture should spend moves.
- With an occupied carrier and an empty copy, test consumption by
  type, crafting and NPC hand-in. Break the occupied copy as a weapon,
  then reload immediately. Check the animal's original gear, health and
  mission identity as well as the remaining physical item numbers.
- Check inherited stackability on TIE_UP equipment. Import a real
  short rope and a spare of the same type. Compare the equipped slot,
  loose copies and remaining charges before and after removing a leash.
  Leave wild creatures' projectile tangles in their ordinary loot.
- When a native stair report gains a field, check the full JSON on both
  landings, including zero visible animals. Repeat the round trip after
  deleting the original world and compare a pre-change checkpoint.
- Keep generated BN stage names and the outputs of replay checks in
  separate directories. Include a stage named `resumed`, then compare
  every original checkpoint with its reopened copy before continuing.
  Also run the spell lessons, which write a file named `reopened` after
  that comparison. Use a temporary directory for the comparison itself.
- Exercise save upgrades with a real previous release and a checkout
  containing later documentation commits. Check which client was built
  and that at least one scenario ran. A syntax check cannot verify that
  Git accepts the history filters or that the archive includes the names
  table embedded by the older client. A release ends at the commit before
  the next version bump, not at its own bump, so later fixes are included.
  Make the old client reload its own save before blaming the new one.
  Check the release commit in `gates.rs` after rebasing each branch. For
  `--previous-client`, use the revision recorded at build time. Test that
  the same version from a different revision fails before running Cargo.
- Check the full five seconds of a fall on native import and restore.
  With mount fear disabled, use a small catalog whose longest knockdown
  lasts three seconds. Reject an extra move without modifying the world.
- Check hostile landings with both aligned and offset stair pairs.
  BN returns matching coordinates before asking about the occupant.
  Verify the stair key, the saved command, the alternate square and the
  move cost separately for each layout.
- Start a pet transfer with a worn jacket and a worn backpack as well as
  loose stacks. Check the initial cursor and the first number entered,
  then restore a partially typed quantity. BN loads worn slots first.
  Keep the menu order separate from selection and transfer order.
- Resume a BN stash after a partial stack has moved and before the last
  item. Change the amount in the delivered portion while keeping the
  remainder correct. Reject the edit in both the bag and a spill on
  the pet's square, without installing any other part of the save.
- Treat a rider's dodge adjustment as a cached turn stat. Check both the first
  attack after mounting and the fall before the next stat refresh. On seed 42,
  six waits in `mount_spooked` cost the rider 17 right-foot HP under the new
  rule and 14 on a v0.195.0 save. Compare the injury with the fall report.
- For pet movement, check the serialized names in `io::enum_to_string<m_flag>`.
  BN writes `MF_AVOID_DANGER_1` as `PATH_AVOID_DANGER_1`. Compare a real
  dog's attempt to enter fire or an open pit with a clear floor, including
  the survivor's cost, the animal's move balance and a reload.
- Before testing field avoidance, check the actual field on the imported
  destination. BN can store electricity without a spell pack. Compare a
  push into sparks on plain floor with one after they expire and resume
  during a negative field age as well as just before the final tick.
- Check terminal and SDL shortcuts before assigning a new submenu key.
  Both clients reserve P to save, even when replay accepts it as an
  ordinary letter. Exercise the chosen key through both input paths.
  When a list opens a directional submenu, use a real arrow key to
  choose a square in each client and compare it with a keypad replay.
  Keep amount changes and destination changes independent.
- Check the resolved BN `spill_field` and `item::on_drop` before treating
  a poured liquid as an item. Compare the field intensity on a floor
  with loose charges in a `LIQUIDCONT` bathtub. Only containers expose
  `contents`. Leave room for a serving in the drinking fixture to avoid
  a nutrition prompt. Clear the prefilled pour amount with Ctrl+U and
  verify both the remaining yield and the actual destination.
  Also import the BN save written after the pour. The ground importer
  packs a containerless liquid in its default vessel unless the square
  is a basin in a new revision, so check `contents` on the imported item.
  Every `LIQUIDCONT` id is a basin, including toilets, tanks and gas pumps.
  List the matching ids before naming only one of them in tests or docs.
- Native spawn slots are local to each floor. Load two mechs in slot
  zero on different floors, cross a stair and check their distinct
  physical batteries and full charge counts after a reload.
- For a timed mounted ambush, account for both vision and elapsed time.
  A giant slug sees only one square on dark flooring, and one wait at
  speed 300 lasts 34 moves. Check that the combat log contains an attack
  before comparing the CLI and window checkpoints.
- Round-trip each new monster timer as the actor's only change. Check
  that a temporary tie, a harvested animal and an installed mech battery
  survive without an unrelated attack cooldown to keep the record alive.
- Check carried positions before using a native inventory fixture.
  Two 10 L mech cells need more than a 15 L backpack. At turn zero,
  restore with the same seed, including the timed symptom stream.
- Validate a legacy import with `build_nearby`. Deserialization alone
  does not check revision dependencies. When adding a climate field, check
  every loop over `climate.fields`, including fungicide absorption. Load a
  previous release's ordinary campaign as well as a native world before
  declaring the new fingerprint compatible.
- Kill a ridden frame with nonempty death drops. Initial map placement
  forbids the player's square, but a mount has to leave its gear right
  there. Verify the capped loss, drop counts and rider's kill total.
- Keep one-portion BN milking activities with a zero move budget.
  Check that the original tie releases after choosing a bottle and
  that a larger yield cannot start as a zero-cost import.
- A native world's first combat roll can stay fixed across CLI seeds.
  Schedule two attackers one wait apart and save between them to exercise
  both defenders through ordinary play. In the seed 42 lifter examples,
  save after three regular swings and check the fourth swing for a
  five-charge hydraulic impact. Compare HP with that intermediate save.
- For timed relics, distinguish an unprocessed item from one that has
  already been carried. Check a floor item and an installed pack one move
  before the same global tick, then check that a full pack keeps its clock.
  Import a carried cell with its inventory flag already set. A world
  needs its native revision flags when validating that clock. Check sap
  on the player too, since the generic stat modifier uses the same ID.
- In a single imported submap, count the 12×12 saved tiles separately
  from the surrounding rock. For a miss through the aimed square, target
  the smaller rider. A horse fills the entire square.
- In a shot at a neutral resident, compare a live refusal, an accepted shot and a
  blocked old sight key at the end of a save. Reload and replay each. A bystander
  entering the line of fire must still stop an aimed shot after confirmation.
- An immobile monster can fire. Check range on a diagonal using the world's
  distance option and shoot through a creature with a lower spawn slot.
  A miss passing through the aimed square must never reroll against it.
- When testing flings, use a bulkhead for a hard stop. A heavy creature
  can break reinforced glass. Check the last occupied tile separately from
  the last attempted tile and compare the damage to both bodies.
- A test module loaded with an explicit path resolves its own modules
  relative to the containing directory. Give a nested test file its path
  from that directory so rustfmt and rustc load the same file.
- A follower test needs a robot that can see the survivor. Without
  senses, or on a roofed floor, a robot with no `vision_night` sees one
  square and stops. Use an open `t_dirt` submap at noon with senses on.
- `rewind` changes only the rules of an import. A legacy fixture that must
  load also has to drop the fields that only later rules allow, such as
  `pet_duration`.
- Keep a runtime change of allegiance out of the fingerprinted native
  monster record. Store it per actor and read friendliness and the `pet`
  effect only through the helpers that honor it.
- Gate a BN menu on the BN effect it tests, not on an import helper
  struct. The importer builds a rideable `Pet` for any friendly frame, but
  BN opens the battery and pilot entries only with the `pet` effect.
- A panel or action-bar branch that returns early, such as the cockpit or
  saddle lists, must still show every key the controls accept there.
- A "stays still" test must give a follower a reason to move: walk the
  survivor away in daylight and compare against a robot that does follow.
- A new typed-number prompt must also join the Backspace guard in
  `crates/crt/src/terminal.rs`; the crossterm client drops the key otherwise.
  Only `terminal-smoke.py` catches this, because view tests send `\u{8}`.
- When a rule takes friendship away, check every restore validator that
  keys on `friendly_animal()` or the `pet` effect, including push debt.
  Follow BN timing first: BN runs special attacks only with positive moves.
- A fixture that proves a revision rejects one field must carry no other
  new-revision field. Use a one-second `pet` effect, which every revision
  keeps, and assert the old build accepts the same fixture without it.
- A creature that leaves the map without a kill, such as a lost mount or
  a deactivated robot, must still balance the snapshot kill equation.
  Mark its lifecycle `Fate` and make the restore validator check the mark.
- `World::pickup` refuses for lack of room only with `manual_pickup`. A
  test of a refused pickup must enable it and resume with the same rule.
  Run the full terminal smoke test after changing the default. In the pet
  bag menu, offer a worn pack only if the other gear still fits without it.
- The movement panel prints four commands per 52-column row and cuts the
  last one. Keep a command label short and check it at 56×21 in Korean.
- Prove each refusal test fails without its guard. Mounting moves the
  survivor onto the horse, so query the target relative to the saddle.
  Pin a rejected restore to its error text, since an earlier rule check
  can refuse the snapshot first. Give each refusal an accepted control.
- To settle a BN turn order in a native case, step the monster as
  `game::monmove` does: `process_items`, `process_turn`, then `move()`
  while it has moves. `monmove` is private. BN's `pay_bot` and
  `check_money_left` change `friendly` without refiling the monster in
  the tracker's faction map, so refile it with `update_faction` before
  each action, or planning logs an error that fails the test. A native
  case imported with `_6` keeps the mobility menu open in its checkpoint:
  continue with `-.`, not `_6-.`, and close it with `_` before waiting.
- In a native case, capture a stage before anything that refunds the
  cost you compare. `process_turn` gives the survivor its next moves and
  hid the 100 moves of `mount_creature`. BN counts moves and CRT counts
  world time, so state the speed you convert at and whether BN agrees.
  Select a wandering monster on its own square, never on a fixed one,
  and fail a stage that must have the preview instead of skipping it.
  Assert a 0-second BN effect as present; do not fold it into a missing
  one.
- A new `--replay` report key can break a smoke script that compares a
  whole dict, such as `actor["robot"]` in `import-smoke.py` and
  `native-save-smoke.py`. Grep the scripts for the parent key and run the
  cases that read it before committing. Give a new value its own key.
- Monster data that BN does not ship, such as two `starting_ammo` slots
  that share rounds, still needs a test. In `bn_world`, load a hard-linked
  copy of `data/json` with extra records and set it as the thread's
  `CATALOG`, as `robot_items.rs` does.
- When a rule gate ports a BN primitive such as `add_item_or_charges`,
  port every call of it in the same BN function, or list the rest as
  deviations. Read a new data field with BN's own reader (furniture
  `max_volume` sums terms), and refuse a bad value where the rule is
  enabled, not while the catalog loads for every older rule.
- An expected value that a test computes with the ported formula, or a
  smoke comparison where both sides are empty, proves nothing about BN.
  Pin the number from a BN capture, and give each compared stage a
  non-empty value on the BN side.
- Build `target/release/crt` with `--features bn-sqlite,lua,graphics`
  (or add `,asm-kernels` when benchmarking/testing SIMD kernels) after
  `cargo test --release`, which rebuilds the binary without them and
  makes the import, native-save and SDL checks fail. Do not link a
  public item's docs to a private one: stable `cargo doc` with
  `RUSTDOCFLAGS="-D warnings"` rejects it, and Rust 1.75 Clippy does not.
- Cross-check the release on Windows x64 and macOS ARM64 with
  `cargo +stable check --locked --workspace --all-targets --target
  x86_64-pc-windows-gnu` and `--target aarch64-apple-darwin` after
  `rustup target add` for both. Run Clippy for Rust 1.75 with a rustup
  toolchain that has the clippy component.
- Run SDL-window comparisons under `xvfb-run`. Send replay digits such
  as `4` as literal keys. While a companion panel stays open after `-.`,
  arrow keys cycle its rows (`arrows_cycle_rows`), so `Left` is not `4`.
- Check duplicate BN item definitions against the flags in a running BN
  test. The chicken walker and tripod in obsoletion omit remote use, but
  the live items allow it. Preserve older item checksums when resolving
  placement rules. Use a bag that actually fits a carried robot, then
  verify the physical copy is still in the pack after import.
- In both item lists, test Left before and after pressing A. A navigation
  key must not activate an item. Reopen the direction prompt and match its
  physical id, action cost and remaining ammo against a direct replay.
- Test restore failures on a freshly constructed world. A played world
  rejects even valid snapshots before checking their contents. For a
  multi-floor fixture enable senses before populating the parked floors.
- On the portal menus, compare the first physical item with the earliest
  spare after a wait. Check the imported work menu and the scenario
  examination menu separately, including a reload before confirmation.
- A detonated tool can still show its name and radius on the impact line.
  Check the caret and time for a live fuse and the landing coordinates
  and item id for the result in both languages.
- Check the live placement flags again after a mod inherits an item from
  a duplicate record. Test both extending an unrelated flag and deleting
  remote use. Scale legacy ammo before checking its range, with a wide
  enough intermediate for the largest signed count and the slot weight.
- For EMP tests, space native RNG seeds widely. Consecutive small seeds
  can all select shutdown. Pin separate CRT seeds for damage and recovery
  and verify equipment, ammo and kills after reloading each outcome.
  A native world already initializes implants. Set `my_bionics`,
  `power_level` and `max_power_level` in the saved player before import.
- Reload deaths caused by other creatures on a generated map as well as
  a native import. A temporary ally or stray bullet can kill an enemy
  even when the campaign has no BN companion or mount rules.
- For Nearby work, check the interruption question for every job ID of
  the activity, including batch jobs. Test a disabled hostile warning and
  an enabled one from the same start. Keep progress when work resumes.
  Compare the final salvage time with the world clock across every ignored
  warning, including cuts that span multiple items.
- Exercise salvage on a lifecycle-only map too. A recovered magazine
  can hold rounds without player shooting controls. Reload a loose stack
  larger than its default pack and a half-full detached magazine. Keep
  the check against installing a magazine in a gun when shooting is off.
- Pass the temporary BN user directory before `--check-mods`, which
  treats every following argument as a mod ID.
- Check a 100 kg security robot wreck at 56 columns in both languages.
  Reserve room for the actual damage, coordinates and both dimensions.
  Compact units must not round partial kilograms or litres, and separate
  magazines must still show each remaining load after pickup and reload.
- Price the remaining charges on an item card against `stack_size`.
  A new pack of aspirin has 20 charges but its price buys 200. Test a
  recipe with repeated ingredients and a tool-only recipe separately.
- An open inventory panel is checkpoint state. The replay log only
  records committed actions. Verify the restored panel first, then close
  it before comparing against a fresh replay of Session::commands().
- BN world import builds a preview before returning. Check malformed
  actor health at `BnSave::load_world` and separately at checkpoint
  restore. A native small blob can have 48 HP at speed 48 even though
  its definition has 40 HP. Keep a non-blob control in the same test.
- After a stair landing, compare an immediate long action with the same
  action after reloading. Invalidate the sound paths in the continuous
  case and check what monsters heard on the first turn and when it fades.
- Check a long action from both whole and partial seconds against split
  waits and a reload at the fatal tick. New creatures earn moves only
  after birth. Keep ordinary movement decisions independent of calendar
  ticks and replay the seed 42 shore errand through the return trip.
- A BN monster fire of D seconds burns once when it starts and then D + 1
  more times, because `effect::decay` removes it one turn after zero.
  Import a zero-duration `onfire` row as a live fire. Armor that stops the
  first tick does not end the fire. Compare whole-tick counts, not rolls.
- Resolve a `BlastQueue` once, after an attack has recorded all of its
  direct hits. `apply_monster_hit` does this itself; a caller of `hit_in`
  passes its own queue and looks the actor up again by its spawn slot. A
  death blast can also kill the survivor, so stop later shots and strikes.
- After a pod hatches or a blob heals a brain, check both the kill total
  and the survivor's statistics. Reload the death and the offspring, then
  compare with a survivor who killed the pod before it hatched.
- Resume a gasbag and a bomb carrier one second before they self-destruct.
  Check gas or flash effects as well as the kill count. Use a real SUICIDE
  gasbag for the range test. A tear gas drone has KAMIKAZE instead.
- Deaths by fire, fields or another monster's blast have no player credit.
  Check saved mission targets against all creature deaths, not `kills`.
- Put a rule that changes old results behind a campaign marker such as
  `death_blasts`, bind its data to a hash, and test the old result, the new
  result and an old checkpoint. When an older revision is rebuilt in a
  fixture, remove the new marker there as well.
- An edit of a tile that a terrain spell already changed must record the
  generated tile as its original. Save and load both orders: spell then
  edit, and edit then spell.
- Let a monster act before capturing its death. A stunned searchlight hides
  the processors it stores as aiming state. Read `monster::die` as well as
  the death function: the inventory drops first and can change the result.
- Use an armored target and one behind a wall in every damage capture.
  Unarmored zombies cannot tell flat penetration from a multiplier.
- Use the BN revision and refresh steps in `tests/data/bn/README.md` at the repository
  root. Keep its source and test executable in a separate checkout. Run `just crt-compare`
  against the recorded output before changing reference data. Compare the vehicle and
  recipe catalogs at the recorded release (0.210.0), including disassembly. Test additions
  in the current catalog separately and keep missing BN rows fatal.
- Each external capture `[crt_native_NAME]` needs a row in `tests/data/bn/native-captures.txt`
  and the scenario `scripts/native_cases/NAME.py`.
  `native-save-smoke.py` finds the file and explains its parts. Set `GFX = True`
  when the BN test calls `use_real_mapgen()`. Put a helper in `native_shared` only
  when a second scenario uses it. `native-save-smoke.py --list` counts the
  scenarios and stages and finds a capture without a scenario. Rebuild the release binary after the
  last code change and before the smoke scripts: they test the file given.
- An unoptimized external BN runner can take over 900 seconds for the fungal and plant
  attack trials. Use `--bn-timeout` for the producer only. Keep the CRT timeout and all
  stage comparisons intact.
- `flame_deaths` covers the last action, like the combat log. One long wait
  and the same wait in parts can differ there after a fire death; compare
  the rest of the snapshot.
- A client test with a fixed key script and exact numbers, whose subject is not
  a new rule, plays by an earlier release: `Sandbox::pinned` in
  `tests/checkpoint.rs`, `CampaignRules::pinned()` in unit tests. The release is
  in `crt/tests/common/pinned.rs`. A test of a new rule must not pin.
- `crates/crt-kernel` contains zero-dependency, zero-game-logic SoA compute
  kernels. Default builds (`not(feature = "asm-kernels")`) MUST keep
  `#![forbid(unsafe_code)]`. Any `unsafe` SIMD/assembly code is strictly
  confined to private `arch_*` modules behind `--features asm-kernels` with
  `deny(unsafe_op_in_unsafe_fn)`, runtime CPUID detection, `CRT_KERNEL_BACKEND=scalar`
  fallback, and differential tests proving bit-exact parity with `scalar::*`.
- Parallel execution in `crates/crt-core/src/parallel.rs` MUST remain
  bit-identical across every thread count `T` (`CRT_THREADS`, `1..=64`;
  production defaults `DEFAULT_BATCH_CAP = 16`, `DEFAULT_TURN_CAP = 8`;
  `cfg(test)` defaults to `1`). Never depend on `HashMap`/`HashSet` iteration
  order or thread scheduling for RNG draws, floating-point reductions, or error
  selection; write into pre-allocated indexed slots and reduce in canonical
  ascending order. Verify changes with `determinism_parallel` (`T ∈ {1, 2, 7, 32}`
  and reverse chunk order).
- The pure-Rust Web front end (`crates/crt/src/web/{mod.rs,http.rs,ws.rs,delta.rs}`
  and `crates/crt/web/`) uses only Rust `std` for HTTP/1.1 + RFC 6455 WebSocket
  (no web framework dependencies) and obeys `outputs/crt-port/client-boundary.md`:
  mutate state exclusively via `client::apply`, read via `client::status::status`
  / `Snapshot::new` / `View::inspect`, enforce strict `Host`/`Origin` validation,
  CSP/`nosniff`/`DENY`/`same-origin`/`no-referrer` headers, bounded inbound/outbound
  queues and deadlines, `/tests/` and dotfile blocking, `?role=watch` read-only
  enforcement with `hud.seed`/screen seed redaction, and `MSX++UnDeadPeopleEdition`
  as the default web tileset. Never send `Refusal.detail` or host file paths over
  WebSocket, never write to `stdout` during play, and never use `innerHTML` or
  `eval` in `crates/crt/web/`. Require explicit `--web-allow-remote` before binding
  outside loopback. Run `bash crates/scripts/check-web.sh` whenever touching web
  files. It checks each module separately and runs the browser unit tests.
- For web save changes, compare the primary file after both player disconnect
  and actual process exit. Exercise alternate slots with the real binary on
  Linux using `node crates/scripts/check-web-slots.mjs /absolute/path/to/crt`.
  Set `CRT_PLAYWRIGHT_DIR` to a local Playwright package with installed browsers.
  Use the live Esc menu and F3 slot cards. A player's role badge is hidden.
  Verify that resuming an autosave preserves slot 1 until a manual save or load.
- For a transform notice, save the original item and action key with static
  fallback text. Resolve the translated message with its JSON context before
  substituting the old item name. Compare saves from English and Korean
  clients and open each in the other language.
- Display translation (`crates/crt/src/translate.rs`, `view/names.rs`,
  `view/effects.rs`) is strictly view-layer and offline-only (reads local repo
  and mod `lang/` `.po`/`.mo` files; zero network requests). Never print raw
  `.name` fields or internal BN IDs on player screens; route through `Language::*`
  accessors and keep Korean HUD `Vitals` as `생명력`. Mark all `crt-core`
  translation metadata `#[serde(skip)]`, keep `Message::new` strictly static
  (`Language::Ko`/`Language::En`), and keep menu row IDs, sorting, and filter
  indices language-independent so switching languages leaves simulation state,
  saves, and transcripts byte-identical. Truncate and align CJK strings using
  `unicode_width` (`fit_name`, `fit_tail`, `wrap_dialogue`) and verify both
  `56×21` and `80×24` in `En`, `Ko`, `ko_KR`, and `ja_JP`.
