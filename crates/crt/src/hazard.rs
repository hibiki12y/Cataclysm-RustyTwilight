//! The field under a new survivor, as --hazard names it.
use std::ffi::OsString;

use crt_core::{Catalog, FieldKind};

use crate::compat::Notice;

pub(crate) type Hazard = (FieldKind, u8);

/// Read FIELD:INTENSITY. `check` compares it with the data once that is loaded.
pub(crate) fn parse(arg: Option<OsString>) -> Result<Hazard, Notice> {
    let text = arg.and_then(|s| s.into_string().ok());
    let (id, level) = text
        .as_deref()
        .and_then(|s| s.split_once(':'))
        .ok_or_else(|| {
            Notice::new(
                "--hazard 뒤에 필드:강도가 필요합니다. 예: --hazard fd_smoke:2",
                "--hazard requires FIELD:INTENSITY, for example --hazard fd_smoke:2",
            )
        })?;
    let field = FieldKind::from_id(id).ok_or_else(|| unknown(id))?;
    let intensity = level.parse().ok().filter(|n| (1..=3).contains(n));
    let intensity = intensity.ok_or_else(|| {
        Notice::new(
            "--hazard의 강도는 1-3이어야 합니다",
            "hazard intensity must be 1-3",
        )
    })?;
    Ok((field, intensity))
}

/// Some fields have fewer than three intensities.
pub(crate) fn check((field, intensity): Hazard, data: &Catalog) -> Result<(), Notice> {
    let highest = data.field_levels(field);
    if intensity <= highest {
        return Ok(());
    }
    let id = field.id();
    Err(Notice {
        ko: format!(
            "필드 {id}의 최고 강도는 {highest}입니다. 강도 {intensity}은(는) 쓸 수 없습니다"
        ),
        en: format!("{id} has no intensity {intensity}. Its highest intensity is {highest}"),
    })
}

/// BN has about a hundred fields. Name only those that may be meant.
fn unknown(id: &str) -> Notice {
    let similar = similar(id).join(", ");
    let (ko, en) = if similar.is_empty() {
        (String::new(), String::new())
    } else {
        (
            format!(". 비슷한 필드: {similar}"),
            format!(". Similar fields: {similar}"),
        )
    };
    Notice {
        ko: format!(
            "알 수 없는 필드 {id:?}{ko}. 모든 필드는 BN 데이터의 field_type.json에 있습니다"
        ),
        en: format!(
            "unknown hazard field {id:?}{en}. field_type.json in the BN data lists every field"
        ),
    }
}

/// Up to six ids. Those that begin with the text come first, then those with
/// a typing mistake, and last those that only hold the text.
fn similar(id: &str) -> Vec<&'static str> {
    const PREFIX: &str = "fd_";
    let id = id.to_ascii_lowercase();
    let name = id.strip_prefix(PREFIX).unwrap_or(&id);
    let length = name.chars().count();
    let rank = |known: &str| {
        let mistakes = distance(name, known);
        if length > 2 && known.starts_with(name) {
            Some(0)
        } else if mistakes <= length / 3 {
            Some(mistakes)
        } else {
            (length > 2 && known.contains(name)).then_some(usize::MAX)
        }
    };
    let mut near = FieldKind::ALL
        .iter()
        .filter_map(|kind| Some((rank(kind.id().strip_prefix(PREFIX)?)?, kind.id())))
        .collect::<Vec<_>>();
    near.sort_by_key(|(rank, _)| *rank);
    near.into_iter().map(|(_, id)| id).take(6).collect()
}

/// How many letters have to be added, removed or replaced.
fn distance(a: &str, b: &str) -> usize {
    let mut row = (0..=b.len()).collect::<Vec<_>>();
    for (i, x) in a.chars().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.chars().enumerate() {
            let replaced = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = replaced.min(row[j] + 1).min(corner + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(text: &str) -> Notice {
        parse(Some(text.into())).unwrap_err()
    }

    /// A player who mistypes a field needs its id and not the ids of all
    /// fields. Check a slip, a missing prefix, a part of several ids and a
    /// word without any relation. The answer stays short in both languages.
    #[test]
    fn an_unknown_field_names_only_similar_ones() {
        for (text, similar) in [
            ("fd_smok:1", &["fd_smoke", "fd_smoke_vent"][..]),
            ("fire:1", &["fd_fire", "fd_fire_vent"]),
            ("FD_FIRE:1", &["fd_fire"]),
            ("fd_eletricity:1", &["fd_electricity"]),
            ("fd_nowhere:1", &[]),
            ("fd_null:1", &[]),
            (":1", &[]),
        ] {
            let Notice { ko, en } = refused(text);
            for line in [&ko, &en] {
                assert!(similar.iter().all(|id| line.contains(id)), "{line}");
                assert!(line.contains("field_type.json"), "{line}");
                assert!(line.len() < 260, "{line}");
            }
            assert_eq!(en.contains("Similar"), !similar.is_empty(), "{en}");
            assert_eq!(ko.contains("비슷한"), !similar.is_empty(), "{ko}");
        }
    }

    /// Everything else that can be wrong with the text has its own reason,
    /// and a valid text gives the field.
    #[test]
    fn a_malformed_hazard_says_what_is_missing() {
        for (text, reason) in [
            ("fd_fire", "FIELD:INTENSITY"),
            ("fd_fire:0", "1-3"),
            ("fd_fire:4", "1-3"),
            ("fd_fire:-1", "1-3"),
            ("fd_fire:", "1-3"),
        ] {
            assert!(refused(text).en.contains(reason), "{text}");
        }
        assert!(parse(None).unwrap_err().en.contains("FIELD:INTENSITY"));
        assert_eq!(parse(Some("fd_fire:3".into())), Ok((FieldKind::Fire, 3)));
    }
}
