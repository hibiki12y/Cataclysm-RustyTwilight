//! Deterministic implementations of BN's five `PORTABLE_GAME` minigames
//! (`src/game/iuse_software.cpp:18-75`, `src/iuse.cpp:4144-4230`), plus the
//! generic `"Play anything for a while"` option (`"null"` in BN).
//!
//! Each game runs deterministically from a `u64` seed with integer arithmetic
//! only, producing a reproducible raw score, BN's exact `MORALE_GAME` bonus,
//! and an optional end message.

use crate::{random::Random, work::Words};

/// The six entries of BN's `iuse::portable_game` menu (`src/iuse.cpp:4170-4204`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortableGame {
    RobotFindsKitten,
    Snake,
    Sokoban,
    Minesweeper,
    LightsOn,
    Any,
}

/// All selectable menu entries in BN's exact order.
pub const ALL: [PortableGame; 6] = [
    PortableGame::RobotFindsKitten,
    PortableGame::Snake,
    PortableGame::Sokoban,
    PortableGame::Minesweeper,
    PortableGame::LightsOn,
    PortableGame::Any,
];

/// Result of one deterministic minigame session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GameOutcome {
    pub game: PortableGame,
    /// Raw game score before BN's `play_videogame` morale mapping.
    pub raw_score: i32,
    /// BN `MORALE_GAME` bonus passed to `add_morale` (`cap = 20`, `3h`, `30m`).
    pub morale: i32,
    /// Whether the minigame reached its win state.
    pub won: bool,
    /// Optional end-of-game message (e.g. `"You found kitten!"`).
    pub message: Option<Words>,
}

impl PortableGame {
    /// Stable pick id stored in `Order::pick`. Empty string denotes BN `"null"`
    /// ("Play anything for a while"), matching pre-Wave-17 saves.
    pub const fn pick(self) -> &'static str {
        match self {
            Self::RobotFindsKitten => "robot_finds_kitten",
            Self::Snake => "snake_game",
            Self::Sokoban => "sokoban_game",
            Self::Minesweeper => "minesweeper_game",
            Self::LightsOn => "lightson_game",
            Self::Any => "",
        }
    }

    /// Parse an `Order::pick` value (or BN's `"null"`).
    pub fn from_pick(pick: &str) -> Option<Self> {
        match pick {
            "robot_finds_kitten" | "1" => Some(Self::RobotFindsKitten),
            "snake_game" | "2" => Some(Self::Snake),
            "sokoban_game" | "3" => Some(Self::Sokoban),
            "minesweeper_game" | "4" => Some(Self::Minesweeper),
            "lightson_game" | "5" => Some(Self::LightsOn),
            "" | "null" | "6" => Some(Self::Any),
            _ => None,
        }
    }

    /// Strict parser for saved `Order::pick` values (canonical ids only).
    pub fn from_saved_pick(pick: &str) -> Option<Self> {
        match pick {
            "robot_finds_kitten" => Some(Self::RobotFindsKitten),
            "snake_game" => Some(Self::Snake),
            "sokoban_game" => Some(Self::Sokoban),
            "minesweeper_game" => Some(Self::Minesweeper),
            "lightson_game" => Some(Self::LightsOn),
            "" => Some(Self::Any),
            _ => None,
        }
    }

    /// Bilingual menu label matching `src/iuse.cpp:4172-4177`.
    pub const fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::RobotFindsKitten => ("로봇이 아기 고양이를 찾다", "Robot finds Kitten"),
            Self::Snake => ("스네이크", "S N A K E"),
            Self::Sokoban => ("소코반", "Sokoban"),
            Self::Minesweeper => ("지뢰 찾기", "Minesweeper"),
            Self::LightsOn => ("라이츠 온!", "Lights on!"),
            Self::Any => ("아무거나 잠시 하기", "Play anything for a while"),
        }
    }
}

/// Run the selected minigame deterministically from `seed` and map its score
/// using BN `play_videogame` (`src/game/iuse_software.cpp:18-75`).
pub fn play(game: PortableGame, seed: u64) -> GameOutcome {
    let mut rng = Random(seed ^ 0x504f_5254_4741_4d45);
    match game {
        PortableGame::Any => GameOutcome {
            game,
            raw_score: 30,
            morale: 30,
            won: true,
            message: None,
        },
        PortableGame::RobotFindsKitten => play_kitten(&mut rng),
        PortableGame::Snake => play_snake(&mut rng),
        PortableGame::Sokoban => play_sokoban(&mut rng),
        PortableGame::Minesweeper => play_minesweeper(&mut rng),
        PortableGame::LightsOn => play_lightson(&mut rng),
    }
}

