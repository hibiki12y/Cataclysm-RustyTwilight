//! Cataclysm: Rusty Twilight terminal client and replay tool.

mod checkpoint;
mod controls;
mod mission;
mod terminal;
#[cfg(test)]
mod tests;
mod view;

use std::collections::hash_map::RandomState;
use std::env;
use std::hash::BuildHasher;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{BodyPart, Catalog, Item, Survivor};

use controls::{Mode, Session};
use mission::{Mission, Phase};
use view::{Language, SpawnFormat, View};

const NAME: &str = "Cataclysm: Rusty Twilight";
const DATA_HINT: &str = "could not load BN data. Use --data-dir PATH to select data/json";

const HELP: &str = "crt [--data-dir PATH] [--lang ko|en] [--seed N|random] [--survival]
    [--strength N] [--dexterity N] [--melee N] [--stamina N]
    [--load PATH] [--save PATH]
    [--check-data | --list-maps | --mapgen ID [--spawns map|json] |
     --overmap | --route | --demo | --replay KEYS]

  --data-dir PATH  BN JSON and JSONC directory (data/json by default)
  --lang ko|en     Display language (Korean by default)
  --seed N|random  Choose a valley or map preview seed (u64)
  --survival       Start the valley with gear and three zombie types (default seed 42).
  --strength N     Survival strength, 1-20 (default 8)
  --dexterity N    Survival dexterity, 1-20 (default 8)
  --melee N        Survival melee skill, 0-10 (default 0)
  --stamina N      Starting stamina, 0 to the data maximum (default full, normally 10000)
  --load PATH      Resume a CRT checkpoint, including its seed and mode
  --save PATH      Save on exit or after replay. Also sets the manual save path.
  --overmap        Print the regional map (default seed 0, or 42 with --survival)
  --route          Print a winning sequence for --replay
  --check-data     Validate tiles, palettes, supported maps, spawns and the mission
  --list-maps      List available BN mapgen ids, one per line
  --mapgen ID      Preview one 24x24 terrain and furniture map (default seed 0)
  --spawns map|json  With --mapgen, overlay placements or print JSON.
                     Includes item and monster groups and place_loot.
                     Coordinates start at [0,0] in the top left.
  --demo           Play a winning route and print the final map
  --replay KEYS    Simulate keys and print the final state as JSON
  -h, --help       Show help
  -V, --version    Print the version

Run crt without arguments to play the fixed relay mission.
Move with arrows, WASD, hjkl or numpad 1-9. Diagonals also use yubn.
Bump a door to open it, or type o/c followed by a direction to open/close.
In the valley, m toggles the overmap and g toggles guidance to the next goal.
Step on * batteries, ! bandages or & mixed supplies to collect everything.
Press i for inventory.
In survival, step into Z (zombie), z (decayed) or B (tough) to strike.
Press ! in movement mode to toggle running for free. Running needs over 10%
stamina to start. Dropping to 10% or less on a step switches you back to walking.
G estimates travel time at your current pace, including any switch back to walking.
Walk left for the bat (e), cudgel (t) and wooden flail (z), or right for the
leather jacket (v) and Kevlar vest (x). Check coverage and reach with i.
With the flail, press / then a direction to strike up to two squares away.
The first enemy in that direction is hit. A wall or closed door stops the attack.
Select gear to equip or switch it. Select it again to put it away. Press f to bandage.
These keys also work from the inventory. Each gear change costs 1 s.
Below 25% stamina, attacks take longer. Wait to recover. Check costs with i.
Press p in live play to save to --save, --load or crt-save.json, in that order.
Use --load and --save only with play or --replay. Loading restores seed, mode and stats.
Wait with . or 5, restart with r, quit with q. Spaces in a replay are ignored.";

enum Command {
    Play,
    CheckData,
    ListMaps,
    Mapgen(String),
    Overmap,
    Route,
    Demo,
    Replay(String),
}

#[derive(Default, PartialEq)]
struct SurvivorOptions {
    strength: Option<u8>,
    dexterity: Option<u8>,
    melee: Option<u8>,
    stamina: Option<u32>,
}

impl SurvivorOptions {
    fn resolve(&self, data: &Catalog) -> Survivor {
        let defaults = Survivor::new(data);
        Survivor {
            strength: self.strength.unwrap_or(defaults.strength),
            dexterity: self.dexterity.unwrap_or(defaults.dexterity),
            melee: self.melee.unwrap_or(defaults.melee),
            stamina: self.stamina.unwrap_or(defaults.stamina),
        }
    }
}

