//! The passive relic values of the selected item that have no rule yet.

use unicode_width::UnicodeWidthStr;

use super::View;

/// At most this many rows of the item list.
pub(super) const RELIC_ROWS: u16 = 2;

impl View {
    /// BN's ids name the values. The ones that its own items use have words.
    fn relic_value<'a>(&self, id: &'a str) -> &'a str {
        let tr = |ko, en| self.language.text(ko, en);
        match id {
            "NOISE" => tr("소음", "noise"),
            "BLISTER_COUNT" => tr("물집", "blisters"),
            "FLASH_PROTECTION" => tr("섬광 방호", "flash guard"),
            "CLAIRVOYANCE" => tr("투시", "clairvoyance"),
            "special_vision" => tr("특수 시야", "special sight"),
            "ench_effects" => tr("상태 효과", "effects"),
            "mutations" => tr("변이", "mutations"),
            "hit_you_effect" => tr("명중 효과", "on hit"),
            "intermittent_activation" => tr("간헐 발동", "at times"),
            "flags" => tr("특성", "flags"),
            id if id.starts_with("CLIMATE_CONTROL") => tr("온도 조절", "climate"),
            id if id.starts_with("RANGED_") => tr("사격 보정", "shooting"),
            id => id,
        }
    }

    /// The names of `values` behind a heading, in rows of `width` columns.
    pub(super) fn relic_note(&self, values: &[&str], width: usize) -> Vec<String> {
        if values.is_empty() {
            return Vec::new();
        }
        let mut names: Vec<&str> = values.iter().map(|id| self.relic_value(id)).collect();
        names.dedup();
        let mut rows = vec![self
            .language
            .text("미지원 효과:", "No effect yet:")
            .to_owned()];
        for name in names {
            let room = rows.len() < usize::from(RELIC_ROWS);
            let row = rows.last_mut().expect("heading");
            if row.width() + 2 + name.width() > width && room {
                rows.push(format!("  {name}"));
            } else {
                let gap = if row.ends_with(':') { " " } else { ", " };
                row.push_str(gap);
                row.push_str(name);
            }
        }
        rows
    }
}
