//! Formatting for the achievements list screen (KO & EN, 56x21 and 80x24).

use crt_core::{AchievementState, AchievementView};
use unicode_width::UnicodeWidthChar;

/// Format one achievement row truncated cleanly to `width` terminal columns.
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
    let mut out = String::new();
    let mut used = 0usize;
    for ch in line.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > width {
            break;
        }
        out.push(ch);
        used += w;
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    /// Verify Korean achievement names truncate by terminal display width so
    /// rows never overflow 56x21 or 80x24 screens.
    #[test]
    fn format_row_respects_korean_display_width() {
        let entry = AchievementView {
            id: "test".into(),
            name: "가나다라마바사아자차카타파하가나다라마바사아자차카타파하가나다라마바사아자차카타파하"
                .into(),
            description: None,
            state: AchievementState::Pending,
            hidden: false,
        };
        let narrow = format_row(&entry, true, 56);
        let wide = format_row(&entry, true, 80);
        assert!(narrow.width() <= 56, "width={}", narrow.width());
        assert!(wide.width() <= 80, "width={}", wide.width());
    }
}
