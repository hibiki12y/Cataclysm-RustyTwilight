//! Formatting for the achievements list screen (KO & EN, 56x21 and 80x24).

use crt_core::{AchievementState, AchievementView};

/// Format one achievement row truncated cleanly to `width` columns.
#[allow(dead_code)]
pub fn format_row(entry: &AchievementView, korean: bool, width: usize) -> String {
    let badge = match entry.state {
        AchievementState::Achieved { .. } => {
            if korean {
                "[달성]"
            } else {
                "[DONE]"
            }
        }
        AchievementState::Failed => {
            if korean {
                "[실패]"
            } else {
                "[FAIL]"
            }
        }
        AchievementState::Unachievable => {
            if korean {
                "[불가]"
            } else {
                "[N/A ]"
            }
        }
        AchievementState::Pending => {
            if korean {
                "[진행]"
            } else {
                "[OPEN]"
            }
        }
    };
    let name = if entry.hidden {
        "???"
    } else {
        entry.name.as_str()
    };
    let line = format!("{badge} {name}");
    line.chars().take(width).collect()
}

/// Format header summary counts (`achieved / total`).
#[allow(dead_code)]
pub fn format_header(entries: &[AchievementView], korean: bool) -> String {
    let done = entries
        .iter()
        .filter(|e| matches!(e.state, AchievementState::Achieved { .. }))
        .count();
    let total = entries.len();
    if korean {
        format!("업적 {done}/{total}")
    } else {
        format!("Achievements {done}/{total}")
    }
}
