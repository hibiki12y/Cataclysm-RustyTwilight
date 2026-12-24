//! BN's melee_actor and bite_actor: the values of one bite, scratch, smash or
//! other contact of a species. The registry already laid the changes of the
//! monster over the table row, as BN does: effects are added to the table's,
//! body parts are replaced by name, everything else is replaced.

use super::{AttackDeclaration, SpecialAttack, Tactics};
use crate::{BodyPart, DamageType};
use serde::Serialize;
use serde_json::{json, Value};

/// One damage unit with the armor share and the factor after armor that BN
/// keeps for each unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ContactUnit {
    pub(crate) kind: DamageType,
    pub(crate) amount: u16,
    pub(crate) penetration: u16,
    pub(crate) armor: f64,
    pub(crate) factor: f64,
}

/// Where an effect of a contact goes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) enum EffectPart {
    Hit,
    Whole,
    /// The BN name of a body part.
    Named(String),
}

/// BN's mon_effect_data.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct ContactEffect {
    pub(crate) id: String,
    pub(crate) seconds: u32,
    pub(crate) part: EffectPart,
    pub(crate) chance: u8,
}

/// An attack of BN's melee_actor or bite_actor.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ContactAttack {
    pub(crate) damage: Vec<ContactUnit>,
    /// min_mul and max_mul, one factor for the whole attack.
    pub(crate) scale: [f64; 2],
    /// None uses the melee skill of the monster.
    pub(crate) accuracy: Option<u16>,
    pub(crate) requires_grab: bool,
    /// throw_strength
    pub(crate) force: u16,
    /// Empty takes the ordinary hit table.
    pub(crate) parts: Vec<(BodyPart, f64)>,
    pub(crate) effects: Vec<ContactEffect>,
    /// Some only for a bite.
    pub(crate) no_infection: Option<u16>,
}

// `read` bounds every float to a finite range, so equality is reflexive.
impl Eq for ContactAttack {}

/// BN folds feet, hands and the mouth into the parts that CRT has.
pub(crate) fn body_part(name: &str) -> Option<BodyPart> {
    match name {
        "foot_l" => Some(BodyPart::LegL),
        "foot_r" => Some(BodyPart::LegR),
        "hand_l" => Some(BodyPart::ArmL),
        "hand_r" => Some(BodyPart::ArmR),
        "mouth" => Some(BodyPart::Head),
        _ => serde_json::from_value(Value::String(name.into())).ok(),
    }
}

impl ContactEffect {
    /// BN's load_mon_effect_data for a list. An effect of no time and a
    /// permanent one, which no data has, are left out.
    pub(crate) fn list(raw: &Value) -> Vec<Self> {
        let rows = raw.as_array().into_iter().flatten();
        rows.filter_map(Self::read).collect()
    }

    fn read(row: &Value) -> Option<Self> {
        let id = row["id"].as_str()?;
        let seconds = u32::try_from(row["duration"].as_i64().unwrap_or(0)).ok()?;
        let chance = row["chance"].as_i64().unwrap_or(100).clamp(0, 100) as u8;
        if seconds == 0 || row["permanent"] == true {
            return None;
        }
        let part = if row["affect_hit_bp"] == true {
            EffectPart::Hit
        } else {
            row["bp"]
                .as_str()
                .filter(|name| body_part(name).is_some())
                .map_or(EffectPart::Whole, |name| EffectPart::Named(name.into()))
        };
        Some(Self {
            id: id.into(),
            seconds,
            part,
            chance,
        })
    }
}

fn number(value: &Value, default: f64, max: f64) -> Option<f64> {
    let n = value.as_f64().unwrap_or(default);
    (0.0..=max).contains(&n).then_some(n)
}

/// A unit of BN's load_damage_instance. A type that CRT does not have is left
/// out and the rest of the attack stays.
fn unit(row: &Value) -> Option<Option<ContactUnit>> {
    let Ok(kind) = serde_json::from_value::<DamageType>(row["damage_type"].clone()) else {
        return Some(None);
    };
    let whole = |key: &str| number(&row[key], 0., f64::from(u16::MAX)).map(|n| n as u16);
    Some(Some(ContactUnit {
        kind,
        amount: whole("amount")?,
        penetration: whole("armor_penetration")?,
        armor: number(&row["armor_multiplier"], 1., 100.)?,
        factor: number(&row["damage_multiplier"], 1., 100.)?,
    }))
}

