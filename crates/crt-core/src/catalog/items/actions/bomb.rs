//! `explosion_iuse` as the holder of a lit bomb meets it. The blast itself is
//! in `catalog::ranged`.

use serde::Serialize;
use serde_json::Value;

use super::text;

/// The ticks of a lit bomb and its answer to one more use.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct BombActor {
    /// Loudness of each second of the fuse. None is silent.
    pub volume: Option<u8>,
    /// Texts are not part of the rules.
    #[serde(skip)]
    pub sound: Option<String>,
    /// `%s` stands for the name of the bomb.
    #[serde(skip)]
    pub lit_message: Option<String>,
}

impl BombActor {
    pub(super) fn read(value: &Value) -> Self {
        // BN writes "20 dB". A plain number counts decibels too.
        let volume = &value["sound_volume"];
        let volume = volume.as_i64().or_else(|| {
            let number = volume.as_str()?.trim().strip_suffix("dB")?;
            number.trim().parse().ok()
        });
        Self {
            volume: volume.and_then(|n| u8::try_from(n.min(255)).ok()),
            sound: text(value, "sound_msg"),
            lit_message: text(value, "no_deactivate_msg"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What: the loudness and the texts of a lit bomb. Why: BN writes a unit
    /// behind the number, and a missing or negative loudness means silence.
    /// How: read one record of each shape.
    #[test]
    fn a_lit_bomb_reads_its_ticks() {
        let volume = |value: Value| BombActor::read(&value).volume;
        assert_eq!(volume(json!({"sound_volume":"20 dB"})), Some(20));
        assert_eq!(volume(json!({"sound_volume":33})), Some(33));
        assert_eq!(volume(json!({"sound_volume":"-1 dB"})), None);
        assert_eq!(volume(json!({})), None);
        let actor = BombActor::read(&json!({"sound_msg":"ssss...","no_deactivate_msg":"Run!"}));
        assert_eq!(actor.sound.as_deref(), Some("ssss..."));
        assert_eq!(actor.lit_message.as_deref(), Some("Run!"));
    }
}
