//! Cataclysm: Rusty Twilight terminal client and replay tool.

mod controls;
mod mission;
mod terminal;
mod view;

use std::env;
use std::io::{self, IsTerminal};
use std::path::PathBuf;

use anyhow::{bail, ensure, Context, Result};
use crt_core::Catalog;

use controls::{Session, DEMO};
use mission::{Mission, Phase};
use view::{Language, View};

const NAME: &str = "Cataclysm: Rusty Twilight";

const HELP: &str = "crt [--data-dir PATH] [--lang ko|en] [--check-data | --demo | --replay KEYS]

  --data-dir PATH  BN JSON directory (data/json by default)
  --lang ko|en     Display language (Korean by default)
  --check-data     Validate tiles, palettes, supported maps and the mission
  --demo           Play a winning route and print the final map
  --replay KEYS    Simulate keys and print the final state as JSON
  -h, --help       Show help
  -V, --version    Print the version

Move with arrows, WASD, hjkl or numpad 1-9. Diagonals also use yubn.
Bump a door to open it, or type o/c followed by a direction to open/close.
Wait with . or 5, restart with r, quit with q. Spaces in a replay are ignored.";

enum Command {
    Play,
    CheckData,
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
            "choose one of --check-data, --demo or --replay"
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
    let mut session = Session::new(Mission::new(&data)?);
    match command {
        Command::CheckData => {
            let map = session.mission.world.map();
            println!(
                "{NAME} | terrain={} furniture={} relay={}x{} palettes={} row_maps={checked}",
                data.terrains().len(),
                data.furnishings().len(),
                map.width(),
                map.height(),
                data.palette_names().len()
            );
        }
        Command::Replay(keys) => {
            session.replay(&keys)?;
            let game = &session.mission;
            let point = game.world.player();
            println!(
                "{}",
                serde_json::json!({
                    "phase": game.phase, "player": [point.x, point.y],
                    "elapsed_moves": game.world.elapsed_moves(), "remaining_moves": game.remaining()
                })
            );
        }
        Command::Play if io::stdin().is_terminal() && io::stdout().is_terminal() => {
            let color = env::var_os("NO_COLOR").is_none();
            terminal::play(session, View { language, color })?;
        }
        Command::Play | Command::Demo => {
            if matches!(command, Command::Demo) {
                session.replay(DEMO)?;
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
                .frame(&session, 80)
            );
        }
    }
    Ok(())
}
