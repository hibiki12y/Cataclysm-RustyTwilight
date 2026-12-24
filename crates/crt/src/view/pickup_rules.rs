//! Compact KO/EN rendering for auto-pickup rules (fits 56x21 and 80x24).
use super::super::controls::pickup_rules::rule_badge;
use crt_core::PickupRule;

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
    lines.push(title.chars().take(width).collect());
    let limit = max_rows.saturating_sub(2);
    if rules.is_empty() {
        let empty = if korean {
            "(규칙 없음)"
        } else {
            "(no rules)"
        };
        lines.push(empty.chars().take(width).collect());
    } else {
        for (i, rule) in rules.iter().take(limit).enumerate() {
            let line = format!("{} {} {}", i + 1, rule_badge(rule), rule.pattern);
            lines.push(line.chars().take(width).collect());
        }
    }
    let hint = if korean {
        "a:추가 d:삭제 Space:켜기/끄기"
    } else {
        "a:add d:delete Space:toggle"
    };
    lines.push(hint.chars().take(width).collect());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: KO/EN pickup rule view fits 56x21 and 80x24 with title and key hints.
    /// Why: minimum terminal size must never drop key hints or exceed width.
    /// How: render sample rules in both languages at both sizes and check bounds.
    #[test]
    fn pickup_rules_view_fits_both_languages_and_sizes() {
        let rules = vec![
            PickupRule {
                pattern: "ammo_*".into(),
                exclude: false,
                enabled: true,
            },
            PickupRule {
                pattern: "rock".into(),
                exclude: true,
                enabled: true,
            },
        ];
        for (cols, rows) in [(56usize, 21usize), (80, 24)] {
            for korean in [true, false] {
                let out = render_rules(&rules, korean, cols, rows);
                assert!(out.len() <= rows);
                assert!(out.iter().all(|l| l.chars().count() <= cols));
                assert!(out.last().unwrap().contains("Space"));
            }
        }
    }
}
