//! Cataclysm: Rusty Twilight terminal client and replay tool.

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
use std::path::PathBuf;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Catalog, Item};

use controls::{Mode, Session};
use mission::{Mission, Phase};
use view::{Language, View};

const NAME: &str = "Cataclysm: Rusty Twilight";
const DATA_HINT: &str = "could not load BN data. Use --data-dir PATH to select data/json";

const HELP: &str = "crt [--data-dir PATH] [--lang ko|en] [--seed N|random] [--survival]
    [--check-data | --list-maps | --mapgen ID | --overmap | --route | --demo | --replay KEYS]

  --data-dir PATH  BN JSON directory (data/json by default)
  --lang ko|en     Display language (Korean by default)
  --seed N|random  Choose a valley or map preview seed (u64)
  --survival       Add zombies to the valley (default seed 42). Step into Z to strike.
  --overmap        Print the regional map (default seed 0, or 42 with --survival)
  --route          Print a winning sequence for --replay
  --check-data     Validate tiles, palettes, supported maps and the mission
  --list-maps      List available BN mapgen ids, one per line
  --mapgen ID      Preview one 24x24 terrain and furniture map (default seed 0)
  --demo           Play a winning route and print the final map
  --replay KEYS    Simulate keys and print the final state as JSON
  -h, --help       Show help
  -V, --version    Print the version

Run crt without arguments to play the fixed relay mission.
Move with arrows, WASD, hjkl or numpad 1-9. Diagonals also use yubn.
Bump a door to open it, or type o/c followed by a direction to open/close.
In the valley, m toggles the overmap and g toggles guidance to the next goal.
Step on * or ! to pick up items. Press i for inventory, f to bandage in survival.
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
    let mut survival = false;
    let mut data_dir = None;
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
    let load = || Catalog::load(&data_dir).context(DATA_HINT);
    let load_maps = || Catalog::load_with_maps(&data_dir).context(DATA_HINT);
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
            let map = maps
                .build(&catalog, &id, seed)
                .context("could not generate map. Use --list-maps for supported ids")?;
            println!("{}", view::preview(&map, &id, seed, language));
        }
        Command::CheckData => {
            let (data, checked) = Catalog::check(&data_dir).context(DATA_HINT)?;
            let mission = load_mission(&data, seed, survival)?;
            let map = mission.world.map();
            let label = if seed.is_some() { "valley" } else { "relay" };
            let mut suffix = seed.map(|n| format!(" seed={n}")).unwrap_or_default();
            if survival {
                suffix.push_str(&format!(
                    " survival=true zombies={}",
                    mission.world.zombies().len()
                ));
            }
            println!(
                "{NAME} | terrain={} furniture={} {label}={}x{} palettes={} row_maps={checked} regional_templates={}{suffix}",
                data.terrains().len(),
                data.furnishings().len(),
                map.width(),
                map.height(),
                data.palette_names().len(),
                data.regional_template_count()
            );
        }
        Command::Route => {
            let data = load()?;
            let session = Session::new(load_mission(&data, seed, survival)?);
            if let Some(seed) = seed {
                let mode = if survival { " survival=true" } else { "" };
                eprintln!("seed={seed}{mode}");
            }
            println!("{}", session.solution());
        }
        Command::Replay(keys) => {
            let data = load()?;
            let mut session = Session::new(load_mission(&data, seed, survival)?);
            session.replay(&keys)?;
            println!("{}", report(&session.mission));
        }
        Command::Play | Command::Demo | Command::Overmap => {
            let data = load()?;
            let mut session = Session::new(load_mission(&data, seed, survival)?);
            if matches!(command, Command::Play)
                && io::stdin().is_terminal()
                && io::stdout().is_terminal()
            {
                let color = env::var_os("NO_COLOR").is_none();
                return Ok(terminal::play(session, View { language, color })?);
            }
            if matches!(command, Command::Overmap) {
                session.mode = Mode::Overmap;
            }
            if matches!(command, Command::Demo) {
                session.replay(&session.solution())?;
                ensure!(
                    session.mission.phase == Phase::Transmitted,
                    "demo did not reach the relay"
                );
            }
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
    if game.survival {
        result["survival"] = true.into();
        result["hp"] = game.world.hp().into();
        result["kills"] = game.world.kills().into();
        result["zombies"] = game
            .world
            .zombies()
            .iter()
            .map(|z| json!({"position": [z.position.x, z.position.y], "hp": z.hp}))
            .collect();
    }
    for (item, id) in [
        (Item::Battery, "medium_battery_cell"),
        (Item::Bandage, "bandages"),
    ] {
        let count = game.world.count(item);
        if count > 0 {
            result["inventory"][id] = count.into();
        }
    }
    result
}

fn load_mission(data: &Catalog, seed: Option<u64>, survival: bool) -> Result<Mission<'_>> {
    match seed {
        Some(n) => {
            let generate = if survival {
                Mission::survival
            } else {
                Mission::generate
            };
            generate(data, n).with_context(|| format!("generating valley seed {n}"))
        }
        None => Mission::new(data),
    }
}