fn number<T: std::str::FromStr>(
    field: &mut Option<T>,
    flag: &str,
    value: Option<std::ffi::OsString>,
) -> Result<()> {
    ensure!(field.is_none(), "{flag} can only be used once");
    *field = Some(
        value
            .and_then(|v| v.to_str()?.parse().ok())
            .with_context(|| format!("{flag} requires an unsigned integer"))?,
    );
    Ok(())
}

fn default_data_dir() -> PathBuf {
    // Cargo may put the binary outside the checkout and run tests from a member crate.
    let starts = [env::current_dir().ok(), env::current_exe().ok()];
    starts
        .iter()
        .flatten()
        .flat_map(|path| path.ancestors())
        .map(|dir| dir.join("data/json"))
        .find(|path| path.is_dir())
        .unwrap_or_else(|| PathBuf::from("data/json"))
}

fn main() -> Result<()> {
    let mut command = Command::Play;
    let mut language = Language::default();
    let mut seed = None;
    let mut spawns = None;
    let mut survival = false;
    let mut stats = SurvivorOptions::default();
    let mut data_dir = None;
    let mut load_path = None;
    let mut save_path = None;
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let selected = match arg.to_str() {
            Some("-h" | "--help") => {
                println!("{NAME}\n\n{HELP}");
                return Ok(());
            }
            Some("-V" | "--version") => {
                println!("{NAME} {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            Some("--data-dir") => {
                data_dir = Some(PathBuf::from(
                    args.next().context("--data-dir requires a path")?,
                ));
                continue;
            }
            Some(flag @ ("--load" | "--save")) => {
                let target = if flag == "--load" {
                    &mut load_path
                } else {
                    &mut save_path
                };
                ensure!(target.is_none(), "{flag} can only be used once");
                let path = args
                    .next()
                    .filter(|s| !s.is_empty() && !s.to_string_lossy().starts_with("--"))
                    .with_context(|| format!("{flag} requires a path"))?;
                *target = Some(PathBuf::from(path));
                continue;
            }
            Some("--lang") => {
                language = match args.next().as_deref().and_then(|v| v.to_str()) {
                    Some("en") => Language::En,
                    Some("ko") => Language::Ko,
                    _ => bail!("--lang requires ko or en"),
                };
                continue;
            }
            Some("--survival") => {
                ensure!(!survival, "--survival can only be used once");
                survival = true;
                continue;
            }
            Some(flag @ ("--strength" | "--dexterity" | "--melee" | "--stamina")) => {
                match flag {
                    "--strength" => number(&mut stats.strength, flag, args.next())?,
                    "--dexterity" => number(&mut stats.dexterity, flag, args.next())?,
                    "--melee" => number(&mut stats.melee, flag, args.next())?,
                    _ => number(&mut stats.stamina, flag, args.next())?,
                }
                continue;
            }
            Some("--seed") => {
                ensure!(seed.is_none(), "--seed can only be used once");
                let value = args
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .context("--seed requires an unsigned integer or random")?;
                seed = Some(if value == "random" {
                    RandomState::new().hash_one(())
                } else {
                    value
                        .parse::<u64>()
                        .context("--seed requires a 64-bit unsigned integer or random")?
                });
                continue;
            }
            Some("--list-maps") => Command::ListMaps,
            Some("--spawns") => {
                ensure!(spawns.is_none(), "--spawns can only be used once");
                spawns = Some(match args.next().as_deref().and_then(|v| v.to_str()) {
                    Some("map") => SpawnFormat::Map,
                    Some("json") => SpawnFormat::Json,
                    _ => bail!("--spawns requires map or json"),
                });
                continue;
            }
            Some("--mapgen") => Command::Mapgen(
                args.next()
                    .and_then(|v| v.into_string().ok())
                    .filter(|id| !id.is_empty() && !id.starts_with("--"))
                    .context("--mapgen requires a map id. Use --list-maps")?,
            ),
            Some("--overmap") => Command::Overmap,
            Some("--route") => Command::Route,
            Some("--demo") => Command::Demo,
            Some("--check-data") => Command::CheckData,
            Some("--replay") => Command::Replay(
                args.next()
                    .and_then(|v| v.into_string().ok())
                    .context("--replay requires keys")?,
            ),
            _ => bail!("unknown argument {arg:?}. See crt --help"),
        };
        ensure!(
            matches!(command, Command::Play),
            "choose one of --check-data, --list-maps, --mapgen, --overmap, --route, --demo or --replay"
        );
        command = selected;
    }

    ensure!(
        spawns.is_none() || matches!(command, Command::Mapgen(_)),
        "--spawns requires --mapgen ID"
    );
    let custom_stats = stats != SurvivorOptions::default();
    ensure!(
        load_path.is_none() || (seed.is_none() && !survival && !custom_stats),
        "--load restores its own seed, mode and survivor. Omit --seed, --survival and survivor options"
    );
    ensure!(
        survival || !custom_stats,
        "--strength, --dexterity, --melee and --stamina require --survival"
    );
    ensure!(
        (save_path.is_none() && load_path.is_none())
            || matches!(command, Command::Play | Command::Replay(_)),
        "--save and --load are only available for play or --replay"
    );
    let data_dir = data_dir.unwrap_or_else(default_data_dir);
    if survival {
        ensure!(
            !matches!(command, Command::Mapgen(_) | Command::ListMaps),
            "--survival is only available for valley missions"
        );
        seed.get_or_insert(42);
    } else if matches!(command, Command::Overmap) {
        seed.get_or_insert(0);
    }
    let load = || Catalog::load_for_mission(&data_dir).context(DATA_HINT);
    let load_maps = || Catalog::load_with_maps(&data_dir).context(DATA_HINT);
    let survivor = |data: &Catalog| survival.then(|| stats.resolve(data));
    match command {
        Command::ListMaps => {
            ensure!(seed.is_none(), "--list-maps does not take a seed");
            let (_, maps) = load_maps()?;
            let mut out = io::stdout().lock();
            for id in maps.ids() {
                if let Err(error) = writeln!(out, "{id}") {
                    if error.kind() == io::ErrorKind::BrokenPipe {
                        return Ok(());
                    }
                    return Err(error.into());
                }
            }
        }
        Command::Mapgen(id) => {
            let seed = seed.unwrap_or(0);
            let (catalog, maps) = load_maps()?;
            let generated = maps
                .build_populated(&catalog, &id, seed)
                .context("could not generate map. Use --list-maps for supported ids")?;
            println!("{}", view::preview(&generated, &id, seed, language, spawns));
        }
        Command::CheckData => {
            let (data, checked) = Catalog::check(&data_dir).context(DATA_HINT)?;
            let mission = load_mission(&data, seed, survivor(&data))?;
            let map = mission.world.map();
            let label = if seed.is_some() { "valley" } else { "relay" };
            let mut suffix = seed.map(|n| format!(" seed={n}")).unwrap_or_default();
            if survival {
                suffix.push_str(&format!(
                    " survival=true zombies={}",
                    mission.world.zombies().len()
                ));
                let rules = data.stamina_rules();
                suffix.push_str(&format!(
                    " stamina_max={} stamina_regen={} walk_burn={} min_move_cost={}",
                    rules.maximum, rules.regen, rules.walk_burn, rules.min_move_cost
                ));
                for (item, name) in [
                    (Item::Bat, "bat"),
                    (Item::Cudgel, "cudgel"),
                    (Item::Flail, "flail"),
                ] {
                    let weapon = data
                        .weapon_stats(item)
                        .with_context(|| format!("missing {}", item.id()))?;
                    suffix.push_str(&format!(
                        " {name}_damage={} {name}_attack_cost={} {name}_reach={} {name}_weight_mg={}",
                        weapon.bashing, weapon.attack_cost, weapon.reach, weapon.weight_mg
                    ));
                }
                for (item, name) in [(Item::Jacket, "jacket"), (Item::Kevlar, "kevlar")] {
                    let armor = data
                        .armor_stats(item)
                        .with_context(|| format!("missing {}", item.id()))?;
                    suffix.push_str(&format!(
                        " {name}_protection={} {name}_coverage={} {name}_encumbrance={}",
                        armor.protection, armor.coverage, armor.encumbrance
                    ));
                }
            }
            println!(
                "{NAME} | terrain={} furniture={} {label}={}x{} palettes={} row_maps={checked} regional_templates={} item_groups={}{suffix}",
                data.terrains().len(),
                data.furnishings().len(),
                map.width(),
                map.height(),
                data.palette_names().len(),
                data.regional_template_count(),
                data.item_group_count()
            );
        }
        Command::Route => {
            let data = load()?;
            let profile = survivor(&data);
            let session = Session::new(load_mission(&data, seed, profile)?);
            if let Some(seed) = seed {
                match profile {
                    Some(p) if custom_stats => eprintln!(
                        "seed={seed} survival=true strength={} dexterity={} melee={} stamina={}",
                        p.strength, p.dexterity, p.melee, p.stamina
                    ),
                    Some(_) => eprintln!("seed={seed} survival=true"),
                    None => eprintln!("seed={seed}"),
                }
            }
            println!("{}", session.solution());
        }
        Command::Replay(_) | Command::Play | Command::Demo | Command::Overmap => {
            let data = load()?;
            let mut session = match &load_path {
                Some(path) => checkpoint::load(path, &data)
                    .with_context(|| format!("loading {}", path.display()))?,
                None => Session::new(load_mission(&data, seed, survivor(&data))?),
            };
            let interactive = matches!(command, Command::Play)
                && io::stdin().is_terminal()
                && io::stdout().is_terminal();
            let slot = checkpoint::Slot {
                path: save_path
                    .as_deref()
                    .or(load_path.as_deref())
                    .unwrap_or_else(|| Path::new("crt-save.json")),
                data_dir: &data_dir,
                data: &data,
            };
            if interactive {
                if save_path.is_some() {
                    slot.check()
                        .with_context(|| format!("checking save path {}", slot.path.display()))?;
                }
                let color = env::var_os("NO_COLOR").is_none();
                terminal::play(&mut session, View { language, color }, &slot)?;
            } else if let Command::Replay(keys) = &command {
                session.replay(keys)?;
            } else if matches!(command, Command::Overmap) {
                session.mode = Mode::Overmap;
            } else if matches!(command, Command::Demo) {
                session.replay(&session.solution())?;
                ensure!(
                    session.mission.phase == Phase::Transmitted,
                    "demo did not reach the relay"
                );
            }
            if save_path.is_some() {
                slot.save(&session)
                    .with_context(|| format!("saving {}", slot.path.display()))?;
            }
            if matches!(command, Command::Replay(_)) {
                println!("{}", report(&session.mission));
            } else if !interactive {
                println!(
                    "{}",
                    View {
                        language,
                        color: false
                    }
                    .frame(&session, 80, 24)
                );
            }
        }
    }
    Ok(())
}

