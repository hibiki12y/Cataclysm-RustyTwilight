//! Names used by BN's paint selector. An overlay can rename a color by
//! supplying the same RGBA value. The value is also the stable menu key.

use super::Catalog;
use anyhow::Result;
use serde_json::Value;
use std::collections::BTreeMap;

impl Catalog {
    /// Paint colors by packed RGBA value, including colors from active mods.
    pub fn paint_colors(&self) -> &BTreeMap<u32, String> {
        &self.named_colors
    }

    /// Resolve a color saved by BN or the layer picker.
    pub fn paint_color_name(&self, color: &str) -> Option<&str> {
        self.named_colors.get(&hex(color)?).map(String::as_str)
    }
}

fn hex(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        3 | 4 => {
            let mut rgba = [255; 4];
            for (index, slot) in rgba.iter_mut().take(digits.len()).enumerate() {
                let shift = (digits.len() - index - 1) * 4;
                *slot = ((value >> shift) & 15) as u8 * 17;
            }
            Some(u32::from_be_bytes(rgba))
        }
        6 => Some(value << 8 | 255),
        8 => Some(value),
        _ => None,
    }
}

fn rgba(value: &Value, colors: &BTreeMap<u32, String>) -> Option<u32> {
    if let Some(s) = value.as_str() {
        return hex(s).or_else(|| {
            colors
                .iter()
                .find_map(|(&rgba, name)| name.eq_ignore_ascii_case(s).then_some(rgba))
        });
    }
    let components = value.as_array()?;
    if !matches!(components.len(), 3 | 4) {
        return None;
    }
    let mut bytes = [255; 4];
    for (slot, component) in bytes.iter_mut().zip(components) {
        *slot = component.as_i64()?.clamp(0, 255) as u8;
    }
    Some(u32::from_be_bytes(bytes))
}

pub(super) fn add(colors: &mut BTreeMap<u32, String>, text: &str) -> Result<()> {
    let row: Value = serde_json::from_str(text)?;
    if let (Some(name), Some(value)) = (row["name"].as_str(), rgba(&row["value"], colors)) {
        if !name.trim().is_empty() && !name.chars().any(char::is_control) {
            colors.insert(value, name.to_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same swatch can come from a short hex literal or bounded RGBA
    /// channels. Load both, then a bad overlay, and keep the last good name.
    #[test]
    fn overlays_use_color_values_for_identity() {
        let mut colors = BTreeMap::new();
        add(&mut colors, r##"{"name":"First","value":"#f0a8"}"##).unwrap();
        add(&mut colors, r#"{"name":"Second","value":[300,-9,170,136]}"#).unwrap();
        add(&mut colors, r#"{"name":"Third","value":[12,15]}"#).unwrap();
        assert_eq!(colors, BTreeMap::from([(0xff00aa88, "Second".to_owned())]));
        assert_eq!(hex("#622625"), Some(0x622625ff));
        assert_eq!(hex("#6Aa"), Some(0x66aaaaff));
        assert_eq!(hex("#12345"), None);
        assert_eq!(hex("#+bec"), None);
    }
}
