//! The terminal client ends when its terminal is gone, and saves as Q does.
//! A pseudo-terminal stands in for the window, so no real terminal is needed.
#![cfg(target_os = "linux")]

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use rustix::process::{kill_process, Pid, Signal};
use rustix::pty::{grantpt, openpt, ptsname, unlockpt, OpenptFlags};
use rustix::termios::{tcgetattr, LocalModes};

/// Every frame of the client starts by clearing the screen.
const CLEAR: &[u8] = b"\x1b[2J";

struct Game {
    child: Child,
    /// The side of the window. Dropping it hangs the terminal up.
    window: File,
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Start a campaign that saves to `save`. It has no controlling terminal,
/// so a lost window sends it no signal.
fn start(save: &Path) -> Game {
    // A game that inherits this side would keep its own window open.
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
    let master = openpt(flags).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    rustix::io::ioctl_fionbio(&master, true).unwrap();
    let name = ptsname(&master, Vec::new()).unwrap();
    let side = OpenOptions::new()
        .read(true)
        .write(true)
        .open(name.to_str().unwrap())
        .unwrap();
    rustix::termios::tcsetwinsize(
        &side,
        rustix::termios::Winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        },
    )
    .unwrap();
    // setsid leaves the terminal of the test, if it has one.
    let child = Command::new("setsid")
        .arg(env!("CARGO_BIN_EXE_crt"))
        .args([
            "--data-dir",
            "../../data/json",
            "--campaign",
            "--lang",
            "en",
        ])
        .args(["--seed", "42", "--save"])
        .arg(save)
        .stdin(Stdio::from(side.try_clone().unwrap()))
        .stdout(Stdio::from(side.try_clone().unwrap()))
        .stderr(Stdio::from(side))
        .spawn()
        .unwrap();
    Game {
        child,
        window: File::from(master),
    }
}

impl Game {
    /// Read the screen until a new frame has arrived and the output rests.
    fn frame(&mut self) {
        let mut seen = Vec::new();
        let mut buffer = [0; 4096];
        let begun = Instant::now();
        let mut last = begun;
        loop {
            match self.window.read(&mut buffer) {
                Ok(n) if n > 0 => {
                    seen.extend_from_slice(&buffer[..n]);
                    last = Instant::now();
                }
                _ => sleep(Duration::from_millis(10)),
            }
            let cleared = seen.windows(CLEAR.len()).any(|w| w == CLEAR);
            if cleared && last.elapsed() > Duration::from_millis(200) {
                return;
            }
            assert!(begun.elapsed() < Duration::from_secs(120), "no frame");
        }
    }

    fn press(&mut self, keys: &str) {
        self.window.write_all(keys.as_bytes()).unwrap();
        self.frame();
    }

