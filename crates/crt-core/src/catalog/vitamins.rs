//! BN's `vitamin` records: the limits, the pace at which the body uses one up
//! and the levels of deficiency and excess.

use super::Catalog;
use serde_json::Value;

/// One `vitamin` record.
#[derive(Clone, Debug, Default)]
pub(crate) struct VitaminKind {
    /// `vit_type` "vitamin", which the option NO_VITAMINS switches off.
    pub(crate) real: bool,
    pub(crate) min: i32,
    pub(crate) max: i32,
    /// Seconds in which the body uses one unit. Zero uses none.
    pub(crate) rate: i32,
    pub(crate) deficiency: Option<String>,
    pub(crate) excess: Option<String>,
    disease: Vec<(i32, i32)>,
    disease_excess: Vec<(i32, i32)>,
}

impl VitaminKind {
    pub(in crate::catalog) fn read(record: &Value) -> Self {
        let number = |value: &Value| {
            value
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(0)
        };
        let ranges = |key: &str| {
            let rows = record[key].as_array().into_iter().flatten();
            rows.map(|row| (number(&row[0]), number(&row[1]))).collect()
        };
        let effect = |key: &str| record[key].as_str().map(str::to_owned);
        Self {
            real: record["vit_type"] == "vitamin",
            min: number(&record["min"]),
            max: number(&record["max"]),
            rate: record["rate"].as_str().map_or(0, duration),
            deficiency: effect("deficiency"),
            excess: effect("excess"),
            disease: ranges("disease"),
            disease_excess: ranges("disease_excess"),
        }
    }

    /// BN `vitamin::severity`: a positive level of deficiency, a negative one
    /// of excess, or zero. The ends of a range can be in either order.
    pub(crate) fn severity(&self, level: i32) -> i32 {
        let find = |ranges: &[(i32, i32)]| {
            let holds = |&(a, b): &(i32, i32)| (a.min(b)..=a.max(b)).contains(&level);
            ranges.iter().position(holds).map(|at| at as i32 + 1)
        };
        find(&self.disease)
            .or_else(|| find(&self.disease_excess).map(|n| -n))
            .unwrap_or(0)
    }
}

/// A BN duration such as "15 m" or "4 h", in seconds.
fn duration(text: &str) -> i32 {
    let text = text.trim();
    let split = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let unit = match unit.trim() {
        "s" | "second" | "seconds" => 1,
        "m" | "minute" | "minutes" => 60,
        "h" | "hour" | "hours" => 3600,
        "d" | "day" | "days" => 86_400,
        _ => 0,
    };
    number
        .trim()
        .parse::<i32>()
        .unwrap_or(0)
        .saturating_mul(unit)
}

impl Catalog {
    pub(crate) fn vitamin_kind(&self, id: &str) -> Option<&VitaminKind> {
        self.items.vitamins.get(id)
    }

    /// Every vitamin in the order of the ids.
    pub(crate) fn vitamin_kinds(&self) -> impl Iterator<Item = (&str, &VitaminKind)> {
        let kinds = self.items.vitamins.iter();
        kinds.map(|(id, kind)| (id.as_str(), kind))
    }

    /// The option NO_VITAMINS.
    pub(crate) fn no_vitamins(&self) -> bool {
        self.items.no_vitamins
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The stages that decide each effect: a record with reversed ranges as in
    /// BN's calcium, checked at both ends of each range.
    #[test]
    fn severity_counts_the_ranges_of_a_record() {
        let kind = VitaminKind::read(
            &json!({"vit_type": "vitamin", "min": -12000, "rate": "15 m",
            "disease": [[-4800, -5600], [-5601, -6400]], "disease_excess": [[10, 19]]}),
        );
        assert_eq!(kind.rate, 900);
        let levels = [-4799, -4800, -5600, -5601, -6400, -6401, 9, 10, 19, 20];
        let stages: Vec<_> = levels.iter().map(|&n| kind.severity(n)).collect();
        assert_eq!(stages, [0, 1, 1, 2, 2, 0, 0, -1, -1, 0]);
    }
}
