//! The one recorded form of a choice in a list, in ASCII without spaces:
//!
//! `{diary:3:e}` `{diary:3:body=ed959c}` `{look:0:@12.7}` `{zones:4:@12.7-15.9}`
//!
//! Text is the lower-case hexadecimal form of its UTF-8 bytes, so a letter
//! of the player can never become a command.
use std::{borrow::Cow, fmt};

use crt_core::Point;

use super::{plain_name, registered, Deed, TEXT_LIMIT};

/// The longest record that can be read, with room for the names and squares.
pub(crate) const RECORD_LIMIT: usize = TEXT_LIMIT * 2 + 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub panel: String,
    pub row: u64,
    pub deed: Deed,
}

impl fmt::Display for Record {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{{{}:{}:", self.panel, self.row)?;
        match &self.deed {
            Deed::Act(key) => write!(f, "{key}")?,
            Deed::Text { field, text } => {
                write!(f, "{field}=")?;
                for byte in text.bytes() {
                    write!(f, "{byte:02x}")?;
                }
            }
            Deed::Square(at) => write!(f, "@{}.{}", at.x, at.y)?,
            Deed::Area(a, b) => write!(f, "@{}.{}-{}.{}", a.x, a.y, b.x, b.y)?,
        }
        f.write_str("}")
    }
}

fn point(text: &str) -> Option<Point> {
    let (x, y) = text.split_once('.')?;
    Some(Point {
        x: x.parse().ok()?,
        y: y.parse().ok()?,
    })
}

fn text(digits: &str) -> Option<String> {
    if digits.len() % 2 != 0 || digits.len() > TEXT_LIMIT * 2 {
        return None;
    }
    let bytes: Option<Vec<_>> = (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).ok())
        .collect();
    String::from_utf8(bytes?).ok()
}

fn deed(body: &str) -> Option<Deed> {
    if let Some(squares) = body.strip_prefix('@') {
        return Some(match squares.split_once('-') {
            Some((a, b)) => Deed::Area(point(a)?, point(b)?),
            None => Deed::Square(point(squares)?),
        });
    }
    if let Some((field, digits)) = body.split_once('=') {
        return Some(Deed::Text {
            field: field.into(),
            text: text(digits)?,
        });
    }
    let mut keys = body.chars();
    let key = keys.next()?;
    keys.next().is_none().then_some(Deed::Act(key))
}

/// Read one complete record at the start of `s` and return the rest. Any
/// other spelling of the same choice is refused.
pub(crate) fn read(s: &str) -> Option<(Record, &str)> {
    let (body, rest) = s.strip_prefix('{')?.split_once('}')?;
    if !body.is_ascii() || body.len() > RECORD_LIMIT {
        return None;
    }
    let mut parts = body.splitn(3, ':');
    let record = Record {
        panel: parts.next()?.into(),
        row: parts.next()?.parse().ok()?,
        deed: deed(parts.next()?)?,
    };
    let whole = &s[..s.len() - rest.len()];
    let valid = plain_name(&record.panel) && record.deed.valid() && record.to_string() == whole;
    valid.then_some((record, rest))
}

/// The keys of a saved history without its records. None when a record is
/// cut, changed or belongs to an unknown list.
pub(crate) fn without_records(actions: &str) -> Option<Cow<'_, str>> {
    if !actions.contains(['{', '}']) {
        return Some(Cow::Borrowed(actions));
    }
    let mut keys = String::new();
    let mut rest = actions;
    while let Some(start) = rest.find('{') {
        keys.push_str(&rest[..start]);
        let (record, tail) = read(&rest[start..])?;
        registered(&record.panel)?;
        rest = tail;
    }
    keys.push_str(rest);
    (!keys.contains('}')).then_some(Cow::Owned(keys))
}

/// The first position from `offset` on that is not inside a record.
pub(crate) fn boundary(commands: &str, offset: usize) -> usize {
    match commands[..offset].rfind(['{', '}']) {
        Some(start) if commands[start..].starts_with('{') => commands[offset..]
            .find('}')
            .map_or(commands.len(), |end| offset + end + 1),
        _ => offset,
    }
}
