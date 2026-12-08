use crate::project::{Instrument, Project};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::f64::consts::TAU;

pub const SAMPLE_RATE: u32 = 44_100;

pub struct Wave {
    bytes: Vec<u8>,
    start: usize,
    frames: usize,
    channels: usize,
    sample_bytes: usize,
    rate: u32,
    float: bool,
}

impl Wave {
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / f64::from(self.rate)
    }

    fn sample(&self, frame: usize, channel: usize) -> f32 {
        if frame >= self.frames {
            return 0.0;
        }
        let offset = self.start
            + (frame * self.channels + channel.min(self.channels - 1)) * self.sample_bytes;
        let b = &self.bytes[offset..offset + self.sample_bytes];
        match (self.float, b) {
            (false, [a, b]) => f32::from(i16::from_le_bytes([*a, *b])) / 32768.0,
            (false, [a, b, c]) => (i32::from_le_bytes([0, *a, *b, *c]) >> 8) as f32 / 8_388_608.0,
            (false, [a, b, c, d]) => i32::from_le_bytes([*a, *b, *c, *d]) as f32 / 2_147_483_648.0,
            (true, [a, b, c, d]) => {
                let v = f32::from_le_bytes([*a, *b, *c, *d]);
                if v.is_finite() {
                    v.clamp(-2.0, 2.0)
                } else {
                    0.0
                }
            }
            _ => 0.0,
        }
    }

    fn at(&self, sample_position: f64, channel: usize) -> f32 {
        let i = sample_position as usize;
        let fraction = sample_position.fract() as f32;
        self.sample(i, channel) * (1.0 - fraction) + self.sample(i + 1, channel) * fraction
    }
}

pub fn decode(encoded: &str) -> Result<Wave, String> {
    let bad = || {
        "Invalid or unsupported WAV. Use mono or stereo WAV with 16-, 24-, or 32-bit PCM, or 32-bit float.".to_owned()
    };
    if encoded.len() > 40 * 1024 * 1024 {
        return Err(bad());
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| bad())?;
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err(bad());
    }
    let word = |i| u16::from_le_bytes(bytes[i..i + 2].try_into().unwrap());
    let dword = |i| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    let mut pos = 12;
    let mut format = None;
    let mut data = None;
    while pos + 8 <= bytes.len() {
        let size = dword(pos + 4) as usize;
        let start = pos + 8;
        let end = start
            .checked_add(size)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(bad)?;
        match &bytes[pos..pos + 4] {
            b"fmt " if size >= 16 => {
                let mut encoding = word(start);
                if encoding == 0xfffe
                    && size >= 40
                    && bytes[start + 26..start + 40]
                        == [0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]
                {
                    encoding = word(start + 24);
                }
                format = Some((
                    encoding,
                    word(start + 2) as usize,
                    dword(start + 4),
                    word(start + 12) as usize,
                    word(start + 14),
                ));
            }
            b"data" => data = Some((start, size)),
            _ => {}
        }
        pos = end + (size % 2);
    }
    let (encoding, channels, rate, stride, bits) = format.ok_or_else(bad)?;
    let (start, size) = data.ok_or_else(bad)?;
    let sample_bytes = usize::from(bits / 8);
    if !matches!((encoding, bits), (1, 16 | 24 | 32) | (3, 32))
        || !(1..=2).contains(&channels)
        || !(8_000..=192_000).contains(&rate)
        || stride != channels * sample_bytes
        || size == 0
        || size % stride != 0
    {
        return Err(bad());
    }
    Ok(Wave {
        bytes,
        start,
        frames: size / stride,
        channels,
        sample_bytes,
        rate,
        float: encoding == 3,
    })
}

pub fn render(project: &Project) -> Result<Vec<u8>, String> {
    mix(project, None).map(|samples| encode(&samples))
}

const METER_FRAMES: usize = 1024;
type StereoPeak = [f32; 2];

#[derive(Default)]
pub struct Meters {
    channels: std::collections::HashMap<u32, Vec<StereoPeak>>,
    main: Vec<StereoPeak>,
}

impl Meters {
    pub fn peak(&self, channel: Option<u32>, seconds: f64) -> StereoPeak {
        let peaks = match channel {
            Some(id) => self.channels.get(&id),
            None => Some(&self.main),
        };
        let block = (seconds * f64::from(SAMPLE_RATE)) as usize / METER_FRAMES;
        peaks
            .and_then(|values| values.get(block))
            .copied()
            .unwrap_or_default()
    }
}

fn meter_peaks(samples: &[[f32; 2]]) -> Vec<StereoPeak> {
    samples
        .chunks(METER_FRAMES)
        .map(|block| {
            block.iter().fold([0.0_f32; 2], |peak, frame| {
                [peak[0].max(frame[0].abs()), peak[1].max(frame[1].abs())]
            })
        })
        .collect()
}

