//! Item modifiers apply inside out. Preserve the draw on the placement until
//! the world selects its campaign revision, even across rotated map pieces.
use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct FoundFirearm {
    pub(crate) seed: u64,
    pub(crate) modifiers: Vec<GunModifier>,
}

#[derive(Clone)]
pub(super) struct Loot {
    pub(super) id: String,
    pub(super) count: u32,
    pub(super) modifiers: Vec<GunModifier>,
    pub(super) layers: Vec<super::item_state::Layer>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub(crate) struct GunModifier {
    pub(crate) ammo: u8,
    pub(crate) magazine: u8,
    pub(crate) damage: [i32; 2],
    pub(crate) dirt: [i32; 2],
    pub(crate) charges: [i32; 2],
    pub(crate) ammo_item: Option<String>,
    pub(crate) ammo_group: Option<String>,
}

impl Default for GunModifier {
    fn default() -> Self {
        Self {
            ammo: 0,
            magazine: 0,
            damage: [0; 2],
            dirt: [0, 500],
            charges: [-1; 2],
            ammo_item: None,
            ammo_group: None,
        }
    }
}

impl GunModifier {
    pub(super) fn read(value: &Value) -> Option<Self> {
        let obj = value.as_object()?;
        let modified = obj.keys().any(|key| {
            matches!(
                key.as_str(),
                "damage"
                    | "damage-min"
                    | "damage-max"
                    | "dirt"
                    | "dirt-min"
                    | "dirt-max"
                    | "charges"
                    | "charges-min"
                    | "charges-max"
                    | "count"
                    | "count-min"
                    | "count-max"
                    | "ammo-item"
                    | "ammo-group"
                    | "container-item"
                    | "container-group"
                    | "contents-item"
                    | "contents-group"
                    | "vars"
                    | "custom-flags"
            )
        }) || value["active"] == true;
        if !modified {
            return None;
        }
        let range = |key: &str, mut pair: [i32; 2]| {
            let number = |v: &Value| v.as_i64().and_then(|n| i32::try_from(n).ok());
            if let Some(n) = number(&value[key]) {
                pair = [n; 2];
            }
            for (index, suffix) in ["-min", "-max"].iter().enumerate() {
                if let Some(n) =
                    number(&value[format!("{key}{suffix}")]).or_else(|| number(&value[key][index]))
                {
                    pair[index] = n;
                }
            }
            pair
        };
        Some(Self {
            damage: range("damage", [0, 0]),
            dirt: range("dirt", [0, 500]),
            charges: range("charges", [-1, -1]),
            ammo_item: value["ammo-item"].as_str().map(str::to_owned),
            ammo_group: value["ammo-group"].as_str().map(str::to_owned),
            ..Default::default()
        })
    }
}
