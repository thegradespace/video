//! Risers, whooshes and hits, worked out here instead of bought: noise and a low tone through a
//! moving filter. Mono, 48 kHz, the same every time.

/// Samples a second.
pub const RATE: u32 = 48_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Grows, and stops at its end: put the end on the cut.
    Riser,
    /// Passes by.
    Whoosh,
    /// A low thump that dies away.
    Hit,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Riser, Kind::Whoosh, Kind::Hit];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Riser => "riser",
            Kind::Whoosh => "whoosh",
            Kind::Hit => "hit",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// The lengths that sound right, in seconds.
    pub fn fit(self, seconds: f64) -> f64 {
        let (low, high) = match self {
            Kind::Riser => (0.8, 8.0),
            Kind::Whoosh => (0.4, 2.0),
            Kind::Hit => (0.8, 3.0),
        };
        seconds.clamp(low, high)
    }
}

/// The sound, `seconds` long (see [`Kind::fit`]), peaking at about -6 dB.
pub fn make(kind: Kind, seconds: f64) -> Vec<f32> {
    let n = (kind.fit(seconds) * f64::from(RATE)).round() as usize;
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f64 / f64::from(1_u32 << 23) - 1.0
    };
    let (mut low, mut band, mut phase) = (0.0_f64, 0.0_f64, 0.0_f64);
    let mut out: Vec<f64> = Vec::with_capacity(n);
    for i in 0..n {
        let x = i as f64 / n.max(1) as f64;
        // the filter's frequency, the tone's frequency, how loud each is
        let (cutoff, tone, air, hum) = match kind {
            Kind::Riser => (200.0 * 40.0_f64.powf(x), 55.0 * 4.0_f64.powf(x), x * x, 0.35 * x * x),
            Kind::Whoosh => {
                let swell = (std::f64::consts::PI * x).sin();
                (300.0 + 3500.0 * swell, 0.0, swell * swell, 0.0)
            }
            Kind::Hit => {
                let t = i as f64 / f64::from(RATE);
                (900.0 * (-9.0 * t).exp() + 60.0, 42.0 + 70.0 * (-18.0 * t).exp(), 0.5 * (-22.0 * t).exp(), (-4.0 * t).exp())
            }
        };
        // a state-variable filter: stable for these frequencies
        let f = 2.0 * (std::f64::consts::PI * cutoff / f64::from(RATE)).sin();
        low += f * band;
        band += f * (noise() - low - 0.7 * band);
        phase = (phase + tone / f64::from(RATE)).fract();
        out.push(band * air + (std::f64::consts::TAU * phase).sin() * hum);
    }
    // 5 ms at both ends, so that neither clicks
    let edge = (RATE as usize / 200).min(n / 2);
    for i in 0..edge {
        let k = i as f64 / edge as f64;
        out[i] *= k;
        out[n - 1 - i] *= k;
    }
    let peak = out.iter().fold(1e-9_f64, |m, v| m.max(v.abs()));
    out.into_iter().map(|v| (v / peak * 0.5) as f32).collect()
}

/// `samples` as a 16-bit WAV file.
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    for v in [1_u16, 1] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    for v in [2_u16, 16] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}