impl ContactAttack {
    /// None for a declaration of another actor, and for values that no BN
    /// data has: such an attack keeps the plain rule of CRT.
    pub(crate) fn read(declared: &AttackDeclaration) -> Option<Self> {
        let bite = match declared.actor.as_deref() {
            Some("melee") => false,
            Some("bite") => true,
            _ => return None,
        };
        let row = &declared.settings;
        let listed = match &row["damage_max_instance"] {
            Value::Array(units) => units.clone(),
            // BN reads an object wrongly. CRT's own catalogs use one unit.
            one @ Value::Object(_) => vec![one.clone()],
            _ => vec![json!({"damage_type": "bash", "amount": 9})],
        };
        let damage = listed
            .iter()
            .map(unit)
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect();
        let scale = [
            number(&row["min_mul"], 0.5, 100.)?,
            number(&row["max_mul"], 1., 100.)?,
        ];
        if scale[0] > scale[1] {
            return None;
        }
        // A negative accuracy is BN's "use the melee skill".
        let accuracy = match row["accuracy"].as_i64() {
            Some(n) if n >= 0 => Some(u16::try_from(n).ok().filter(|&n| n <= 1000)?),
            _ => None,
        };
        let force = number(&row["throw_strength"], 0., f64::from(u16::MAX))? as u16;
        let mut parts = Vec::new();
        for pair in row["body_parts"].as_array().into_iter().flatten() {
            let part = pair[0].as_str().and_then(body_part)?;
            let weight = number(&pair[1], 0., 1e9)?;
            if weight > 0. {
                parts.push((part, weight));
            }
        }
        let no_infection = bite.then(|| {
            let n = row["no_infection_chance"].as_i64().unwrap_or(14);
            n.clamp(0, i64::from(u16::MAX)) as u16
        });
        Some(Self {
            damage,
            scale,
            accuracy,
            requires_grab: row["requires_grab"].as_bool().unwrap_or(false),
            force,
            parts,
            effects: ContactEffect::list(&row["effects"]),
            no_infection,
        })
    }
}

impl Tactics {
    /// Read the contacts of the declared attacks that CRT knows by kind.
    pub(in crate::catalog) fn resolve_contacts(&mut self) {
        self.contacts = self
            .declared
            .values()
            .filter_map(|d| Some((SpecialAttack::from_bn_id(&d.id)?, ContactAttack::read(d)?)))
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declared(actor: &str, settings: Value) -> AttackDeclaration {
        AttackDeclaration {
            id: "bite".into(),
            actor: Some(actor.into()),
            cooldown: 0,
            settings,
        }
    }

    /// A field that a monster leaves out has the value of BN's actor class.
    /// Read an empty bite and an empty melee row and compare each default.
    #[test]
    fn an_empty_row_has_the_class_defaults() {
        let bite = ContactAttack::read(&declared("bite", json!({}))).unwrap();
        assert_eq!(bite.damage.len(), 1);
        assert_eq!(
            (bite.damage[0].kind, bite.damage[0].amount),
            (DamageType::Bash, 9)
        );
        assert_eq!(bite.scale, [0.5, 1.]);
        assert_eq!(bite.no_infection, Some(14));
        assert_eq!(
            (bite.accuracy, bite.force, bite.requires_grab),
            (None, 0, false)
        );
        assert!(bite.parts.is_empty() && bite.effects.is_empty());
        let melee = ContactAttack::read(&declared("melee", json!({"accuracy": -5}))).unwrap();
        assert_eq!((melee.no_infection, melee.accuracy), (None, None));
        assert!(ContactAttack::read(&declared("spell", json!({}))).is_none());
    }

    /// An effect goes to the hit part, to a named part or to the whole body,
    /// and BN's defaults are a full chance. Read one row of each.
    #[test]
    fn effects_name_their_part_and_chance() {
        let list = ContactEffect::list(&json!([
            {"id": "a", "duration": 5, "affect_hit_bp": true},
            {"id": "b", "duration": 6, "bp": "torso", "chance": 50},
            {"id": "c", "duration": 7},
            {"id": "d", "duration": 0},
            {"id": "e", "duration": 9, "permanent": true}
        ]));
        let got: Vec<_> = list
            .iter()
            .map(|e| (e.id.as_str(), e.seconds, e.part.clone(), e.chance))
            .collect();
        assert_eq!(
            got,
            [
                ("a", 5, EffectPart::Hit, 100),
                ("b", 6, EffectPart::Named("torso".into()), 50),
                ("c", 7, EffectPart::Whole, 100),
            ]
        );
    }
}
