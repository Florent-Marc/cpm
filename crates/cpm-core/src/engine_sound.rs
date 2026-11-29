//! RPM-based listening model. It does not simulate Minecraft acoustics or addon events.
use crate::{Document, Pack};
use std::path::{Path, PathBuf};
#[derive(Clone, Debug)]
pub struct EngineSoundTrack {
    pub section: usize,
    pub name: String,
    pub interior: bool,
    pub starting: bool,
    pub range: Option<[f64; 2]>,
    pub pitch: [f64; 2],
    pub resource: Result<PathBuf, String>,
}
#[derive(Clone, Copy, Debug)]
pub struct SoundMix {
    pub track: usize,
    pub gain: f32,
    pub pitch: f32,
}
impl EngineSoundTrack {
    pub fn read(pack: &Pack, path: &Path, document: &Document) -> Vec<Self> {
        let pair = |value: &str| -> Option<[f64; 2]> {
            let v: Vec<f64> = value
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            (v.len() == 2 && v.iter().all(|n| n.is_finite())).then(|| [v[0], v[1]])
        };
        let mut tracks = Vec::new();
        for p in document.properties().iter().filter(|p| p.key == "Sound") {
            let Some(section) = p.section else {
                continue;
            };
            let info = &document.sections()[section];
            let mut ancestor = info.parent;
            let mut side = None;
            let mut engine = false;
            while let Some(index) = ancestor {
                let parent = &document.sections()[index];
                if parent.name.eq_ignore_ascii_case("Interior") {
                    side = Some(true);
                }
                if parent.name.eq_ignore_ascii_case("Exterior") {
                    side = Some(false);
                }
                if parent.name.eq_ignore_ascii_case("Engine") {
                    engine = true;
                }
                ancestor = parent.parent;
            }
            let Some(interior) = side.filter(|_| engine) else {
                continue;
            };
            let value = |key| {
                document
                    .properties()
                    .iter()
                    .find(|p| p.section == Some(section) && p.key == key)
                    .map(|p| p.value.as_str())
            };
            let starting = info.name.eq_ignore_ascii_case("Starting");
            let range = if let Some(explicit) = value("RPMRange") {
                pair(explicit)
            } else {
                info.name
                    .split_once('-')
                    .and_then(|(a, b)| pair(&format!("{a} {b}")))
            }
            .filter(|r| r[0] >= 0.0 && r[1] > r[0]);
            let pitch = value("PitchRange").map(pair).unwrap_or(Some([0.5, 2.0]));
            let mut resource = pack.resolve_sound(path, &p.value);
            if !starting && range.is_none() {
                resource = Err("RPMRange absent ou invalide".into());
            }
            if pitch.is_none_or(|r| r.iter().any(|v| *v < 0.0 || *v > 16.0)) {
                resource = Err("PitchRange invalide pour l’écoute".into());
            }
            tracks.push(Self {
                section,
                name: info.name.clone(),
                interior,
                starting,
                range,
                pitch: pitch.unwrap_or([0.5, 2.0]),
                resource,
            });
        }
        tracks
    }
    pub fn mix(tracks: &[Self], interior: bool, rpm: f64) -> Vec<SoundMix> {
        if !rpm.is_finite() || rpm < 0.0 {
            return Vec::new();
        }
        let active: Vec<_> = tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.interior == interior
                    && !t.starting
                    && t.resource.is_ok()
                    && t.range.is_some_and(|r| rpm >= r[0] && rpm <= r[1])
            })
            .take(64)
            .collect();
        let mut mix = Vec::new();
        for (index, track) in &active {
            let r = track.range.unwrap();
            let mut gain = 1.0;
            for (_, other) in &active {
                let o = other.range.unwrap();
                let start = r[0].max(o[0]);
                let end = r[1].min(o[1]);
                if end > start {
                    let t = ((rpm - start) / (end - start)).clamp(0.0, 1.0);
                    if o[0] > r[0] {
                        gain *= 1.0 - t;
                    } else if o[0] < r[0] {
                        gain *= t;
                    }
                }
            }
            let ratio = ((rpm - r[0]) / (r[1] - r[0])).clamp(0.0, 1.0);
            mix.push(SoundMix {
                track: *index,
                gain: gain as f32,
                pitch: (track.pitch[0] + (track.pitch[1] - track.pitch[0]) * ratio) as f32,
            });
        }
        mix.sort_by(|a, b| b.gain.total_cmp(&a.gain).then(a.track.cmp(&b.track)));
        mix.truncate(4);
        let total: f32 = mix.iter().map(|m| m.gain).sum();
        if total > 0.0 {
            for m in &mut mix {
                m.gain /= total;
            }
        }
        mix
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlap_crossfades_pitch_interpolates_and_starting_is_separate() {
        let track = |name: &str, range, interior| EngineSoundTrack {
            section: 0,
            name: name.into(),
            interior,
            starting: false,
            range: Some(range),
            pitch: [0.5, 2.0],
            resource: Ok("sound.ogg".into()),
        };
        let mut tracks = vec![
            track("low", [0.0, 1500.0], true),
            track("high", [1400.0, 5000.0], true),
            track("outside", [0.0, 6000.0], false),
        ];
        let mix = EngineSoundTrack::mix(&tracks, true, 1450.0);
        assert_eq!(mix.len(), 2);
        assert!((mix[0].gain - 0.5).abs() < 1e-6);
        assert!((mix[1].gain - 0.5).abs() < 1e-6);
        assert!((mix[0].pitch - 1.95).abs() < 1e-6);
        assert_eq!(EngineSoundTrack::mix(&tracks, false, 1450.0).len(), 1);
        tracks[0].starting = true;
        assert_eq!(EngineSoundTrack::mix(&tracks, true, 1000.0).len(), 0);
        assert!(EngineSoundTrack::mix(&tracks, true, f64::NAN).is_empty());
    }
}