    /// The exit code, if the game ends within `limit`.
    fn ends(&mut self, limit: Duration) -> Option<i32> {
        let begun = Instant::now();
        while begun.elapsed() < limit {
            if let Some(status) = self.child.try_wait().unwrap() {
                return Some(status.code().unwrap_or(-1));
            }
            sleep(Duration::from_millis(20));
        }
        None
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("crt-hangup-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Wait a turn, so that the save of the end differs from the start.
fn played(save: &Path) -> Game {
    let mut game = start(save);
    game.frame();
    game.press("5");
    game
}

/// What it checks: closing the window at the map, in the action list, at a
/// question or inside a key sequence ends the game, and the save is the one
/// that Q writes. Why: the client used to run on and take a whole core, or
/// ended without saving. How: play one turn in a pseudo-terminal, save once
/// with Q, then repeat and drop the window instead.
#[test]
fn a_lost_terminal_saves_as_q_does() {
    let dir = folder("lost");
    let save = dir.join("q.json");
    let mut game = played(&save);
    game.window.write_all(b"q").unwrap();
    assert_eq!(game.ends(Duration::from_secs(60)), Some(0));
    let expected = fs::read(&save).unwrap();
    for (name, keys) in [("map", ""), ("list", "\x1bOP"), ("question", "r")] {
        let save = dir.join(format!("{name}.json"));
        let mut game = played(&save);
        if !keys.is_empty() {
            game.press(keys);
        }
        drop(std::mem::replace(
            &mut game.window,
            File::open("/dev/null").unwrap(),
        ));
        assert_eq!(game.ends(Duration::from_secs(10)), Some(0), "{name}");
        assert!(fs::read(&save).unwrap() == expected, "{name}");
    }
    // Half of an arrow key leaves the reader in the middle of a sequence.
    let save = dir.join("half.json");
    let mut game = played(&save);
    game.window.write_all(b"\x1b[").unwrap();
    sleep(Duration::from_millis(100));
    drop(std::mem::replace(
        &mut game.window,
        File::open("/dev/null").unwrap(),
    ));
    assert_eq!(game.ends(Duration::from_secs(10)), Some(0));
    assert!(fs::read(&save).unwrap() == expected);
    fs::remove_dir_all(dir).unwrap();
}

/// What it checks: SIGHUP ends the game with the same save while the window
/// is still open. Why: a hang-up used to kill the game without a save. How:
/// send the signal after one turn and compare with what Q writes.
#[test]
fn a_hang_up_signal_saves_as_q_does() {
    let dir = folder("signal");
    let save = dir.join("q.json");
    let mut game = played(&save);
    game.window.write_all(b"q").unwrap();
    assert_eq!(game.ends(Duration::from_secs(60)), Some(0));
    let expected = fs::read(&save).unwrap();
    let save = dir.join("signal.json");
    let mut game = played(&save);
    let pid = Pid::from_child(&game.child);
    kill_process(pid, Signal::Hup).unwrap();
    assert_eq!(game.ends(Duration::from_secs(10)), Some(0));
    assert!(fs::read(&save).unwrap() == expected);
    fs::remove_dir_all(dir).unwrap();
}

/// What it checks: SIGHUP also ends the game, with the save of Q and a
/// restored terminal, after half of an arrow key and after a sequence that
/// crossterm does not know (keypad 5). Why: crossterm then reads on until a
/// key is complete, and the game could not see the signal. How: keep the
/// window open, send the bytes and then the signal.
#[test]
fn a_hang_up_inside_a_key_sequence_saves_as_q_does() {
    let dir = folder("sequence");
    let save = dir.join("q.json");
    let mut game = played(&save);
    game.window.write_all(b"q").unwrap();
    assert_eq!(game.ends(Duration::from_secs(60)), Some(0));
    let expected = fs::read(&save).unwrap();
    for (name, keys) in [("half", "\x1b["), ("unknown", "\x1b[E")] {
        let save = dir.join(format!("{name}.json"));
        let mut game = played(&save);
        game.window.write_all(keys.as_bytes()).unwrap();
        sleep(Duration::from_millis(500));
        kill_process(Pid::from_child(&game.child), Signal::Hup).unwrap();
        assert_eq!(game.ends(Duration::from_secs(10)), Some(0), "{name}");
        assert!(fs::read(&save).unwrap() == expected, "{name}");
        let mode = tcgetattr(&game.window).unwrap();
        assert!(mode.local_modes.contains(LocalModes::ICANON), "{name}");
    }
    fs::remove_dir_all(dir).unwrap();
}

/// What it checks: a window that closes while the game still loads ends it,
/// with the save that Q writes at the start. Why: no hang-up signal reaches
/// it, and the game used to print a frame and panic instead. How: drop the
/// window right after the start.
#[test]
fn a_terminal_lost_while_loading_saves_as_q_does() {
    let dir = folder("loading");
    let save = dir.join("q.json");
    let mut game = start(&save);
    game.frame();
    game.window.write_all(b"q").unwrap();
    assert_eq!(game.ends(Duration::from_secs(60)), Some(0));
    let expected = fs::read(&save).unwrap();
    let save = dir.join("lost.json");
    let mut game = start(&save);
    sleep(Duration::from_millis(100));
    drop(std::mem::replace(
        &mut game.window,
        File::open("/dev/null").unwrap(),
    ));
    assert_eq!(game.ends(Duration::from_secs(120)), Some(0));
    assert!(fs::read(&save).unwrap() == expected);
    fs::remove_dir_all(dir).unwrap();
}
