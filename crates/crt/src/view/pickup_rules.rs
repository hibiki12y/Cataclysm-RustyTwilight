//! Compact KO/EN rendering for auto-pickup rules (fits 56x21 and 80x24).
use super::super::controls::pickup_rules::rule_badge;
use crt_core::PickupRule;
use unicode_width::UnicodeWidthChar;

/// Truncate `text` so its terminal display width never exceeds `max_cols`.
fn truncate_cols(text: &str, max_cols: usize) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w > max_cols {
            break;
        }
        out.push(ch);
        used += w;
    }
    out
}

/// Render the auto-pickup rule list bounded to `width` columns and `max_rows` lines.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn render_rules(
    rules: &[PickupRule],
    korean: bool,
    width: usize,
    max_rows: usize,
) -> Vec<String> {
    let mut lines = Vec::new();
    let title = if korean {
        "자동 줍기 규칙 (뒤 규칙 우선)"
    } else {
        "Auto-pickup rules (last match wins)"
    };
    lines.push(truncate_cols(title, width));
    let limit = max_rows.saturating_sub(2);
    if rules.is_empty() {
        let empty = if korean {
            "(규칙 없음)"
        } else {
            "(no rules)"
        };
        lines.push(truncate_cols(empty, width));
    } else {
        for (i, rule) in rules.iter().take(limit).enumerate() {
            let line = format!("{} {} {}", i + 1, rule_badge(rule), rule.pattern);
            lines.push(truncate_cols(&line, width));
        }
    }
    let hint = if korean {
        "a:추가 d:삭제 Space:켜기/끄기"
    } else {
        "a:add d:delete Space:toggle"
    };
    lines.push(truncate_cols(hint, width));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    /// What: KO/EN pickup rule view fits 56x21 and 80x24 with title and key hints.
    /// Why: Hangul characters are 2 columns wide, so char-count truncation overflows.
    /// How: render sample rules including a long Korean pattern and assert display width.
    #[test]
    fn pickup_rules_view_fits_both_languages_and_sizes() {
        let rules = vec![
            PickupRule {
                pattern: "ammo_*".into(),
                exclude: false,
                enabled: true,
            },
            PickupRule {
                pattern: "매우긴한글자동줍기규칙패턴테스트".repeat(3),
                exclude: true,
                enabled: true,
            },
        ];
        for (cols, rows) in [(56usize, 21usize), (80, 24)] {
            for korean in [true, false] {
                let out = render_rules(&rules, korean, cols, rows);
                assert!(out.len() <= rows);
                assert!(
                    out.iter()
                        .all(|l| UnicodeWidthStr::width(l.as_str()) <= cols),
                    "line exceeded {cols} cols: {out:?}"
                );
                assert!(out.last().unwrap().contains("Space"));
            }
        }
    }
}
