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
use std::io::{self, IsTerminal};
use std::path::PathBuf;

use anyhow::{bail, ensure, Context, Result};
use crt_core::Catalog;

use controls::{Mode, Session};
use mission::{Mission, Phase};
use view::{Language, View};

const NAME: &str = "Cataclysm: Rusty Twilight";

const HELP: &str = "crt [--data-dir PATH] [--lang ko|en] [--seed N|random]
    [--check-data | --overmap | --route | --demo | --replay KEYS]

  --data-dir PATH  BN JSON directory (data/json by default)
  --lang ko|en     Display language (Korean by default)
  --seed N|random  Generate a valley (u64 seed), omit for the fixed relay
  --overmap        Print the regional map (default seed 0)
  --route          Print a winning sequence for --replay
  --check-data     Validate tiles, palettes, supported maps and the mission
  --demo           Play a winning route and print the final map
  --replay KEYS    Simulate keys and print the final state as JSON
  -h, --help       Show help
  -V, --version    Print the version

Move with arrows, WASD, hjkl or numpad 1-9. Diagonals also use yubn.
Bump a door to open it, or type o/c followed by a direction to open/close.
In the valley, m toggles the overmap and g toggles guidance to the next goal.
Wait with . or 5, restart with r, quit with q. Spaces in a replay are ignored.";

enum Command {
    Play,
    CheckData,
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
            "choose one of --check-data, --overmap, --route, --demo or --replay"
        );
        command = selected;
    }

    let data_dir = data_dir.unwrap_or_else(default_data_dir);
    let (data, checked) = if matches!(command, Command::CheckData) {
        Catalog::check(&data_dir)
    } else {
        Catalog::load(&data_dir).map(|data| (data, 0))
    }
    .context("could not load BN data. Use --data-dir PATH to select data/json")?;
    if matches!(command, Command::Overmap) {
        seed.get_or_insert(0);
    }
    let mission = match seed {
        Some(n) => {
            Mission::generate(&data, n).with_context(|| format!("generating valley seed {n}"))?
        }
        None => Mission::new(&data)?,
    };
    let mut session = Session::new(mission);
    match command {
        Command::CheckData => {
            let map = session.mission.world.map();
            let label = if seed.is_some() { "valley" } else { "relay" };
            let suffix = seed.map(|n| format!(" seed={n}")).unwrap_or_default();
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
            if let Some(seed) = seed {
                eprintln!("seed={seed}");
            }
            println!("{}", session.solution());
        }
        Command::Replay(keys) => {
            session.replay(&keys)?;
            let game = &session.mission;
            let point = game.world.player();
            let mut result = serde_json::json!({
                "phase": game.phase, "player": [point.x, point.y],
                "elapsed_moves": game.world.elapsed_moves(), "remaining_moves": game.remaining()
            });
            if let Some(seed) = seed {
                result["seed"] = seed.into();
                result["battery"] = serde_json::json!([game.battery.x, game.battery.y]);
                result["relay"] = serde_json::json!([game.relay.x, game.relay.y]);
                result["world_size"] =
                    serde_json::json!([game.world.map().width(), game.world.map().height()]);
            }
            println!("{result}");
        }
        Command::Play if io::stdin().is_terminal() && io::stdout().is_terminal() => {
            let color = env::var_os("NO_COLOR").is_none();
            terminal::play(session, View { language, color })?;
        }
        Command::Play | Command::Demo | Command::Overmap => {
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