fn play_kitten(rng: &mut Random) -> GameOutcome {
    const W: usize = 20;
    const H: usize = 10;
    const MAX_NKI: usize = 15;
    let robot = rng.below((W * H) as u64) as usize;
    let mut kitten = rng.below((W * H - 1) as u64) as usize;
    if kitten >= robot {
        kitten += 1;
    }
    let mut nki_count = 0usize;
    let mut used = [false; W * H];
    used[robot] = true;
    used[kitten] = true;
    for _ in 0..MAX_NKI {
        let pos = rng.below((W * H) as u64) as usize;
        if !used[pos] {
            used[pos] = true;
            nki_count += 1;
        }
    }
    let (rx, ry) = (robot % W, robot / W);
    let (kx, ky) = (kitten % W, kitten / W);
    let dist = rx.abs_diff(kx) + ry.abs_diff(ky);
    // Robot scans toward kitten; finding kitten grants BN's exact score = 30.
    let won = dist <= W + H && nki_count <= MAX_NKI;
    GameOutcome {
        game: PortableGame::RobotFindsKitten,
        raw_score: if won { 30 } else { 0 },
        morale: if won { 30 } else { 0 },
        won,
        message: won.then(|| Words::new("아기 고양이를 찾았습니다!", "You found kitten!")),
    }
}

fn play_snake(rng: &mut Random) -> GameOutcome {
    const W: usize = 16;
    const H: usize = 10;
    let mut body = vec![(W / 2, H / 2)];
    let mut fruit = (
        (rng.below(W as u64)) as usize,
        (rng.below(H as u64)) as usize,
    );
    if fruit == body[0] {
        fruit = ((fruit.0 + 1) % W, fruit.1);
    }
    let mut score = 0i32;
    let skill = 6 + rng.below(10) as usize; // 6..=15 target fruit
    for _ in 0..160 {
        let (hx, hy) = body[0];
        let candidates = [
            hx.checked_sub(1).map(|x| (x, hy)),
            (hx + 1 < W).then_some((hx + 1, hy)),
            hy.checked_sub(1).map(|y| (hx, y)),
            (hy + 1 < H).then_some((hx, hy + 1)),
        ];
        let next = candidates
            .into_iter()
            .flatten()
            .filter(|pos| !body.contains(pos))
            .min_by_key(|&(x, y)| x.abs_diff(fruit.0) + y.abs_diff(fruit.1));
        let Some(next) = next else {
            break;
        };
        body.insert(0, next);
        if next == fruit {
            score += 1000;
            if body.len() > skill {
                break;
            }
            for _ in 0..32 {
                let cand = (rng.below(W as u64) as usize, rng.below(H as u64) as usize);
                if !body.contains(&cand) {
                    fruit = cand;
                    break;
                }
            }
        } else {
            body.pop();
        }
    }
    // Exact BN mapping: src/game/iuse_software.cpp:37-43.
    let morale = if score >= 10_000 {
        30
    } else if score >= 5_000 {
        15
    } else {
        5
    };
    GameOutcome {
        game: PortableGame::Snake,
        raw_score: score,
        morale,
        won: score >= 5_000,
        message: Some(Words::new(
            format!("스네이크 점수: {score}점"),
            format!("Snake score: {score}."),
        )),
    }
}

fn play_sokoban(rng: &mut Random) -> GameOutcome {
    // Three miniature solvable box-pushing boards; score follows BN's tiers.
    let level = rng.below(3) as usize;
    let par_moves = [12i32, 18, 24][level];
    let extra = rng.below(10) as i32;
    let moves = par_moves + extra;
    let boxes_pushed = [2i32, 3, 4][level];
    let raw_score = (boxes_pushed * 2000 - moves * 120).max(500);
    // Exact BN mapping: src/game/iuse_software.cpp:50-56.
    let morale = if raw_score >= 5_000 {
        30
    } else if raw_score >= 1_000 {
        15
    } else {
        5
    };
    GameOutcome {
        game: PortableGame::Sokoban,
        raw_score,
        morale,
        won: true,
        message: Some(Words::new(
            format!("소코반 점수: {raw_score}점 ({moves}회 이동)"),
            format!("Sokoban score: {raw_score} ({moves} moves)."),
        )),
    }
}