pub fn mix(project: &Project, mut meters: Option<&mut Meters>) -> Result<Vec<[f32; 2]>, String> {
    let frames_per_beat = 60.0 * f64::from(SAMPLE_RATE) / project.bpm;
    let frames = (project.beats() * frames_per_beat).ceil() as usize;
    let solo = project.tracks.iter().any(|t| t.solo && !t.mute);
    let mut mix = vec![[0.0f32; 2]; frames];
    let mut channel = meters.is_some().then(|| vec![[0.0_f32; 2]; frames]);
    let mut work = 0usize;

    for track in &project.tracks {
        if track.mute || (solo && !track.solo) || track.gain == 0.0 {
            continue;
        }
        let gains = [
            track.gain * (1.0 - track.pan.max(0.0)).sqrt(),
            track.gain * (1.0 + track.pan.min(0.0)).sqrt(),
        ];
        let output = if let Some(channel) = &mut channel {
            channel.fill([0.0; 2]);
            channel
        } else {
            &mut mix
        };
        for clip in &track.clips {
            let offset = (clip.start * frames_per_beat).round() as usize;
            if let Some(wav) = &clip.wav {
                let wave = decode(wav)?;
                let available = (wave.seconds() * f64::from(SAMPLE_RATE)).ceil() as usize;
                let count = ((clip.length * frames_per_beat).round() as usize)
                    .min(available)
                    .min(frames - offset);
                work += count;
                if work > 160_000_000 {
                    return Err("The mix exceeds the rendering limit.".into());
                }
                let ratio = f64::from(wave.rate) / f64::from(SAMPLE_RATE);
                for (i, frame) in output[offset..offset + count].iter_mut().enumerate() {
                    let fade = envelope(i, count, 64, 128);
                    for ch in 0..2 {
                        frame[ch] += wave.at(i as f64 * ratio, ch) * gains[ch] * fade;
                    }
                }
            } else {
                for note in &clip.notes {
                    let start = ((clip.start + note.start) * frames_per_beat).round() as usize;
                    let count =
                        ((note.length * frames_per_beat).round() as usize).min(frames - start);
                    work += count;
                    if work > 160_000_000 {
                        return Err("The mix exceeds the rendering limit.".into());
                    }
                    let frequency = 440.0 * 2.0_f64.powf((f64::from(note.pitch) - 69.0) / 12.0);
                    let step = frequency / f64::from(SAMPLE_RATE);
                    let volume = note.velocity * 0.23;
                    for (i, frame) in output[start..start + count].iter_mut().enumerate() {
                        let phase = (i as f64 * step).fract();
                        let value = match track.instrument {
                            Instrument::Sine => (phase * TAU).sin(),
                            Instrument::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
                            Instrument::Square => {
                                // Limit harmonics to the output Nyquist frequency.
                                let harmonics = ((0.5 / step) as usize).min(9);
                                (1..=harmonics)
                                    .step_by(2)
                                    .map(|h| (phase * TAU * h as f64).sin() / h as f64)
                                    .sum::<f64>()
                                    * (4.0 / std::f64::consts::PI)
                            }
                            Instrument::Audio => 0.0,
                        };
                        let value = value as f32 * envelope(i, count, 220, 780) * volume;
                        for ch in 0..2 {
                            frame[ch] += value * gains[ch];
                        }
                    }
                }
            }
        }
        if let (Some(meters), Some(channel)) = (meters.as_deref_mut(), channel.as_ref()) {
            meters.channels.insert(track.id, meter_peaks(channel));
            for (output, input) in mix.iter_mut().zip(channel) {
                output[0] += input[0];
                output[1] += input[1];
            }
        }
    }
    if let Some(meters) = meters {
        meters.main = meter_peaks(&mix);
    }
    Ok(mix)
}

fn envelope(index: usize, total: usize, attack: usize, release: usize) -> f32 {
    (index as f32 / attack as f32)
        .min((total - 1 - index) as f32 / release as f32)
        .min(1.0)
}

fn encode(mix: &[[f32; 2]]) -> Vec<u8> {
    let data_size = (mix.len() * 4) as u32;
    let mut bytes = Vec::with_capacity(data_size as usize + 44);
    bytes.extend(b"RIFF");
    bytes.extend((data_size + 36).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(SAMPLE_RATE.to_le_bytes());
    bytes.extend((SAMPLE_RATE * 4).to_le_bytes());
    bytes.extend(4u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data_size.to_le_bytes());
    for sample in mix.iter().flatten() {
        bytes.extend(((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    bytes
}

#[cfg(test)]
mod meter_tests {
    use super::*;
    use crate::project::Session;
    use serde_json::json;

    #[test]
    fn meters_follow_pan_mute_and_the_mixed_output() {
        let mut session = Session::default();
        session.execute("load_demo", &json!({})).unwrap();
        for (index, track) in session.project.tracks.iter_mut().enumerate() {
            track.pan = -1.0;
            track.mute = index != 0;
        }
        let track_id = session.project.tracks[0].id;
        let muted_id = session.project.tracks[1].id;
        let mut meters = Meters::default();
        let samples = mix(&session.project, Some(&mut meters)).unwrap();

        let left = meters.peak(Some(track_id), 0.1);
        assert!(left[0] > 0.0);
        assert_eq!(left[1], 0.0);
        assert_eq!(meters.peak(Some(muted_id), 0.1), [0.0; 2]);
        assert_eq!(meters.peak(None, 0.1), left);
        assert_eq!(samples, mix(&session.project, None).unwrap());
    }
}
