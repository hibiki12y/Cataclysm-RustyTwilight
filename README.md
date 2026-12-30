# Cataclysm: Rusty Twilight

[한국어](README.ko.md) · [Rust porting notes (한국어)](crates/README.md) · [Roadmap (한국어)](todo.md) · [Contributing](CONTRIBUTING.md) · [Bright Nights upstream](https://github.com/cataclysmbn/Cataclysm-BN)

Cataclysm: Rusty Twilight (CRT) is an incremental Rust port of Cataclysm: Bright Nights. Rusty Twilight is the release name.
In **v0.211.0**, create a survivor in your [web browser](#play-in-a-web-browser) or the [tile window](#play-in-a-tile-window), or start a campaign in your terminal.
All three clients [open the same save](#save-and-resume-a-mission) and share the exact same deterministic rules.

Install Rust 1.75 or newer and Cargo. Run this command from the repository root and open the printed address in your browser.

```sh
cargo run --release --locked -- --web --lang en --save twilight.json
```

Press **U** to choose a scenario and profession. For example, choose **Infected** and set the starting location to **School** to begin at a school with an infected wound. Run the same command again and press **L** to continue.

- [Play in a web browser](#play-in-a-web-browser), [play in a tile window](#play-in-a-tile-window) or start the [tutorial and optional build features](#tutorial-campaign-options-and-optional-features).

- [Run the legacy campaign](#run-the-legacy-campaign), [find food](#eat-drink-and-sleep), [craft](#craft-and-cook-in-the-shelter) and [build a home](#build-power-the-shelter-and-grow-food).
- [Recruit a companion](#travel-with-a-survivor), [take a job](#visit-a-mission-site-and-report-back), [bluff on a hunt](#make-a-false-report-on-a-hunt) or [drive](#drive-and-service-a-vehicle).
- [Check a fungal infection](#check-and-treat-a-fungal-infection), [share vehicle power](#share-power-between-vehicles) or [siphon a tank](#fill-and-siphon-vehicle-tanks).
- [Block a hit](#block-a-hit-with-a-riot-shield), [fit a garment](#fit-one-garment) or [refrigerate food](#load-apples-into-a-food-truck).
- [Recruit the cabin tracker](#recruit-the-tracker-at-the-cabin) and [find the horde master](#find-the-horde-master).
- [Push a companion one tile away](#push-a-companion-one-tile-away).
- [Fight on horseback](#fight-on-horseback).
- [Finish packing a pet bag](#finish-packing-a-pet-bag).
- [Split supplies with a dog](#split-supplies-with-a-dog).
- [Ride an animal upstairs](#ride-an-animal-upstairs).
- [When a horse balks](#when-a-horse-balks).
- [Train a pet](#train-a-pet).
- [Play with a pet](#play-with-a-pet).
- [Feed a pet](#feed-a-pet).
- [Fit armor on a dog](#fit-armor-on-a-dog).
- [Lead a dog upstairs](#lead-a-dog-upstairs).
- [Let a dog carry supplies](#let-a-dog-carry-supplies).
- [Fit a bag on a dog](#fit-a-bag-on-a-dog).
- [Save while naming a companion](#save-while-naming-a-companion).
- [Pick a rope and lead a dog](#pick-a-rope-and-lead-a-dog).
- [Blow a dog whistle upstairs](#blow-a-dog-whistle-upstairs).
- [Choose where to release the cat](#choose-where-to-release-the-cat).
- [Bring home a cat already in its cage](#bring-home-a-cat-already-in-its-cage).
- [Watch a puppy grow at midnight](#watch-a-puppy-grow-at-midnight).
- [Resume an assigned cat rescue](#resume-an-assigned-cat-rescue).
- [Lead the lost dog home](#lead-the-lost-dog-home).
- [Hunt wolves and rescue animals](#hunt-wolves-and-rescue-animals), [bring a cat back to Claire](#bring-a-cat-back-to-claire) or [find a target in town](#find-a-mission-target-in-town).
- [Check a mission chain](#check-a-mission-chain-and-deliver-a-trade-agreement) or [cross a saved border](#cross-a-saved-border-on-horseback-or-by-e-bike).
- [Bring a BN survivor and load mods](#bring-a-bn-survivor-and-load-mods) or [try the shorter survival mission](#play-survival-mode).

For terminal play, use a UTF-8 terminal of at least 56 columns and 21 rows. The terminal client uses the BN data in this checkout and needs no SDL libraries.

## Play in a tile window

![The starting shelter, survivor and action buttons](crates/docs/tiles.ko.png)

On Debian or Ubuntu, install the SDL2 development packages and start a campaign from the repository root.
Keep `gfx/`, `data/font/unifont.ttf` and `data/sound/Basic/` beside the game data.

```sh
sudo apt-get install libsdl2-dev libsdl2-image-dev libsdl2-ttf-dev libsdl2-mixer-dev
cargo run --release --locked --features graphics -- --graphics --lang en
```

Press **N** or click **New game**. Choose a seed, scenario, profession, sex and starting location.
Review the starting gear, choose a skill and adjust its level. The first purchase raises it to level 2.
Use **L** or **F3** on the title screen to pick a slot, then press **Enter** to continue.
**P** saves to that slot in game. **Q** exits. With `--save`, a normal exit also writes the selected slot.

To skip the title, append `--campaign` for a new game or `--load my-slot.json` to continue an existing one.
Supply any required Lua approvals on the command line.

Click a neighboring tile to step, or your current tile to wait. **.** and **5** also wait. **Enter** no longer waits a turn on the map. Use the wheel to zoom and **Home** to center the view.
Click a distant known tile to preview a route. Click again or press **Enter** to walk. Right-click to stop.
Walking pauses at hazards, nearby enemies and the edge of sight. Only steps and actions already taken enter the save.

Click an adjacent resident or vehicle to interact. Right-click a nearby stack to choose an item.
Use **F4** to page through available actions. While driving, click above or below the driver to change speed, left or right to steer and the driver to brake.
In the terminal, press **F1** to choose an action with the arrow keys and **Enter**. **Esc** cancels.
On the map, **Esc** opens the main menu, where you can save, or save and quit. No game time passes. Press **Esc** again to close it.
**R**, or **Restart** at the end of the action list, asks before it restarts, because progress since the last save is lost. **Y** restarts. Any other key, or a click outside the two buttons, only cancels.

- **F1** in the tile window opens settings for four movement keys, eight action keys, tile sets (default `UltimateCataclysm` in SDL for settings compatibility), animation, sound effects, music and volume.
- **F2** switches between Korean and English; pass `--lang ID` to start in any of the 13 Bright Nights locales (such as `ko_KR`, `ja_JP`, `fr_FR`, `de_DE`). Items, monsters, traits, bionics, spells, effects, traps, terrain/furniture, vehicles, factions, and NPC dialogue localize offline from local `lang/` and mod `lang/` `.po`/`.mo` files (no network downloads). Switching languages keeps simulation results, saves, and input transcripts byte-identical.
- **F3** opens four slots. Select **1–4** and press **P** to save or **L** to load. Confirm with Enter when prompted.
- **P** saves to the active slot. The other files append `.slot2`, `.slot3` and `.slot4` to the main path. The terminal, graphical, and web clients share the same saves.

## Play in a web browser

![Selecting a scenario and starting location in the web character creator](crates/docs/web-creation.en.png)

Start the built-in pure-Rust HTTP/1.1 + WebSocket client with `--web [HOST:PORT]` (default `127.0.0.1:8080`, or `127.0.0.1:0` for an ephemeral port). It needs no SDL libraries, no Node runtime, and no third-party web framework.

```sh
cargo run --release --locked -- --web --lang en --save twilight.json
cargo run --release --locked -- --web --load twilight.json --save twilight.json --lang en
```

Open the printed address, normally `http://127.0.0.1:8080/`. **U** opens the Bright Nights character creator. Choose the point system, scenario, profession, stats, traits, bionics and skills. Scenarios and professions that prohibit implants skip the bionics step. Changing scenarios resets your occupation, age and point allocation. If a scenario has several starting locations, pick one or use **Roll**.

A new game searches the overmap for the starting location you selected. Choose **Evacuee** and an evac shelter to start in one of the three shelter layouts, depending on the seed. Walk outside to explore the surrounding roads, fields and forests. The basement and roof share the building’s overmap coordinates.

You can see across an area boundary before stepping over it. Terrain you have seen stays on the map when you move away or reload. Press **N** on the play map to toggle the minimap.

Press **m** to browse the overmap. Move the cursor with the direction keys. Use **z** and **Z** to switch between three zoom levels, **<** and **>** to change floors, **.** to switch between ground level and your floor, and **0** to return to your position. Press **N** to write or edit a note, **L** to find one, **D** to delete it or **G** to hide or show notes. Notes are private and stay on the floor where you placed them.

New web scenarios use Bright Nights shortcuts by default. The game distinguishes upper and lower case.

| Task                                                      | Keys                           |
| --------------------------------------------------------- | ------------------------------ |
| Browse actions, search shortcuts, open the main menu      | **Enter**, **?**, **Esc**      |
| Examine, peek, list nearby items and creatures            | **e**, **X**, **V**            |
| Pick up, grab, go upstairs or downstairs                  | **g**, **G**, **<**, **>**     |
| Open inventory, inspect the selected item, reload, unload | **i**, **Enter**, **r**, **U** |
| Craft, construct, disassemble                             | **&**, `*`, `(`                |
| Character, achievements and scores                        | **@**, `)`                     |
| Manage zones, work in zones                               | **Y**, **O**                   |
| View missions, talk, read messages                        | **M**, **C**, **P**            |
| Save and quit                                             | **S**, then **Y** to confirm   |

Press **x** or **;** to look around. Move the cursor across the boundary with direction keys or a click. Press **Enter** to inspect that square without moving or spending a turn.

Click a visible destination on the play map to preview the route, even across an area boundary. Click it again or press **Enter** to walk. **Esc** cancels the route.

Press **?** on the play map to change a primary shortcut in this browser. Search with **/**, choose an action and press the new key. If another action uses that key, **Y** swaps the two. Choose **Restore defaults** to undo your changes. Direction keys and menu controls stay available.

The **q** option in the **Esc** menu also asks you to confirm before leaving the game.

In the inventory, **Tab** switches between individual items and categories. Press **w** to wield the selected item, **W** to wear it or `*` to mark it as a favorite. In a new game the hands hold anything but loose liquid: food, medicine, books and clothes too. You can eat or use a thing from there, throw it or hit with it, and **W** puts on a garment that you hold. Press **/** and type `c:electronics` to see items in that category.

On the character screen, **Tab** and **Shift+Tab** cycle through six sections. Select a skill and press **Enter** to pause or resume training. A skill purchase offered by a mod requires confirmation.

Earlier campaign saves keep their maps and controls. The browser also offers the CRT keymap in settings.

Start the server again with the same `--save` or `--autosave` path and press **L** to continue your latest save. The manual save wins a timestamp tie. The overview asks for confirmation before replacing an existing game.

To use **L** with data mods, pass the same `--mods` list. `--load` skips the menu and reads that list from the save. Both methods require the same `--lua-mods` approvals.

Your profession and traits can grant a martial art. Select a school to read its description and techniques. Your gear, companions, addictions and perks carry into play. If both your scenario and profession give you a mission, you can pursue both at once.

In **Overview**, check your gear and starting conditions, name your survivor, set age, sex, height (145–200 cm), location and world seed, then select **Start game**. Passing `--seed` to the single-player server locks that field. Use **1–8** (**1–7** without bionics) to change steps, **/** to search, **S** to sort scenarios and professions by name or cost, and **F2** to switch between English and Korean.

Select **Overview → Save preset** to keep your character settings in this browser. In **New Game**, press **P**, choose a preset with **↑↓** or **j/k**, then press **Enter**. Loading a preset rolls a new world seed unless the server has fixed it.

- **R** rolls a random character and scenario. You can review and edit both before starting.
- **D** starts a random survivor in the default Evacuee scenario. If Evacuee is unavailable, **D** uses the first available scenario.
- **O** starts a random survivor in a random scenario.

In single-player, **D** and **O** skip setup and start immediately unless you have an existing save. Confirm before replacing it. In the lobby, both shortcuts start the game immediately if you're signed in. Otherwise, sign in or register, then select **Start game** in **Overview**.

Mods can restrict point pools and trait points. Setting `CITY_SIZE=0` removes scenarios that require a city, including Evacuee.

Open `/?role=watch` to wait for the player and spectate without controls or the world seed.

For separate characters and accounts, start the lobby in place of the single-player server.

```sh
cargo run --release --locked -- --lobby 127.0.0.1:8080 --lobby-dir crt-lobby --lang en
```

You can create a character before signing in. Sign in or register when prompted to return to the draft. If you switch accounts in another tab, sign back in to the original account in the tab where you started the draft. Keep that tab open without reloading it. Drafts live only in that tab's memory.

Each new character gets a separate save, even if two characters have the same name. **Esc → Save and quit** returns to **Load game**. The lobby keeps old mode saves on disk and lists only the new character saves. Keep the lobby private. It has accounts and public spectator views, and needs a separate TLS endpoint for remote use.

Set data mods with `--mods` when starting the lobby. Build with `--features lua` to run trusted scripts and approve them with `--lua-mods`. On restart, use the same mods and repeat the script approvals. The lobby leaves incompatible saves untouched.

- **Graphics & tilesets**: Renders in Canvas2D using the same visibility-checked `Scene` data as SDL, with incremental WebSocket scene deltas, open-air lower-floor depth (`scene.below`), dimmed out-of-FOV memory sprites, and **`MSX++UnDeadPeopleEdition`** as the default web tileset. All 9 shipped tilesets (including `HitButton_iso` and `ASCIITileset`) are selectable in the toolbar or via **F6**.
- **Languages**: Includes a 13-locale selector matching the repo/mod `lang/` catalogs, live **F2** KO/EN toggle, and Korean word-preserving wrapping (`word-break: keep-all`).
- **Web saves** begin when you finish creating your character. The first checkpoint goes to `--autosave` if set, or to the manual slot if only `--save` is set. With neither option, starting a game creates no file. If the first write fails, fix the path and retry from the same overview. With `--save`, disconnect and exit write to the active slot. Give `--autosave` a separate path outside the four slots and their backups. After resuming the automatic file, exit updates only that file until you save or load a manual slot. This keeps slot 1 intact when the automatic file came from another slot. In Docker, press **L** to continue from the latest save. The manual save wins a timestamp tie.
- **Local play** uses loopback by default. Binding to any other IP, including a wildcard, requires `--web-allow-remote` and still prints a warning. The single-player server provides no authentication or TLS. Anyone who can reach the listener may be able to play, change saves or quit. A spectator link only selects a view. Keep the listener private. Remote access needs an authenticated HTTPS/WSS gateway that enforces access per world and role.
- **Optional authenticated play** uses the [per-world TLS gateway](docker/gateway/README.md) and a separate Compose project. It requires a registered client certificate and a login. Only its HTTPS port is published on loopback. The game stays on a private loopback interface and the browser uses built-in text rendering. Keep this setup private until you have reviewed the deployment and content rights.
- **Browser protection** includes HTTP `Host` validation and matching `Origin` on WebSocket upgrades. CSP limits connections to `'self'` and blocks framing and form submissions. Responses set `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and same-origin resource and opener policies. Camera, microphone and geolocation access are disabled. The server blocks test and hidden files and limits connections, queues and wait times.

### Windows and actions that follow Bright Nights

These work in new games of 0.210.0 and later. Sight in the dark, drinks left in open vessels, the days of a mission and work that stops at every new enemy in sight need a new game of 0.211.0. Games that started with older rules keep them.

- **Disturbed work**: waiting, crafting, reading, repairs, construction and similar work ask whether to stop when something disturbs you. **Esc** means No, and the work goes on. The main menu opens the distractions manager with **6**.
- **Dangerous steps**: the game asks before a step into a visible danger, deep water or a neutral creature. No costs no time.
- **Items**: equal items share one line. **D** marks several items to drop, **I** compares two items, and **a**, **r** and **U** open an item window that tells why an item cannot be used. The item window gives the figures of weapons, food, ammunition and clothing.
- **Tools**: radios, directional antennas, control laptops, voltmeters, plumbing kits, teleporters and hand-crank chargers work from **a**. A folded vehicle unfolds under you.
- **Bombs**: a use pulls the pin, lights the fuse or asks for the timer. A throw arms nothing. The map draws blasts, shots and damage numbers in the squares that you see. The browser's reduced-motion setting turns them off.
- **Crafting and construction**: the windows describe skills, time, speed, tools and components. A recipe shows `NEW!` until you select it.
- **Buildings**: examine the controls of a lift to choose a floor, lie on a couch beside an autodoc to be treated, and examine a shower or bathtub to wash.
- **Monsters**: some call creatures that leave after a while, daze you with beams or blind you before they vanish.

[Known differences from Bright Nights](todo.md#2026년-12월-29일-대조에서-남은-차이) are listed in the roadmap (Korean).

### Run with Docker

Use the default host publication on `127.0.0.1` and keep the container network private. Compose declares `CRT_PUBLISH_ADDR` to the entrypoint so it can add `--web-allow-remote` for the internal IPv4 bridge. A non-loopback publication also requires `CRT_ALLOW_REMOTE_PUBLISH=1`. Changing the address alone stops CRT at startup. Neither setting provides authentication or TLS.

The entrypoint cannot verify Docker port mappings or restrict other containers. Review the effective configuration, including overrides, before starting. Direct image launches without a declared address do not get automatic bridge consent. An explicit command must supply its own CRT options. Keep local `.env` files private.

The default Docker builder uses Rust 1.100.1. Refresh the pinned builder and runtime image digests when you review security updates. The default-feature Cargo minimum stays at Rust 1.75.

Use Docker Compose to start a single-player server. The default `CRT_MODE=new` opens the main menu on every start. Choose **New Game** to create a character or press **L** to continue an existing save.

```sh
docker compose up -d --build
```

For the account lobby, use `docker compose -f docker-compose.lobby.yml up -d --build` instead. The lobby stores accounts and characters in the `crt-lobby-data` volume.

The single-player container runs as non-root user `crt` on a read-only root filesystem. The `crt-saves` volume holds the manual save at `/var/lib/crt/campaign.json` and the automatic checkpoint at `/var/lib/crt/autosave.json`. The server flushes saves on `SIGTERM` (`docker compose down`). The explicit `campaign`, `survival` and `tutorial` modes automatically resume the latest save on restart.

- **Key environment variables**: `CRT_LANG` (`ko`/`en`/locale ID, default `ko`), `CRT_MODE` (`new` by default, with `campaign`, `survival` and `tutorial` for explicit command-line starts), `CRT_SEED`, `CRT_HOST_PORT` (default `8080`), `CRT_PUBLISH_ADDR` (default `127.0.0.1`), `CRT_WANDERING_HORDES=1` and `CRT_RANDOM_NPCS=1` (both apply only to fresh `CRT_MODE=campaign` games), `CRT_MODS`, `CRT_LUA_MODS`, `CRT_THREADS`, `CRT_KERNEL_BACKEND`, and build arg `CRT_FEATURES` (default `lua,bn-sqlite,asm-kernels`).
- **Reverse proxy & remapped ports**: Set `CRT_WEB_ALLOWED_HOSTS` to a comma-separated list of exact `host[:port]` entries (for example `CRT_WEB_ALLOWED_HOSTS=crt.example.com` or `localhost:18080`). Leave it unset to keep strict loopback/bound-address `Host` checks. The list adds accepted authorities without granting access by user or role. For remote access, require an authenticated HTTPS/WSS gateway with world and role checks. Preserve the browser’s `Host` and `Origin` and forward the WebSocket upgrade for `/ws`.

## Tutorial, campaign options and optional features

- **Tutorial**: Run `crt --tutorial` (terminal, `--graphics`, or `--web`) to learn basic actions in BN's tutorial house (`crt-tutorial.json` by default).
- **World & campaign toggles**: `--wandering-hordes` enables wandering zombie hordes, `--random-npcs` enables periodic random survivor arrivals (matching BN's `RANDOM_NPC` / `NPC_DENSITY`), and `--rules RELEASE` starts a campaign under an earlier release's rules (such as `0.209.0`).
- **Localization files**: Built-in Korean and English UI chrome and names work out of the box, and so do the official Korean texts of conversations, missions, signs and notes. Standard BN `.po` (`lang/po/<locale>.po`) and `.mo` (`lang/mo/<locale>/LC_MESSAGES/cataclysm-bn.mo`) catalogs plus mod `lang/` catalogs are loaded offline automatically when present.
- **Cargo feature flags**:
  - Default build: enforces `#![forbid(unsafe_code)]` across all three workspace crates (`crt-core`, `crt-kernel`, `crt`) using pure safe Rust.
  - `--features graphics`: SDL2 tile window and audio (`libsdl2-dev`, `image`, `ttf`, `mixer`).
  - `--features lua`: vendored Lua 5.4 runtime for BN Lua mods (`--lua-mods ID,...`).
  - `--features bn-sqlite`: import BN SQLite worlds with bundled SQLite and `miniz_oxide` (`--import-bn-world`). This feature and `--all-features` require Rust 1.89 or later. Use a compatible Docker builder when enabling it.
  - `--features asm-kernels`: opt-in runtime-dispatched AVX2/BMI2 SoA compute kernels in `crates/crt-kernel` (LOS, FOV, scent/sound diffusion, Dijkstra grid, JSON scanning), bit-identical to the safe scalar backend. Set `CRT_KERNEL_BACKEND=scalar` to force the scalar backend at runtime.
- **Deterministic parallelism**: Set `CRT_THREADS=N` (`1..=64`) to override thread count for parallel loading, mapgen, parked-zone updates, and per-turn simulation (production defaults cap batch work at `16` and per-turn loops at `8`; tests default to `1`). Simulation results, saves, and replays remain bit-identical across all thread counts.

## Run the legacy campaign

```sh
cargo run --release --locked -- --campaign --lang en --save crt-save.json
```

Start with `--campaign` to explore Dusk Valley and its neighbors without a relay deadline.
The default seed is 42. Injuries, detailed combat and ranged weapons are enabled.
Press **M** to see the exit tiles on the current map and the addresses of nearby cities, roads, wilderness and special sites.
The valley is at `(0,0)`. Press **G** to cycle east, south, west, north and off. Press **>** to walk to the selected exit.
An attack or hit stops the walk. Once at the gate, take a step outward to enter the next region.

```sh
cargo run --quiet --locked -- --campaign --overmap
cargo run --quiet --locked -- --campaign --replay 'aeddva g>>>>>>>>d' --save city-v020.json
cargo run --quiet --locked -- --load city-v020.json --replay '>d' --save road-v020.json
cargo run --quiet --locked -- --load road-v020.json --replay 'agg>@g1>a'
```

The example equips a bat and jacket and heads east. After fighting a zombie you reach the city at `(1,0)`.
The first save is inside `cs_public_art_piece`. The second is at a crossroads at `(2,0)`.
The last command takes you back through the city. Use `@g` to escape a grab on the return to the valley's eastern gate at `[119,58]`.
**R** restarts the campaign and clears all visits. Omit `--sector`, `--encounter`, `--route` and `--demo` in campaigns.

## Manage zones

Press **)** on the map, or pick **Zone manager** in the **F1** list, to see the loot and work zones of BN. Press **Enter** on a **new zone** row and choose two corners to make one. **E** names it, **T** changes its kind, **O** its options and **L** the layout of a blueprint. **A** turns it on or off, **U/D** move it in the list and **X** deletes it. **/** searches names and kind ids such as `LOOT_FOOD`. Zones are saved, but no automatic job sorts items into them yet. Only campaigns that started with the new rules have the manager.

## Use items and read the messages

Open these lists from the list of actions (**F1** in the terminal, **F4** in the tile window).

- **Use item** folds, unfolds or changes an item that you carry. The chosen row shows the result, the time and the price. **Enter** confirms. Campaigns that start in 0.209.0 or later have this list.
- **Pets and robots** shows what you can do with animals and robots beside you. Feeding, and moving items in or out of a pet's bag, stay in the `_` movement menu. All keys of that menu still work.
- **Message log** also opens with **`\`** on the map. It shows the last 255 messages, newest first, and stays in the save. **/** searches. **E** and then `y` erases all messages.

## Check the time and wait

Campaigns start on day 16 of spring at 08:00 by default. Press **~** to see the time, season, sunrise, sunset, moon phase and light level.
Choose **1** for a minute, **2** for five minutes, **3** for an hour, **4** for sunrise, **5** for sunset, **6** for midnight, **7** for 24 hours or **8** for eight hours.
In a new campaign, **9** catches your breath until stamina is full (15 minutes at most) and **#** waits until the weather changes. Both also stop when an enemy comes into sight.
If cold, smoke or other surroundings hurt you, any wait in a new campaign stops and names the cause.
An attack or exploding grenade interrupts the wait. Close the panel with **~** or **Esc**.

```sh
cargo run --quiet --locked -- --campaign --replay '~5~' --save sunset-v021.json
cargo run --quiet --locked -- --load sunset-v021.json --replay '4'
cargo run --quiet --locked -- --campaign --season-days 14 --start-day 55 --start-hour 23 --replay 'y~6'
```

The first command saves at 20:00 with the time panel open. The second waits for the following sunrise at 05:28.
The last command starts in the final hour of a year with 14-day seasons. A diagonal step takes 1.41 seconds.
Waiting until midnight brings the total to exactly 3,600 seconds and starts spring of year two.
On a new campaign, `--start-day` is the number of days since the first spring began (0–65,535), `--start-hour` sets the hour (0–23),
and `--season-days` sets the length of each season (14–127 days). Defaults are 15, 8 and 30 respectively.

## Eat, drink and sleep

In a new campaign, look one square north of the shelter start. Press `,` for nearby items or `;` for your inventory,
type an item number, then press **!** to take one serving. With the default gear, the canteen (14) holds six drinks,
the apple (16) is a single serving and the crackers (17) have eight portions. With another kit, press **/** in the list to search for `canteen` or `crackers`.
You refuse rotten food. If you are too full, try again in five minutes.

Press **~** and then **Z** to switch between waiting and sleeping. Choose a duration with **1** through **8**.
You wake early when rested or attacked. Severe thirst slows you down and dehydration can kill you.

```sh
cargo run --quiet --locked -- --campaign --replay '~8,14!,17!~z' --save meal-v022.json
cargo run --quiet --locked -- --load meal-v022.json --replay '8'
cargo run --quiet --locked -- --item-info crackers
```

On seed 42 the first command waits eight hours, takes a drink, eats some crackers and saves at the sleep prompt.
The second allows up to eight hours of sleep. You wake rested at 20:00 with five drinks and seven portions of crackers left.
Campaigns started in v0.20.0 or v0.21.0 keep their original rules.

## Explore in the dark

In a new campaign, press **^** to toggle the lamp and **&** to shout. Nearby creatures can investigate sounds.
Open **~** to check the light, noise and scent at your position. On a square hidden by darkness or a door,
you see the last terrain and furniture you observed. Items and monsters reappear when you can see them again.
Automatic aiming cycles through visible enemies.

```sh
cargo run --quiet --locked -- --campaign --start-hour 0 --replay '^&~' --save light-v023.json
cargo run --quiet --locked -- --load light-v023.json --replay '1^'
```

On seed 42 you start at midnight, switch on the lamp, shout and save with the time panel open.
Wait a minute and switch off the lamp. The shout has faded, the lamp has 9,938 seconds left and you remember the ground you saw.

## Create a survivor and train skills

Use `--list-scenarios`, then `--list-professions --scenario ID` to see the available occupations.
Look up trait and skill IDs with `--list-traits` and `--list-skills`. Preview your starting gear and points with `--character-info`.
In a new campaign, press **%** to open or close your character sheet. Use **[** and **]** to switch between attributes, skills and traits.
Scroll with **J** and **K**.

```sh
cargo run --quiet --locked -- --character-info --profession firefighter --intelligence 10 --skill melee:3
cargo run --quiet --locked -- --campaign --scenario missed --profession neighborhood_watch --replay '%'
cargo run --quiet --locked -- --campaign --profession soldier --replay '%]j' --save skills-v024.json
cargo run --quiet --locked -- --load skills-v024.json --replay '%*d+.'
```

The firefighter starts with melee 7 after buying three levels. The soldier starts with a loaded service rifle.
Resume from the skill sheet and shoot east. You have 29 rounds left and gain 10 points of rifle practice.

Use `--female`, `--age N` and `--start-location ID` to set your background. Set attributes with
`--strength`, `--dexterity`, `--intelligence` and `--perception`. Repeat `--trait ID` or `--skill ID:LEVEL` for distinct choices.
Use `--freeform` to waive the point budget. A campaign without character options keeps the original valley equipment and starting position.

## Craft and cook in the shelter

Look up recipes with `--list-recipes` and check time, materials and tools with `--recipe-info ID`.
In a campaign, press **+** to browse known recipes. Search with **/** and finish the query with **.**.
Choose a recipe with **J** or **K** and inspect requirements with **A** or **D**.
Press **\***, enter a quantity and confirm with **.**. Work for up to ten minutes at a time. Resume with **+>** at the same spot or cancel with **+X**.

```sh
cargo run --quiet --locked -- --recipe-info water_clean
cargo run --quiet --locked -- --campaign --replay '+/pointy_stick.*13.' --save craft-v025.json
cargo run --quiet --locked -- --load craft-v025.json --replay '+>'
cargo run --quiet --locked -- --campaign --replay '+/water_clean.*2.+/meat_cooked..+>'
cargo run --quiet --locked -- --campaign --replay ',56b,56z+/liver_onion.'
```

Save while sharpening 13 sticks. After resuming, work for 24 more seconds to finish the batch at your feet.
The cooking example boils two servings of water and cooks one piece of meat with supplies just north of the shelter start.
Select a nearby item with **,** or a carried one with **;**. Press **B** to read, **Z** to dismantle or **M** to repair.
In the last example the new recipe is still available after you turn the cookbook into paper.

## Build, power the shelter and grow food

In a new campaign, press **|** and use the numpad directions **1–9** to pick a tile. Use **5** to place or disarm a trap on your own square.
Use **B** for construction, **/** to search and **.** to finish the query. Use **J/K** to choose a plan and **A/D** to inspect its requirements.
Confirm with **.**. Press **M** and a second direction to move furniture, or **X** to bash it.

```sh
cargo run --quiet --locked -- --construction-info constr_chair
cargo run --quiet --locked -- --campaign --skill fabrication:2 --replay 'aeddva|1b/constr_chair..|>|>|1m4.|4'
cargo run --quiet --locked -- --campaign --replay '|7v.~2~2|7' --save grid-v026.json
cargo run --quiet --locked -- --load grid-v026.json --replay 'v.~2|7'
cargo run --quiet --locked -- --campaign --season-days 14 --start-day 18 --replay 'aeddvawssssssssssssss|6t.|6s*2.|6'
```

On seed 42, the construction example picks up a bat and jacket, builds a chair to the southwest and moves it west.
Switch the ceiling light on to the northwest with **V** and wait ten minutes. The solar panel supplies 44 kJ to the battery in the drizzle.
The last example collects supplies north of the start, defeats the guard outside the door, tills the soil to the east with **T** and sows zucchini with **S**.
With 14-day seasons the crop is ready to harvest with **H** after seven days. Use **F** at the well pump to the west to refill a vessel, then boil the water with `water_clean`.

## Forecasts and environmental hazards

In a campaign, press **#** to check shelter, temperature, wetness, smoke, poisoning and radiation.
The panel shows the weather one, three and six hours ahead. Seeds need a temperature of at least 10°C.
In a new campaign, snow and snowstorms soak you outdoors, and thunderstorms rumble and light up the night. A roof, rainproof clothes or an umbrella keep the snow off.

```sh
cargo run --quiet --locked -- --campaign --replay '#' --save forecast-v027.json
cargo run --quiet --locked -- --load forecast-v027.json --replay '#~3~3~3#'
cargo run --quiet --locked -- --campaign --replay '|3l.+/water_clean.*2.|3e.|3'
cargo run --quiet --locked -- --campaign --hazard fd_fire:3 --replay 'a~1#'
cargo run --quiet --locked -- --campaign --hazard fd_toxic_gas:3 --replay 'w;78e;78as~1#'
```

On seed 42, press **|3L.** to light a stick on the southeast bench with a match from the north shelf.
Boil two servings of water over the fire to conserve the battery. **|3E.** uses one serving of water to reduce fire intensity by one. Smoke lingers after the flames go out.
Use `--hazard` to start in any BN field, such as fire, smoke, toxic gas or blood, at intensity 1–3. Some fields have fewer levels. In the last example, move north, put on mask 78 with `;78e` and prepare its filter with `;78a`. Step back into the gas and wait one minute. On seed 42, the mask has 92 charges left and has absorbed 75 points toward the next charge.

## Explore basements and buildings

Stand on stairs or a ladder and press **[** to descend or **]** to climb. On seed 42, press **Y** to reach the shelter stairs to the northwest.
There is no daylight or solar power underground. Press **^** for your lamp. A **one way** warning means the house has no return stair.

```sh
cargo run --quiet --locked -- --campaign --replay 'y[^m' --save cellar-v028.json
cargo run --quiet --locked -- --load cellar-v028.json --replay 'm]'
cargo run --quiet --locked -- --list-start-locations --scenario basement_dweller
cargo run --quiet --locked -- --list-sites --seed 42
cargo run --quiet --locked -- --campaign --site hospital --replay 'gad'
cargo run --quiet --locked -- --campaign --freeform --start-location water_tower --replay 'w[]s]w]s]w]s]w]'
cargo run --quiet --locked -- --campaign --seed 10 --scenario lab_chal --start-location sloc_lab_finale --replay 'ddddu,/id_science..aaaab]!wwwwwwwwwwwwwwwwwwww|7c.www'
```

`--list-sites` shows buildings with a western entrance for the chosen seed. At a `--site` entrance, press **A** to reach the valley and **D** to return.
A scenario restricts your starting location. Use `--freeform` to pick any of the 92 locations.
In the water tower press **|**, a numpad direction and **G** to operate a gate or **U** to climb a fence.
**N** shows the drop before you descend. Confirming with **.** can injure or kill you.
In the last example, pick up a science ID underground. Press **!** as soon as you reach the surface and run north before the turret fires.
Use **|7C.** at the reader to unlock the lab and disarm the turret.

## Travel with a survivor

Press **"** beside a friendly survivor to talk. Switch between neighbors with **[** and **]**. Use **I** for a greeting and **M** to read a job.
Press **A** to accept, **C** to turn it in or **X** to abandon it at a cost to your reputation. Confirm an action with **.**.

Press **S** to sell or **B** to buy, then pick a row with **J**, **K** or a number. Credit stays with the trader.
The trade below sells a bat and saves on the battery row. Confirm after loading to receive a battery at your feet and keep 1,260 cents in credit.

```sh
cargo run --quiet --locked -- --npc-info NPC_evac_shelter_survivor
cargo run --quiet --locked -- --faction-info hells_raiders
cargo run --quiet --locked -- --mission-info MISSION_LEARN_ABOUT_CATTAIL_JELLY
cargo run --quiet --locked -- --campaign --replay 'ws"s1."b4' --save trade-v029.json
cargo run --quiet --locked -- --load trade-v029.json --replay '.'
cargo run --quiet --locked -- --campaign --replay '"f.y[]"g.'
cargo run --quiet --locked -- --campaign --replay 'ws"f."t."d1."v.'
cargo run --quiet --locked -- --campaign --skill survival:2 --replay '"a.2222236669888888887778877882233333333333333333333333333333332233322222222144478888"c.'
```

Use **F** to ask a survivor to follow you. A nearby follower can travel between floors and regions. Press **G** to stand guard or **T** to settle.
Use **D** to donate a serving or **V** to send a resident to forage for camp supplies.
The last example returns 20 cattail stalks from the river and the borrowed bag. The survivor teaches you the recipe and gives you seven portions of jelly.

## Change stance and resume a job

Press **_** for movement options. Use **U** to stand, **C** to crouch or **L** to go prone. Lower stances are slower and quieter.
Choose a numpad direction, then **G** to climb or **V** to vault. Use **F** to push furniture or **B** to pull.
Your load and swimming skill determine whether you sink. Lighten the load and use **_S** to surface before you run out of air.

Build for up to ten minutes at a time. Press **|>** to resume or **|-** to abandon the job. Use **+>** and **+X** for crafting.
If an attack or a nearby threat interrupts you, return to the same spot with the tools and materials. Components are spent on completion.

```sh
cargo run --quiet --locked -- --campaign --replay '_c_6' --save movement-v030.json
cargo run --quiet --locked -- --load movement-v030.json --replay 'ld_u'
cargo run --quiet --locked -- --campaign --skill fabrication:2 --replay 'aeddva|1b/constr_chair..' --save chair-v030.json
cargo run --quiet --locked -- --load chair-v030.json --replay '|>|>|1'
cargo run --quiet --locked -- --campaign --seed 42 --season-days 14 --start-day 18 --skill fabrication:2 --replay-file crates/crt/data/settlement-week.keys --save farm-v030.json
cargo run --quiet --locked -- --load farm-v030.json --replay '|6'
```

The final two commands explore the shelter basement with a companion, build a chair, defend a garden and spend a week tending it on seed 42.
The saved garden holds three zucchini. `--replay-file` reads multiple lines of UTF-8 keystrokes and preserves spaces inside searches.

## Drive and service a vehicle

Stand beside a `V` on the map and press **$**. Press **B** to board, **E** to start the engine and **L** to toggle the headlights.
Drive with **W/S** for forward or reverse, **A/D** to steer by 45 degrees, and **.** to coast. On the vehicle's drive screen the arrow keys do the same as **WASD**.
Press **5** to brake, then **$E** to stop the engine and **$B** to get out. Nearby followers board if there is a free seat.

In the vehicle menu, use **O** to stow cargo and **T** to retrieve it. Use **F** to refuel, **C** to charge a portable cell or **U** to power the vehicle from a cell.
Turn off the lights and engine and get out before working. Use **M** to repair or **X** to remove a part. Use **I** to choose a mount and **/** to enter a part ID.

```sh
cargo run --quiet --locked -- --vehicle-info bicycle_electric
cargo run --quiet --locked -- --vehicle-part-info horn_bicycle
cargo run --quiet --locked -- --vehicle-group-info FUNERAL
cargo run --quiet --locked -- --campaign --replay 'aeddvawssssssssssssss1aaa$x3.$i1/horn_bicycle..'
cargo run --quiet --locked -- --campaign --replay 'aeddvawssssssssssssss1aaa$o1.$l$b$ew' --save bike-v031.json
cargo run --quiet --locked -- --load bike-v031.json --replay '5$e$b$t1.'
cargo run --quiet --locked -- --campaign --seed 4 --strength 20 --dexterity 20 --melee 10 --replay-file crates/crt/data/road-trip.keys --save road-v031.json
cargo run --quiet --locked -- --load road-v031.json --replay '5s5$e$b$t1.'
```

The first three commands inspect a model, a part and a spawn group. The next three reinstall a bicycle horn, save a moving bike with bandages on board, then brake and recover the bandages.
The last two take a companion west by car and reverse back home. Keep single quotes around the keys to protect `$` from shell expansion.

## Escape a grab and learn a martial art

Press **@** during a campaign to open tactics. **V** lists visible enemies and the time until their next special attacks.
When grabbed, attack toward the holder or try **@G** to break free. An attempt takes time even if it fails.
Inside the item list, **@** still throws an item.

A **%** on the map marks a corpse. Stand beside it, choose **@C** and press **X** to pulp it and prevent revival.
With a butchering tool in your inventory, press **B** to harvest meat, bones, hides or organs.
Read a carried manual with **@M**, select a style with **@S** and a technique with **@T**. Choose a row by number and confirm with Enter or **.**.

```sh
cargo run --quiet --locked -- --campaign --replay 'aeddvag>>@v1' --save grab-v032.json
cargo run --quiet --locked -- --load grab-v032.json --replay 'g'
cargo run --quiet --locked -- --campaign --replay 'aeddvag>>>>>>>@c' --save corpse-v032.json
cargo run --quiet --locked -- --load corpse-v032.json --replay 'x'
cargo run --quiet --locked -- --campaign --melee 5 --shelter-item manual_boxing --replay 'w@m.@s2.@t2.'
```

The first example saves while inspecting the attacker, then resumes to break the grab. The second selects a body and prevents its revival.
The final command reads a chapter of a boxing manual and selects the cross. Eligible counters trigger automatically.

## Install an implant and learn a spell

Press **0** in a campaign. **V** shows mutations and **B** lists installed bionics.
Choose a row with **J/K** or a number, then press Enter or **.** to act. Switch pages with **[** and **]**.

- Start with `--augmentation-kit`. Install the flashlight with **I**, choose a battery with **F**, enter `*4` to transfer four charges and switch on the lamp under **B**.
- Pick up the mutagen and purifier from the shelf north of the shelter entrance. Drink each with **D**. Purifying removes the acquired mutation and leaves two empty flasks.
- Start with `--magical-nights`. Read a book with **M** and cast with **S**. Cycle through visible targets with **,** and **;** to check mana and casting time.

```sh
cargo run --quiet --locked -- --campaign --augmentation-kit --replay '0i.0f*4' --save implant-v033.json
cargo run --quiet --locked -- --load implant-v033.json --replay '.0b2.'
cargo run --quiet --locked -- --campaign --augmentation-kit --replay 'w0d.0d.'
cargo run --quiet --locked -- --campaign --magical-nights --replay 'w0m.saeddvag>0s;' --save magic-v033.json
cargo run --quiet --locked -- --load magic-v033.json --replay '.0s;.0s;.'
cargo run --quiet --locked -- --campaign --freeform --profession bionic_worker --trait QUICK --replay '0b2'
```

The first example saves while entering the charge count. After resuming and switching on the lamp you have 3,992 J left.
Move north into the light to study. The magic example saves while aiming a newly learned magic missile. The first two casts fail. The third deals 9 damage and raises the spell to level 1. The bionic worker in the final example starts with two 250 kJ storage implants.

## Bring a BN survivor and load mods

Generate the sample saves used throughout this guide once from the repository root. Python 3 creates a new `demo` directory and refuses to overwrite an existing path.

```sh
python3 crates/scripts/demo-worlds.py demo
```

These small examples only include the map sections needed for each scene. Warnings about missing submaps or starting at full health are expected. To use your own character, substitute a BN `.sav` in save format 29 or 30 for `demo/player.sav`.
Check the name, time, attributes, equipment and warnings with `--character-info` first.
Omit `--site hospital` to start in the shelter. From then on the CRT save is enough to resume or restart with **R**.

```sh
cargo run --quiet --locked -- --import-bn demo/player.sav --character-info
cargo run --quiet --locked -- --import-bn demo/player.sav --site hospital --replay '' --save survivor-v035.json
cargo run --quiet --locked -- --load survivor-v035.json --replay '.r'
cargo run --quiet --locked -- --list-mods
cargo run --quiet --locked -- --mod-info aftershock
cargo run --quiet --locked -- --mods aftershock --recipe-info afs_titanium_vest
cargo run --quiet --locked -- --mods Only_Wildlife --campaign --replay '.' --save wildlife-v035.json
cargo run --quiet --locked -- --load wildlife-v035.json --replay ''
```

Pass comma-separated data mods to `--mods`. Dependencies load first. Include older entries with `--include-obsolete`.
The save records the mod list and data fingerprints. If you set `--mods-dir`, supply that directory again on load.

A BN import uses the mods in the `mods.json` of its world, in that order. Pass `--mods` to choose another list; CRT then says how it differs.
Scripts stay off until you name their mods in `--lua-mods`. If mods are not installed, CRT names them and stops. Put them in `data/mods`, or leave them out with `--mods`. `--mods-dir` replaces `data/mods`, so its directory must be next to `data/json` and hold every mod, including `bn`.
In a BN world that you first import with 0.209.0 or later, bodies on the ground keep their kind and rot, and can rise when their time comes. Lit explosives go off after the time they have left, but gas, fire and flash grenades do not go off. Abilities up to 100 are accepted. BN zones and mood entries come along.
CRT lists mod options that have no effect yet on stderr when it starts or resumes. The tile window does not show this list.

The optional Lua 5.4 build needs a C compiler. Use `--lua-mods` only for scripts you trust. Repeat that approval on each launch.
In this SpeedyDex example, a survivor with dexterity 14 takes one step east for 93 moves.

```sh
cargo run --quiet --locked --features lua -- --campaign --dexterity 14 --lua-mods speedydex --replay d --save speed-v035.json
cargo run --quiet --locked --features lua -- --load speed-v035.json --lua-mods speedydex --replay ''
```

## Visit a mission site and report back

Choose a shelter resident with `--quest-giver`. If the first job needs a person or place, the destination appears east of the valley at `(1,0)`.
An explicit `--site` takes priority. Press **"** for dialogue. Use **A** to accept, **I** to speak to the contact or **C** to report back. Confirm with **.**.

```sh
cargo run --quiet --locked -- --mission-info MISSION_ISHERWOOD_BARRY_1
cargo run --quiet --locked -- --campaign --quest-giver isherwood_barry --replay '"a.aeddvag>>>>>>>>d' --save dairy-v036.json
cargo run --quiet --locked -- --load dairy-v036.json --replay 'a77@g447474411222222222222222112222222214447888"c.'
cargo run --quiet --locked -- --campaign --quest-giver isherwood_carlos --shelter-item anvil --replay '"a."c."m'
```

The second command accepts Barry’s job and saves on arrival at the west side of the dairy. On the way back, use **@ G** to break a zombie’s grip.
Report to Barry for 20,000¢. The last example delivers an anvil to Carlos and shows his second request.

## Geomagnetic storms and skill experience

These examples run two scripts together. Approve only mods you trust.
With seed 155 a geomagnetic storm charges an implant by 5,000 J every five minutes. The save holds 5,000 J. Wait five more minutes to reach 10,000 J.

```sh
cargo run --quiet --locked --features lua -- --campaign --augmentation-kit --start-day 105 --start-hour 0 --seed 155 --lua-mods weather_variants,skills_through_kills --save storm-v038.json --replay '~2%]'
cargo run --quiet --locked --features lua -- --load storm-v038.json --lua-mods weather_variants,skills_through_kills --replay '%~2'
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods npc_lua_hook_test --replay '1"m'
```

With `skills_through_kills`, defeating enemies earns XP. Press **% ]** to see skills, move with **J/K**, check the price
and press **Y** or **.** to buy one level. The last command picks the first dialogue option in the NPC mod and talks to the resident.

## Practice spells and aim an area effect

Stand in the light and press **0 M** to learn from a book. For a known spell, choose a practice duration or stop at the next level.
Press **0 S** and cycle targets with **,** or **;**. For ground spells move the aim point with **H/L/U/N**.
Check the failure chance, mana, health and materials before pressing **.**.
In a new campaign, walls stop area spells and each hit deals 90% to 110% of the damage. The page counts the allies in the area and warns you when you stand in it.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --shelter-item pyro --replay 'w0m3.0m3.0sl' --save fire-v039.json
cargo run --quiet --locked -- --load fire-v039.json --replay '.'
cargo run --quiet --locked -- --campaign --magical-nights --shelter-item druid_spellbook --replay 'w0m2.saeddvag>0s;.0s;.0s;.'
```

The first example learns and practices Burning Hands, then saves while aiming east. The last one deals 7 damage and slows the enemy for 84 seconds with grasping vegetation.

## Assemble a folding bicycle

Bring a frame and tools, then press **$ N**. Choose the frame, point at clear level ground with **W/A/S/D** and confirm with **.**.
Extend the chassis with **$ H** and fit parts with **$ I**. To switch parts, press **/** and enter the part ID.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --profession mechanic --skill fabrication:2 --replay-file crates/crt/data/folding-bike.keys --save bike-v040.json
```

On seed 42 the mechanic salvages an existing bike, crafts two folding frames and assembles an eight-part bicycle.
The replay folds it with **$ Z**, unfolds it with **$ V**, rides it and saves after dismounting. Remove cargo and turn off the lights and engine before folding.

## Operate on implants and refuel

Start with `--surgery-kit` to find an Autodoc, a couch, anesthetic and ethanol north of the shelter spawn.
Press **0 I** to select an implant or **0 X** to select one for removal. Check the odds and anesthetic cost before pressing **.**.

```sh
cargo run --quiet --locked -- --campaign --surgery-kit --replay '0i' --save surgery-v041.json
cargo run --quiet --locked -- --load surgery-v041.json --replay '.0x'
cargo run --quiet --locked -- --campaign --surgery-kit --replay 'w0f3*2.'
```

The first example gives the flashlight implant a 20% chance of an uncomplicated operation. Resuming uses 84 doses of anesthetic and leaves a power-related fault.
The last example uses **0 F** to convert two units of ethanol to 24,000 J. With a cable implant, press **0 G** near a powered grid charger.

## Train against Lua robots and use hair trimmers

Add `--lua-training` to place two training robots beside the shelter.
Wait one turn, save and then wait again. Each robot keeps its own attack cooldown. Lua messages from your previous session are not printed again.

```sh
cargo run --quiet --locked --features lua -- --campaign --lua-mods lua_special_attack_demo --lua-training --replay '.' --save robots-v043.json
cargo run --quiet --locked --features lua -- --load robots-v043.json --lua-mods lua_special_attack_demo --replay '.'
```

Approve `change_hairstyle` and carry a `survivor_hairtrimmer` or `elec_hairtrimmer`. Press **0 H** to select the tool,
then **1** for a hairstyle or **2** for a color. Select a numbered option and confirm with **.**. An attack can interrupt the work after the new appearance takes effect.

## Start at a named BN assignment

Use `--quest-id` to select a mission and its giver. The first command saves just before you accept a software retrieval job.
Resume and press **.** to start the assignment. One USB drive appears at your feet.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_SOFTWARE --replay '"a' --save usb-v044.json
cargo run --quiet --locked -- --load usb-v044.json --replay '.'
```

Press **" m** to inspect the objective. Pick up the drive and follow `quest_route` east to the site.
Use **" e .** beside the marked terminal to write the file, then return to the quest giver and press **" c .**. A different blank drive will not complete the assignment.

## Escape the hospital and check for pursuers

Start at the hospital with seed 42. Walk west twice to reach the valley. Wait three turns and save.
Check `tactics.pursuers` for the number of enemies approaching from other areas. After seven more turns a pursuer from the hospital reaches the valley.

```sh
cargo run --quiet --locked -- --campaign --site hospital --seed 42 --replay 'aa...' --save pursuit-v045.json
cargo run --quiet --locked -- --load pursuit-v045.json --replay '.......'
```

If grabbed, use **@ G** to break free before moving on. Some martial techniques disarm or stun an opponent, or strike several targets at once.

## Continue in a BN neighborhood

To load your own world, close BN and point the command at the character file inside that world. Preview the coordinates, surrounding terrain and warnings with `--character-info`.
`--import-bn-world` reads up to 64 connected 120×120 areas. It follows walkable borders and saved stairs or ladders. Save outside the BN world directory.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/world/#Q1JUIEV4cGxvcmVy.sav' --character-info
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/world/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save neighborhood-v046.json
cargo run --quiet --locked -- --load neighborhood-v046.json --replay '.'
```

For file-based worlds, omit `--features bn-sqlite`. After import you can resume with your CRT save and the same game data.
Use **M** to inspect the neighborhood and **R** to return to the time of import. Check the warnings for missing maps or unsupported items.

## Inspect a returning survivor's abilities

Add `--magical-nights` on import if the character used Magical Nights.
Read `progress` and `warnings` in the preview to see which abilities carry over.

```sh
cargo run --quiet --locked -- --import-bn demo/powers.sav --magical-nights --character-info
cargo run --quiet --locked -- --import-bn demo/powers.sav --magical-nights --replay '' --save powers-v047.json
cargo run --quiet --locked -- --load powers-v047.json --replay '..'
```

Check `powers` for mutations, active implants and energy, spell experience and mana.
Learned recipes appear under `learned_recipes`. Active devices can consume energy while you wait.

## Descend to the third level of an ice lab

Follow the northern stairs in the seed 0 lab and save on level −2. Press **[** to descend once more and **]** to come back.

```sh
cargo run --quiet --locked -- --campaign --scenario lab_chal --seed 0 --start-location sloc_ice_lab_stairs --replay 'wuwwwwwwwwwwwwwwwwww[' --save ice-v048.json
cargo run --quiet --locked -- --load ice-v048.json --replay 'nnnsnnnssnnnndd[' --save cold-v048.json
cargo run --quiet --locked -- --load cold-v048.json --replay ']'
```

As `region.z` changes from −2 to −3, the temperature drops from −27°C to −32°C. You return to the southeast stairs on level −2.
Sound travels through open stairs, and nearby enemies can follow.

## Save while choosing a Lua class

Only allow scripts you trust. This example selects `rpg_system` from the older mods and saves at the class picker.
The second command grants permission again and chooses the first class, Warrior.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.1.' --save class-v049.json
cargo run --quiet --locked --features lua -- --load class-v049.json --lua-mods rpg_system --replay '1.'
```

Look for `RPG_WARRIOR` under `lua_rpg.class`. The entries in `lua_messages` come from the scripts that ran during this launch.
With other mods, press **0** and then **U** to check which devices you carry.

## Cross the Alpha mutation threshold

`--mutation-kit` supplies a syringe and 26 tubes. Use **0 D** to select a dose and **.** to inject it.
In the seed 42 campaign, take three Alpha doses, then save with the fourth tube selected.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --mutation-kit --replay '0d.0d.0d.0d' --save alpha-v050.json
cargo run --quiet --locked -- --load alpha-v050.json --replay '.0dk'
```

After the fourth injection, `powers.progression.threshold` shows tier 1 of `ALPHA`. **0 D K** selects the purifier.
Empty tubes remain in your inventory.

## Spin a web and check the next upkeep cost

Use **0 A** to turn on `WEB_WEAVER` and **~ 1** to wait one minute. `powers_menu.upkeep_in` is measured in moves.
In this example 4,000 moves correspond to 40 seconds.

```sh
cargo run --quiet --locked -- --campaign --mutation-kit --active-mutation WEB_WEAVER --replay '0a.~10a' --save web-v051.json
cargo run --quiet --locked -- --load web-v051.json --replay '0~10a'
```

After another minute, thirst rises from 8 to 16. The next upkeep is 80 seconds away. Press **.** to turn the ability off.

## Check the effects of a boxing stance

Read the boxing manual and choose boxing under **@ S**. The first command saves after entering the second row in **@ T**.

```sh
cargo run --quiet --locked -- --campaign --melee 5 --shelter-item manual_boxing --replay 'w@m.@s2.@t2' --save cross-v052.json
cargo run --quiet --locked -- --load cross-v052.json --replay '.'
```

The first result lists one passive effect in `tactics.buffs`. Confirm the cross with **.** after reloading. Both results show 60,100 elapsed moves.

## Remove one unwanted mutation

`--smart-purifier` gives you a single smart purifier. Inject the alpha serum, then select the second entry, `WEAKSTOMACH`, under **0 Y**. Save before injecting it. In live play **P** saves and **Esc** cancels the selection. Older replays using `0p` still work.

```sh
cargo run --quiet --locked -- --campaign --mutation-kit --smart-purifier --replay '0d.0y2' --save select-v053.json
cargo run --quiet --locked -- --load select-v053.json --replay '.'
```

Confirm with **.** after reloading. You keep `QUICK` and two empty syringes. The two injections cost a total of 498 moves on seed 42.

## Choose how to strike with a quarterstaff

Wield the staff and open **@ W** to choose between automatic selection and attacks at different ranges. The first command saves with the third entry pending.

```sh
cargo run --quiet --locked -- --campaign --shelter-item q_staff --replay 'w;12e@w3' --save staff-v054.json
cargo run --quiet --locked -- --load staff-v054.json --replay '.'
```

Confirm with **.** and check `equipment.weapon_attacks.selected` for `BASH_REACH`. Choosing an attack takes no time. Use **@ W 1 .** to return to automatic selection.

## Check a saved fire and its smoke

In the test world, fire and smoke share a square two steps north and one step east.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/station/#Q1JUIEV4cGxvcmVy.sav' --replay 'w' --save smoke-v055.json
cargo run --quiet --locked -- --load smoke-v055.json --replay 'wd'
```

Read intensity in `fields` and age in `field_ages`. The test square has intensity 2 fire and intensity 1 smoke. The imported battery holds 734 kJ. `bn_import.world.stored_kj` shows the starting total. `grid.stored_kj` only counts batteries connected to your current location.

## Take the stairs in a saved BN world

Use a BN save with your survivor standing on stairs and the destination floor already saved. Descend with **[**, save below ground, then return with **]**.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/stairs/#Q1JUIEV4cGxvcmVy.sav' --replay '[' --save stairs-v056.json
cargo run --quiet --locked -- --load stairs-v056.json --replay ']'
```

In the test world the lower landing is one square east of the entrance. Check `bn_import.current_position` for `[2401,2400,-1]` below ground and `[2400,2400,0]` after returning.

## Summon a cat from a scroll

Pick up the scroll on the north shelf and study it with **0 M**. On seed 42 the first two casts fail. The first command saves just before the third attempt.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --shelter-item spell_scroll_summon_cats --replay 'w0m.0s.0s.0s' --save cat-v057.json
cargo run --quiet --locked -- --load cat-v057.json --replay '.'
```

Press **.** after reloading to summon one friendly cat with 735 mana left. Check `powers.magic.arcana.summons` for the cat's identity and expiration time.

## Navigate with isometric tiles

```sh
cargo run --release --locked --features graphics -- --graphics --campaign --seed 42
```

From the default tileset, press **F6** three times to select `HitButton_iso`. East is up and right, south is down and right.
Click once to preview a route, then click the same destination again to move. **F5** switches between a fixed camera and following the survivor. Preferences persist across sessions.

## Inspect and disarm a nailboard

The test save has a visible nailboard immediately east of the survivor. Use **| 6** to inspect the square and **Y** to prepare the disarm action.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/trap/test.sav' --seed 8 --replay '|6y' --save disarm-v059.json
cargo run --quiet --locked -- --load disarm-v059.json --replay '.'
```

Preparing the action takes no time. Confirm with **.** to spend 100 moves and recover one nailboard. Check `traps.last` for the outcome and the number of items recovered.

## Measure radiation on the ground and on your survivor

Open the weather panel with **#**. Press **G** to scan the ground, **S** for your body and belongings, and **B** to use an implanted dosimeter. Press **#** to close the panel.

```sh
cargo run --quiet --locked -- --campaign --profession hazmat_unit --hazard fd_nuke_gas:2 --replay '..'
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/radiation/#Q1JUIEV4cGxvcmVy.sav' --replay '#g' --save meter-v060.json
cargo run --quiet --locked -- --load meter-v060.json --replay 'sb#'
```

The first example exposes a hazmat responder to radioactive gas. The next two commands use a BN survivor with a handheld meter and an implanted dosimeter. The weather panel stays open when you reload.

## Run an implanted generator

Use **0 F** to move seven charges from the battery in `--implant-kit`, then switch the generator on with **0 B**. Stored power is still 0 J at this point.

```sh
cargo run --quiet --locked -- --campaign --implant-kit --replay '0f*7.0b.' --save implant-v061.json
cargo run --quiet --locked -- --load implant-v061.json --replay '...0b'
```

Reload and wait three seconds. The first second warms up the generator. The next two produce 2,000 J and leave five charges of fuel.

## Check injury timers after importing a survivor

The first command reports the initial state. The second waits once and reports the resulting state.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/wounds/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save wounds-v062.json
cargo run --quiet --locked -- --load wounds-v062.json --replay '.'
```

Check `injuries.parts.arm_l.bleed_seconds` for the time left on a bleeding left arm. The injured survivor in this example starts on the ground and spends two seconds. The timer drops from 123 to 121.

## Compare a quiet hour with a gunshot

Pass `--wandering-hordes` when starting a new campaign to let groups outside the active region follow sounds. The option is off by default.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --wandering-hordes --ranged-kit glock_19 --replay '~3'
cargo run --quiet --locked -- --campaign --seed 42 --wandering-hordes --ranged-kit glock_19 --replay ':*6.~3' --save noise-v063.json
cargo run --quiet --locked -- --load noise-v063.json --replay '~3'
```

Wait quietly for one hour, then repeat the experiment on the same seed with a single shot to the east. The second report shows a rumor to the south at `[0,1]` under `hordes`. Reload to wait another hour.

In a new campaign, packs also roam the sewers under cities and the subway under main roads. They follow sounds on their floor and arrive when you are on that floor. The region map does not show them.

## Hand in one of several jobs from a resident

This survivor has a deputy badge, two active jobs and a new offer from the same resident.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/badge/#Q1JUIEV4cGxvcmVy.sav' --replay '."n' --save badge-v064.json
cargo run --quiet --locked -- --load badge-v064.json --replay 'c.'
```

Press **"** to talk and **N** to select the next quest. **C** and **.** hand over the badge and credit the survivor's account. The other active job stays open.

## Crystallize mana and inspect the fatigue effect

Start with `--magical-nights`. Pick up the scroll and learn the spell with **0 M**. The first cast fails in this example. Save just before the second attempt.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --freeform --intelligence 20 --shelter-item spell_scroll_crystallize_mana --replay 'w0m.0s.0s' --save crystal-v065.json
cargo run --quiet --locked -- --load crystal-v065.json --replay '.'
```

Confirm the cast to create one charge of `crystallized_mana`. The entry for `mana_fatigue` in `powers.magic.effects` lasts 60 seconds.

## Follow a circuit across buildings and floors

In `demo/circuit/`, wires connect the building to the west and the floor below.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/circuit/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save grid-v066.json
cargo run --quiet --locked -- --load grid-v066.json --replay '.|w*4'
```

The example reports three connected tiles in `network.members`. Open the wiring menu with **| W** and press `*4` for west to inspect the link. An isolated battery to the north keeps its own balance.

## Check the warmth of winter boots in a blizzard

Pick up the boots and put them on with **; 12 E**. Wait five minutes with **~ 2** and open the weather panel with **#**.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --start-day 95 --start-hour 2 --shelter-item boots_winter --replay 'w;12e~2#' --save boots-v067.json
cargo run --quiet --locked -- --load boots-v067.json --replay '#~2#'
```

Under this roof, the boots keep both feet at 37.96°C while bare hands reach 35.98°C. Wait another five minutes and compare the temperature and wetness of each body part in `exposure.parts`.

## Ride a bicycle onto a nailboard

In this example, `demo/wheel/test.sav` belongs to a BN world with a nailboard one square ahead of the front wheel.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/wheel/test.sav' --seed 8 --replay '$b$ew' --save wheel-v068.json
cargo run --quiet --locked -- --load wheel-v068.json --replay ''
```

Board the bicycle and move east. The wheel drops from 40 HP to zero and the bicycle stops. Reload and inspect `wheel_hit` and `vehicles` for the wheel and its cargo.

## Open sealed milk from a BN save

The sample BN world under `demo/pantry/` contains a rotten apple, bottled milk and sealed milk. Find the instance number of `jar_glass_sealed` in the first report. This survivor carries it as number 11.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/pantry/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save milk-v069.json
cargo run --quiet --locked -- --load milk-v069.json --replay '.;11!'
```

Drink one serving. The sealed jar becomes a regular glass jar. Both the jar and the remaining serving retain their own instance numbers.

## Check when a capoeira sweep is available

Take the manual, put the knife away and learn capoeira. Moving unlocks a sweep kick for 300 moves. This example saves after entering the technique number.

```sh
cargo run --quiet --locked -- --campaign --freeform --skill unarmed:5 --shelter-item manual_capoeira --replay 'w;21e@m.@s2.s@t3' --save sweep-v070.json
cargo run --quiet --locked -- --load sweep-v070.json --replay '....' --save wait-v070.json
cargo run --quiet --locked -- --load wait-v070.json --replay 'w@t'
```

Confirm the selection and wait three times. The effect expires but the selection remains. Take another step and open **@ T** to see the sweep become available again.

## Place a teleport anchor

List only the mods you want to authorize with `--lua-mods`. This example allows teleportation and resurrection. Use **0 U** to select the first anchor on the adjacent shelf. Reload to place it on your square.

```sh
cargo run --quiet --locked --features lua -- --campaign --seed 42 --lua-mods teleportation_tech,resurrection_tech --shelter-item teleporter_anchor_undeployed --replay '0u1' --save anchor-v071.json
cargo run --quiet --locked --features lua -- --load anchor-v071.json --lua-mods teleportation_tech,resurrection_tech --replay '.'
```

A controller can find the anchor from another visited region or floor. By default a station gains one unit per hour and accepts grid power in 1,000 kJ increments on the same overmap tile. Its charge must exceed the travel distance.

## Inspect the Scout's promotion requirements

The original `rpg_system` mod is marked obsolete. Open the interface with **0 U**, choose Scout and return to Manage Class.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.1.4.0u1.1.' --save scout-v072.json
cargo run --quiet --locked --features lua -- --load scout-v072.json --lua-mods rpg_system --replay '1.'
```

Inspect the requirements for Ranger and Craftsman. The starting level is too low for Ranger, so this attempt takes no time. The third entry abandons the class and weakens the survivor for 72 hours.

## Place and recover a nailboard

Pick up both nailboards from the shelf to the north. Use **| 2 O** to prepare a trap to the south and **J** to select the second board.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --shelter-item board_trap --replay 'w|2oj' --save board-v073.json
cargo run --quiet --locked -- --load board-v073.json --replay '.|2y.'
```

Confirm with **.** and disarm with **| 2 Y .**. After 350 moves, the recovered board is on the square to the south. Press **5** in the placement or disarm menu to target your own square.

## Let the survivor pick a capoeira technique

After reading the manual and moving, select the automatic row with **@ T K**. Confirm with **.** and approach the enemy.

```sh
cargo run --quiet --locked -- --campaign --freeform --skill unarmed:5 --shelter-item manual_capoeira --replay 'w;21e@m.@s2.s@tk' --save auto-v074.json
cargo run --quiet --locked -- --load auto-v074.json --replay '.g>>'
```

After the attack, look under `combat_report.attacks` for the technique used. Return to basic attacks with **@ T 1 .** to disable automatic selection.

## Check corrosion after standing in acid

Wait one turn on a pool of acid and press **#** to open the weather panel. Both feet have two seconds of corrosion left.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --hazard fd_acid:1 --replay '.#' --save acid-v075.json
cargo run --quiet --locked -- --load acid-v075.json --replay '#.#'
```

On resuming, close the panel with **#**, wait once and reopen it. Both feet now show three seconds. The command line reports exposure under `field_exposure` and the remaining time per body part under `corrosion`.

## Release a friendly manhack

This example uses a BN survivor carrying a manhack hatch with room to deploy it to the east. Open the deployment menu with **| 6 O** and save.

```sh
cargo run --quiet --locked --features bn-sqlite,lua -- --import-bn-world 'demo/hatch/test.sav' --seed 8 --lua-mods bn --replay '|6o' --save hatch-v076.json
cargo run --quiet --locked --features lua -- --load hatch-v076.json --lua-mods bn --replay '.d'
```

On resuming, press **.** to deploy the hatch and **D** to step east. The hatch disappears and a friendly manhack appears on a nearby empty square. Only use `--lua-mods bn` with trusted data. Reopening the save requires the same approval.

## Compare mana before and after leaving the Mage class

Enable magic with `--magical-nights` and choose Mage in the `rpg_system` class menu. The `powers.magic` report shows 1,000 mana out of 2,000.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --magical-nights --lua-mods rpg_system --replay '0u1.1.2.' --save mage-v077.json
cargo run --quiet --locked --features lua -- --load mage-v077.json --lua-mods rpg_system --replay '0u1.1.3.'
```

Abandon the class after loading. Current and maximum mana both drop to 600. Changing to a class with a larger reserve leaves the current mana unchanged until it regenerates.

## Choose a trait and reset the list

Start with one trait slot and gain another every five levels. Open the interface with **0 U** and select row 8, `Efficient Metabolism`.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.2.8.' --save trait-v078.json
cargo run --quiet --locked --features lua -- --load trait-v078.json --lua-mods rpg_system --replay '0u1.2.28.'
```

After loading, row 28 resets all traits. The slot is available again and `damaged_soul` lasts for 72 hours. Browsing and failed selections take no time.

## Change the teleporter's charging rates

Open the controller with **0 U**. Choose option 6, then the hourly charge rate. This example saves just before choosing a multiplier.

```sh
cargo run --quiet --locked --features lua -- --campaign --seed 42 --lua-mods teleportation_tech --shelter-item teleporter_controller --replay '0u1.6.1.' --save rates-v079.json
cargo run --quiet --locked --features lua -- --load rates-v079.json --lua-mods teleportation_tech --replay '3.0u1.6.2.2.0u1.5.'
```

After loading, double the passive rate and halve the grid price. Option 5 now reports two charges an hour and 500 kJ per charge. Use **J** and **K** to read the guide and **.** to close it. Option 4 recovers a station or anchor on the same overmap tile.

## Store an apple in a winter shelter

Start in winter, wait five minutes and search nearby items for an apple.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --start-day 105 --replay '~2,/apple.' --save cold-v080.json
cargo run --quiet --locked -- --load cold-v080.json --replay '!'
```

Apple 16 in `item_instances` is at −19 °C. Its `food.temperature.rot_per_hour` is zero and the remaining time is `null` while spoilage is paused. Press **!** after loading to eat it. The stomach now contains 95 kcal.

## Adjust RPG level scaling

Open the device with **0 U** and choose Adjust Level Scaling under Help. The first command saves the menu with 100% checked.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.3.2.' --save scale-v081.json
cargo run --quiet --locked --features lua -- --load scale-v081.json --lua-mods rpg_system --replay '2.0u1.3.2.' --save half-v081.json
cargo run --quiet --locked --features lua -- --load half-v081.json --lua-mods rpg_system --replay '1.'
```

After loading, set the bonus to 50%. The check mark moves to the second row and `lua_rpg.level_scaling` becomes 50. Load again and set it to 0%. Each change costs 100 moves. The survivor keeps their experience, class and traits.

## Draw water and purify a bottle

On seed 24, drink one serving from bottle 58, then refill it at the pump to the west. Press **F** on the homestead panel to check the contamination risk and time before drawing water.

```sh
cargo run --quiet --locked -- --campaign --seed 24 --shelter-item pur_tablets --replay 'aeddvawssssssssssssss;58!|4f.;58' --save pump-v082.json
cargo run --quiet --locked -- --load pump-v082.json --replay 'y' --save clean-v082.json
```

The first command saves with the bottle selected. It holds two servings of water with poison level 4. After loading, **Y** in the item panel spends one tablet from pack 12 and 207 moves. Liquid 59 is now 500 ml of clean water. You can also boil raw water with the `water_clean` recipe.

## Resume a repair and recover cloth

Select a nearby item with **,** or a carried item with **;**, then press **M** to repair it. The first example saves when a threat interrupts work on bat 2. Resume at the same site with the same bat and kit.

```sh
cargo run --quiet --locked -- --campaign --weapon-wear always --replay 'aeddva ssssssswwwwww;2m' --save bench-v083.json
cargo run --quiet --locked -- --load bench-v083.json --replay ';2m;2m;2m'
cargo run --quiet --locked -- --campaign --replay '+/loincloth..' --save cloth-v083.json
cargo run --quiet --locked -- --load cloth-v083.json --replay ',100z'
```

The first interval spends 94 of the 1,000 moves. Three more intervals finish one attempt. The kit drops from 50 to 45 charges, the bat stays at damage 2 and the splinter stays in the workshop. The next example crafts item 100, listed under `craft_report.produced`. Dismantle it with **Z** to recover four rags with fresh IDs.

## Escape a web

Start on an intensity 3 web with seed 9. Press **.** for one escape attempt, then open tactics with **@** and save.

```sh
cargo run --quiet --locked -- --campaign --seed 9 --hazard fd_web:3 --replay '.@' --save silk-v084.json
cargo run --quiet --locked -- --load silk-v084.json --replay 'g'
```

The web disappears from the ground and reduces speed by 30. After spending 143 moves the survivor is still trapped. Resume and press **G** to break free on the same square at 286 moves.

## Import a blinded survivor caught in a web

The generated `demo/effects/test.sav` contains a survivor and a zombie caught in webs. The survivor starts with 200 moves of blindness left.

```sh
cargo run --quiet --locked -- --import-bn-world 'demo/effects/test.sav' --seed 9 --replay '' --save effects-v085.json
cargo run --quiet --locked -- --load effects-v085.json --replay '.' --save blink-v085.json
cargo run --quiet --locked -- --load blink-v085.json --replay '.'
```

Wait once to escape the web with 46 moves of blindness left. Reload and wait again to regain sight without moving. The adjacent zombie is still trapped. Press **@** to check the remaining blindness and invisibility timers.

## Load apples into a food truck

Start from the generated `demo/food_truck/test.sav`. Open the vehicle panel with **$** and switch on the freezer with **K**. Press **O** to select an item, then **<** or **>** to choose a compartment.

```sh
cargo run --quiet --locked -- --import-bn-world 'demo/food_truck/test.sav' --seed 42 --replay '$k$o1>>' --save cooler-v086.json
cargo run --quiet --locked -- --load cooler-v086.json --replay '.~2$t' --save cargo-v086.json
cargo run --quiet --locked -- --load cargo-v086.json --replay 'gk$y'
```

The first command saves with the second compartment selected. Resume, stow the apple, wait five minutes and press **T** to inspect the cargo. The apple in the basket has aged by 171 seconds. The refrigerated apple has aged by 62 seconds. The frozen apples have not aged. The last command uses **G** to go back, then **K** and **Y** to switch off the freezer and fridge.

## Fit one garment

Press **,** or **;** and select a garment by number. **M** first mends damage, then adjusts the fit if possible, then attempts to reinforce the fabric.

```sh
cargo run --quiet --locked -- --campaign --seed 61 --shelter-item loincloth --replay ',12' --save sewing-v087.json
cargo run --quiet --locked -- --load sewing-v087.json --replay 'm' --save fitted-v087.json
cargo run --quiet --locked -- --load fitted-v087.json --replay ''
```

On seed 61 the survivor uses one rag and one charge of thread to fit garment 12. Garment 13 keeps its original size. Newly crafted adjustable clothing normally fits already, so an undamaged piece can be reinforced immediately.

## Block a hit with a riot shield

In a new campaign, press **;** and select a worn shield to see the chance of intercepting a projectile aimed at the torso or a leg. Use **[** or **]** to switch arms. Press **?** after a hit to inspect the damage and wear.

The first command picks up two riot shields at the shelter and equips number 12. The next three use the generated `demo/shield/test.sav` to take three blows from a zombie.

```sh
cargo run --quiet --locked -- --campaign --shelter-item shield_riot --seed 42 --replay 'w;12e;12'
cargo run --quiet --locked -- --import-bn-world 'demo/shield/test.sav' --seed 42 --weapon-wear always --replay '.' --save shield-v088.json
cargo run --quiet --locked -- --load shield-v088.json --replay ';4e.' --save parry-v088.json
cargo run --quiet --locked -- --load parry-v088.json --replay '.'
```

Shield 1 starts on the right arm with two points of wear. It stops all five points of the first torso hit. Trying to wield the two-handed club in slot 4 before the next blow fails without spending time. The third blow breaks the shield. The spare in slot 3 stays intact.

## Check on a webbed companion

Press **"** to select a resident or **@** to inspect threats. The panel shows how badly a resident is entangled. Wait nearby until your companion breaks free. A trapped follower spends movement trying to escape and can still strike an adjacent enemy.

```sh
cargo run --quiet --locked -- --import-bn-world demo/residents/test.sav --seed 2 --replay '..' --save neighbor-v093.json
cargo run --quiet --locked -- --load neighbor-v093.json --replay '..'
```

On seed 2 the follower remains caught in a level 3 web after two waits, breaks free on the third and takes one step east on the fourth. The guard beside the follower is immune.

## Switch a single fridge

Press **$ J** in a vehicle, type a cooler's row number and press **.** to switch it. **Y** operates all fridges together and **K** operates all freezers together.

```sh
cargo run --quiet --locked -- --import-bn-world demo/coolers/test.sav --seed 42 --replay '$j3' --save truck-v090.json
cargo run --quiet --locked -- --load truck-v090.json --replay '.$j1.~2$j'
```

Save with the third cooler selected. On resuming, switch it on, switch the first one off and wait five minutes. Parts 8 and 10 in the zero-based JSON list are running. The battery has 77,320 J left.

## Resize clothing for a tiny survivor

Use the generated `demo/tailor.sav`.

Press **;**, choose the worn hoodie numbered 14 and press **M**. The first repair fits the hoodie and the second makes it smaller.

```sh
cargo run --quiet --locked -- --import-bn demo/tailor.sav --seed 388 --replay ';14m' --save tailor-v091.json
cargo run --quiet --locked -- --load tailor-v091.json --replay ';14m'
```

Encumbrance drops from 24 to 12 and then 6. Each step takes 1,000 moves and one use of the sewing kit. The second repair reports `downsized`.

## Check freshness after cooking

Cook meat at the shelter. Save after ten minutes, then use **+ >** to finish the last five minutes.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --replay '+/meat_cooked..' --save kitchen-v092.json
cargo run --quiet --locked -- --load kitchen-v092.json --replay '+>'
```

In `item_instances`, the remaining raw meat numbered 35 has 279 seconds of rot. The cooked meat numbered 100 has 558. Cooked meat lasts twice as long, so both have used the same fraction of their shelf life.

## Check a corpse for decay and revival

On seed 42, kill a decayed zombie and press **@ C** to list nearby bodies. Press **X** beside the corpse to pulp it and stop it from rising.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --replay 'aeddvag>>>>>>>@c' --save body-v093.json
cargo run --quiet --locked -- --load body-v093.json --replay 'x..@c'
```

The first report gives a revival deadline under `tactics.corpses[0].revive_at`. After loading, pulp the corpse and wait twice. The deadline is now `null` and `age_seconds` shows one second of rot at room temperature. The rate depends on the temperature of the tile holding the body.

## Mount a sight on a pistol

Press **;**, type the number of the attachment and press **G**. To remove it, choose the wielded gun, press **G** to open its parts list, select the sight and press **G** again.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit glock_19 --shelter-item red_dot_sight --replay ':w;12g' --save optics-v094.json
cargo run --quiet --locked -- --load optics-v094.json --replay ';14g12g'
cargo run --quiet --locked -- --ranged --item-info red_dot_sight
```

Fitting sight 12 to pistol 14 reduces sight dispersion from 30 to 26. After loading, remove the sight to return to 30. Magazine 15 still holds all 15 rounds.

## Take an antiparasitic and an antibiotic

The survivor has a bite on the left arm, a tapeworm and food poisoning. Climb one floor with **]** and select antiparasitic tablets numbered 2. Save before taking a dose.

```sh
cargo run --quiet --locked -- --import-bn-world demo/illness/test.sav --seed 42 --replay '];2' --save clinic-v095.json
cargo run --quiet --locked -- --load clinic-v095.json --replay '!;3![i'
```

Resume and press **!** to take one tablet. Take a strong antibiotic from pack 3, return downstairs and press **I** to check your condition. One dose remains in each pack. The tapeworm is gone and food poisoning has 16 seconds left.

## Deliver bandages to Uyen and accept the next job

Generate the sample BN saves, then talk to Uyen. The first command saves just before you confirm the hand-in.

```sh
cargo run --quiet --locked -- --import-bn-world demo/followup/test.sav --seed 42 --replay '"c' --save uyen-v096.json
cargo run --quiet --locked -- --load uyen-v096.json --replay '."na.'
cargo run --quiet --locked -- --mission-info MISSION_REFUGEE_Uyen_2
```

Press **.** to deliver the bandages and talk to Uyen again. Press **N** to select the new job, then **A** and **.** to accept it. The original job keeps its ID of 7. Refugee happiness rises from 5 to 6.

## Switch to kicks while holding a staff

Open styles with **@S**. With seed 42, wield staff 12, select its second attack and switch to kicks.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --shelter-item q_staff --replay 'w;12e@w2.@s2.@w' --save kicks-v097.json
cargo run --quiet --locked -- --load kicks-v097.json --replay 's1.'
```

Adjacent attack damage drops from 10 to 3. Resume and clear the style to return to 10. The staff stays in your hands and retains the attack you picked.

## Ride a horse through a web

Use **_6M** to mount the horse to the east, then ride east one tile. Save with the horse caught in a web.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mounts/test.sav --seed 42 --replay '_6md' --save ride-v098.json
cargo run --quiet --locked -- --load ride-v098.json --replay '@gd_2d'
```

Press **@G** to break free and ride one more tile. Dismount to the south with **_2D**. The horse stays at (51,48) and you stand at (51,49). The trip takes 1.96 seconds.

## Deliver an inhaler and collect the reward

Press **"** to talk to the resident, then **A** and **.** to accept the job. The first command saves it there.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_INHALER --shelter-item inhaler --replay '"a.' --save inhaler-v099.json
cargo run --quiet --locked -- --load inhaler-v099.json --replay '"c.' --save inhaler-v099.json
```

Talk to the resident again and press **C** and **.** to hand over the inhaler. The resident resumes investigating noises and you have 150,000 cents of trading credit. You can collect this reward only once.

## Brace a rifle on a bipod

In the **;** menu select bipod 12 and press **G** to install it. Save with the loaded rifle in hand.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit ar15 --shelter-item bipod --replay ':w;12g' --save bipod-v100.json
cargo run --quiet --locked -- --load bipod-v100.json --replay '_l'
```

Resume and press **_L** to go prone. The bipod is now braced. Predicted recoil per shot drops from 750 to 250. All 30 rounds of .223 remain in the magazine.

## Check paralysis before the antitoxin wears off

Go upstairs with **]**, then press **@E** to see active effects. Save while selecting the third entry.

```sh
cargo run --quiet --locked -- --import-bn-world demo/modifiers/test.sav --seed 42 --replay ']@e3' --save poison-v101.json
cargo run --quiet --locked -- --load poison-v101.json --replay '@..[@e'
```

The antitoxin reduces the speed penalty from paralytic poison from 30 to 18. Resume, close the list, wait twice and go downstairs. Once the antitoxin wears off and the adrenaline rush ends, speed drops from 102 to 60 and carrying capacity falls from 53 kg to 37 kg.

## Treat four parasites and eat an apple

The survivor in this example carries four kinds of parasites. Wait one turn for thirst to rise from 30 to 31. Press **;2** to select the antiparasitic medicine, then save.

```sh
cargo run --quiet --locked -- --import-bn-world demo/parasites/test.sav --seed 42 --replay '.;2' --save parasites-v102.json
cargo run --quiet --locked -- --load parasites-v102.json --replay '!;3!'
```

Resume and press **!** to take one dose. All four parasites clear and pain reaches 42. Eat apple 3 to put 95 kcal in your stomach.

## Select a Taekwondo technique while holding a knife

Save the following two lines as `fighter.sav`.

```text
# version 30
{"turn":43200,"player":{"name":"Fighter","stamina":8000,"abs_pos":[2,2,0],"str_max":10,"dex_max":10,"int_max":8,"per_max":8,"skills":{"unarmed":5,"melee":6},"weapon":{"typeid":"knife_combat"},"martial_arts_data":{"ma_styles":["style_taekwondo"],"style_selected":"style_taekwondo"}}}
```

Press **@T** and choose option 2 to disarm. Resume and press **.** to confirm.

```sh
cargo run --quiet --locked -- --import-bn fighter.sav --seed 42 --replay '@t2' --save disarm-v103.json
cargo run --quiet --locked -- --load disarm-v103.json --replay '.'
```

Selecting the technique costs no time. A Taekwondo strike counts as unarmed even while you hold a combat knife. If the technique triggers against an armed target, the target drops its weapon.

## Feed and saddle a horse

Face the horse to the east with cattle fodder and tack in your pack. Feed it with **_6T**, put the saddle on with **_6H** and mount with **_6M**. Dismount to the south and save with the horse to your north selected.

```sh
cargo run --quiet --locked -- --import-bn-world demo/taming/test.sav --seed 42 --replay '_6t_6h_6m_2d_8' --save taming-v104.json
cargo run --quiet --locked -- --load taming-v104.json --replay 'h_8h_8m'
```

Resume, press **H** to remove the saddle, then **_8H** to put the same saddle back on. Mount again with **_8M**. You can ride again without another meal.

## Save a bank destination and start an escort

The first campaign asks you to reach the bank. Wait once and save. Reload to see the bank east of the valley at `(1,0)`. The shelter resident still has a separate job to offer.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_HEIST_DRIVER --replay '.' --save bank-v105.json
cargo run --quiet --locked -- --load bank-v105.json --replay ''
cargo run --quiet --locked -- --campaign --quest-id MISSION_REACH_FEMA_CAMP --replay '"a.' --save fema-v105.json
```

The last command starts a new campaign. Press **"** to talk and **A** then **.** to accept the escort. The resident follows you. The route east leads to the FEMA camp entrance and then a farm.

## Check when smoke causes a cough

The first second is covered by a cough suppressant. Wait with **.** and press **@E** to inspect the remaining time and possible symptoms. Save with the list open.

```sh
cargo run --quiet --locked -- --import-bn-world demo/symptoms/test.sav --seed 36 --replay '.@e' --save smoke-v106.json
cargo run --quiet --locked -- --load smoke-v106.json --replay '@.'
```

Resume, close the list with **@** and wait with **.** again. On this seed, the explorer coughs during the last second of smoke exposure and loses stamina. Coughing adds 0.8 seconds, bringing elapsed time to 2.8 seconds.

## Save while aiming a four-round burst

Reload with **:** and aim with **\***. Select a point to the east. Press **M** to switch firing modes and **+** to steady your aim, then save.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit m4a1 --replay ':*dm+' --save aim-v107.json
cargo run --quiet --locked -- --load aim-v107.json --replay '.'
```

Resume and press **.** to fire. The M4A1 fires four rounds and has 26 left. Check `ranged_report.burst` for the requested and actual shot counts and hits.

## Accept the prototype recovery job

Press **"** to talk and **A** then **.** to accept the robot factory intercom's job. Check the field to the east and save.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_ROBOFAC_INTERCOM_1 --replay '"a.' --save prototype-v108.json
cargo run --quiet --locked -- --load prototype-v108.json --replay ''
```

Defeat the prototype at the scene to recover its I/O recorder. Pick up the recorder and take it back to the issuer to finish the job.

## Ride Daisy into town

Run `python3 crates/scripts/demo-worlds.py demo` first. Bring the clay back with Eddie. Fit Daisy's saddle near the eastern exit, mount her and cross into town.

```sh
cargo run --quiet --locked -- --import-bn demo/rider.sav --quest-id MISSION_ISHERWOOD_EDDIE_3 --seed 42 --replay '"a."f.adg>>>>>>>>"c._8h_8msd' --save rider-v109.json
cargo run --quiet --locked -- --load rider-v109.json --replay a
```

Load the save and press **A** to ride her back into the valley.

## Fire again after a mechanical failure

With seed 899 the first burst stops before the M4A1 fires. Check `gun_event.failure` for `mechanical` and the magazine for all 30 rounds.

```sh
cargo run --quiet --locked -- --campaign --seed 899 --ranged-kit m4a1 --replay ':*dm+.' --save jam-v110.json
cargo run --quiet --locked -- --load jam-v110.json --replay '*d.'
```

Resume and try again. This time four rounds fire and 26 remain.

## Accept the flight recorder assignment

Accept the job to receive one black box at your feet. Check the route through the lab and save.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_BLACK_BOX_TRANSCRIPT --replay '"a.' --save recorder-v111.json
cargo run --quiet --locked -- --load recorder-v111.json --replay ''
```

At the lab put one box on the blue scanner. Stand beside the console within two squares of the scanner. Press **"** then **E** to inspect it and **.** to try the analysis.

## Inspect maintenance options after firing

Fire four rounds, find the M4A1 in your inventory and press **L** to open the maintenance menu.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit m4a1 --replay ':*dm+.;/m4a1.l' --save service-v112.json
cargo run --quiet --locked -- --load service-v112.json --replay ''
```

Choose a method with **W/S**. Use **A/D** to inspect skills, tools and materials. Check `equipment.ranged.maintenance` for the time and availability of each method.

## Take the office and bank route

Accept the request for accounting records and inspect the route to the east.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_RECORD_ACCOUNTING --seed 42 --replay '"a.' --save office-v113.json
cargo run --quiet --locked -- --load office-v113.json --replay ''
```

Find `record_accounting` in the office and give it to the issuer. You earn 140,000 in trade credit and receive the bank deposit box offer.

## Ask the ranch foreman for a prospectus

Accept the Free Merchants' third job. The ranch and the shelter garage appear in order on the route.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_FREE_MERCHANTS_EVAC_3 --replay '"a.' --save ranch-v114.json
cargo run --quiet --locked -- --load ranch-v114.json --replay ''
```

Beside the foreman open the conversation with **"** and press **I** then **.** to ask for the prospectus. Pick it up and return it to the merchant.

## Find a microcentrifuge

Accept the doctor's request and check the first three destinations on the route.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_SCIENCE_REP_1 --replay '"a.' --save supply-v115.json
cargo run --quiet --locked -- --load supply-v115.json --replay ''
```

Find the scavenger near five open crates in the field. In the conversation menu press **+** to persuade or **H** to intimidate and confirm with **.**. You can also press **B** to buy the instrument.

## Join the Necropolis expedition

Start as a soldier, accept the representative's request and save the route to the east.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --profession soldier --freeform --quest-id MISSION_OLD_GUARD_REP_5 --replay '"a.' --save necropolis-v116.json
cargo run --quiet --locked -- --load necropolis-v116.json --replay ''
```

Find the captain on the second basement level. Press **"** then **I** and confirm with **.** to request clearance. Soldiers and federal agents can identify themselves. A marshal must wear the badge.

## Pick up the security passes

Accept the scientist's request. Three identity cards appear at your feet. Save and reopen the campaign.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_TCL_CLEANUP_1 --replay '"a.' --save security-v117.json
cargo run --quiet --locked -- --load security-v117.json --replay ''
```

Take the cards to the laboratory east of the shelter. Descend to the security area and find the assigned target.

## Check the hospital assignment

Accept the doctor's request. Check the two issued items and the location of the hospital to the east.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_GET_ZOMBIE_BLOOD_ANAL --replay '"a.' --save hospital-v118.json
cargo run --quiet --locked -- --load hospital-v118.json --replay ''
```

At the hospital press **"** then **E** to open the field menu. After completing the console objective, return the USB drive with the record to the doctor.

## Recover the convoy recording

Accept the intercom assignment and check the road and headquarters to the east. Pick up the issued kit and data card at your feet.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_ROBOFAC_INTERCOM_2 --replay '"a.' --save convoy-v119.json
cargo run --quiet --locked -- --load convoy-v119.json --replay ''
```

Look for three wrecked vehicles on the road. Stand on the body, press **"** then **E** and select a card with **J/K**. Each press of **.** records up to ten minutes. Switching cards partway through starts a new recording.

## Retrieve the photonics template

Take the next job after the convoy or start directly with this intercom request.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_ROBOFAC_INTERCOM_3 --replay '"a.' --save tower-v120.json
cargo run --quiet --locked -- --load tower-v120.json --replay ''
```

Search the collapsed tower to the east. At the stairs press **[** to descend to B1. Pick up the template, return upstairs with **]** and report at the intercom. This unlocks the doors and powers the elevator controls at headquarters.

## Reach B10 of the physics laboratory

Take the fourth intercom request. Enter the research complex through the subway station east of the valley.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_ROBOFAC_INTERCOM_4 --replay '"a.' --save epsilon-v121.json
cargo run --quiet --locked -- --load epsilon-v121.json --replay ''
```

On B2 and B4 stand next to a fire door console and press **|**, the direction, **Z** and **.**. On B6 step on a pressure plate to reveal the second elevator. Recover the document on B10 and report at the intercom.

## Check suppressor wear

Load the M4A1, pick up suppressor 12 in the shelter and attach it. Reopen the save and fire one shot east.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit m4a1 --shelter-item bottle_suppressor --replay ':w;12g' --save wear-v122.json
cargo run --quiet --locked -- --load wear-v122.json --replay '*d.'
cargo run --quiet --locked -- --ranged --item-info filter_suppressor
```

At seed 42 the suppressor breaks on the first shot. The magazine still holds 29 rounds. Look for the broken part's number in `gun_event.attachment`.

## Save before negotiating with the scavenger

Accept the doctor's request and reach the scavenger with a combat knife in hand. The replay stops after **H** selects the intimidation attempt.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_SCIENCE_REP_1 --shelter-item knife_combat --replay-file crates/docs/supply-drop.keys --save talk-v123.json
cargo run --quiet --locked -- --load talk-v123.json --replay '.'
```

Press **.** on resume to confirm the attempt. You receive one microcentrifuge. Strength 20 gives a base score of 40 and the knife adds 5 points.

## Return to a remembered staircase

Descend into the shelter and walk behind the wall. Open the map with **M**, press **G** to select the stairs you saw earlier and save.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --replay 'y[dddddssssmg' --save stairs-v124.json
cargo run --quiet --locked -- --load stairs-v124.json --replay 'm>]'
```

On resume close the map with **M**, walk to the stairs with **>** and ascend with **]**. The guide clears on arrival.

## Explore the security wing

Accept the doctor's request for classified documents and locate the logistics center.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_SCIENCE_REP_5 --replay '"a.' --save rooms-v125.json
cargo run --quiet --locked -- --load rooms-v125.json --replay ''
```

At seed 42 the cells are on B1 and the kennels are on B2. If you find an armory on another seed, stand beside its console and press **|**, the direction, **Z** and **.** to unlock the door.

## Report a hunt completed in BN

Load the survivor with `--import-bn-world` from a world that includes `master.gsav` and the giver’s map. Check the reward and follow-up for the Jabberwock hunt with this command.

```sh
cargo run --quiet --locked -- --mission-info MISSION_KILL_JABBERWOCK
```

Stand beside the giver, press **"** to talk and **M** to review the job. Press **C** and **.** to report the kill. You receive 200,000 in credit and an offer to kill 100 zombies. The original assignment and the completed step must match the giver.

## Open and close the ranch garage

Accept the third Free Merchants job and deliver the ranch prospectus. Walk east along the southern road and north to the foreman at (89, 182). Pick up prospectus #166, return it to the merchant, then use the inside winch at the refugee center and save.

```sh
cargo run --quiet --locked -- --campaign --rules 0.209.0 --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_FREE_MERCHANTS_EVAC_3 --replay-file crates/docs/refugee-gate.keys --save gate-v127.json
cargo run --quiet --locked -- --load gate-v127.json --replay '88|6g.'
```

After resuming, press **8** twice to step outside, then press **|**, **6**, **G** and **.** to turn the other winch. Both winches operate the same ten-square gate. Check that the opening is clear of companions and cargo.

This key file was written for the rules of 0.209.0, so the first command names them with `--rules`. A newer fight can end differently and leave the keys out of step.

## Check where a mission starts

This command starts the fourth intercom request at seed 42, accepts it and reopens the checkpoint in memory. Your save slots stay unchanged.

```sh
cargo run --quiet --locked -- --audit-mission MISSION_ROBOFAC_INTERCOM_4 --seed 42
```

Find the mission ID in `missions` and check `route` and `resumed`. The physics lab has a ground floor and levels B1, B2, B3, B4, B6 and B10. Use `--audit-missions --seed 42` to check campaign setup and restoration for every entry.

## Ride the elevator at Hub 01

Check the route for the third intercom request. The collapsed tower is one area east and the headquarters is in the next area.

```sh
cargo run --quiet --locked -- --audit-mission MISSION_ROBOFAC_INTERCOM_3 --seed 42
```

Recover the photonics template and hand it in at the intercom. At headquarters, stand on the elevator floor beside a powered control panel. Press **[** to descend or **]** to ascend. The elevator stops at B2, B3, B4, B6 and B7. Recruited guards can follow you back to the surface.

## Resume a BN hunt and deliver a file

Create the examples once with `python3 crates/scripts/demo-worlds.py demo`. In the first world, report a completed hunt. In the second, collect a file from the assigned workstation.

```sh
cargo run --quiet --locked -- --import-bn-world demo/hunt/test.sav --seed 42 --replay '"m' --save hunt-v130.json
cargo run --quiet --locked -- --load hunt-v130.json --replay 'c.'
cargo run --quiet --locked -- --import-bn-world demo/workstation/test.sav --seed 42 --replay '"e.' --save usb-v130.json
cargo run --quiet --locked -- --load usb-v130.json --replay '"c.'
```

Reporting the hunt earns 200,000 in credit. In the second example, **"**, **E** and **.** copy the file for assignment 7 onto your USB drive. Handing it in earns 80,000 in credit and removes the file. You keep the drive.

## Retrieve a file from the next area

In `demo/border`, cross into the eastern area, download a file and save. On the way back, walk 61 squares west and hand it to the giver.

```sh
cargo run --quiet --locked -- --import-bn-world demo/border/test.sav --seed 42 --replay 'g>d"e.' --save border-v131.json
cargo run --quiet --locked -- --load border-v131.json --replay 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"c.'
```

The starting position is `[2339,2400,0]`. Check `bn_import.current_position` for `[2400,2400,0]` after crossing. At ground level, **G** and **>** guide you to a border. Press the direction once more to cross. Underground the guide leads to stairs.

## Deliver two files to the doctor

The USB drive in `demo/doctor` already contains the requested program and blood analysis. Hand in the program, then press **"** and **N** to select the next offer and save.

```sh
cargo run --quiet --locked -- --import-bn-world demo/doctor/test.sav --seed 42 --replay '"c."n' --save doctor-v132.json
cargo run --quiet --locked -- --load doctor-v132.json --replay 'a."nc.'
```

The original assignment is 7 and the new one is 51. Resume, press **A** and **.** to accept, then hand in the analysis. Your credit increases from 80,000 to 330,000. Your inventory now holds the original USB drive, another drive and the blood collection tube from the doctor.

## Cross a saved border on horseback or by e-bike

On the surface, saddle the horse and ride east. On B1, drive an electric bicycle across the border with River on the second seat.

```sh
cargo run --quiet --locked -- --import-bn-world demo/horse_border/test.sav --seed 42 --replay '_6h_6mg>d' --save horse-v133.json
cargo run --quiet --locked -- --load horse-v133.json --replay 'a'
cargo run --quiet --locked -- --import-bn-world demo/bike_border/test.sav --seed 42 --replay '$b$ewwww............5' --save bike-v133.json
cargo run --quiet --locked -- --load bike-v133.json --replay '5s'
```

After loading, press **A** to take one mounted step west. On the bicycle, press **5** to brake and **S** to reverse. River and the cargo stay on board. The battery drops from 234 kJ to 231 kJ.

## Check a mission chain and deliver a trade agreement

Look under `missions` for the ranch foreman’s `chain`. It runs from job 1 through job 17. The radio assignment automatically adds a trip back to base, `MISSION_ROBOFAC_MERC_1_RETURN_TO_HUB`.

```sh
cargo run --quiet --locked -- --audit-mission MISSION_RANCH_FOREMAN_1 --seed 42
cargo run --quiet --locked -- --audit-mission MISSION_ROBOFAC_MERC_1_RADIO --seed 42
cargo run --quiet --locked -- --campaign --rules 0.209.0 --seed 42 --quest-id MISSION_SCRAPPER_SET_TRADE_ROUTE --replay-file crates/docs/scrap-trade.keys --save trade-v134.json
```

The final command replays the trip from the scrap trader to the refugee center merchant and back. Check for one entry in `npcs[0].completed` and 10,000 in `credit`. To play it yourself, open the merchant’s dialogue, press **I** and **.**, then pick up the agreement from the floor. Stand next to the scrap trader and press **"**, **C** and **.** to hand it over. These keys also play by the rules of 0.209.0.

## Check fitted clothes on two floors

Create the examples once with `python3 crates/scripts/demo-worlds.py demo`. In `demo/fitted` two different hoodies occupy the same square on separate floors. Press **[** to go down, save there and press **]** to return.

```sh
cargo run --quiet --locked -- --import-bn-world demo/fitted/test.sav --seed 42 --replay '[' --save fitted-v135.json
cargo run --quiet --locked -- --load fitted-v135.json --replay ']'
```

Check `item_instances` for hoodie 2 with size `undersize` downstairs and hoodie 1 with size `oversize` upstairs. In `npc_items` the guard Taylor keeps the same cargo pants, instance 3, with `alterations.fitted` set to true on both floors.

## Resume a ride in progress

In `demo/driver` the bike is already moving at 18 km/h. Save before taking a turn, then brake with **5**. In `demo/passenger` you are in the same seat on a stopped bike. You have no driving controls. Press **$** and **B** to get off.

```sh
cargo run --quiet --locked -- --import-bn-world demo/driver/test.sav --seed 42 --replay '' --save driver-v136.json
cargo run --quiet --locked -- --load driver-v136.json --replay '5'
cargo run --quiet --locked -- --import-bn-world demo/passenger/test.sav --seed 42 --replay '' --save passenger-v136.json
cargo run --quiet --locked -- --load passenger-v136.json --replay '$b'
```

Braking reduces the speed from three tiles per turn to one. The bike moves one tile east with River in the next seat, the same cargo and 250,000 J in the battery. In the second example `passenger_only` disappears when you get off.

## Choose a giver and return from the river

Choose the refugee with `--quest-giver` to collect 20 cattail stalks. The first command replays all 88 keys from acceptance to handover. The second gives a scientist the centrifuge supplied in the shelter and accepts the next assignment.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --skill survival:2 --quest-giver NPC_homeless_survivor --replay-file crates/docs/jelly-return.keys --save jelly-v137.json
cargo run --quiet --locked -- --campaign --seed 42 --shelter-item microcentrifuge --quest-giver science_rep --replay '"a."c."a.' --save scientist-v137.json
```

Look for `cattail_jelly` under `community_recipes` after the river trip. The scientist’s `quest_route` starts with a field and a lab.

## Accept a job without pockets

The survivor in `demo/empty_pockets` has nowhere to carry supplies. Save just before accepting the doctor's assignment, then press **.** to confirm.

```sh
cargo run --quiet --locked -- --import-bn-world demo/empty_pockets/test.sav --seed 42 --replay '"a' --save tube-v138.json
cargo run --quiet --locked -- --load tube-v138.json --replay '.'
```

`load.storage_ml` is zero. In `item_instances` the blood tube and USB drive now share the player's position. In `demo/doctor` a leather jacket holds both items. If the new supplies do not fit, CRT keeps your previous items and sets down the excess supplies. BN can also drop a randomly chosen item you already carried.

## Choose whether to take payment

When you are ready to deliver the inhaler, press **U** to decline payment. The first command saves just before confirmation. Load that file twice. Confirm with **.** on the first run and switch to **C** before confirming on the second.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_INHALER --shelter-item inhaler --seed 42 --replay '"a."u' --save help-v139.json
cargo run --quiet --locked -- --load help-v139.json --replay '.'
cargo run --quiet --locked -- --load help-v139.json --replay 'c.'
```

The resident receives the inhaler and recovers either way. Declining payment leaves you with no credit and shows a trust gain of 9 in `volunteer_opinions`. Choosing **C** gives you 150,000 cents. **U** appears for jobs that offer standard payment. You keep any earlier balance and any items awarded separately.

## Reopen a declined offer

Open the conversation with Carlos and press **O** to decline the offer. Save on his reply. Press **M** to review the job and **A** followed by **.** to accept. After giving him the anvil, speak to him again and use **L** to read his reply about the completed job.

```sh
cargo run --quiet --locked -- --campaign --quest-giver isherwood_carlos --shelter-item anvil --seed 42 --replay '"o' --save reply-v140.json
cargo run --quiet --locked -- --load reply-v140.json --replay 'ma."c."l'
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_INHALER --shelter-item inhaler --seed 42 --replay '"a."u."l' --save helped-v140.json
```

Declining an offer costs no time. Abandoning an active job with **X** records a failure. Scroll with **J/K** and press **M** to inspect the next job. The menus are bilingual. The dialogue uses the language of the loaded BN data.

## Make a false report on a hunt

Talk to the giver after accepting a hunt and before reaching the target. Press **!** to see the chance of success and the cost of getting caught. Press **M** to go back without making a claim. Press **.** or **Enter** to commit. Reopen the conversation and press **L** to read the response.

Run `python3 crates/scripts/demo-worlds.py demo`. The survivor has killed 115 zombies, including 16 before taking the job. That leaves 99 credited kills and a 50% chance of persuading the giver.

```sh
cargo run --quiet --locked -- --import-bn-world demo/unfinished_hunt/test.sav --seed 1 --replay '"!' --save claim-v171.json
cargo run --quiet --locked -- --load claim-v171.json --replay '."l' --save believed-v171.json
cargo run --quiet --locked -- --import-bn-world demo/unfinished_hunt/test.sav --seed 42 --replay '"!."l' --save caught-v171.json
```

The first command saves before the roll. In the second, the giver believes you. Trade credit rises from 97 to 250,097 cents and you gain 5 points of speech practice. The third command uses a different seed. You get caught, keep your 97 cents and gain 7 points of speech practice. Both runs preserve the real kill count. You cannot report the same job again.

## Recruit the tracker at the cabin

Run `python3 crates/scripts/demo-worlds.py demo`. Talk to the hunter and accept the search. A star marks the cabin on the overmap. In this example the hunter is on your left and the new tracker is on your right.

```sh
cargo run --quiet --locked -- --import-bn-world demo/tracker/test.sav --seed 317 --replay '"a."m' --save cabin-v172.json
cargo run --quiet --locked -- --load cabin-v172.json --replay '""]a."c."]c."n' --save recruited-v172.json
```

The first command saves with the cabin marked. The second closes and reopens the conversation, selects the tracker with **]** and accepts the badge job. The tracker joins you immediately. Report the recruitment to the hunter, then give the tracker the one deputy badge you started with. Press **N** in the hunter’s conversation to see the next offer.

## Find the horde master

Run `python3 crates/scripts/demo-worlds.py demo`. The `tracker_road` example adds a road east of the cabin and a forest. Recruit the tracker, deliver the deputy badge and accept the hunter’s next offer. The map shows your current overmap tile beside the forest destination.

```sh
cargo run --quiet --locked -- --import-bn-world demo/tracker_road/test.sav --seed 317 --replay '"a."]a."c."]c."na."nm' --save forest-v173.json
cargo run --quiet --locked -- --import-bn-world demo/horde/test.sav --seed 317 --replay 'd"m' --save decoy-v173.json
cargo run --quiet --locked -- --load decoy-v173.json --replay '"s"mc.' --save reported-v173.json
```

The first command marks (111, 100) while you are at (100, 100). The last two commands use a separate example in the forest. Two wounded monsters share the name `Demonic Soul`. Kill the decoy to the east and open the journal. It still shows 0/1. The last command closes the journal, kills the assigned target to the south and reports back.

## Hunt wolves and rescue animals

Run `python3 crates/scripts/demo-worlds.py demo`. All three examples start next to the person who gave you the job. The first command opens the journal beside four wolves. The target is one wolf. The second closes the journal, attacks the wolf to the east, reports the kill and selects the next job.

```sh
cargo run --quiet --locked -- --import-bn-world demo/wolves/test.sav --seed 317 --replay '"m' --save wolves-v174.json
cargo run --quiet --locked -- --load wolves-v174.json --replay '"d"mc."n' --save saddle-v174.json
cargo run --quiet --locked -- --import-bn-world demo/cats/test.sav --seed 317 --replay '"mc.' --save cats-v174.json
cargo run --quiet --locked -- --import-bn-world demo/dog/test.sav --seed 317 --replay '"mu.' --save dog-v174.json
```

The third command reports the living cats to Claire for her herbal remedies journal. The last reports the rescued dog and declines payment. You keep the whistle. The death of a tagged rescue animal fails the job even if another animal of the same kind is nearby.

## Bring a cat back to Claire

Run `python3 crates/scripts/demo-worlds.py demo`. Claire gives you a chicken cage when you accept her request. The first command walks to the cabin. One cat escapes the first attempt. The second attempt catches the cat to the southeast, then saves. The second takes it back to Claire, releases it and reports the rescue.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_road/test.sav --seed 42 --replay-file crates/docs/retry-cat.keys --save cage-v175.json
cargo run --quiet --locked -- --load cage-v175.json --replay-file crates/docs/bring-cat.keys --save claire-v175.json
cargo run --quiet --locked -- --import-bn-world demo/wolves_road/test.sav --seed 42 --replay '"a."m' --save pack-v175.json
```

Five cats stay in the cabin and one appears beside Claire. To catch one yourself, stand beside it, press **"** to open the conversation, select **E** and confirm with **Enter**. If it escapes, try again. Use the same keys to release the cat before reporting back. The last command starts a separate example and accepts Jesse’s first hunt to reveal the forest coordinates.

## Find a mission target in town

Run `python3 crates/scripts/demo-worlds.py demo`. Each example opens the conversation with **"**, accepts the request with **A** and **Enter**, then shows the objective with **"** and **M**.

```sh
cargo run --quiet --locked -- --import-bn-world demo/city_dog/test.sav --seed 42 --replay '"a."m' --save dog-v176.json
cargo run --quiet --locked -- --import-bn-world demo/city_mother/test.sav --seed 42 --replay '"a."m' --save mother-v176.json
cargo run --quiet --locked -- --import-bn-world demo/city_center/test.sav --seed 42 --replay '"a."m' --save center-v176.json
```

The dog rescue gives you a whistle. The request to find a missing mother shows her name, Mavis on seed 42. Both jobs point to `[116, 100, 0]`. The third example has no saved house in the selected town, so the marker points to the center at `[113, 100, 0]`.

## Lead the lost dog home

Run `python3 crates/scripts/demo-worlds.py demo`. The first command accepts the rescue, walks to the house and waits for the dog to come closer. It opens the inventory with **;**, selects whistle **2** and presses **A** to stop the dog chasing enemies before saving.

```sh
cargo run --quiet --locked -- --import-bn-world demo/city_dog/test.sav --seed 42 --replay-file crates/docs/find-dog.keys --save dog-trip-v177.json
cargo run --quiet --locked -- --load dog-trip-v177.json --replay-file crates/docs/lead-dog.keys --save dog-home-v177.json
```

The second command leads the same dog across three area boundaries and reports back to the keeper. The dog follows when it sees you. Blowing the whistle costs no time. Blow it again to let the dog attack. If it falls behind or cannot move at a crossing, go back and wait for it.

## Resume an assigned cat rescue

Run `python3 crates/scripts/demo-worlds.py demo`. Claire has already given you a chicken cage. There is one cat at the cabin. The first command walks 273 squares east and 10 south, catches that cat and saves.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_assigned/test.sav --seed 42 --replay-file crates/docs/cage-cat.keys --save cat-v178.json
cargo run --quiet --locked -- --load cat-v178.json --replay-file crates/docs/bring-cat.keys --save claire-v178.json
```

The second command takes the cat north and west, releases it and reports back. Claire gives you a book of herbal remedies. You keep the cage. If you drop it on the way, pick up the same cage to continue.

## Watch a puppy grow at midnight

Run `python3 crates/scripts/demo-worlds.py demo`. Start one second before midnight with two well-fed puppies, each with 3 HP. Both are friendly. Only the second is a pet.

```sh
cargo run --quiet --locked -- --import-bn-world demo/puppies/test.sav --seed 42 --replay '' --save pup-v179.json
cargo run --quiet --locked -- --load pup-v179.json --replay . --save dog-v179.json
```

The first command saves without advancing time. The second waits one turn. The pet becomes an adult dog with 11 HP. The other puppy stays a puppy. Compare `id`, `hp` and `evolution` for the two entries in `monsters`.

## Bring home a cat already in its cage

Run `python3 crates/scripts/demo-worlds.py demo`. Claire’s cat is already inside a chicken cage. Save outside the cabin, then take the cat back to Claire.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_caged/test.sav --seed 42 --replay '' --save held-v180.json
cargo run --quiet --locked -- --load held-v180.json --replay-file crates/docs/bring-cat.keys --save home-v180.json
```

In the first report, look for `caged_cat` on item 2 in `item_instances`. The cat has 12 HP. The loaded cage weighs 4.25 kg. In the second report the cat is beside Claire and the empty cage weighs 250 g. The cage takes up the same space either way.

## Choose where to release the cat

Run `python3 crates/scripts/demo-worlds.py demo`. The first command returns from the cabin and tries to release the cat to the west. Claire occupies that square, so the cat stays in its cage.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_caged/test.sav --seed 42 --replay-file crates/docs/blocked-cat.keys --save blocked-v181.json
cargo run --quiet --locked -- --load blocked-v181.json --replay '"el."c.' --save home-v181.json
```

In the second command, `"el.` releases the cat on the empty square to the east. Then `"c.` reports the rescue to Claire. To play by hand, press **"** and **E**. Choose a direction, such as **H** for west, **L** for east or **N** for southeast, then confirm with **Enter**. An escaped cat costs one turn. A blocked release costs no time.

## Blow a dog whistle upstairs

Run `python3 crates/scripts/demo-worlds.py demo`. In the first command, **]** goes upstairs, `;2a` blows the dog whistle and the four dots wait four turns. Both dogs can hear the whistle on the floor below.

```sh
cargo run --quiet --locked -- --import-bn-world demo/dog_stairs/test.sav --seed 42 --replay '];2a....' --save upstairs-v182.json
cargo run --quiet --locked -- --load upstairs-v182.json --replay '["u.'
```

After loading the save, **[** goes downstairs. Both dogs follow you and refrain from attacking first. Use `"u.` to return the lost dog and finish the rescue. If a friendly dog occupies the landing, it steps onto a free neighboring square. If it cannot move aside, you stay put and spend no time.

## Pick a rope and lead a dog

Run `python3 crates/scripts/demo-worlds.py demo`. The first command opens the movement menu with **_**, selects Juniper to the east with **6**, then uses **]** and **J** to attach the second rope. It ties the dog in place with `_6k` and saves.

```sh
cargo run --quiet --locked -- --import-bn-world demo/dog_leash/test.sav --seed 42 --replay '_6]j_6k' --save tied-v183.json
cargo run --quiet --locked -- --load tied-v183.json --replay '_6e_6e_6j'
```

The second command unties and leads Juniper with `_6e`, repeats the keys to stop leading, then recovers the same rope with `_6j`. **K** ties or unties a dog without removing the rope. The other friendly dog has no leash menu because it is not a pet.

## Save while naming a companion

Run `python3 crates/scripts/demo-worlds.py demo`. The first command uses **_**, **6** and **N** to rename the dog to the east. It saves after the first syllable of the new name.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_orders/test.sav --seed 42 --replay '_6n온' --save name-v184.json
cargo run --quiet --locked -- --load name-v184.json --replay '빛._4o'
```

On loading, type the second syllable and press **Enter** to change Cedar’s name to 온빛. Then `_4o` tells only Scout, the drone to the west, to ignore enemies. Repeat the command to resume combat. Use a dog whistle to give the dogs a group order.

## Fit a bag on a dog

Run `python3 crates/scripts/demo-worlds.py demo`. Press **_**, **6** and **A** to open the bag menu for the dog to the east. Use **[** and **]** to cycle through the backpack you are wearing and the bags you carry. The first command saves with the third bag, a purse, selected.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_bag/test.sav --seed 42 --replay '_6a[' --save purse-v185.json
cargo run --quiet --locked -- --load purse-v185.json --replay '._6a.'
```

The second command fits the purse and then removes it. Each action costs 200 moves. The same purse lands at your feet. Emptying a loaded bag first costs another 200 moves. The leash stays on the dog.

## Let a dog carry supplies

Run `python3 crates/scripts/demo-worlds.py demo`. Open the dog’s bag to the east with **_**, **6** and **A**. Use **S** to store an item, **T** to take one or **D** to empty the bag. Cycle with **[** and **]** and confirm with **Enter**.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_stash/test.sav --seed 42 --replay '_6as._6as._6at]' --save stash-v186.json
cargo run --quiet --locked -- --load stash-v186.json --replay '._6as._6ad.'
```

The first command stores a rock and a rope, then saves with the second item selected. The next command retrieves just the rope, puts it back and drops both items at your feet. The bag and the leash stay on the dog.

## Lead a dog upstairs

Run `python3 crates/scripts/demo-worlds.py demo`. The first command goes upstairs with **]** while you hold Cedar’s lead. Wait four turns, move one square west and wait another four turns. Cedar is still downstairs when the game is saved.

```sh
cargo run --quiet --locked -- --import-bn-world demo/led_up/test.sav --seed 42 --replay ']....h....' --save led-v187.json
cargo run --quiet --locked -- --load led-v187.json --replay 'h'
```

After loading, press **H** to move one more square west. Cedar steps onto the upper landing. Try `[hh` in `demo/led_down` to go downstairs. In `demo/led_loose`, let go of the lead with `_6e` before pressing `]hh` and Cedar will stay downstairs.

## Fit armor on a dog

Create the examples with `python3 crates/scripts/demo-worlds.py demo`. Cedar is east of you. Press **_**, **6** and **I** to inspect the armor choices. Press **]** to select the second suit and save before fitting it.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_armor/test.sav --seed 42 --replay '_6i]' --save suit-v188.json
cargo run --quiet --locked -- --load suit-v188.json --replay '.' --save fitted-v188.json
cargo run --quiet --locked -- --load fitted-v188.json --replay '_6i.'
```

On the first reload, **.** fits the leather suit. On the second, `_6i.` removes it and leaves it at Cedar’s feet. The stone in the bag and the leash stay in place. In `demo/pet_burdened` the suit weighs exactly as much as the remaining allowance, so Cedar cannot wear it.

## Feed a pet

Create the examples with `python3 crates/scripts/demo-worlds.py demo`. Enter `_6w` to choose food for Cedar to the east. Press **[** to wrap to the end of the list and select serving 4 of the dog food. The first command saves before you offer it.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_meal/test.sav --seed 42 --replay '_6w[' --save meal-v189.json
cargo run --quiet --locked -- --load meal-v189.json --replay '._6w'
```

Load the game, press **.** to give Cedar the serving and enter `_6w` to check what remains. You still have serving 3 and the cat food. Press **]** and **.** to offer a second helping. Press **N** to decline or **.** to feed Cedar again. Pressing **Esc** while choosing food takes no time.

## Play with a pet

Create the examples with `python3 crates/scripts/demo-worlds.py demo`. Cedar is east of you. Enter `_6y` to invite the dog to play. Press **X** to play for ten seconds and reopen the menu before saving.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_play/test.sav --seed 42 --replay '_6yx_6y' --save play-v190.json
cargo run --quiet --locked -- --load play-v190.json --replay '._6y'
```

Cedar’s bond reaches level 1 during those ten seconds. Morale stays unchanged. Load the game and press **.** to finish the remaining work and earn the morale bonus. Use `_6y.` in `demo/pet_playing` or `demo/pet_paused` to finish an active or interrupted game from a BN save.

## Train a pet

Create the examples with `python3 crates/scripts/demo-worlds.py demo`. Cedar is well fed and stands to the east. Enter `_6+` to check the training requirements. Press **X** to train for up to ten seconds and pause. The first command reopens the training screen and saves at that point.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_train/test.sav --seed 42 --replay '_6+x_6+' --save train-v191.json
cargo run --quiet --locked -- --load train-v191.json --replay '._6+'
```

Press **.** or **Enter** to finish the lesson after loading. Cedar reaches level 1 and keeps 30 HP as the maximum rises to 36. Try `_6+.` in `demo/pet_lesson` to finish a lesson interrupted in BN or in `demo/pet_bonded` to complete a bonded dog’s final level.

## When a horse balks

Create the examples with `python3 crates/scripts/demo-worlds.py demo`. Willow can see an enemy to the east. Press **L** to approach and Willow stops. Press **H** to back away. Use **_** to see which directions Willow refuses and the highest chance of being thrown by any one enemy.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mount_refusal/test.sav --seed 42 --replay 'l' --save balk-v192.json
cargo run --quiet --locked -- --load balk-v192.json --replay 'h'
cargo run --quiet --locked -- --import-bn-world demo/mount_trained/test.sav --seed 42 --replay 'l'
cargo run --quiet --locked -- --import-bn-world demo/mount_spooked/test.sav --seed 42 --replay '.....' --save fall-v192.json
cargo run --quiet --locked -- --load fall-v192.json --replay '.'
```

In the third command, combat training lets Willow step east. The last two commands save after five waits without a saddle, then wait once more. With this seed the rider falls beside the horse and injures their right foot.

## Ride an animal upstairs

Create the examples with `python3 crates/scripts/demo-worlds.py demo`. Press **]** to go up and **[** to come back. Pip, the dog carrying this small survivor, can use stairs. Press **M** to check whether your mount can use the passage.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mount_stairs/test.sav --seed 42 --replay ']' --save ride-v193.json
cargo run --quiet --locked -- --load ride-v193.json --replay '['
cargo run --quiet --locked -- --import-bn-world demo/mount_ladder/test.sav --seed 42 --replay ']['
cargo run --quiet --locked -- --import-bn-world demo/mount_push/test.sav --seed 42 --replay ']n' --save push-v193.json
cargo run --quiet --locked -- --load push-v193.json --replay ']y'
cargo run --quiet --locked -- --import-bn-world demo/mount_aligned/test.sav --seed 42 --replay ']'
```

In the fourth command the upper stairs are one square to the east and a zombie blocks the landing. Press **N** or **Esc** to stay put. Press **]** again and confirm with **Y** to emerge beside the zombie with Pip. The zombie stays on the stairs. In the last example the stairs line up. Press **]** once to emerge beside the zombie.

## Split supplies with a dog

Create the examples with `python3 crates/scripts/demo-worlds.py demo`. Enter `_6am` to choose several items for the dog to the east. Switch rows with **[** and **]**, then type a quantity. **Backspace** erases the last digit. Press **X** or the space bar to select or clear a whole stack.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_multi/test.sav --seed 42 --replay '_6am2]1' --save pack-v194.json
cargo run --quiet --locked -- --load pack-v194.json --replay '2]x.'
cargo run --quiet --locked -- --import-bn-world demo/pet_limited/test.sav --seed 42 --replay '_6am2]x.'
```

The first command selects two bandages and saves after the first digit of the ammunition count. Press **2** to complete **12**, select the rock on the next row and press **.** or **Enter** to pack all three items. In the last example only the bandages fit. The rope stays with you. Press **A** or **Esc** before confirming to return to the bag without moving anything.

## Finish packing a pet bag

Create the examples with `python3 crates/scripts/demo-worlds.py demo`. When BN saved the world, a rock, seven rounds and a rope were still waiting to go into the bag. Press **_** to review the remaining items and move balance. Press **X** for one turn or **Y**, **Enter** or **.** to finish the transfer.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_pending/test.sav --seed 42 --replay '_x_' --save pending-v195.json
cargo run --quiet --locked -- --load pending-v195.json --replay '.'
cargo run --quiet --locked -- --import-bn-world demo/pet_cancel/test.sav --seed 42 --replay '_n'
cargo run --quiet --locked -- --import-bn-world demo/pet_spill/test.sav --seed 42 --replay '_y'
```

The first command moves just the rock and saves with the list open. Finishing the transfer leaves you with 43 rounds. **Esc** closes the list and keeps the task. The third command uses **N** to cancel it. In the last example the bag is already full, so the remaining items land on the dog’s square.

## Fight on horseback

Create the examples with `python3 crates/scripts/demo-worlds.py demo`. While riding Willow, press **L** to attack the zombie to the east. Open the combat log with **?** and save. On loading the save, close the log and attack again.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mount_strike/test.sav --seed 42 --replay 'l?' --save strike-v196.json
cargo run --quiet --locked -- --load strike-v196.json --replay '?l'
cargo run --quiet --locked -- --import-bn-world demo/mount_guard/test.sav --seed 42 --replay '.?'
cargo run --quiet --locked -- --import-bn-world demo/foot_guard/test.sav --seed 42 --replay '.?'
```

The zombie drops from 80 HP to 73 and then to 61. Willow stays in place with 90 HP. The last two commands let the same enemy attack you on horseback and on foot. Its attack roll is 35. You roll 20 on horseback and take 11 damage. On foot you roll 40 and dodge. Press **_** to see how riding affects your dodge and when the change takes effect.

## Push a companion one tile away

Run `python3 crates/scripts/demo-worlds.py demo` to create the examples. Press **_** and **6** to select Cedar to the east.
Press **>** to push the dog one tile east. Your survivor stays in place.

```sh
cargo run --quiet --locked -- --import-bn-world demo/push_dog/test.sav --seed 42 --replay '_6' --save push-v197.json
cargo run --quiet --locked -- --load push-v197.json --replay '>'
cargo run --quiet --locked -- --import-bn-world demo/push_wall/test.sav --seed 42 --replay '_6>'
```

In the last example a wall stops Cedar. Both attempts cost your survivor 30 moves.
In `push_occupied`, a second dog blocks the way. In `push_tied`, the dog keeps its rope.
Try `_3>` in `push_drone` to push a friendly drone southeast.
Dogs avoid fire and electrical sparks even when pushed. Sparks in a BN save work without a spell pack. Fresh intensity-one sparks fade after two seconds. You can then push the dog onto the cleared floor.

## When an enemy aims at your horse

In `horse_melee` and `horse_acid`, two giant slugs target your horse. Wait with **.** and press **?** to compare **Aimed at** with the defender to the right of the arrow.
In `horse_melee` the first blow reaches you and the second costs the horse 1 HP.
In `horse_acid`, compare the shot path, target size and shot error. A missed glob can still leave a pool of acid.
In `horse_sap`, the biollante’s sap passes one hulk and slows the hulk beside your horse. A boomer in `horse_bile` sprays along the whole line.

```sh
cargo run --quiet --locked -- --import-bn-world demo/horse_melee/test.sav --seed 42 --replay '.' --save horse-v199.json
cargo run --quiet --locked -- --load horse-v199.json --replay '.?'
cargo run --quiet --locked -- --import-bn-world demo/horse_acid/test.sav --seed 42 --replay '..?'
cargo run --quiet --locked -- --import-bn-world demo/horse_sap/test.sav --seed 42 --replay '.?'
cargo run --quiet --locked -- --import-bn-world demo/horse_bile/test.sav --seed 42 --replay '.?'
```

## Milk and shear a sheep

In `milk`, press **_** and **6** to select the sheep to the east. Press **,** to milk it and **[** or **]** to choose a container.
Work for ten seconds with **X** or finish with **.**. Press **_** to return to a job in progress, then continue or cancel with **N**.
This example puts two portions of raw milk in the second bottle and leaves three with the sheep.

```sh
cargo run --quiet --locked -- --import-bn-world demo/milk/test.sav --seed 42 --replay '_6,]x' --save milk-v199.json
cargo run --quiet --locked -- --load milk-v199.json --replay '_.'
cargo run --quiet --locked -- --import-bn-world demo/shear/test.sav --seed 42 --replay '_x_.'
```

To start shearing, select the sheep and press **X** and **.**. The last command resumes a job started in BN.
The electric shears go from 75 to 50 charges and 22 wool staples land at your feet. Wait a season for regrowth. You cannot start shearing in winter.
A temporary tie comes off when work ends. A rope you attached yourself stays in place.

To milk without a bottle, open **_**, **6**, **,**. Press **E** to drink one serving or **G** to pour.
Choose a square with **1–9** (**5** for your feet). The initial amount is the whole yield. Press **]** twice to select two servings, then **.** to confirm.
You can save at the amount prompt. **Esc** returns to the bottle list. Cancelling work with **N** leaves the milk with the sheep.
Milk poured on the floor forms a puddle you cannot pick up. A bathtub holds the milk as a liquid instead.

```sh
cargo run --quiet --locked -- --import-bn-world demo/milk_drink/test.sav --seed 42 --replay '_6,x_e'
cargo run --quiet --locked -- --import-bn-world demo/milk_pour/test.sav --seed 42 --replay '_6,g2]]' --save pour-v199.json
cargo run --quiet --locked -- --load pour-v199.json --replay '.'
cargo run --quiet --locked -- --import-bn-world demo/milk_spill/test.sav --seed 42 --replay '_6,._g5.'
```

## Pilot a mech

From v0.200.0 you can also wake an idle mech or utility robot. Select it, press **-** to open the security card menu and press **.** to swipe the card. A robot with the military flag (the combat and recon mechs and the hauler bot) needs a military ID card. Every other robot (the lifter mech and the cleaner bot) needs an industrial ID card. You can also swipe from a saddle or a cockpit. The swipe uses one card and 100 moves. A mech then waits for a pilot, and other robots follow you. Without the card, the game names the card you need and no time passes.
Select a friendly mech and press **-** to manage its battery. Press **.** to insert or remove a pack.
Free your hands before boarding a mech with an integrated gun. Press **M** on the selected mech to board.
Walking costs two charges per step, crouching one and running three. Press **_**, choose an exit direction and press **D** to dismount. A removed pack lands at your feet.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mech_card/test.sav --seed 42 --replay '_6-._6-._6m'
cargo run --quiet --locked -- --import-bn-world demo/bot_card/test.sav --seed 42 --replay '_2-._6-.4444....'
cargo run --quiet --locked -- --import-bn-world demo/mech/test.sav --seed 42 --replay '_6-._6ml' --save pilot-v199.json
cargo run --quiet --locked -- --load pilot-v199.json --replay '_4d_6-.'
cargo run --quiet --locked -- --import-bn-world demo/mech_burst/test.sav --seed 42 --replay '_6-._6m*m6.'
```

The last command aims with **\***, selects automatic fire with **M** and fires east. Each beam costs 50 charges, so the combat mech fires twice from a pack with 149 charges and leaves 49.
Recon and combat cockpits protect you from hits aimed at the frame. In the open lifting mech, a hit can divert to you.

Press **_** to check the next charge. The atomic pack gains 200 every 12 minutes up to 100,000. In `mech_charge` one wait raises it from 99,701 to 99,901. Only 99 more will fit.
With seed 42, press **L** four times. The fourth attack is a hydraulic strike and costs five charges. Press **?** to check the landing and damage after the target hits a bulkhead or another creature.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mech_charge/test.sav --seed 42 --replay '._'
cargo run --quiet --locked -- --import-bn-world demo/mech_wall/test.sav --seed 42 --replay 'llll?'
cargo run --quiet --locked -- --import-bn-world demo/mech_collision/test.sav --seed 42 --replay 'llll?'
```

## Pay a grocery bot

Select a grocery bot and press **-** to open its friendship menu. Ten cents on your cash cards buy one minute. The menu starts with the most minutes you can buy. The first digit you type replaces that amount, and Backspace erases one digit. Press **.** to pay. Paying takes no time. With no cash, the bot only says that you cannot extend the friendship. Zero minutes cancels.
The bot follows you until the paid time ends. On its next turn it turns neutral and drops the contents of its bag on its own square. The bag, armor, leash and name stay on the bot.

```sh
cargo run --quiet --locked -- --import-bn-world demo/grocery_pay/test.sav --seed 42 --replay '_6-15._6-.'
cargo run --quiet --locked -- --import-bn-world demo/grocery_expire/test.sav --seed 42 --replay '...............................'
```

The first command pays $1.50 of $17.34 for 15 minutes, then buys 158 more minutes with the remaining $15.84. In the second, the bot has 30 paid seconds left. On the 31st wait it drops a hammer and a rock and turns neutral.

## Turn off a friendly robot

Select a friendly robot and press **-** to open its deactivation panel. The panel shows the item the robot becomes, where each piece of gear goes, the ammo that drops and the cost in moves. Press **.** to turn it off. A pet mech with a battery shows the battery row first, so press **]** to go to the deactivation row.

```sh
cargo run --quiet --locked -- --import-bn-world demo/bot_off/test.sav --seed 42 --replay '_6-._2-.'
```

The friendly light turret to the east becomes a `bot_turret_light` for 100 moves, and its 90 rounds of 9mm drop on the same square. The pet cleaner bot to the south takes 500 moves. Its rock and backpack drop at your feet, the leash goes into your inventory, and the `bot_hazmatbot` stays on its square.

## Deploy a robot and manage its ammo

In a BN world first imported with v0.201.0 or later, press **,** for nearby items or **`;`** for carried items. Choose an inactive robot and press **A**. Pick an empty adjacent square with a direction key. Drones that place themselves skip this prompt. A blocked square costs no time or items. You can save with **P** while choosing a direction.

**A robot can wake up hostile.** It takes compatible loose ammo from your inventory before this check. Set aside the rounds you want to keep. A pet keeps its friendly mark and name when you switch it off. Other robots can require a new programming check each time.

For a friendly turret, press **_** and its direction, then **-**. Use **]** to move from deactivation to reload or unload, then **.** to confirm. Each transfer costs 100 moves. Trying to reload a full weapon costs nothing.

```sh
cargo run --quiet --locked -- --import-bn-world demo/bot_deploy/test.sav --seed 42 --replay '_6-.,/bot_turret_light.a6'
cargo run --quiet --locked -- --import-bn-world demo/bot_hauler/test.sav --seed 42 --replay '_6-.,/bot_haulerbot.a2'
cargo run --quiet --locked -- --import-bn-world demo/bot_drone/test.sav --seed 42 --replay ';/bot_grenade_hack.a'
cargo run --quiet --locked -- --import-bn-world demo/bot_reload/test.sav --seed 42 --replay '_6-]._6-[.'
```

The damaged turret returns with 14 of 30 HP. It loads 80 rounds from your pack and leaves the 90 on the ground. Bolt, the 360 kg hauler, can move from the eastern floor pile to the south without being picked up. The grenade drone uses the only open square for 60 moves. The last example loads 50 rounds into a turret that held 40, then returns all 90 to your inventory. Older campaigns retain their original robot controls.

## Turret targeting and fire

In new campaigns and BN worlds first imported with v0.202.0 or later, turrets and armed monsters can fire. Move behind a wall when you see **Enemy aiming! Take cover**. The warning appears only while a visible enemy has a clear shot at you. Some enemies fire without aiming first. Press **?** to inspect the gun, ammunition, impact point and damage from the last action. Older saves keep their original combat rules.

```sh
cargo run --quiet --locked -- --import-bn-world demo/turret_hostile/test.sav --seed 317 --replay '.' --save aiming-v202.json
cargo run --quiet --locked -- --load aiming-v202.json --replay '..?'
cargo run --quiet --locked -- --import-bn-world demo/turret_friend/test.sav --seed 317 --replay '...?'
cargo run --quiet --locked -- --import-bn-world demo/turret_screen/test.sav --seed 317 --replay '...8..?'
```

The first two commands save while a hostile turret is aiming, then wait two more turns for its last shot. The third command shows a friendly turret firing four rounds at a hulk with 86 rounds left. In the last example, the survivor blocks the line of fire for three turns. Step north with **8** to let the turret start aiming.

## EMP and scrambler grenades

In a new campaign or a BN world first imported with v0.203.0 or later, press **`;`** to open your inventory, select a grenade, aim with **@** and throw with **.**. An **EMP** can shut down a robot for recovery or deal electric damage. It can also drain your bionic reserve and battery-powered tools on the ground. A **scrambler** makes electronic enemies fight on your side for a short time. Both grenades have a three-second fuse and a four-square radius.

Watch the **Temporary ally** countdown. The robot can fight enemies it sees, but you cannot reload or dismantle it. Find cover before its original behavior returns.

```sh
cargo run --quiet --locked -- --ranged --item-info EMPbomb
cargo run --quiet --locked -- --import-bn-world demo/pulse_emp/test.sav --seed 2 --replay ';2@7...' --save emp-v203.json
cargo run --quiet --locked -- --load emp-v203.json --replay '.'
cargo run --quiet --locked -- --import-bn-world demo/pulse_scramble/test.sav --seed 317 --replay ';2@7....'
cargo run --quiet --locked -- --import-bn-world demo/pulse_expiry/test.sav --seed 317 --replay '.' --save ally-v203.json
cargo run --quiet --locked -- --load ally-v203.json --replay '.'
```

The first command shows the EMP bomb's ten-square pulse and seven-square pressure wave under `pulse`. The next two commands save with 0.19 seconds left on the grenade, then show a light turret with 2,001 damage and 17 rounds of 9 mm ammunition on the ground. The scrambler example leaves 18.17 seconds of protection. The last two commands save one second before the imported truce ends, then show the turret aiming at you.

## Robot wrecks and hazards after a kill

In a new campaign or a BN world first imported with v0.204.0 or later, press **,** to inspect a destroyed robot's wreck and remaining ammunition. The list shows the wear on the wreck and the rounds in each magazine. You cannot deploy a wreck. To reuse a robot, switch off a friendly unit or recover one that an EMP shuts down.

```sh
cargo run --quiet --locked -- --import-bn-world demo/wreck_magazines/test.sav --seed 317 --replay 'd' --save wreck-v204.json
cargo run --quiet --locked -- --load wreck-v204.json --replay 'd'
cargo run --quiet --locked -- --import-bn-world demo/acid_remains/test.sav --seed 317 --replay 'dd#'
cargo run --quiet --locked -- --import-bn-world demo/smoke_burst/test.sav --seed 317 --replay 'd#'
cargo run --quiet --locked -- --import-bn-world demo/pulse_emp/test.sav --seed 317 --replay ';2@7....'
```

The first command destroys a security robot one square east and saves the game. The second walks onto that square with automatic pickup enabled. In `item_instances`, look for a `wreck_damage` of 125 and three magazines with 30, 30 and 1 `rounds`. The wreck alone weighs 100 kg. Check your carrying limit if you use manual pickup.

The third example kills an acidic zombie and steps onto its corpse, exposing both feet to acid. The smoker in the fourth example leaves no corpse. The smoke reaches you even if you stay where you attacked. Both examples use **#** to inspect the hazard on your square. The last EMP example leaves a wreck with 3,166 damage and 17 rounds. Use seed 2 in the same scene to recover a reusable turret.

## When one kill leaves several creatures

In a new campaign or a BN world first imported with v0.205.0 or later, worms and blobs can split when they die. Press **@** for tactics and **J** to check the next creature's HP and speed. Fewer creatures appear if there is little room.

```sh
cargo run --quiet --locked -- --import-bn-world demo/split_worm/test.sav --seed 317 --replay 'd@j'
cargo run --quiet --locked -- --import-bn-world demo/split_blob/test.sav --seed 317 --replay 'dd' --save split-v205.json
cargo run --quiet --locked -- --load split-v205.json --replay 'd@'
cargo run --quiet --locked -- --import-bn-world demo/split_truce/test.sav --seed 317 --replay 'd........' --save truce-v205.json
cargo run --quiet --locked -- --load truce-v205.json --replay '.'
cargo run --quiet --locked -- --import-bn-world demo/roach_nest/test.sav --seed 317 --replay 'd@'
```

- One strike kills the worm and leaves two halfworms with 20 HP and speed 80. The first command selects the second halfworm.
- The large blob splits into two creatures with 58 HP and speed 58. The second strike reduces one to 24 HP. Save there, then load and strike again. Only the wounded blob splits. You now have one blob with 58 HP, two with 24 HP each and two slime scraps on the ground.
- The two fragments of a temporary ally have 0.27 seconds of truce left when you save. Wait once more and both turn hostile.
- The pregnant giant cockroach leaves a corpse and three nymphs with 10 HP each.

## When a dying monster explodes or burns

In a new campaign or a BN world first imported with v0.206.0 or later, some monsters explode or spread fire when they die. Shoot them from a distance or put a wall between you. The side panel shows `On fire` if the nearest monster is burning. The terminal map draws burning monsters on a red background. With colors off, it puts ▲ beside them on screens at least 76 columns wide. The tile window draws a small flame over them.

```sh
cargo run --quiet --locked -- --import-bn-world demo/blast_chain/test.sav --seed 317 --replay 'd'
cargo run --quiet --locked -- --import-bn-world demo/blast_wall/test.sav --seed 317 --replay 'dd' --save breach-v206.json
cargo run --quiet --locked -- --load breach-v206.json --replay 'dw'
cargo run --quiet --locked -- --import-bn-world demo/fuel_fire/test.sav --seed 317 --replay 'd#'
cargo run --quiet --locked -- --import-bn-world demo/fuel_spark/test.sav --seed 317 --replay 'd'
cargo run --quiet --locked -- --import-bn-world demo/burning_zombie/test.sav --seed 317 --replay '..' --save burning-v206.json
cargo run --quiet --locked -- --load burning-v206.json --replay '...'
```

- Killing the first hazmat bot also destroys the second one behind it. The first blast hits all six body parts and the second one hits each of them again. The soldier beside them keeps 62 HP and the zombie further away keeps 65 HP. You are credited with one kill, not two.
- The second strike destroys a mini-tank. Its blast opens the wall square beside it and takes 25 HP from the zombie on the other side. Load the save, step onto the wreck and walk through the opening.
- The gasoline zombie is already on fire, so it explodes and spreads flames over the nearby squares. **#** inspects the fire on your square.
- The next gasoline zombie is not burning. It bursts into flames when it dies but does not explode. With another seed the fuel may fizzle out.
- The last zombie walked out of a fire and keeps burning. It has 67 HP when you save and 50 HP three seconds later, when the fire goes out. A monster that burns to death is not counted as your kill.

## Continue a trip from a BN world

Check the destinations for two jobs. The farmhouse visit requires the current terrain to be `farm_2`. Escorting Barry home requires a position within one overmap tile of the saved dairy farm target.

```sh
cargo run --quiet --locked -- --mission-info MISSION_REACH_FARM_HOUSE
cargo run --quiet --locked -- --mission-info MISSION_ISHERWOOD_BARRY_1
```

After importing a BN world with active assignments, press **N** in the conversation to switch jobs. `community.native_objective` shows `travel` until you meet the location rule, then `ready`. Leaving the area changes it back to `travel`. Report with **C** and **.** while the giver is in reach.

## Open the merchant's back bay

Accept the merchant's first job, clear the bay to the east and return to the shelter to report. The replay file includes the route and combat for seed 42.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-giver evac_merchant --replay-file crates/docs/back-bay.keys --save bay-v142.json
```

The two locked metal doors stay in place after the last kill. When you report to the merchant, both squares become floor. You get 50,000 cents of credit and 25 trade notes. The notes land at your feet in this example. The merchant then offers the next job.

## Compare the doctor's opinion after two jobs

Run `python3 crates/scripts/demo-worlds.py demo` once to create the examples. Deliver the medical software for 80,000 cents of credit and accept the doctor's second request. Load the same save to compare declining payment with taking credit.

```sh
cargo run --quiet --locked -- --import-bn-world demo/doctor/test.sav --seed 42 --replay '"c."na."nu' --save favor-v143.json
cargo run --quiet --locked -- --load favor-v143.json --replay '.'
cargo run --quiet --locked -- --load favor-v143.json --replay 'c.'
```

Both reports put the doctor's value at 17 and anger at −2 in `mission_opinions`. The faction has 9 likes, 9 respect and 10 power in `reputation`. Decline payment to keep the first job's balance or take credit to reach 330,000 cents.

## See what Carlos can teach

Press **Y** in a conversation to see the tutor's skills. Press **K** at the first entry to select the last one and save. After loading, use **J** to return to the first entry or **.** to close the list.

```sh
cargo run --quiet --locked -- --campaign --quest-giver isherwood_carlos --seed 42 --replay '"yk' --save tutor-v144.json
cargo run --quiet --locked -- --load tutor-v144.json --replay 'j'
cargo run --quiet --locked -- --load tutor-v144.json --replay '.'
```

Carlos can teach 17 skills on seed 42. Each row in `community.teachable_skills` shows the student's and tutor's current levels. `selected_skill` identifies the highlighted skill. Browsing costs no time, experience or credit.

## Deliver a shovel and find the camp latrine

Start at the fifth camp job. Hand over the shelter shovel and save. Head east to the camp and inspect the tile directly south.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_BUILD_CAMP_5 --shelter-item shovel --replay '"a."c.' --save camp-v145.json
cargo run --quiet --locked -- --load camp-v145.json --replay 'aeddvag>>>>>>>>d888888666|2'
```

You earn 2,500 cents of credit and get an offer to find a charcoal smoker. The `homestead` panel shows the closed latrine door at (3, 7). Starting at this job leaves out the stockade from the earlier jobs.

## Resume a speech lesson at the farmhouse

Run `python3 crates/scripts/demo-worlds.py demo` to create the examples. At the farm, press **"** to talk and **Y** to see the lessons. Highlight speech with **J**, then press **Z** and **.** to take a lesson as your reward.

```sh
cargo run --quiet --locked -- --import-bn-world demo/farm_lesson/test.sav --seed 42 --replay 'a"yjz.' --save speech-v146.json
cargo run --quiet --locked -- --load speech-v146.json --replay '"z."nc.'
```

After 30 seconds `mission_lessons` shows 3,000 units of work and no XP yet. Talk again and press **Z** and **.** to finish the last 25 seconds and reach speech level 1. Open another conversation and use **N**, **C**, **.** to report Barry's job for 20,000 cents of credit.

## Find the anvil you delivered to the farm

Give Carlos an anvil. Head east past the cabin to the horse farm in the second region. Save while inspecting the tile to your east.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-giver isherwood_carlos --shelter-item anvil --replay '"a."c.aeddvag>>>>>>>>d>>>>>>>>d66666|6' --save anvil-v147.json
cargo run --quiet --locked -- --load anvil-v147.json --replay ''
```

In both reports `homestead` shows the anvil `f_anvil` over the dirt floor `t_dirtfloor` at (6, 12). The anvil is in place even if you made the delivery before visiting the farm.

## Visit the lumbermill before collecting the nails

Take the job for 6,800 nails, go east and save at the west entrance. Open the save to check the route.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_LUMBERMILL_GET_6800_NAILS --replay '"a.aeddvag>>>>>>>>d' --save mill-v148.json
cargo run --quiet --locked -- --load mill-v148.json --replay ''
```

You arrive at (0, 23) in `Occupied Lumbermill` with 15 loggers on site. The next stop is `evac_center_18`. The job is still open in this example. Deliver the nails to build the perimeter and a reinforced door. Deliver six blankets in the next job to build a roofed bunkhouse with six beds.

## Deliver a chemistry set to the clinic

Take the nurse's fifth job and hand over a chemistry set. Head east to the ranch and save. Leave to the west and immediately return.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_RANCH_NURSE_5 --strength 20 --dexterity 20 --melee 10 --shelter-item chemistry_set --replay '"a."c.' --save nurse-v149.json
cargo run --quiet --locked -- --load nurse-v149.json --replay 'aeddvag>>>>>>>>d' --save clinic-v149.json
cargo run --quiet --locked -- --load clinic-v149.json --replay 'ad'
```

The nurse offers the next job. You enter the ranch at (0, 214), beside the southern road. The chemistry set is at (113, 141) in the clinic. Compare the `chemistry_set` entries under `item_instances` after each visit. You will find a single item with the same ID.

## Reach the refugee center roof with a sledgehammer

Accept the merchant's solar panel job. Pick up and equip the heavy sledgehammer at the shelter. The first command takes you east to the site. The replay file breaks through a locked metal door on each floor and leads you to a future panel location.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --shelter-item hammer_sledge_heavy --quest-id MISSION_FREE_MERCHANTS_EVAC_4 --replay '"a.aeddvag,12.=>>>>>>>>d' --save solar-v150.json
cargo run --quiet --locked -- --load solar-v150.json --replay-file crates/docs/solar-roof.keys --save roof-v150.json
cargo run --quiet --locked -- --load roof-v150.json --replay ''
```

The save opens at (21, 36) on a 72×72 roof. The panels are still missing. Deliver ten solar panels to the merchant to install them across four rooftop sections.

## Learn karate while keeping judo selected

Go to the farm in `demo/style_lesson` and start a conversation. Press **Y** to browse lessons, **J** to highlight karate and **Z** followed by **.** to start. For each subsequent minute, use **"** to talk again, then **Z** and **.** to continue.

```sh
cargo run --quiet --locked -- --import-bn-world demo/style_lesson/test.sav --seed 42 --replay 'a"yjz."z."z."z."z."z."z."z."z."z."z."z."z."z."z.' --save karate-v151.json
cargo run --quiet --locked -- --load karate-v151.json --replay '"z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."y'
```

The first command saves 15 minutes into the class. The cold slows you down to 83,760 units of work by then. Finish the remaining 20 minutes and 34 seconds to add `style_karate` to `tactics.styles`. Judo stays selected. You keep the manual and all 88 points of experience. The instructor can still teach Wing Chun and Aikido.

## Trade an anvil for horse armor

Accept Carlos's first request on seed 42 and hand him the anvil. Reload, then press **"** and **M** to read the next request.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-giver isherwood_carlos --shelter-item anvil --replay '"a."c.' --save armor-v152.json
cargo run --quiet --locked -- --load armor-v152.json --replay '"m'
```

You receive one suit of horse armor (`leather_armor_medium_quadruped`). The listed 50,000 cents affect your reputation. This job gives you no trade credit, so your balance with Carlos stays at zero.

## Get the merchant's permission and visit Dave's shelter

Select Dave's roof job directly. The first replay gets permission from the merchant at the refugee center to the east. The roof doors are still locked. The second replay reports back to Dave. Follow the third route into the new shelter.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_BEGGAR_2_PERMISSION --replay-file crates/docs/dave-approval.keys --save permit-v153.json
cargo run --quiet --locked -- --load permit-v153.json --replay-file crates/docs/dave-report.keys --save reported-v153.json
cargo run --quiet --locked -- --load reported-v153.json --replay-file crates/docs/dave-roof.keys --save shelter-v153.json
cargo run --quiet --locked -- --load shelter-v153.json --replay ''
```

Resume at (26, 42) on the roof in the second region east of the valley. Reporting unlocks the doors and adds the shelter and canopy once. Dave stays where he gave you the job.

## Bring an inhaler to a new companion

Accept the inhaler job and use **F** followed by **.** to recruit the patient. Use **C** to hand over the inhaler in the first example. In the second, choose **Z** to hand it over and start an archery lesson.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_GET_INHALER --shelter-item inhaler --replay '"a."f."c.' --save friend-v154.json
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_GET_INHALER --shelter-item inhaler --replay '"a."f."z.' --save ally-v154.json
```

The companion recovers in both games and gives no trade credit. In the first, personal trust rises by 9. The second save records 3,000 of the 5,900 units of archery practice.

## Finish a speech lesson from a BN save

In `demo/active_lesson`, a survivor was studying speech when the world was saved. Talk to the instructor with **"**, then use **Z** and **.** to continue for up to 30 seconds at a time.

```sh
cargo run --quiet --locked -- --import-bn-world demo/active_lesson/test.sav --seed 42 --replay '"z.' --save active-v155.json
cargo run --quiet --locked -- --load active-v155.json --replay '"z."z.'
cargo run --quiet --locked -- --import-bn-world demo/paused_lesson/test.sav --seed 42 --replay '"z' --save paused-v155.json
cargo run --quiet --locked -- --load paused-v155.json --replay '.'
```

The first save records another 30 seconds of study. Finish the last 37 seconds to raise speech practice from 73 to 273. The `demo/paused_lesson` example has 21 units of work left on a suspended class. One turn finishes it. Both examples preserve 5,000 cents of credit, the active antibiotics job, a vacutainer and a USB drive.

## Recover a former speech level

The survivor in `demo/recover_lesson` once reached speech level 2 and now has level 1 with 73 practice points. Save with one turn left and finish the class.

```sh
cargo run --quiet --locked -- --import-bn-world demo/recover_lesson/test.sav --seed 42 --replay '"z' --save recover-v156.json
cargo run --quiet --locked -- --load recover-v156.json --replay '.'
```

The class awards 400 XP and restores level 2. Practice resets to zero and speech drops out of `training.recovery`. Further lessons grant the usual amount of experience.

## Learn barter from Uyen

Sell an item to Uyen for 1,875 cents of credit. Open the conversation with **"**, ask for a lesson with **W**, and browse subjects with **J** and **K**. Confirm with **.** and return with **"** and **Z** to continue.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-giver refugee_UyenTran --replay 'ws"s1."w."z' --save fee-v157.json
cargo run --quiet --locked -- --load fee-v157.json --replay '.'
```

The save holds 875 cents of credit after the first 30 seconds. Press **.** to finish the remaining 28 seconds and reach barter level 1. Use **S** to sell goods to the same teacher if you need credit. Allies teach for free.

The first request to Foodperson requires persuasion. The two examples below open the lesson list on success and show the reason for refusal on a second request after failure.

```sh
cargo run --quiet --locked -- --campaign --seed 98 --quest-giver true_foodperson --replay '"w.' --save ask-v157.json
cargo run --quiet --locked -- --campaign --seed 108 --quest-giver true_foodperson --replay '"w."w' --save refusal-v157.json
```

## Scout the bandit camp and the radio tower

Accept the merchant’s second job and enter the camp in the eastern field. Reopen the save to find a van, a quad bike and two motorcycles in place.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_FREE_MERCHANTS_EVAC_2 --replay '"a.aeddvag>>>>>>>>d' --save bandits-v158.json
cargo run --quiet --locked -- --load bandits-v158.json --replay ''
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_ROBOFAC_MERC_1_RADIO --replay '"a.aeddvag>>>>>>>>d' --save tower-v158.json
```

The last command starts a separate campaign with a radio assignment from the robot factory. Only one of the ten leeches at the tower is the target, `mon_leech_radio`.

## Study at a base speed of 80

In `demo/speed_lesson` the survivor had a base speed of 80 and a temporary bonus of 19 at the time of the BN save. Use **Z** to continue the speech lesson.

```sh
cargo run --quiet --locked -- --import-bn-world demo/speed_lesson/test.sav --seed 42 --replay '"z.' --save speed-v159.json
cargo run --quiet --locked -- --load speed-v159.json --replay '"z."z.'
```

The first 30 seconds reduce the remaining work from 6,681 to 3,981. Continue twice more to finish in 75 seconds total. CRT recalculates temporary modifiers from the current equipment and condition after import.

## Identify one target among two monsters of the same species

Enter the field on the third Old Guard assignment. Of the two graboids, the target is the one named `Little Guy`.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 12 --dexterity 12 --melee 5 --quest-id MISSION_OLD_GUARD_REP_3 --replay '"a.aeddvag>>>>>>>>d' --save target-v160.json
cargo run --quiet --locked -- --load target-v160.json --replay ''
cargo run --quiet --locked -- --campaign --seed 42 --strength 12 --dexterity 12 --melee 5 --quest-id MISSION_ASSASSINATION --replay '"a.aeddvag>>>>>>>>d' --save airport-v160.json
```

Reopening the save keeps the name and target attached to the same creature. The aiming panel shows the name when the creature is visible. At the airport the target and four escorts each have their own name.

## Continue a lesson or ask to enroll again

In `demo/reapply_lesson` the survivor paused a speech lesson with an instructor who also offers private tuition. Save at the **W** prompt and compare two choices from that same file.

```sh
cargo run --quiet --locked -- --import-bn-world demo/reapply_lesson/test.sav --seed 42 --replay '"w' --save tuition-v161.json
cargo run --quiet --locked -- --load tuition-v161.json --replay 'z."z."z.' --save continued-v161.json
cargo run --quiet --locked -- --load tuition-v161.json --replay '."z."z.' --save paid-v161.json
```

The second command uses **Z** to complete the remaining 67 seconds for free. The third confirms re-enrollment with **.**, pays 4,000 cents and spends one extra second in conversation. Both paths preserve previous work, finish at 273 speech practice and keep the current assignment.

## Accept Dave's request or decide later

The survivor in `demo/dave.sav` has the small boxes, duct tape, medium boxes, plastic sheets and large boxes Dave needs. The first command accepts and delivers all five orders in turn. It asks about Dave's plans with **1.**, invites him along with **2.** and saves after his answer.

```sh
cargo run --quiet --locked -- --seed 42 --import-bn demo/dave.sav --quest-giver refugee_beggar2 --replay '"a."c."a."c."a."c."a."c."a."c."1.2.' --save dave-v162.json
cargo run --quiet --locked -- --load dave-v162.json --replay '4.' --save later-v162.json
cargo run --quiet --locked -- --load dave-v162.json --replay '3.' --save promise-v162.json
```

The second command puts off the decision with **4.**. You can speak to Dave again with **"** and ask about the boxes with **1.**. The third command returns to the original conversation and uses **3.** to promise to speak to the merchant. This starts the roof assignment. Visit the merchant to get permission.

## Finish a spell lesson with an instructor

Enable `--magical-nights` to import a Magic Missile lesson. Open conversation with **"** and inspect the subjects with **Y**. Spells come before martial arts and skills. Use **Z** to continue for free or **W** to pay for a new lesson or re-enroll in a paused one. Each confirmation with **.** spends up to 300 seconds studying.

```sh
cargo run --quiet --locked -- --import-bn-world demo/spell_lesson/test.sav --magical-nights --seed 42 --replay '"z' --save spell-v163.json
cargo run --quiet --locked -- --load spell-v163.json --replay '.' --save learned-v163.json
cargo run --quiet --locked -- --import-bn-world demo/spell_practice/test.sav --magical-nights --seed 42 --replay '"w' --save practice-v163.json
cargo run --quiet --locked -- --load practice-v163.json --replay '."z.' --save trained-v163.json
```

The first two commands finish a course with 21 work units left. That last second unlocks Magic Missile, the MAGUS class, `create_rune_magus` and `crystallize_mana`. In the last two commands a level 2 student pays a level 5 teacher 500 cents to re-enroll. With this seed the lesson raises spell experience from 6,632 to 6,635. Forgotten spells from an existing class stay forgotten.

## Gain a class from a spellbook

Start with `--magical-nights` and walk north with **W** into the light. Open the manual with **0M** and press **.** to study Magic Missile. Open your spells with **0S**. Magic Missile is the first choice. Press **J** once to see the class rune and again to see Crystallize Mana.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --seed 42 --replay 'w0m.0s' --save book-v164.json
cargo run --quiet --locked -- --load book-v164.json --replay 'j' --save rune-v164.json
cargo run --quiet --locked -- --load rune-v164.json --replay 'j' --save crystal-v164.json
```

The last command saves with Crystallize Mana selected. Joining the MAGUS class gives you three level 0 spells. You receive the class bonus once, even if you learn from a teacher first or read another book for the same class.

## Finish reading a spellbook from a BN save

Import the world with `--import-bn-world` and `--magical-nights` while the survivor is learning a new spell. Before spending any time, open the books with **0M** and select the active reading with **E**. Check the work left and the estimated time, then press **.** to continue. Create the examples with `python3 crates/scripts/demo-worlds.py demo`.

```sh
cargo run --quiet --locked -- --import-bn-world demo/spell_reading/test.sav --magical-nights --seed 42 --replay '0me' --save reading-v165.json
cargo run --quiet --locked -- --load reading-v165.json --replay '.' --save learned-v165.json
cargo run --quiet --locked -- --import-bn-world demo/spell_dark/test.sav --magical-nights --seed 42 --replay '0me.' --save dark-v165.json
cargo run --quiet --locked -- --import-bn-world demo/spell_implant/test.sav --magical-nights --seed 42 --replay '0b.0me.' --save light-v165.json
```

The first example has 29 work units left at speed 83. One turn later you know Magic Missile and the two MAGUS bonus spells. In the second example the lamp is covered. Reading stops after a turn in the dark and you learn nothing. In the last example **0B** and **.** switch on the implanted flashlight before you read. Browsing menus and saving keep the reading available. Waiting or walking cancels it.

## Resume spell practice from a BN save

If the survivor was practicing a known spell when you saved in BN, press **0M** and **E** to select the session. Timed practice shows the work left and the estimated duration. Practice until promotion ends when the spell gains a level, so it has no time estimate. Press **.** to continue. Create the examples with `python3 crates/scripts/demo-worlds.py demo`.

```sh
cargo run --quiet --locked -- --import-bn-world demo/spell_level/test.sav --magical-nights --seed 42 --replay '0me' --save level-v166.json
cargo run --quiet --locked -- --load level-v166.json --replay '.' --save promoted-v166.json
cargo run --quiet --locked -- --import-bn-world demo/spell_unlit/test.sav --magical-nights --seed 42 --replay '0me.' --save unlit-v166.json
cargo run --quiet --locked -- --import-bn-world demo/spell_disabled/test.sav --magical-nights --seed 42 --replay '0me.' --save disabled-v166.json
```

In the first example Magic Missile has 4,880 XP. One more point raises its level. The 19 points earned before import count toward the 20 points of spellcraft practice. In the second example darkness ends the session. Magic Missile keeps its 4,531 XP and spellcraft gains 31 points. The last example has skill training turned off. The spell still gains a level while skill XP and focus stay unchanged.

## Choose how long to practice from a spellbook

Create the examples with `python3 crates/scripts/demo-worlds.py demo`. Press **0M** and choose a spell you already know. Press **;** to cycle through 30 minutes, 1 hour, 2 hours, 4 hours, 8 hours and the next spell level. Press **,** to go back. Start with **.**.

```sh
cargo run --quiet --locked -- --import-bn-world demo/book_level/test.sav --magical-nights --seed 42 --replay '0m1,' --save book-v167.json
cargo run --quiet --locked -- --load book-v167.json --replay '.' --save raised-v167.json
cargo run --quiet --locked -- --import-bn-world demo/book_timed/test.sav --magical-nights --seed 42 --replay '0m1;.' --save timed-v167.json
```

The first example saves with Magic Missile selected at 4,880 XP. After loading, the next point raises the spell level and ends the session. The last example sets an hour of practice. The reader slows down in the cold, so the session takes 1 hour, 14 minutes and 56 seconds. Skill training is off. Only the spell gains XP.

## Check and treat a fungal infection

Open the weather panel with **#** to check the infection stage, elapsed seconds and speed penalty. Open the inventory with **;**, select the antifungal tablets and take a dose with **!**. Spores on the body can cause another infection after treatment.

Run `python3 crates/scripts/demo-worlds.py demo` to create the examples.

```sh
cargo run --quiet --locked -- --import-bn-world demo/fungus/test.sav --seed 42 --replay '.;2' --save fungus-v168.json
cargo run --quiet --locked -- --load fungus-v168.json --replay '!;3!' --save treated-v168.json
cargo run --quiet --locked -- --load treated-v168.json --replay '#'
```

An ant changes into its fungal form and the infection reaches stage two at 3,602 seconds. Resume to take one tablet and one dose of agricultural fungicide. In this example, the powder releases spores onto four surrounding squares. The last command reopens the treated survivor with all four spores. Fungicide reduces stimulation and the health modifier even if treatment fails. An active Taste Modifier can prevent the morale loss. It needs more than 15 kJ of stored power, or more than 7 kJ for a Gourmand. It draws exactly that amount when it works.

## Check the last filter charge

Press **;** to select a gas mask, then **A** to prepare its filter. Wear it with **E** to get protection. A scavenger cowl uses one charge when you prepare it. Press **#** to check the protection of your mouth and eyes separately.

Use the `mask` world created by `python3 crates/scripts/demo-worlds.py demo`. A survivor is wearing a hood and a mask with one charge left in fungal haze.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mask/test.sav --seed 42 --replay ';1a......#' --save mask-v168.json
cargo run --quiet --locked -- --load mask-v168.json --replay '#.#'
```

After six seconds the mask has absorbed 90 points. Mouth protection is 16 and eye protection is 26. The seventh breath uses the final charge. The mask and hood stay on. The panel now reads 1 and 11 and shows the next exposure.

Each active, worn filter absorbs 12 points per second in smoke and 15 for each of toxic gas, fungicidal gas and fungal haze. At 100 or more it spends one charge and resets to zero. Campaigns started in v0.167.0 or earlier keep the automatic ten-second rule.

## Share power between vehicles

Stand beside a parked vehicle and press **$**, then **=**. Select a row with a cable and another vehicle. Press **.** to connect them. Use **[** or **]** to switch vehicles. To disconnect, select the installed cable at either end. Leave space in your pack for the spool.

Use `python3 crates/scripts/demo-worlds.py demo` to create two electric bikes.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cables/test.sav --seed 42 --replay '$=2.$]c1*40' --save cables-v169.json
cargo run --quiet --locked -- --load cables-v169.json --replay '.$]=1.' --save isolated-v169.json
```

Charge a portable cell with 40 kJ from the second bike. It supplies 30 kJ locally and draws 10 kJ from the first bike. After you retrieve the cable, the bikes hold 240 kJ and 0 kJ. Driving away with a cable attached drops it at the departure point.

## Fill and siphon vehicle tanks

Park and turn off the engine. Press **$** and then **-**. Check the tank, vessel and direction before choosing a row. To move part of a stack, press **\*** and type a quantity. Press **.** to confirm. You need a hose to draw liquid from a tank. Use **$ J** to switch a refrigerated tank on or off.

Run `python3 crates/scripts/demo-worlds.py demo`. The first two commands move two servings of milk from the northern tank after a blackout to a refrigerated tank in the south. The next two use two jugs to move water.

```sh
cargo run --quiet --locked -- --import-bn-world demo/tank_milk/test.sav --seed 42 --replay '~2~2~1$-1.$]-1*2' --save milk-v170.json
cargo run --quiet --locked -- --load milk-v170.json --replay '.$-' --save cool-v170.json
cargo run --quiet --locked -- --import-bn-world demo/tank_water/test.sav --seed 42 --replay '$-2*8' --save tank-v170.json
cargo run --quiet --locked -- --load tank-v170.json --replay '.$-2*3.' --save water-v170.json
```

The tanks now hold 10 and 14 servings of milk. In the water example, 17 servings remain in the tank and 5 in the second jug. An empty destination takes the source water’s poison level. Topping up a vessel keeps its existing level. The tank retains level 1 and the second jug retains level 2.

## Take a side trip

Start a survival run with `--sector cave`. At the shelter press **>** to enter the cave.
**G** guides you back to its entrance. Stand on the entrance and press **<** to return.
**M** shows the shelter on the valley map. A crossing normally takes one second of the relay deadline.
The survivor keeps equipment, injuries and stamina. Doors, enemies and loose items stay on their own maps.
Time pauses for enemies on the other map. A grenade with a live fuse keeps you on the current map until it explodes.

```sh
cargo run --locked -- --survival --sector cave --ranged-kit glock_19 --lang en
cargo run --quiet --locked -- --survival --sector cave --ranged-kit glock_19 --replay ':>*+.;14.<' --save cave-v018.json
cargo run --quiet --locked -- --load cave-v018.json --replay '>,14.;14e<'
```

With seed 42 and the default shelter supplies, this fires once and leaves pistol 14 at the cave entrance.
Load the save to retrieve the same gun and return with **14 rounds** in magazine 15.
Use `--list-maps --expanded` for 2,501 map IDs. A map without a free starting tile can still be previewed.
A linked sector may be quiet. A standalone `--encounter` requires monsters.

## Aim and fire

Use `--ranged` to enable shooting and throwing with the equipment you find.
`--ranged-kit ID` also supplies a weapon, matching ammunition, a magazine if needed and a grenade when available.
Try `glock_19`, `ar15`, `shortbow`, `longbow`, `sw_619` or `remington_870`.

| Key                             | Action                                                                                             |
| ------------------------------- | -------------------------------------------------------------------------------------------------- |
| `:`                             | Reload. A revolver or pump shotgun loads one round at a time. A bow can draw when fired.           |
| `-`                             | Eject the magazine. Press again to remove its rounds. An integral weapon unloads directly.         |
| `*`                             | Open the sights. Move the cursor with the movement keys or cycle visible targets with `[` and `]`. |
| `+`                             | Spend up to ten moves steadying the weapon. Enemies can act during that time.                      |
| Enter or `.`                    | Fire or throw. Use `*` or Esc to cancel.                                                           |
| `;` then an item number and `@` | Select one carried item to throw. A loose ammunition pack supplies one projectile.                 |
| `?`                             | Review the last combat exchange. Use `[` and `]` to change pages.                                  |

```sh
cargo run --quiet --locked -- --survival --ranged-kit glock_19 --replay ':*ddd+d' --save aim-v017.json
cargo run --quiet --locked -- --load aim-v017.json --replay '.-'
cargo run --quiet --locked -- --encounter prison_1_b_9_hidden --ranged-kit shortbow --replay '*.'
cargo run --quiet --locked -- --item-info glock_19 --ranged
```

Shooting enables `--combat` and `--injuries`. Use `--combat` separately for melee accuracy, dodge,
critical hits, layered clothing and armor wear. A miss still costs time and stamina.
Wear the leather jacket over the vest with `--survival --combat --replay aeddvdx`,
or inspect a specific piece with `--item-info kevlar --combat`.

## Treat a wound

Use `--injuries` with `--survival` or `--encounter MAP_ID` to track your head, torso, arms and legs separately.
At strength 8, each starts with **84 HP**. An eye injury affects your head. Losing all head or torso HP is fatal.
A broken leg prevents running. Pain slows your actions, and damage to either leg increases the cost of each step.

To try the treatment screen, start with a cut on the left leg. A starting wound enables `--injuries` automatically.

```sh
cargo run --quiet --locked -- --survival --wound leg_l:cut:18 --replay sf --save leg-v015.json
cargo run --quiet --locked -- --load leg-v015.json --replay 5
```

On seed 42, **S** collects three bandages. **F** opens the treatment screen and the save remembers this choice.
After loading, press **5** to dress the left leg. Bleeding stops in this example. You have two bandages left
and the leg is still at **66/84 HP** after **4.38 seconds**. The dressing supports gradual healing for up to a day.
Each attempt has a 90% chance of stopping bleeding. Press **F** again or **Esc** to cancel the selection.

The keys are **1** torso, **2** head, **3** left arm, **4** right arm, **5** left leg and **6** right leg.
For `--wound PART:TYPE:DAMAGE` use `torso`, `head`, `eyes`, `arm_l`, `arm_r`, `leg_l` or `leg_r`.
The damage types are `bash`, `cut`, `stab`, `bullet` and `bite`. A deep bite can become infected.
The replay lists each part in `injuries.parts`. The top-level `hp` is the lower of the head and torso percentages, rounded up.

The automatic route treats an initial bleed before leaving the shelter. If the route would kill you,
you can still play manually. In that case `--route` and `--demo` report that the solver found no surviving route.

## Explore a BN map

Use `--list-monsters` to browse **631 monster types** and `--monster-info ID` to see one type's
stats and initial reaction as JSON. The Labrador puppy (`mon_dog_pup`) has 8 HP and ignores you.
Rabbits flee and prisoner zombies attack. Other creatures may follow without attacking or be friendly.

```sh
cargo run --quiet --locked -- --list-monsters
cargo run --quiet --locked -- --monster-info mon_dog_pup
cargo run --locked -- --encounter prison_1_b_9_hidden --lang en
```

`--encounter MAP_ID` starts you near the first monster on a single 24×24 [BN map](#preview-bn-maps).
The map and seed must allow at least one monster to spawn and leave a free starting square for you.
You can explore freely without a relay, time limit, guided route or extra shelter gear.
Survival rules apply automatically. You can also pass `--survival` explicitly.
Omit `--overmap`, `--route`, `--demo`, `--shelter-item`, `--water-kit` and `--armor-kit` in encounters.

On the default seed **42**, you start at (20, 11) in the prison. Press **S** three times to kill the
prisoner zombie one square south in **1.68 seconds**. Press **S** again to step onto (20, 12) and
collect the loot, including a striped shirt (`striped_shirt`, #25) and pants (`striped_pants`, #26).
Try saving between the kill and the pickup.

```sh
cargo run --quiet --locked -- --encounter prison_1_b_9_hidden --replay sss --save prison-v014.json
cargo run --quiet --locked -- --load prison-v014.json --replay s
```

In the replay JSON, `encounter` gives the map ID, `seed` and `world_size` describe the map and
`phase` is `exploring` while you are alive. Each entry in `monsters` shows a living creature's
`id`, `position`, `hp` and `attitude`. The `unplaced_monsters` count tells you how many creatures
couldn't spawn because they had no suitable free square within three tiles of their marker.
For example, fish need swimmable water.
Check `item_instances` to see where the loot went.

You can set [survivor stats](#survivor-stats-and-stamina) and [weapon wear](#check-weapon-wear).
With `--manual-pickup`, press `,` to choose what to take. You start with no storage for the uniform.
Adding `--dangerous-pickups` raises the weight limit but leaves the storage limit in place.

## Play survival mode

In **Dusk Valley survival mode**, guide the survivor `@` to the battery `*` at the depot,
then cross the river to send a rescue signal from the radio tower `>`. Five regular zombies `Z`
guard the shelter, depot and cabins, two decayed zombies `z` guard the bridges and one tough zombie `B`
guards the tower. Time advances only when you act.

```sh
cargo run --locked -- --survival --lang en
```

The default seed is **42**, with a 284-second limit at the default stats. Start in the E4 shelter.

1. Type `aeddva` (or `4e66v4`) to gear up in six seconds. Step left onto the baseball bat `/`
   and press **E** to wield it. Step right twice onto the leather jacket `[` and press **V** to put
   it on. Step left to return to the starting square.
2. Press `s` seven times. You pick up three bandages `!`, open the south door, step into the doorway
   and strike the zombie twice. You have **94 HP** and **9,680 stamina** after the kill at **13.06 seconds**.
3. Press **I** to open your inventory and **F** to use one bandage. This brings you back to **100 HP**.

To try the other gear, restart with **R**. Walk two steps left from the start and press **T**
to wield the cudgel `)`. Walk four steps right and press **X** to wear the Kevlar vest `]`.
The following command replays the first fight with this gear.

```sh
cargo run --quiet --locked -- --survival --replay "aa t dddd x aa sssssss"
```

You collect four pieces of gear and kill the zombie in **16.64 seconds** with **95 HP**.

### Pick up and drop items

By default, stepping onto a square collects all accessible items there. Add `--manual-pickup` to choose what to take.
You can reach your own square and the eight around it, including racks and lockers.
To open an unlocked safe, press **O** and a direction. Items inside a locked safe are out of reach.

```sh
cargo run --locked -- --survival --manual-pickup --lang en
cargo run --quiet --locked -- --survival --manual-pickup --replay ',2. ,5. ,10. ;10*1. ,14.'
```

On seed 42 the replay picks up the bat (2), leather jacket (5) and bandages (10) without moving.
It then drops one bandage at your feet and picks it up again.
Pack 10 keeps two uses. The separated bandage gets its own number, 14.

| Keys                            | Action                                                                           |
| ------------------------------- | -------------------------------------------------------------------------------- |
| `,` / `;`                       | Open nearby items / carried items. Press the same key or Esc to cancel for free. |
| W / S, ↑ / ↓ or a number        | Select an item by moving through the list or typing its number.                  |
| Enter or `.`                    | Pick up the selection or drop it at your feet.                                   |
| `*` then a number, or `+` / `-` | Choose how many bandage uses to drop.                                            |
| D then a direction              | Drop on an adjacent square.                                                      |
| E                               | In survival mode, equip or stow an item from the carried list.                   |
| `[` / `]`                       | Move the selected worn shield to your left / right arm.                          |
| F                               | Choose where to pour water from the selected container.                          |
| C / U                           | In survival mode, charge / discharge a battery from the carried list.            |
| `/` then text and `.`           | Search by BN ID or English name.                                                 |
| T                               | Cycle through number, name, weight and volume order.                             |

In manual survival mode, you start with no storage. Your first weapon can go straight into your hands
and you can put on the jacket as you take it. The jacket provides **1,000 ml** of storage.
Worn and wielded gear adds weight but takes no space in your pockets. The depot battery needs **500 ml**.
If you drop it, the objective moves to its new location.

At strength 8 you can safely carry **45 kg**. Add `--dangerous-pickups` to `--survival --manual-pickup`
to allow up to four times that weight. Storage limits still apply. Extra weight increases stamina use and
can slow you down. At normal speed, picking up one item takes a second. With bare hands, dropping one bandage takes 1.01 seconds.

Try taking a 54 kg anvil and walking one step east on seed 42.

```sh
cargo run --quiet --locked -- --survival --manual-pickup --dangerous-pickups --shelter-item anvil --replay ',12.d'
```

The anvil lowers your speed from 100 to 95. The pickup and step take **2.06 seconds** in total.

### Charge and discharge batteries

Try two empty light batteries one square north of the shelter start.

```sh
cargo run --locked -- --survival --manual-pickup --shelter-item light_battery_cell --lang en
cargo run --quiet --locked -- --survival --manual-pickup --shelter-item light_battery_cell --replay ',5.,12.,13.;12c.;12u40.'
cargo run --quiet --locked -- --item-info light_battery_cell
```

On seed 42, `,5.,12.,13.` puts on the jacket and picks up both batteries. Type `;12c.` to fill battery 12,
then `;12u40.` to discharge 40 units. Press **I** to check the result. Battery 12 shows **60/100**
and battery 13 still shows **0/100**. The replay takes **5 seconds**.

Select a carried battery with `;` and its number. Press **C** to charge at the shelter start or on any
of the eight adjacent squares. Press **U** anywhere to discharge the battery for testing. Enter a positive
amount or leave it blank for the maximum. If you ask for more than the battery can accept or supply,
the preview shows the amount available. Confirm with Enter or `.`. Each successful action costs 100 moves
(one second at normal speed). Failed or canceled actions take no time.

A light disposable battery (`light_disposable_cell`) starts at 300/300 and stays in your inventory at 0/300.
It cannot be recharged. CRT does not yet simulate automatic charging of plutonium cells or powering devices.
The relay still requires the medium battery from the depot, even when you carry other cells. It works at 0/500.

### Pour water between containers

Start with `--survival --water-kit` to replace the two bolted bats one square north with a plastic bottle
of clean water (12) and an empty IV bag (13). Choose only one of `--water-kit`, `--armor-kit` and `--shelter-item`.

```sh
cargo run --locked -- --survival --manual-pickup --water-kit --lang en
cargo run --quiet --locked -- --survival --manual-pickup --water-kit --replay ',12f13. ,12f13. ,5. ,13. ;13. ,13.'
```

Select the source in the nearby (`,`) or carried (`;`) list and press **F**. Choose a nearby or carried
container and press Enter or `.` to pour **250 ml**. Each pour takes one second at normal speed.

On seed 42, the first `,12f13.` leaves half the water (14) in the bottle and gives the portion in the bag
a new number (15). The second empties the bottle and adds the rest to portion 15. The replay then puts on
the jacket (5), picks up the bag, drops it and picks it up again. All 500 ml stay in the bag.
The full replay takes **6.27 seconds**.

The jacket's storage limit applies in survival mode with manual pickup (`--survival --manual-pickup`).
If you put both containers in the jacket first, only the first pour fits. The bottle always takes up 500 ml.
The bag expands from 50 to 300 ml and would reach 550 ml on the second pour. Together they would need
1,050 ml, exceeding the jacket's 1,000 ml capacity. Drop the bottle to finish pouring.

### Choose a shelter item

Start a survival mission with the default settings and press **W** to pick up both bolted bats (`bat_metal_bolted`) one square north.
Press `=` to wield one. Open the inventory with **I** and you will still see two bats. Press `=` again to stow it.
At the default stats without armor, an undamaged bolted bat deals **73 damage** and costs **0.87 seconds** and **103 stamina** per swing.

`--list-items` prints the sorted list of concrete BN item IDs, one per line. `--item-info ID` shows an item after
`copy-from` inheritance and adjustments. The bolted bat inherits its 1,750 ml volume from `bat` through `bat_metal`.
It weighs 850 g and has 33 bashing damage and a +2 hit bonus. The `weapon` field gives the base stats of
weapons and is `null` for other items, which the hands can hold all the same. The bolted bat has a base attack cost of 107 moves. An unarmored survivor
with the default stats can swing it one-handed in 87 moves.

```sh
cargo run --quiet --locked -- --list-items
cargo run --quiet --locked -- --item-info bat_metal_bolted
cargo run --quiet --locked -- --survival --shelter-item bullwhip_razor --replay "w=s ssss /s /s"
```

The last command places two scourges (`bullwhip_razor`) on the same square. You wield one, return to the start,
open the south door and strike twice with `/s`. On seed 42 you kill the first zombie in **8.76 seconds** with **100 HP**.

Use `--shelter-item ID` only when starting a survival mission. Abstract templates and the mission battery at the depot
are unavailable as shelter items. Press `=` for a wieldable `GENERIC` weapon from this square. The original gear and
bandages keep their usual keys. With manual pickup, items marked `NO_DROP`, such as digital files, need a container.
Enable `--combat` for cutting damage and hit rolls. Most item-specific actions and crafting remain unimplemented.

### Wear gloves and a shield

Start a new survival mission with `--armor-kit` to replace the two bolted bats one square north of the start.
The kit contains leather gloves (12), a wooden shield (13), a right-hand fencing glove (14),
steel plating (15) and a wooden greatclub (16).

```sh
cargo run --quiet --locked -- --survival --armor-kit --replay "w;14e;13e;13]"
```

On seed 42, `w` collects all five items. Type `;14e` to put on the fencing glove, then `;13e` to wear the shield.
The shield goes on the less encumbered side, choosing the left on a tie. With the glove on your right hand,
the shield starts on your left. Type `;13]` to move it to the right or `;13[` to move it back.
Switching sides takes **2.50 seconds** at normal speed. The whole replay takes **5.50 seconds**.
Selecting the current side takes no time.
Use `;` followed by the item number and **E** again to remove a piece of gear.

The glove adds 4 encumbrance to your right hand. The shield adds 15 to the arm and hand on its side.
Switching the shield to the right changes left/right hand encumbrance from **15/4 to 0/19**.
One-handed tasks use the lower value, so handling the depot battery drops from **129 to 125 moves**.
Two-handed tasks use the sum, so handling the steel plating still takes **269 moves**.
Try adding `;15.` to the replay to drop the plating. The total time rises to **8.19 seconds**.

Leather gloves cover both hands at 95% and add 10 encumbrance per hand. The wooden shield covers one arm
and hand at 90% and can block up to 3 damage on that arm, independently of the jacket.
It prevents you from wielding a two-handed weapon such as the greatclub. A wooden targe
(`--shelter-item shield_targe_wooden`) covers one arm at 55% and leaves both hands free.
Use `--combat` for damage to worn armor. Ordinary melee attacks cannot target a hand directly. New campaigns also support [active blocks](#block-a-hit-with-a-riot-shield).

### Check weapon wear

Press **I** to inspect the weapon in your hands. To compare two copies, press `;` and select each by number.
Try wielding the second baseball bat and landing one hit on the zombie outside the shelter.

```sh
cargo run --quiet --locked -- --item-info bat
cargo run --quiet --locked -- --survival --weapon-wear always --shelter-item bat --replay 'w;13esssssss'
```

On seed 42, `w` picks up both bats and `;13e` equips number 13. Press **S** seven times to land the first hit.
The replay ends at **8.90 seconds** (890 moves) with **91 HP**. Bat 13 shows **1/4** wear.
Its bashing damage has dropped from 26 to 23, so your next attack deals **63** damage including the 40
from bare hands. Bat 12 is still at **0/4**.

Choose a wear setting when starting a new survival mission.

- `--weapon-wear normal` is the default. BN's wear chance depends on the material, weapon flags,
  strength, dexterity and melee skill. At the default stats a baseball bat has a **1 in 480** chance of
  taking damage per hit. The mission seed gives wear and enemy attacks independent sequences of random numbers.
- `--weapon-wear always` damages a breakable weapon after every hit, including a killing blow or a reach attack.
  Weapons with `UNBREAKABLE_MELEE` stay intact.
- `--weapon-wear off` disables wear.

Each damage level costs 10% of the weapon's original bashing damage. The bat's damage falls from **26 to 23, 20, 18 and 15**.
You can still swing it at **4/4**. The next hit that causes wear uses the bat's current damage and then breaks it.
Your hands are empty until you equip another weapon. In a campaign, you can try to repair a weapon before it breaks. Once it breaks, you cannot recover its parts.

### Walk or run

You start out walking. Press `!` on the movement screen to run. Press it again to walk.
Switching takes no time. You need **more than 10% stamina** to start running.
If a step leaves you at 10% or less, you switch back to walking before that turn's recovery.
Press `!` again when you have recovered enough.

With full stamina and a load within the safe weight limit, a straight step across the shelter floor
costs 1 second and 15 stamina walking, or 0.50 seconds and 105 stamina running, before recovery.
Opening a door, changing gear and swinging a weapon still take their usual time.

Try the opening fight at a run. Single quotes keep the shell from interpreting `!`.

```sh
cargo run --quiet --locked -- --survival --replay '!aeddva sssssss'
```

You finish in **9.06 seconds** with **95 HP** and **8,996 stamina**. Walking the same route saves
684 stamina but takes four seconds longer.

### Strike from inside the shelter

Restart with **R**. Walk three steps west, press **Z** to wield the wooden flail `}`, then walk
three steps east. Press `s` four times to open the south door. Press `/` followed by `s` to hit
the zombie two squares south. It steps closer with 10 HP left. Press `/s` again to finish it.

```sh
cargo run --quiet --locked -- --survival --replay "aaa z ddd ssss /s /s"
```

Both swings leave you on the same square inside the shelter. You finish the fight at **12.98 seconds**
with **100 HP**. The flail hits the first enemy in the chosen direction, including diagonals.
Closed doors, windows and other barriers stop the swing. If there is no valid target, no time passes.

### Find supplies and send the signal

With the default health rules, a bandage restores up to 20 HP immediately. Treatment takes three seconds at normal speed.
Zombies can attack during that time.
Each of the three cabins also has three bandages. The cabin closest to your starting square
by Manhattan distance has a spare weapon or piece of armor with them. Look for `&` on the overmap.
On seed 42, stepping onto `&` inside the C4 cabin picks up three bandages and a bat by default.
With manual pickup, press `,` nearby to choose what to take.

Press **M** to find the depot in B4 and the tower in E2. Press **M** again, then **G** to
mark a route to the next objective. The estimate follows the walking route at your current pace,
including time to open doors, slower travel under a heavy load and any automatic return to walking
(`Run→Walk`). Allow extra time for manual pickups, gear changes, fighting and healing.
Stepping onto `*` picks up the battery by default. With manual pickup, use `,` to collect it.
Reaching `>` with the battery installs it in the relay and sends the signal.

### Survivor stats and stamina

Use any of these options when starting with `--survival` or `--encounter MAP_ID`.

| Option        | Range                 | Default       | Effect                                                   |
| ------------- | --------------------- | ------------- | -------------------------------------------------------- |
| `--strength`  | 1–20                  | 8             | Reduces stamina use and helps swing heavy weapons faster |
| `--dexterity` | 1–20                  | 8             | Shortens attacks                                         |
| `--melee`     | 0–10                  | 0             | Reduces attack time and stamina use                      |
| `--stamina`   | 0 to the data maximum | 10,000 (full) | Sets your starting stamina                               |

Below **25% stamina** (2,500 in this checkout), the display warns **LOW** and attacks slow down.
You can still attack at zero. Moving and attacking spend stamina. You recover 20 points per
full second of game time, even while moving. Wait with **.** or **5** to recover without moving.

Try the first fight with a skilled survivor who starts tired.

```sh
cargo run --quiet --locked -- --survival --strength 12 --dexterity 14 --melee 6 --stamina 1250 --replay "aeddva sssssss"
```

You finish at **13.13 seconds** with **1,174 stamina**. The next swing costs 136 stamina and takes 1.11 seconds.

Press **I** to compare weapons with your current stats and armor.
The table shows **seconds / stamina spent** per hit before recovery. It assumes weapons in perfect condition,
default stats, normal speed, at least 25% stamina and no gloves or shield. The leather jacket protects your arms but makes swinging more tiring.

| Weapon       | Damage | No armor   | Leather jacket | Kevlar vest |
| ------------ | ------ | ---------- | -------------- | ----------- |
| Bare hands   | 40     | 0.56 / 50  | 0.71 / 110     | 0.66 / 50   |
| Baseball bat | 66     | 0.90 / 120 | 1.03 / 180     | 0.99 / 120  |
| Bolted bat   | 73     | 0.87 / 103 | 1.00 / 163     | 0.96 / 103  |
| Cudgel       | 48     | 0.72 / 75  | 0.87 / 135     | 0.82 / 75   |
| Wooden flail | 70     | 0.99 / 150 | 1.12 / 210     | 1.08 / 150  |

### Controls and armor

| Keys                        | Action                                                                         |
| --------------------------- | ------------------------------------------------------------------------------ |
| Arrows, WASD, hjkl, numpad  | Move. Bump a closed door to open it, then step through.                        |
| 7/9/1/3 or y/u/b/n          | Move diagonally                                                                |
| `!`                         | Switch between walking and running in survival mode                            |
| Move toward `Z`, `z` or `B` | Strike an adjacent enemy without moving.                                       |
| O or C, then a direction    | Open or close a door. Esc cancels.                                             |
| M / G                       | Toggle the overmap / route guidance in Dusk Valley                             |
| I                           | Open or close the inventory. Time pauses. Esc closes it.                       |
| `,` / `;`                   | Choose a nearby item to pick up / a carried item to drop or equip.             |
| E                           | Wield or stow the bat `/`                                                      |
| T                           | Wield or stow the cudgel `)`                                                   |
| Z                           | Wield or stow the flail `}`                                                    |
| `=`                         | Wield or stow the extra melee weapon north of the start                        |
| `/` then a direction        | Strike with a reach weapon. Esc cancels.                                       |
| V                           | Wear or remove the jacket `[`. It covers 90% of the torso and arms.            |
| X                           | Wear or remove the vest `]`. It covers 85% of the torso.                       |
| F                           | Pour water in the `,` or `;` list. Elsewhere, use a bandage or open treatment. |
| C / U in the `;` list       | Charge / discharge the selected battery in survival mode.                      |
| P                           | Save the current mission                                                       |
| . or 5                      | Wait for 100 moves (one second at normal speed)                                |
| R / Q                       | Restart with the same map (asks first) / quit                                  |

In survival mode, **E**, **T**, **Z**, `=`, **V**, **X** and **F** also work from the inventory. You can
equip one weapon, one jacket or vest, one set of gloves and one shield at a time. With the bat equipped and the
cudgel in your bag, press **T** to switch to the cudgel. Press **T** again to stow it.
At normal speed, equipping, replacing or stowing gear takes one second. Trying to equip a missing item costs no time and leaves your gear in place.

Each incoming hit lands on the torso, head, eyes, left or right arm, or left or right leg.
The game checks coverage on each hit. The jacket has a 90% chance to block up to 3 damage on
the torso or either arm. The vest has an 85% chance to block up to 6 damage on the torso.
It leaves both arms exposed. By default, all body parts share one HP bar.

<details>
<summary>Watch a v0.5 run with the bat, jacket and three zombie types (24 seconds, Korean)</summary>

![The survivor equips both items, fights at the shelter and crosses the bridge to reach the tower.](crates/docs/gear.ko.webp)

On seed 42 the player kills the shelter guard and uses one bandage, then slips past a decayed zombie
on the bridge and a tough one at the tower. They send the signal in 208.06 seconds with 68 HP and three kills.

</details>

<details>
<summary>Watch the player save, resume and use a bandage in v0.4 (19.2 seconds, Korean)</summary>

![The survivor picks up bandages, saves after the first fight and resumes to heal and deliver the battery.](crates/docs/inventory.ko.webp)

On seed 42, the player saves with the inventory open after the first kill.
After loading the save, they use one bandage and reach the relay in 204.06 game seconds with 62 HP.

</details>

<details>
<summary>Watch the first fight and rescue in v0.3 on seed 42 (16.5 seconds, Korean)</summary>

![The survivor kills the zombie outside the shelter, collects the battery and crosses the bridge to the tower.](crates/docs/survival.ko.webp)

This run includes the fight at the shelter and ends with four kills in 201.06 game seconds.
The `--route` sequence evades the first zombie and ends with three kills in 199.06 seconds.
Both runs finish with 53 HP.

</details>

## Save and resume a mission

If you're typing an item search, press `.` first so **P** and **Q** work as commands.
Press **P** to save to `crt-save.json` in the current directory. Quit with **Q**, then run this command to resume.

```sh
cargo run --locked -- --load crt-save.json --lang en
```

After loading, **P** writes to the loaded file. Use `--save PATH` to direct **P** to another file and
save automatically on normal exit. With `--save`, non-interactive play saves the displayed state and
`--replay` saves the state after the last input.

Use `--autosave PATH` for a second slot. In the terminal it saves when an action takes you to another map
or at least 60 game seconds have passed since loading or the last autosave. It also saves on a clean exit or a successful replay.
For example, these commands save inside a cave, return to the valley and load the previous cave visit.

```sh
cargo run --quiet --locked -- --survival --sector cave --replay '>' --autosave trip.json
cargo run --quiet --locked -- --load trip.json --replay '<' --autosave trip.json
cargo run --quiet --locked -- --load trip.json.bak --replay ''
```

Each slot keeps the previous distinct save at `PATH.bak`. If the main file is missing or damaged, loading can recover the backup
and prints a warning. To keep a damaged file intact, save your recovered game to a different path.
An unsupported CRT version or changed BN rules stop the load.

CRT v0.211.0 restores the survivor and all visited maps directly from a snapshot of up to 32 MiB (compatible with saves from v0.13.0 through v0.210.0).
A game keeps the rules of the release it started in, also after an upgrade.
CRT can also replay saves of up to 1 MiB from v0.13.0 through v0.18.0 with their original BN data. Saving again upgrades the file.
Missions from v0.13.0 through v0.13.2 keep weapon wear set to `off`. Later missions keep their saved wear setting. Older saves keep the shared HP bar.
**It cannot load or overwrite saves from v0.12 or earlier.** If `crt-save.json` holds one of those missions,
start a new one with a separate save path.

```sh
cargo run --locked -- --survival --save crt-v013.json --lang en
```

To try saving and resuming without an interactive terminal, run these two commands.

```sh
cargo run --quiet --locked -- --survival --replay "w=i" --save demo-v013.json
cargo run --quiet --locked -- --load demo-v013.json --replay "="
```

The first command saves with one bolted bat equipped and the inventory open. The second resumes in the
inventory and stows the bat. Both bats keep their individual IDs, the count stays at two and your damage
returns from 73 to 40. Omitting `--save` on the second command leaves `demo-v013.json` unchanged.

`--load`, `--save` and `--autosave` work only with regular play or `--replay`. Loading restores the seed, mode,
survivor stats, stamina, movement and pickup modes, and each item's number, location, count and equipped state.
Loading also restores the shield's side, the weapon wear setting, each weapon's condition, container contents and each battery's charge.
You can resume while choosing where to pour or entering an amount to charge or discharge.
**R** asks first, then restarts at a walk with your original stamina. An `r` in `--replay` restarts without a question.
Omit `--seed`, `--survival`, `--campaign`, `--encounter`, `--sector`, `--ranged`, `--ranged-kit`, `--combat`, `--injuries`, `--wound`, `--shelter-item`, `--water-kit`, `--armor-kit`, `--weapon-wear`, both pickup options and the four survivor options when loading.
Resume with the same BN data you used to save. CRT checks the file for corruption before restoring the world. It only replaces existing files that pass its save file checks.
Choose an existing folder outside the BN data directory for JSON saves.

## Try another valley or play in peace

```sh
cargo run --locked -- --survival --seed random --lang en
cargo run --locked -- --seed 42 --lang en
cargo run --locked -- --lang en
```

The first command starts survival mode in a new 120×120 valley. Replace `random` with the seed
shown on screen to replay it with the same build and data. The second command starts seed 42 in
**peaceful mode** without zombies. The third starts **The Last Signal**, a fixed 24×14 mission
with a 38-second limit. Korean is the default language. Without an interactive terminal, play
prints the first frame and exits.

<details>
<summary>Watch a peaceful run in v0.2 on seed 42 (Korean)</summary>

![The survivor checks the overmap, collects the battery and reaches the tower.](crates/docs/valley.ko.webp)

</details>

## Inspect a map or replay a route

```sh
cargo run --locked -- --help
cargo run --locked -- --survival --overmap --lang en
cargo run --locked -- --survival --demo --lang en
keys=$(cargo run --quiet --locked -- --survival --route)
cargo run --quiet --locked -- --survival --replay "$keys"
```

`--help` lists the options and controls. `--overmap` prints the regional map. `--demo` shows the
final frame of a winning run. `--route` prints a walking solution, including gear changes and
attacks, and reports the seed and mode on standard error. On seed 42 this route sends the signal
in **202.85 seconds** with **59 HP**, two kills and three bandages left at the default stats.

Add `--manual-pickup` to `--route` or `--demo` to include the required pickups in the solution.
On seed 42 the manual route takes **199.85 seconds** and ends with **49 HP** and two kills.
Pass the keys to `--replay` with the same mode, pickup options, seed and starting stats to get the final state as JSON.
Repeat any `--weapon-wear`, `--shelter-item ID`, `--water-kit` or `--armor-kit` settings you used.
In survival mode, `survivor` shows strength, dexterity, melee skill, `stamina` and `stamina_max`.
`load` reports carried weight and capacity in milligrams, stored volume and storage capacity in milliliters, and speed.
`movement.mode` is `walk` or `run`. `movement.can_run` reports whether you have enough stamina to start running.
`movement.auto_stopped` records an automatic return to walking on the last action.
For example, `--survival --stamina 1116 --replay '!ad'` leaves you walking with 1,020 stamina.
You reached exactly 1,000 on the second step, then recovered 20, so both flags are true.
`equipment` shows the weapon, armor, attack damage, protection and the next attack's time
and stamina costs (`attack_cost` and `stamina_cost`).
It also gives the weapon's `reach` in squares, the body parts the jacket or vest `covers` and its
`coverage` percentage. Both `equipment.attack_cost` and `elapsed_moves` use 100 moves per game second.
If you were hit during the last action, `last_hit.part` identifies the last body part struck and
`last_hit.blocked` gives the damage prevented on that hit. For example, `--survival --replay "aeddva ssssss"`
reports `arm_l` and `3`. One more `s` kills the zombie without a counterattack, so `last_hit` is absent.
Each entry in `zombies` gives a surviving enemy's BN ID, position and HP. When you carry items, `inventory`
lists counts by BN ID, including equipped gear.
In survival mode or with manual pickup, `item_instances` reports each item's unique number (`instance`), BN type (`id`),
`position`, `count` and `equipped` status. Carried items have a `null` position. For a pack of bandages,
`count` gives the remaining uses.

With `--armor-kit`, the replay includes `"armor_kit": true`. In missions with gloves or a shield,
`equipment.gloves` and `equipment.shield` give the BN IDs of the worn items.
`equipment.shield_side` is `left` or `right` while wearing a shield. Check `equipment.encumbrance`
for each hand and arm (`hand_l`, `hand_r`, `arm_l`, `arm_r`).

In survival mode, `item_instances[].handling_cost` gives the handling cost in moves before speed adjustments.
`two_handed` tells you whether the survivor needs both hands. For armor, `--item-info ID` and
`item_instances[].armor` show the slot, covered parts (`covers`), coverage percentage, protection and encumbrance.
For example, a wooden shield lists `arm_either` and `hand_either` until you wear it.
The [shield replay](#wear-gloves-and-a-shield) shows `arm_r` and `hand_r`.

For a weapon, `--item-info ID` shows the wear limit (`durability.max_damage`) and material resistance
(`durability.chip_resistance`). A survival replay reports the setting in `weapon_wear`.
Each weapon's `item_instances[].weapon_condition` gives its accumulated wear (`damage`), limit (`max_damage`),
damage level (`level`, 0–4) and current `bashing` damage. A `wear_one_in` of 480 means a 1 in 480 chance of
wear per hit. A value of `null` means the weapon cannot wear out. If the last action damaged a weapon,
`last_weapon_wear` identifies its type (`id`), number (`instance`) and whether it broke (`destroyed`).

For a battery, `--item-info ID` reports `capacity`, `initial` and `rechargeable` in the `battery` object.
In a replay, `item_instances[].battery` shows `capacity`, current `charges` and `rechargeable` for each cell.
The top-level `battery` field records the mission battery's last position on the ground.

With `--water-kit`, the report includes `"water_kit": true`. In `item_instances`, containers show capacity
(`capacity_ml`), weight including contents (`weight_mg`) and external volume (`volume_ml`). The `contents`
field is `null` when empty. Otherwise it gives the liquid's `instance`, `id`, `charges`, `volume_ml` and `weight_mg`.
The liquid has no separate entry in `inventory`.

## Preview BN maps

Choose an ID from `--list-maps` to preview a 24×24 section of terrain and furniture.
CRT reads **2,828 named item groups** and **1,281 base mapgen records** in this checkout.
The base records cover **2,261 map IDs**. Another 232 records add 240 IDs with overlays and rotation. The default seed is 0.

```sh
cargo run --locked -- --list-maps
cargo run --locked -- --mapgen radio_tower --seed 42 --lang en
cargo run --locked -- --mapgen shipwreck_river_3 --seed 42 --spawns map --lang en
cargo run --locked -- --mapgen lab_escape_cells --spawns json
```

The preview reads individual placements (`item`, `monster`, `place_item`, `place_monster`),
group draws (`items`, `monsters`, `place_items`, `place_monsters`) and `place_loot`.
To preview an [encounter](#explore-a-bn-map), use the same map ID and seed in both modes.
Pass `--seed 42` to `--mapgen` to match the default encounter. Creatures sharing a square in the
preview spread out to nearby free squares where possible. An item marked inside a wall that
cannot hold items can move up to two squares when you play.

- `--spawns map` marks items and monsters on the map and lists each placement below it.
  In the shipwreck, `&` at (12, 9) marks two placements, `razorclaw_roe × 5` and `mon_razorclaw × 1`.
- `--spawns json` lists the kind, BN ID, position and count of each placement in `spawns`.
  The top left is `[0, 0]`. The x coordinate increases to the right and y increases downward.
  The preview omits container, charge and damage information.

```sh
cargo run --locked -- --check-data
cargo test --workspace --locked
```

Use `--data-dir PATH` to select another BN `data/json` directory.
With the [BN build dependencies](docs/en/dev/building/cmake.md) and [just](https://just.systems/),
run `just crt-compare` to compare Rust results with the C++ engine. The **131,592 checks** include 148 individual monster flag numbers, 7,877 firearm and attachment checks,
1,890 attribute and speed modifiers for 39 timed effects, 648 symptom fields, 42,055 recipe fields, 8,828 disassembly fields, 1,627 character checks, 165 focus and skill checks, 992 food and drink definitions, 2,285 calendar and sunlight readings, 6,336 terrain and furniture squares from 11 maps, 41,522 checks of melee and armor rules, 1,186 ranged checks,
220 checks of body health, injured movement, bleeding and bandages,
10,727 checks of monster stats, species, flags, factions, corpse shelf life and initial reactions across 631 types,
seven checks of death drop groups and guaranteed prisoner clothing,
291 checks of glove and shield coverage, side selection, encumbrance, handling costs, weapon compatibility and attack costs,
209 checks of material resistance, damage levels, bashing damage, breakage and spare weapons across six BN weapons and three test weapons,
109 checks covering 24 battery definitions and the effects of charging and discharging,
42 checks of container capacity, weight, volume, liquid compatibility and storage space,
93 checks of item access, pickup and drop times, carrying capacity and overburden,
72 checks of inherited fields and weapon stats across eight item types,
attack time and stamina cost across 96 combinations of survivor stats, armor and weapons,
walking and running costs, stamina recovery, the automatic switch to walking, weapon damage and reach,
hit location weights, armor thickness and coverage,
and 34 fixed item and monster placements across seven BN maps and two temporary maps built from JSON.

The campaign includes multiple floors, vehicle travel, residents and combat. BN character import and mods have
[documented limits](#bring-a-bn-survivor-and-load-mods). World generation and combat still differ from BN.
The Rust code and missions follow the Cataclysm and Bright
Nights contributors’ [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/) license.
See [LICENSE.txt](LICENSE.txt) for component-specific terms.

## Contributing to Rusty Twilight

AI writes the code here, and people decide what it must do. Pull requests written by AI are preferred, and human-written code is discouraged. People set goals, play the changes, review them and decide what is merged. See [CONTRIBUTING.md](CONTRIBUTING.md) for the policy and the checks to run.

<details>
<summary>Original Bright Nights README, downloads and C++ build instructions</summary>

# Cataclysm: Bright Nights

<header align="center">
  <a><img src="docs/en/contribute/img/readme-title.png" title="screenshots of (clockwise from upper-right: Chaosvolt (x2), ExecutorBill, scarf005"></a>

[![en][icon-en]][en] [![ko][icon-ko]][ko] [![ja][icon-ja]][ja]

</header>

[en]: ./README.md
[icon-en]: https://img.shields.io/badge/lang-en-red?style=flat-square
[ko]: ./README.ko.md
[icon-ko]: https://img.shields.io/badge/lang-ko-orange?style=flat-square
[ja]: ./README.ja.md
[icon-ja]: https://img.shields.io/badge/lang-ja-green?style=flat-square

Cataclysm: Bright Nights is a roguelike with sci-fi elements set in a post-apocalyptic world.

While some have described it as a "zombie game", there is far more to Cataclysm than that. Struggle
to survive in a harsh, persistent, procedurally generated world. Scavenge the remnants of a dead
civilization for food, equipment, or, if you are lucky, a vehicle with a full tank of gas to get you
the hell out of there.

Fight to defeat or escape from a wide variety of powerful monstrosities, from zombies to giant
insects to killer robots and things far stranger and deadlier, and against the others like yourself,
who want what you have.

Find a way to stop the Cataclysm ... or become one of its strongest monsters.

> Cataclysm: Bright Nights is a fork of Cataclysm: Dark Days Ahead.
> [see the differences from its ancestor.](https://docs.cataclysmbn.org/game/changelog/).

## Downloads

### Executables

[![Stable][stable-releases-badge]][stable-releases] [![Flatpak][flathub-badge]][flathub-releases]

[![Recent][all-releases-badge]][all-releases] [![Experiemental][experimental-badge]][experimental-releases]

### Launchers

We do not support any launchers, none of them are maintained by any members of the development team and the vast majority of them do not keep up with our stable release cadence.

### Third Party Mods

Bright Nights uses a [mod registry](https://mods.cataclysmbn.org/) for easier discovery of mods not shipped with the main game.

### Source Code

[![Source Code][source-badge]][source] [![Zip Archive][clone-badge]][clone]

[stable-releases]: https://github.com/cataclysmbn/Cataclysm-BN/releases/latest "Download stable executable"
[stable-releases-badge]: https://img.shields.io/github/v/release/cataclysmbn/Cataclysm-BN?style=for-the-badge&color=success&label=stable
[all-releases]: https://github.com/cataclysmbn/Cataclysm-BN/releases?q=prerelease%3Atrue&expanded=true
[all-releases-badge]: https://img.shields.io/github/v/release/cataclysmbn/Cataclysm-BN?style=for-the-badge&color=important&label=Latest%20Release&include_prereleases&sort=date
[experimental-releases]: https://github.com/cataclysmbn/Cataclysm-BN/releases/tag/experimental
[experimental-badge]: https://img.shields.io/github/v/release/cataclysmbn/Cataclysm-BN?style=for-the-badge&color=salmon&label=Experimental%20Release&include_prereleases&sort=date
[flathub-releases]: https://flathub.org/apps/org.cataclysmbn.CataclysmBN
[flathub-badge]: https://img.shields.io/flathub/v/org.cataclysmbn.CataclysmBN?style=for-the-badge&color=success
[source]: https://github.com/cataclysmbn/Cataclysm-BN/archive/master.zip "The source can be downloaded as a .zip archive"
[source-badge]: https://img.shields.io/badge/Zip%20Archive-black?style=for-the-badge&logo=github
[clone]: https://github.com/cataclysmbn/Cataclysm-BN/ "clone from our GitHub repo"
[clone-badge]: https://img.shields.io/badge/Clone%20From%20Repo-black?style=for-the-badge&logo=github

#### Building from source

Please read the official docs for details:

- [building with cmake](docs/en/dev/building/cmake.md)
- [building with MSYS2](docs/en/dev/building/cmake.md#windows-environment-msys2)
- [building with vcpkg](docs/en/dev/building/vs_vcpkg.md)

## Contributing

> Cataclysm: Bright Nights developed under Creative Commons Attribution ShareAlike 3.0 license. The
> code and content of the game is free to use, modify, and redistribute for any purpose whatsoever.
> See http://creativecommons.org/licenses/by-sa/3.0/ for details. Some code distributed with the
> project is not part of the project and is released under different software licenses, the files
> covered by different software licenses have their own license notices.

Please check the [official docs](https://docs.cataclysmbn.org/contribute/contributing/) for
details. They are the rules of Bright Nights. This repository follows [its own policy](CONTRIBUTING.md).

## Documentation

Gameplay and developing documentation is available in the [doc](./docs/) directory
in markdown format. You can also

- visit the [official docs](https://docs.cataclysmbn.org/) site
- [build and serve the documentation locally](./docs/en/contribute/docs.md)

## Community

[![Official Docs](https://img.shields.io/badge/Docs-LightGray?style=for-the-badge)][docs]
[![Discussions](https://img.shields.io/badge/Discussions-black?style=for-the-badge&logo=github)][discussion]
[![Discord](https://img.shields.io/discord/830879262763909202?style=for-the-badge&logo=discord)][discord]
[![Discussions](https://img.shields.io/badge/CDDA%20Modding-green?style=for-the-badge&logo=discord)][modding]

[discussion]: https://github.com/cataclysmbn/Cataclysm-BN/discussions
[discord]: https://discord.gg/XW7XhXuZ89
[modding]: https://discord.gg/B5q4XCa "Unofficial DDA modding community discord has a BN channel"
[docs]: https://docs.cataclysmbn.org "Official BN documentation"

## Frequently Asked Questions

#### Is there a tutorial?

Yes, you can find the tutorial in the **Special** menu at the main menu (be aware that due to many
code changes the tutorial may not function). You can also access documentation in-game via the `?`
key.

#### How can I change the key bindings?

Press the `?` key, followed by the `1` key to see the full list of key commands. Press the `+` key
to add a key binding, select which action with the corresponding letter key `a-w`, and then the key
you wish to assign to that action.

#### How can I start a new world?

**World** on the main menu will generate a fresh world for you. Select **Create World**.

#### There is no music (or sound) in the game. How can I add it?

See where to place 3rd party mods, but replace mods/ with sounds/, this is the folder you will put it into

Find a soundpack such as the recommended one [Otopack](https://github.com/NarandBD/Otopack-BN-Mk-2).

Unzip the zip into the noted folder

Then finally select it from the settings, and then restart the game.

#### Where should I put 3rd-party mods?

If not in the List of common directories or it fails to work:

First boot up the game, select help, click 6 ( resolved game directories )

Place mods in the folder after "user mods: "

Otherwise:

For Windows users it is wherever your game folder is ( same level as the EXE ) /mods

For Android users using the non-legacy storage, the user mods folder is `Documents/Cataclysm-BN/mods`

For Linux users using the XDG directories (but NOT the flatpak): The user mods directory should be in `~/.local/share/cataclysm-bn/mods` (`~/.local/share/cataclysm-bn` is the user directory in general)

For flatpak users, the user mods folder is `~/.var/app/org.cataclysmbn.CataclysmBN/data/cataclysm-bn/mods` (the user directory in general is `~/.var/app/org.cataclysmbn.CataclysmBN/data/cataclysm-bn/`)

#### How do I update the game manually?

Assuming you've managed your mods appropriately, the correct update process is to delete the old data folder (alongside the gfx folder if you want to be extra safe) and _then_ overwrite the contents of the old BN folder with the new BN download. Deleting the old data folder is specifically necessary due to the fact that simply overwriting the old folder will **not** account for updates which delete files, as may happen with the obsoletion folder for example.

Don't delete any of the userdata folders!

Userdata folders are found by selecting help from the launch menu and clicking 6 ( resolved game directory )

#### I've found a bug. What should I do?

[Bug report](https://github.com/cataclysmbn/Cataclysm-BN/issues/new?template=bug_report.yml) can
be submitted via debug menu.

Run `Submit a bug report on github` inside the game to submit an issue.

|   1. open Options (ESC) -> Debug Menu (a)   |              2. open Info (i)               |
| :-----------------------------------------: | :-----------------------------------------: |
| ![](docs/en/contribute/img/readme-bug1.png) | ![](docs/en/contribute/img/readme-bug2.png) |
|    3. Submit a bug report on github (U)     |      4. An link to issue is generated       |
| ![](docs/en/contribute/img/readme-bug3.png) | ![](docs/en/contribute/img/readme-bug4.png) |

It will open a bug report on browser with `Version and configuration` filled in.

#### I would like to make a suggestion. What should I do?

- For simple ideas: please visit
  [our Discussions page](https://github.com/cataclysmbn/Cataclysm-BN/discussions/categories/ideas).
  It could be a new feature, a port request, a mod idea, or anything else.
- Please submit an issue on
  [our GitHub page](https://github.com/cataclysmbn/Cataclysm-BN/issues/) using
  [feature request form](https://github.com/cataclysmbn/Cataclysm-BN/issues/new?template=feature_request.yml).

</details>