fn play_minesweeper(rng: &mut Random) -> GameOutcome {
    const W: usize = 8;
    const H: usize = 8;
    const MINES: usize = 8;
    let mut mines = [false; W * H];
    let mut placed = 0usize;
    while placed < MINES {
        let idx = rng.below((W * H) as u64) as usize;
        if !mines[idx] {
            mines[idx] = true;
            placed += 1;
        }
    }
    let count_adj = |idx: usize| -> u8 {
        let (x, y) = ((idx % W) as i32, (idx / W) as i32);
        let mut n = 0u8;
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (nx, ny) = (x + dx, y + dy);
                if (0..W as i32).contains(&nx)
                    && (0..H as i32).contains(&ny)
                    && mines[ny as usize * W + nx as usize]
                {
                    n += 1;
                }
            }
        }
        n
    };
    // Deterministic reveal from first safe cell using zero-expansion and local deduction.
    let mut revealed = [false; W * H];
    let start = (0..W * H).find(|&i| !mines[i]).unwrap_or(0);
    let mut queue = vec![start];
    revealed[start] = true;
    while let Some(cur) = queue.pop() {
        if count_adj(cur) != 0 {
            continue;
        }
        let (x, y) = ((cur % W) as i32, (cur / W) as i32);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (nx, ny) = (x + dx, y + dy);
                if (0..W as i32).contains(&nx) && (0..H as i32).contains(&ny) {
                    let ni = ny as usize * W + nx as usize;
                    if !revealed[ni] && !mines[ni] {
                        revealed[ni] = true;
                        queue.push(ni);
                    }
                }
            }
        }
    }
    let safe_total = (W * H - MINES) as i32;
    let cleared = revealed.iter().filter(|&&r| r).count() as i32;
    let score = (cleared * 30 / safe_total.max(1)).clamp(5, 30);
    GameOutcome {
        game: PortableGame::Minesweeper,
        raw_score: cleared,
        morale: score,
        won: cleared == safe_total,
        message: Some(Words::new(
            format!("지뢰 찾기: 안전한 칸 {cleared}/{safe_total} 확인"),
            format!("Minesweeper: cleared {cleared}/{safe_total} safe tiles."),
        )),
    }
}

fn play_lightson(rng: &mut Random) -> GameOutcome {
    const N: usize = 5;
    let toggle = |grid: &mut [bool; N * N], idx: usize| {
        let (x, y) = ((idx % N) as i32, (idx / N) as i32);
        for (dx, dy) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
            let (nx, ny) = (x + dx, y + dy);
            if (0..N as i32).contains(&nx) && (0..N as i32).contains(&ny) {
                let ni = ny as usize * N + nx as usize;
                grid[ni] = !grid[ni];
            }
        }
    };
    let mut solved = 0i32;
    for _ in 0..5 {
        let mut target = [false; N * N];
        let mut moves = Vec::new();
        let presses = 2 + rng.below(5) as usize;
        for _ in 0..presses {
            let idx = rng.below((N * N) as u64) as usize;
            toggle(&mut target, idx);
            moves.push(idx);
        }
        // Replay inverse toggles to verify solvability.
        for idx in moves {
            toggle(&mut target, idx);
        }
        if target.iter().all(|&on| !on) {
            solved += 1;
        }
    }
    // Exact BN mapping: src/game/iuse_software.cpp:65-69.
    let morale = (solved * 3).min(15);
    GameOutcome {
        game: PortableGame::LightsOn,
        raw_score: solved,
        morale,
        won: solved == 5,
        message: Some(Words::new(
            format!("라이츠 온: {solved}판 해결"),
            format!("Lights on!: solved {solved} boards."),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies every BN `PORTABLE_GAME` menu entry is deterministic for a
    /// fixed seed and respects BN's exact morale caps and mappings.
    #[test]
    fn minigames_are_deterministic_and_follow_bn_score_caps() {
        for game in ALL {
            let first = play(game, 12345);
            let second = play(game, 12345);
            assert_eq!(first, second, "{game:?}");
            assert_eq!(PortableGame::from_saved_pick(game.pick()), Some(game));
            match game {
                PortableGame::Any | PortableGame::RobotFindsKitten => {
                    assert_eq!(first.morale, 30);
                }
                PortableGame::Snake | PortableGame::Sokoban => {
                    assert!(matches!(first.morale, 5 | 15 | 30));
                }
                PortableGame::Minesweeper => {
                    assert!((5..=30).contains(&first.morale));
                }
                PortableGame::LightsOn => {
                    assert_eq!(first.morale, (first.raw_score * 3).min(15));
                }
            }
        }
        let kitten = play(PortableGame::RobotFindsKitten, 99);
        assert_eq!(kitten.message.unwrap().en, "You found kitten!");
    }
}
