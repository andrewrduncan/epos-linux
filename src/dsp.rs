//! EQ band layout, built-in presets, and the math to draw the real response curve.
//! The curve is computed from the same biquads PipeWire runs (RBJ cookbook), so what
//! you see is what you hear.

use crate::config::{BANDS, Preset};

pub const FREQS: [f32; BANDS] = [32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
pub const LABELS: [&str; BANDS] = ["32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
pub const MAX_DB: f32 = 12.0;
/// Q of the peaking bands (≈1 octave wide, so neighbours blend smoothly).
pub const PEAK_Q: f32 = 1.2;
pub const SHELF_Q: f32 = 0.707;
const RATE: f32 = 48000.0;

#[derive(Clone, Copy)]
pub enum Kind {
    LowShelf,
    Peaking,
    HighShelf,
}

/// All bands are peaking filters. (Shelves on the end bands only reach half their gain
/// at the marked frequency and keep boosting past it, which made the curve overshoot.)
pub fn kind(_band: usize) -> Kind {
    Kind::Peaking
}

pub fn q(band: usize) -> f32 {
    match kind(band) {
        Kind::Peaking => PEAK_Q,
        _ => SHELF_Q,
    }
}

pub fn builtin_presets() -> Vec<Preset> {
    let p = |name: &str, gains: [f32; BANDS]| Preset { name: name.into(), gains };
    vec![
        p("FLAT", [0.0; BANDS]),
        p("GAME", [2.0, 1.5, 0.0, -1.0, -1.0, 0.0, 1.5, 3.0, 2.5, 1.0]),
        p("FOOTSTEPS", [-4.0, -3.0, -2.0, -1.0, 0.0, 1.0, 3.0, 5.0, 4.0, 1.0]),
        p("MUSIC", [3.0, 2.5, 1.5, 0.0, -0.5, 0.0, 1.0, 1.5, 2.0, 2.5]),
        p("MOVIE", [3.0, 2.5, 1.0, 0.0, 0.0, 1.5, 2.0, 1.0, 0.5, 0.0]),
        p("BASS BOOST", [6.0, 5.0, 3.5, 1.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ]
}

/// Biquad coefficients (b0, b1, b2, a0, a1, a2), RBJ Audio EQ Cookbook.
fn coeffs(k: Kind, f0: f32, q: f32, gain_db: f32) -> [f64; 6] {
    let a = 10f64.powf(gain_db as f64 / 40.0);
    let w0 = 2.0 * std::f64::consts::PI * f0 as f64 / RATE as f64;
    let (sn, cs) = w0.sin_cos();
    let alpha = sn / (2.0 * q as f64);
    match k {
        Kind::Peaking => [
            1.0 + alpha * a,
            -2.0 * cs,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cs,
            1.0 - alpha / a,
        ],
        Kind::LowShelf => {
            let s = 2.0 * a.sqrt() * alpha;
            [
                a * ((a + 1.0) - (a - 1.0) * cs + s),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cs),
                a * ((a + 1.0) - (a - 1.0) * cs - s),
                (a + 1.0) + (a - 1.0) * cs + s,
                -2.0 * ((a - 1.0) + (a + 1.0) * cs),
                (a + 1.0) + (a - 1.0) * cs - s,
            ]
        }
        Kind::HighShelf => {
            let s = 2.0 * a.sqrt() * alpha;
            [
                a * ((a + 1.0) + (a - 1.0) * cs + s),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cs),
                a * ((a + 1.0) + (a - 1.0) * cs - s),
                (a + 1.0) - (a - 1.0) * cs + s,
                2.0 * ((a - 1.0) - (a + 1.0) * cs),
                (a + 1.0) - (a - 1.0) * cs - s,
            ]
        }
    }
}

fn mag_db(c: &[f64; 6], f: f32) -> f32 {
    let w = 2.0 * std::f64::consts::PI * f as f64 / RATE as f64;
    let (s1, c1) = w.sin_cos();
    let (s2, c2) = (2.0 * w).sin_cos();
    let (nr, ni) = (c[0] + c[1] * c1 + c[2] * c2, -(c[1] * s1 + c[2] * s2));
    let (dr, di) = (c[3] + c[4] * c1 + c[5] * c2, -(c[4] * s1 + c[5] * s2));
    (10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di)).log10()) as f32
}

/// Gain correction: the filter gains that make the actual response pass through the
/// points the user set. Neighbouring bands overlap, so without this two +3 dB points
/// produce ~+4.5 dB between them and the curve bulges past the points.
pub fn solve(target: &[f32; BANDS]) -> [f32; BANDS] {
    let mut g = *target;
    if target.iter().all(|t| t.abs() < 0.01) {
        return g;
    }
    for _ in 0..40 {
        let mut worst = 0.0f32;
        for b in 0..BANDS {
            let err = target[b] - response_db(&g, FREQS[b]);
            worst = worst.max(err.abs());
            g[b] = (g[b] + 0.9 * err).clamp(-2.0 * MAX_DB, 2.0 * MAX_DB);
        }
        if worst < 0.02 {
            break;
        }
    }
    g
}

/// Total EQ gain in dB at frequency `f` for the given band gains.
pub fn response_db(gains: &[f32; BANDS], f: f32) -> f32 {
    (0..BANDS)
        .filter(|&b| gains[b].abs() > 0.01)
        .map(|b| mag_db(&coeffs(kind(b), FREQS[b], q(b), gains[b]), f))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_is_zero() {
        assert!(response_db(&[0.0; BANDS], 1000.0).abs() < 1e-6);
    }

    #[test]
    fn peak_hits_its_gain_at_centre() {
        let mut g = [0.0; BANDS];
        g[5] = 6.0;
        assert!((response_db(&g, 1000.0) - 6.0).abs() < 0.05);
    }

    #[test]
    fn solved_curve_passes_through_points() {
        for target in [
            [2.0, 1.5, 0.0, -1.0, -1.0, 0.0, 1.5, 3.0, 2.5, 1.0],
            [6.0, 5.0, 3.5, 1.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            [3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0],
            [12.0, -12.0, 12.0, -12.0, 0.0, 6.0, 6.0, -6.0, 12.0, -12.0],
        ] {
            let g = solve(&target);
            for b in 0..BANDS {
                let r = response_db(&g, FREQS[b]);
                assert!((r - target[b]).abs() < 0.3, "band {b}: target {} got {r:.2}", target[b]);
            }
        }
    }

    #[test]
    fn uncorrected_neighbours_overshoot() {
        let mut g = [0.0; BANDS];
        g[4] = 3.0;
        g[5] = 3.0;
        // Uncorrected, each point is pushed up by its neighbour's overlap.
        assert!(response_db(&g, 500.0) > 3.5, "uncorrected {:.2}", response_db(&g, 500.0));
        let s = solve(&g);
        assert!((response_db(&s, 500.0) - 3.0).abs() < 0.3);
    }
}
