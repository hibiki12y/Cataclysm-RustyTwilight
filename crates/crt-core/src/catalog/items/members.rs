//! Loading an item asks for about a hundred members, and most records have
//! ten. A small set of the present keys answers the other questions.

use std::ops::Index;

use serde_json::Value;

/// A record in which `assigned` and `tags` look for a field and its edits.
pub(in crate::catalog) trait Row {
    fn member(&self, key: &str) -> Option<&Value>;

    /// The entry of a field in "relative", "extend" and similar members.
    fn edit(&self, kind: &str, key: &str) -> Option<&Value> {
        self.member(kind)?.get(key)
    }
}

impl Row for Value {
    fn member(&self, key: &str) -> Option<&Value> {
        self.get(key)
    }
}

#[derive(Clone, Copy)]
pub(in crate::catalog) struct Members<'a> {
    pub(in crate::catalog) row: &'a Value,
    present: u64,
}

impl<'a> Members<'a> {
    pub(super) fn new(row: &'a Value) -> Self {
        let keys = row.as_object().into_iter().flat_map(|row| row.keys());
        let present = keys.fold(0, |set, key| set | bit(key));
        Self { row, present }
    }

    pub(in crate::catalog) fn get(self, key: &str) -> Option<&'a Value> {
        if self.present & bit(key) == 0 {
            None
        } else {
            self.row.get(key)
        }
    }

    /// Whether `assigned` can find anything for this field.
    pub(super) fn touches(self, key: &str) -> bool {
        let edits = bit("relative") | bit("proportional");
        self.present & (bit(key) | edits) != 0
    }
}

impl Row for Members<'_> {
    fn member(&self, key: &str) -> Option<&Value> {
        self.get(key)
    }
}

impl Index<&str> for Members<'_> {
    type Output = Value;

    fn index(&self, key: &str) -> &Value {
        self.get(key).unwrap_or(&Value::Null)
    }
}

/// Different keys can share a bit, which only costs a search.
fn bit(key: &str) -> u64 {
    let (first, last) = match key.as_bytes() {
        [] => (0, 0),
        [only] => (*only, 0),
        [first, .., last] => (*first, *last),
    };
    let mix = usize::from(first) * 5 + usize::from(last) * 11 + key.len() * 23;
    1 << (mix % 64)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The set of present keys may only save work. Ask for present and absent
    /// keys, also some that share a bit, and compare with the plain record.
    #[test]
    fn answers_equal_those_of_the_record() {
        let row = json!({
            "id": "a", "price": 5, "": 1, "x": null,
            "relative": {"weight": 1}, "extend": {"flags": ["A"]},
        });
        let short = json!({"price": 5});
        let letters = ('a'..='z').flat_map(|a| ('a'..='z').map(move |b| format!("{a}{b}")));
        let known = ["id", "price", "", "x", "relative", "extend", "weight"];
        let keys: Vec<_> = letters.chain(known.map(str::to_owned)).collect();
        for row in [&row, &short, &json!({}), &json!(3)] {
            let members = Members::new(row);
            for key in &keys {
                assert_eq!(members.get(key), row.get(key), "{key}");
                assert_eq!(members[key], row[key], "{key}");
                assert_eq!(members.edit("relative", key), row.edit("relative", key));
            }
        }
        // An edit in "relative" can change every number.
        assert!(Members::new(&row).touches("weight"));
        assert!(!Members::new(&short).touches("weight"));
        assert!(Members::new(&short).touches("price"));
    }
}
