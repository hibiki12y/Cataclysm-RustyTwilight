//! The built-in BN sound pack contains two UI effects and no music.
//! An original quiet chord loop is available even without an extra pack.

use super::{settings::Settings, soundpack::Soundpack};
use crate::client::sounds::SoundCue;
use sdl2::{
    mixer::{self, Channel, Chunk, InitFlag, LoaderRWops, Sdl2MixerContext},
    AudioSubsystem,
};
use std::{
    collections::BTreeMap,
    f32::consts::TAU,
    path::{Path, PathBuf},
};

const RATE: i32 = 22_050;

pub(super) struct Audio {
    tick: Option<Chunk>,
    error: Option<Chunk>,
    pack: Option<Soundpack>,
    cache: BTreeMap<PathBuf, Option<Chunk>>,
    loop_track: Chunk,
    _mixer: Sdl2MixerContext,
    _device: AudioSubsystem,
}

impl Audio {
    pub fn open(sdl: &sdl2::Sdl, root: &Path, selected: Option<&str>) -> Result<Self, String> {
        let device = sdl.audio()?;
        let mixer = mixer::init(InitFlag::OGG)?;
        mixer::open_audio(RATE, mixer::AUDIO_S16SYS, 2, 1024)?;
        mixer::allocate_channels(8);
        mixer::reserve_channels(1);
        let dir = root.join("data/sound/Basic");
        let pack = selected
            .filter(|name| !name.is_empty() && !name.contains(['/', '\\']))
            .map(|name| root.join("data/sound").join(name))
            .and_then(|path| Soundpack::load(&path).ok())
            .or_else(|| Soundpack::load(&dir).ok());
        let tick = Chunk::from_file(dir.join("menu_move.ogg")).ok();
        let error = Chunk::from_file(dir.join("menu_error.ogg")).ok();
        let wav = encode_wav(&theme());
        let loop_track = sdl2::rwops::RWops::from_bytes(&wav)?.load_wav()?;
        Ok(Self {
            tick,
            error,
            pack,
            cache: BTreeMap::new(),
            loop_track,
            _mixer: mixer,
            _device: device,
        })
    }

    pub fn update(&self, prefs: &Settings) {
        if prefs.music {
            if !Channel(0).is_playing() {
                let _ = Channel(0).play(&self.loop_track, -1);
            }
            Channel(0).set_volume(i32::from(prefs.volume));
        } else {
            Channel(0).halt();
        }
    }

    pub fn cue(&self, prefs: &Settings, valid: bool) {
        if !prefs.sounds {
            return;
        }
        let target = if valid { &self.tick } else { &self.error };
        if let Some(chunk) = target {
            if let Ok(ch) = Channel::all().play(chunk, 0) {
                ch.set_volume(i32::from(prefs.volume));
            }
        }
    }

    pub fn play_heard(&mut self, prefs: &Settings, cues: &[SoundCue], seed: u64) {
        if !prefs.sounds || cues.is_empty() {
            return;
        }
        let Some(pack) = &self.pack else {
            return;
        };
        for (i, cue) in cues.iter().enumerate() {
            let Some((path, pack_vol)) =
                pack.pick_effect(&cue.id, &cue.variant, seed.wrapping_add(i as u64))
            else {
                continue;
            };
            let path = path.to_path_buf();
            let chunk = self
                .cache
                .entry(path.clone())
                .or_insert_with(|| Chunk::from_file(&path).ok());
            if let Some(chunk) = chunk {
                let vol = (u32::from(cue.volume) * u32::from(pack_vol) * u32::from(prefs.volume)
                    / 10_000)
                    .min(128) as i32;
                if vol > 0 {
                    if let Ok(ch) = Channel::all().play(chunk, 0) {
                        ch.set_volume(vol);
                    }
                }
            }
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        Channel::all().halt();
        mixer::close_audio();
    }
}

/// Eight slow measures, with overlapping decays wrapped at the loop point.
/// The audio device consumes signed interleaved stereo PCM.
fn theme() -> Vec<i16> {
    const BEAT: usize = RATE as usize * 3 / 4;
    let length = BEAT * 32;
    let mut samples = vec![0_f32; length * 2];
    let chords = [
        [45, 52, 59],
        [41, 48, 55],
        [48, 55, 62],
        [43, 50, 57],
        [41, 48, 57],
        [45, 52, 60],
        [43, 50, 59],
        [40, 47, 55],
    ];
    for (bar, notes) in chords.iter().enumerate() {
        for (j, &note) in notes.iter().enumerate() {
            let hz = 440. * 2_f32.powf((note as f32 - 69.) / 12.);
            let n = BEAT * 6;
            let start = bar * BEAT * 4 + j * BEAT / 2;
            for frame in 0..n {
                let phase = TAU * hz * frame as f32 / RATE as f32;
                let t = frame as f32 / n as f32;
                let envelope = (t * 25.).min(1.) * (1. - t).powi(3);
                let value = envelope * (phase.sin() + 0.18 * (phase * 2.004).sin()) * 4400.;
                let index = 2 * ((start + frame) % length);
                let pan = if (bar + j) % 2 == 0 { 0.72 } else { 0.28 };
                samples[index] += value * pan;
                samples[index + 1] += value * (1. - pan);
            }
        }
    }
    samples.into_iter().map(|v| v as i16).collect()
}

/// Give SDL_mixer an encoded in-memory WAV so it owns both the converted
/// sample data and its allocation on every platform.
fn encode_wav(samples: &[i16]) -> Vec<u8> {
    let n = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + n as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + n).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 4).to_le_bytes());
    wav.extend_from_slice(&4_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&n.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A pair of audience channels must stay interleaved, signed and little
    /// endian. The header is used by SDL_mixer even on a big-endian host.
    #[test]
    fn stereo_pcm_header_and_payload() {
        let wav = encode_wav(&[-2, 2048, 0, 1]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[4..8], &44_u32.to_le_bytes());
        assert_eq!(&wav[24..28], &RATE.to_le_bytes());
        assert_eq!(&wav[40..44], &8_u32.to_le_bytes());
        assert_eq!(&wav[44..], &[254, 255, 0, 8, 0, 0, 1, 0]);
    }
}