fn report(game: &Mission) -> serde_json::Value {
    use serde_json::json;
    let point = game.world.player();
    let mut result = json!({
        "phase": game.phase, "player": [point.x, point.y],
        "elapsed_moves": game.world.elapsed_moves(), "remaining_moves": game.remaining()
    });
    if let Some(valley) = &game.valley {
        result["seed"] = valley.region.seed().into();
        result["battery"] = json!([game.battery.x, game.battery.y]);
        result["relay"] = json!([game.relay.x, game.relay.y]);
        result["world_size"] = json!([game.world.map().width(), game.world.map().height()]);
    }
    if let Some(survivor) = game.world.survivor() {
        result["survival"] = true.into();
        result["survivor"] = json!(survivor);
        result["survivor"]["stamina_max"] = game.world.stamina_max().into();
        result["movement"] = json!({
            "mode": if game.world.is_running() { "run" } else { "walk" },
            "can_run": game.world.can_run(),
            "auto_stopped": game.world.stopped_running(),
        });
        result["hp"] = game.world.hp().into();
        result["kills"] = game.world.kills().into();
        let armor = game
            .world
            .armor()
            .and_then(|item| game.world.armor_stats(item));
        let covers: Vec<_> = BodyPart::ALL
            .into_iter()
            .filter(|&part| armor.is_some_and(|stats| stats.covers(part)))
            .map(BodyPart::id)
            .collect();
        result["equipment"] = json!({
            "weapon": game.world.weapon().map(Item::id),
            "armor": game.world.armor().map(Item::id),
            "attack_damage": game.world.attack_damage(),
            "attack_cost": game.world.attack_cost(),
            "stamina_cost": game.world.stamina_cost(),
            "reach": game.world.reach(),
            "protection": game.world.protection(),
            "coverage": armor.map_or(0, |stats| stats.coverage),
            "covers": covers,
        });
        if let Some(part) = game.world.last_hit_part() {
            result["last_hit"] = json!({
                "part": part.id(),
                "blocked": game.world.last_hit_blocked(),
            });
        }
        result["zombies"] = game
            .world
            .zombies()
            .iter()
            .map(|z| json!({"id": z.kind.id(), "position": [z.position.x, z.position.y], "hp": z.hp}))
            .collect();
    }
    for item in Item::ALL {
        let count = game.world.count(item);
        if count > 0 {
            result["inventory"][item.id()] = count.into();
        }
    }
    result
}

fn load_mission(
    data: &Catalog,
    seed: Option<u64>,
    survivor: Option<Survivor>,
) -> Result<Mission<'_>> {
    match seed {
        Some(n) => Mission::valley(data, n, survivor)
            .with_context(|| format!("generating valley seed {n}")),
        None => Mission::new(data),
    }
}
