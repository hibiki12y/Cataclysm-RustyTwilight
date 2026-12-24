//! Pure rules for companion sleep: readiness, retry timer, waking threshold
//! and tick transitions. No `World`.

/// Thirty minutes between attempts to fall asleep.
pub(super) const LIE_RETRY_MOVES: u64 = 180_000;
/// Asleep companions wake once fatigue drops to this or below (becoming 0).
pub(super) const WAKE_FATIGUE: i32 = 25;

/// Whether a roll in `-8..=8` lets the sleeper fall asleep.
pub(super) fn ready(score: i32, roll: i32) -> bool {
    score + roll > 0
}

/// BN `rate_sleep_spot` readiness score for an ordinary companion.
pub(super) fn score(comfort: i32, fatigue: i32, stimulant: i32) -> i32 {
    let base = if fatigue < 192 {
        -((192 - fatigue) / 4)
    } else {
        (fatigue - 190) / 16
    };
    comfort + base - 2 * stimulant
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Context {
    pub fatigue: i32,
    pub no_danger: bool,
    pub follows: bool,
    pub player_sleeps: bool,
    pub allow_sleep: bool,
}

/// Whether the companion is currently permitted to seek a bed or try sleeping.
pub(super) fn may_sleep(ctx: Context) -> bool {
    let tired = ctx.fatigue >= 191 || (ctx.follows && ctx.player_sleeps && ctx.fatigue > 95);
    let permitted = ctx.allow_sleep || ctx.fatigue > 1000 || ctx.player_sleeps;
    ctx.no_danger && tired && permitted
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Phase {
    Awake,
    Seeking,
    Lying { retry: u64 },
    Asleep,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Action {
    Keep,
    Wake,
    Clear,
    Seek,
    Try,
}

/// Decide the next sleep state at a 5-minute tick after `settle_tick`.
pub(super) fn decide(phase: Phase, ctx: Context, now: u64) -> Action {
    match phase {
        Phase::Asleep if ctx.fatigue <= WAKE_FATIGUE => Action::Wake,
        Phase::Asleep => Action::Keep,
        Phase::Seeking | Phase::Lying { .. } if !may_sleep(ctx) => Action::Clear,
        Phase::Awake if may_sleep(ctx) => Action::Seek,
        Phase::Lying { retry } if now >= retry => Action::Try,
        Phase::Awake | Phase::Seeking | Phase::Lying { .. } => Action::Keep,
    }
}
