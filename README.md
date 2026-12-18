# Cataclysm: Rusty Twilight

[한국어](README.ko.md) · [Rust porting notes (한국어)](crates/README.md) · [Bright Nights upstream](https://github.com/cataclysmbn/Cataclysm-BN)

Rusty Twilight (CRT) is an incremental Rust rewrite of Cataclysm: Bright Nights.
In **Dusk Valley survival mode**, guide the survivor `@` to the battery `*` at the depot,
then cross the river to send a rescue signal from the radio tower `>`. Eight zombies guard
the buildings and bridges. Time advances only when you act.

## Play survival mode

Run from the repository root with Rust 1.75+ and Cargo in a UTF-8 terminal of at least 56 columns
and 21 rows. The client reads the BN data in this checkout and runs without SDL or a tileset.

```sh
cargo run --locked -- --survival --lang en
```

The default seed is **42**, with a 279-second limit. From the shelter in E4, press `s` four times
to open the south door and reveal a zombie `Z`. Press `s` three more times to step into the doorway
and strike twice. You should have 91 HP left after your first kill.

Press **M** to find the depot in B4 and the tower in E2. Press **M** again, then **G** to
mark a route to the next objective. The walking estimate excludes combat. You can detour around enemies.

| Keys                        | Action                                                  |
| --------------------------- | ------------------------------------------------------- |
| Arrows, WASD, hjkl, numpad  | Move. Bump a closed door to open it, then step through. |
| 7/9/1/3 or y/u/b/n          | Move diagonally                                         |
| Move toward an adjacent `Z` | Strike in place for 40 damage in one second             |
| O or C, then a direction    | Open or close a door. Esc cancels.                      |
| M / G                       | Toggle the overmap / route guidance in Dusk Valley      |
| . or 5                      | Wait one turn                                           |
| R / Q                       | Restart with the same map / quit                        |

<details>
<summary>Watch the first fight and the rescue on seed 42 (16.5 seconds, Korean)</summary>

![The survivor kills the zombie outside the shelter, collects the battery and crosses the bridge to the tower.](crates/docs/survival.ko.webp)

This run includes the fight at the shelter and ends with four kills in 201.06 game seconds.
The `--route` sequence evades the first zombie and ends with three kills in 199.06 seconds.
Both runs finish with 53 HP.

</details>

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
<summary>Watch a peaceful run on seed 42 (Korean)</summary>

![The survivor checks the overmap, collects the battery and reaches the tower.](crates/docs/valley.ko.webp)

</details>

## Inspect a map or replay a route

```sh
cargo run --locked -- --survival --overmap --lang en
cargo run --locked -- --survival --demo --lang en
keys=$(cargo run --quiet --locked -- --survival --route)
cargo run --quiet --locked -- --survival --replay "$keys"
```

`--overmap` prints the regional map. `--demo` shows the final frame of a winning run.
`--route` prints the input sequence, including attacks, and reports the seed and mode on standard error.
Pass the keys to `--replay` with the same mode and seed for a JSON result.

```sh
cargo run --locked -- --list-maps
cargo run --locked -- --mapgen radio_tower --seed 42 --lang en
cargo run --locked -- --check-data
cargo test --workspace --locked
```

The preview shows a 24×24 section of BN terrain and furniture. Use `--data-dir PATH` to select
another BN `data/json` directory. With the [BN build dependencies](docs/en/dev/building/cmake.md)
and [just](https://just.systems/), run `just crt-compare` to compare Rust results with the C++ engine.

CRT supports single-level missions with doors, zombie pursuit and melee combat. Full BN world
generation, the complete BN combat rules, mods and BN save files remain outside this version.
The Rust code and missions follow the Cataclysm and Bright
Nights contributors’ [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/) license.
See [LICENSE.txt](LICENSE.txt) for component-specific terms.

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
details.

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
