//! Generated audio: the SOUND TEST signals and the room impulse responses for reverb.
//! Plain 16-bit PCM WAV, no dependencies.

const RATE: u32 = 48000;

/// Sound-test sources: the generated noise test plus the user's own clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clip {
    /// Generated noise: left / right / both, or the 7.1 walk-around in surround mode.
    Noise,
    Music,
    Game,
    Voice,
}

impl Clip {
    pub const ALL: [Clip; 4] = [Clip::Noise, Clip::Music, Clip::Game, Clip::Voice];
    pub fn label(self) -> &'static str {
        match self {
            Clip::Noise => "TEST",
            Clip::Music => "MUSIC",
            Clip::Game => "GAME",
            Clip::Voice => "VOICE",
        }
    }
    /// Your own clip, if present, in ~/.local/share/epos-linux/previews/ named
    /// music / game / voice with a .flac .wav .mp3 .ogg or .opus extension. Never bundled.
    pub fn user_file(self) -> Option<std::path::PathBuf> {
        let stem = match self {
            Clip::Noise => return None,
            Clip::Music => "music",
            Clip::Game => "game",
            Clip::Voice => "voice",
        };
        let dir = user_dir()?;
        ["flac", "wav", "mp3", "ogg", "opus"].iter().map(|e| dir.join(format!("{stem}.{e}"))).find(|p| p.is_file())
    }

    /// What to play: the generated noise test, or the user's file (played in place).
    pub fn source(self, surround: bool) -> Option<Source> {
        match self {
            Clip::Noise if surround => Some(Source::Bytes("gsp-test-71.wav", surround_test().1, Some(SURROUND_MAP))),
            Clip::Noise => Some(Source::Bytes("gsp-test-20.wav", stereo_test().1, None)),
            _ => {
                let path = self.user_file()?;
                let head = std::fs::File::open(&path)
                    .and_then(|mut f| {
                        let mut b = [0u8; 64];
                        let n = std::io::Read::read(&mut f, &mut b)?;
                        Ok(b[..n].to_vec())
                    })
                    .unwrap_or_default();
                let ch = flac_channels(&head).or_else(|| wav_channels(&head));
                Some(Source::File(path, (ch == Some(8)).then_some(SURROUND_MAP)))
            }
        }
    }

    /// TEST always; MUSIC / GAME / VOICE only when the user has dropped in a file for them.
    pub fn available() -> Vec<Clip> {
        if std::env::var_os("GSP_DEMO").is_some() {
            return Clip::ALL.to_vec(); // README screenshots
        }
        Clip::ALL.into_iter().filter(|c| *c == Clip::Noise || c.user_file().is_some()).collect()
    }
}

pub enum Source {
    File(std::path::PathBuf, Option<&'static str>),
    Bytes(&'static str, Vec<u8>, Option<&'static str>),
}

pub fn user_dir() -> Option<std::path::PathBuf> {
    Some(dirs::data_dir()?.join("epos-linux/previews"))
}

/// Channel count from a WAV header.
pub fn wav_channels(b: &[u8]) -> Option<u8> {
    (b.len() >= 24 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE").then(|| b[22])
}

/// Channel count from a FLAC file's STREAMINFO block.
pub fn flac_channels(b: &[u8]) -> Option<u8> {
    (b.len() > 21 && &b[0..4] == b"fLaC").then(|| ((b[20] >> 1) & 0x07) + 1)
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

pub fn wav(channels: u16, samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut v = Vec::with_capacity(44 + data_len as usize);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&channels.to_le_bytes());
    v.extend_from_slice(&RATE.to_le_bytes());
    v.extend_from_slice(&(RATE * channels as u32 * 2).to_le_bytes());
    v.extend_from_slice(&(channels * 2).to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        v.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    v
}

/// A soft noise burst with fades (pinkish: noise through a one-pole low-pass).
fn burst(len: usize, rng: &mut Rng, level: f32) -> Vec<f32> {
    let fade = len / 8;
    let mut lp = 0.0;
    (0..len)
        .map(|i| {
            lp += 0.35 * (rng.next() - lp);
            let env = (i.min(len - 1 - i) as f32 / fade as f32).min(1.0);
            lp * env * level
        })
        .collect()
}

/// Stereo test: left, right, then both. Returns (channels, wav bytes).
pub fn stereo_test() -> (u16, Vec<u8>) {
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let seg = (RATE as f32 * 0.45) as usize;
    let gap = (RATE as f32 * 0.15) as usize;
    let mut out = Vec::new();
    for (l, r) in [(1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        for s in burst(seg, &mut rng, 0.35) {
            out.push(s * l);
            out.push(s * r);
        }
        out.extend(std::iter::repeat_n(0.0, gap * 2));
    }
    (2, wav(2, &out))
}

/// 7.1 test: a burst walks around you: FL, FC, FR, SR, RR, RL, SL.
/// Channel order of the file: FL FR FC LFE RL RR SL SR.
pub const SURROUND_MAP: &str = "FL,FR,FC,LFE,RL,RR,SL,SR";
pub fn surround_test() -> (u16, Vec<u8>) {
    let mut rng = Rng(0x2545F4914F6CDD1D);
    let seg = (RATE as f32 * 0.4) as usize;
    let gap = (RATE as f32 * 0.12) as usize;
    let mut out = Vec::new();
    for ch in [0usize, 2, 1, 7, 5, 4, 6] {
        for s in burst(seg, &mut rng, 0.4) {
            for c in 0..8 {
                out.push(if c == ch { s } else { 0.0 });
            }
        }
        out.extend(std::iter::repeat_n(0.0, gap * 8));
    }
    (8, wav(8, &out))
}

/// Synthetic room impulse response for the reverb send: 12 ms pre-delay, then
/// decaying noise (RT60 ≈ 0.6 s), darkened, normalised. Different seed per ear.
pub fn room_ir(seed: u64) -> Vec<u8> {
    let mut rng = Rng(seed | 1);
    let len = (RATE as f32 * 0.8) as usize;
    let pre = (RATE as f32 * 0.012) as usize;
    let tau = 0.6 / 6.91;
    let mut lp = 0.0f32;
    let mut v: Vec<f32> = (0..len)
        .map(|i| {
            if i < pre {
                return 0.0;
            }
            let t = (i - pre) as f32 / RATE as f32;
            lp += 0.25 * (rng.next() - lp);
            lp * (-t / tau).exp()
        })
        .collect();
    let energy: f32 = v.iter().map(|s| s * s).sum::<f32>().sqrt();
    for s in &mut v {
        *s /= energy.max(1e-6) * 1.2;
    }
    wav(1, &v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flac_channel_counts() {
        let mut h = b"fLaC\0\0\0\x22".to_vec();
        h.extend_from_slice(&[0u8; 14]);
        h[20] = 0b0000_1110; // channels-1 = 7
        assert_eq!(flac_channels(&h), Some(8));
        h[20] = 0b0000_0010;
        assert_eq!(flac_channels(&h), Some(2));
    }

    #[test]
    fn wav_channel_count() {
        assert_eq!(wav_channels(&surround_test().1), Some(8));
        assert_eq!(wav_channels(&stereo_test().1), Some(2));
    }

    #[test]
    fn wav_header_sizes() {
        let (ch, w) = surround_test();
        assert_eq!(ch, 8);
        assert_eq!(&w[0..4], b"RIFF");
        let data_len = u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize;
        assert_eq!(w.len(), 44 + data_len);
        assert_eq!(data_len % (8 * 2), 0);
    }
}
