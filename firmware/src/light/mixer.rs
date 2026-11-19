//! The light's physics: brightness and colour to LED drive fractions.
//!
//! The mixer's contract:
//!
//! 1. The brightness curve is CIE L* applied against the panel's maximum
//!    possible brightness: equal brightness steps are equal perceptual
//!    steps, at any colour.
//! 2. Colour is mireds, linear: the delivered warm/cool flux share is
//!    linear in mireds between the two bin centres.
//! 3. A brightness change never affects the colour temperature.
//! 4. A colour change never affects the level unless an LED channel would
//!    have to exceed its maximum current to achieve it. In that case the
//!    brightness is capped at the maximum the panel supports at that CCT.
//! 5. Fractions saturate in [0, 1].
//! 6. The thermal derate scales both channels equally (colour preserved):
//!    full at T_MAX - range, zero at T_MAX.
//! 7. No panics on any inputs; off-contract inputs saturate.
//!
//! Everything is f32 and the interface speaks domain quantities:
//! brightness 0..1 (L*/100 of the panel's maximum), mireds, celsius in;
//! drive fractions out, 1.0 at a channel's maximum current. The wire's
//! u16 units are the codec's business.

use crate::error::Error;

// Base constants: stated, with provenance. Everything else derives.

/// Luminous efficacy per LED at 85 °C, lm/A (datasheet).
const LM_A_WARM: f32 = 855.0;
const LM_A_COOL: f32 = 959.0;
/// Channel current maxima, mA (hardware).
const I_WARM_MAX_MA: f32 = 200.0;
const I_COOL_MAX_MA: f32 = 500.0;
/// Channel flux maxima, proportional to lm (lm/A · mA).
const W: f32 = LM_A_WARM * I_WARM_MAX_MA;
const C: f32 = LM_A_COOL * I_COOL_MAX_MA;
/// Full-panel flux over each channel's flux: how far a channel's demanded
/// drive may pass 1 before the envelope clips it.
const K_W: f32 = (W + C) / W;
const K_C: f32 = (W + C) / C;

/// Bin centres, mireds (2725.1 K warm, 6532.2 K cool).
pub const M_2700K: f32 = 366.9585;
pub const M_6500K: f32 = 153.0876;
const M_SPAN: f32 = M_2700K - M_6500K;

/// The thermal derate reaches zero at this temperature (105 °C).
const T_MAX: f32 = 105.0;
/// Degrees of derate ramp from full output down to zero.
const THERMAL_DERATE_RANGE: f32 = 10.0;

// CIE 1976 L* definition.
const TOE_Y: f32 = 216.0 / 24_389.0; // (6/29)³
const TOE_P: f32 = 0.08; // L* = 8
const A: f32 = 1.16;
const B: f32 = 0.16;
const K_TOE: f32 = 9.033;

/// Colour exists between the panel's bin centres.
pub fn check_cct(mireds: f32) -> Result<(), Error> {
    if (M_6500K..=M_2700K).contains(&mireds) {
        Ok(())
    } else {
        Err(Error::CctOutOfRange)
    }
}

/// Brightness is CIE L* of the output as a fraction of the panel's
/// maximum. One cube, no roots.
fn brightness_to_flux(brightness: f32) -> f32 {
    let brightness = brightness.clamp(0.0, 1.0);
    if brightness > TOE_P {
        // p = (L* + 16)/116 = (brightness + B)/A; the flux is p³.
        let p = (brightness + B) / A;
        p * p * p
    } else {
        brightness / K_TOE
    }
}

/// The inverse of [`brightness_to_flux`]. The cube root makes this the
/// cold path: only GET calls it.
fn flux_to_brightness(flux: f32) -> f32 {
    // Only [0, 1] is meaningful.
    let flux = flux.clamp(0.0, 1.0);
    if flux > TOE_Y {
        libm::cbrtf(flux) * A - B
    } else {
        flux * K_TOE
    }
}


/// (brightness, mireds, celsius) -> (warm, cool) drive fractions, 1.0 at
/// each channel's maximum current.
pub fn mix(brightness: f32, mireds: f32, celsius: f32) -> (f32, f32) {
    let f = brightness_to_flux(brightness);
    let x = ((mireds - M_6500K) / M_SPAN).clamp(0.0, 1.0);
    // Demanded drive per channel; these can exceed 1, which is what the
    // envelope below is for.
    let dw = f * x * K_W;
    let dc = f * (1.0 - x) * K_C;
    let env = 1.0 / dw.max(dc).max(1.0);
    let therm = ((T_MAX - celsius) / THERMAL_DERATE_RANGE).clamp(0.0, 1.0);
    let s = env * therm;
    ((dw * s).clamp(0.0, 1.0), (dc * s).clamp(0.0, 1.0))
}

/// Reads the brightness and colour back out of the drive fractions: what
/// the panel actually delivers, and what GET reports as "current". In the
/// dark there is no colour, so both come back zero.
pub fn delivered(frac_warm: f32, frac_cool: f32) -> (f32, f32) {
    let y = frac_warm / K_W + frac_cool / K_C;
    if y == 0.0 {
        return (0.0, 0.0);
    }
    let x = (frac_warm / K_W) / y;
    (flux_to_brightness(y), M_6500K + x * M_SPAN)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wire's brightness steps per unit fraction.
    const WIRE: f32 = 65536.0;

    fn brightness(b16: u16) -> f32 {
        b16 as f32 / WIRE
    }

    #[test]
    fn curve_roundtrips_all_wire_values() {
        for b16 in 0..=u16::MAX {
            let rt = flux_to_brightness(brightness_to_flux(brightness(b16)));
            assert!((rt * WIRE - b16 as f32).abs() <= 1.0, "brightness {b16} -> {rt}");
        }
    }

    #[test]
    fn flux_monotone() {
        let mut prev = 0.0;
        for b16 in 0..=u16::MAX {
            let y = brightness_to_flux(brightness(b16));
            assert!(y >= prev, "flux not monotone at brightness {b16}");
            prev = y;
        }
    }

    #[test]
    fn toe_branches_agree() {
        // The two closed forms of L* meet at the toe; a sloppy constant
        // would show up as a step there.
        for y in [TOE_Y - 1e-5, TOE_Y, TOE_Y + 1e-5] {
            let hi = libm::cbrtf(y) * A - B;
            let lo = y * K_TOE;
            let d = (hi - lo).abs() * WIRE;
            assert!(d <= 1.0, "toe branches differ by {d} wire LSB at y={y}");
        }
    }

    #[test]
    fn caps_and_blend() {
        // Full brightness at a bin end pins the active channel; what comes
        // back is the panel's cap at that colour (~0.583 warm, ~0.888 cool).
        let (w, c) = mix(1.0, M_2700K, 85.0);
        assert_eq!(c, 0.0);
        let (lv, _) = delivered(w, c);
        assert!((lv - 0.583).abs() < 0.003, "warm cap {lv}");
        let (w, c) = mix(1.0, M_6500K, 85.0);
        assert_eq!(w, 0.0);
        let (lv, _) = delivered(w, c);
        assert!((lv - 0.888).abs() < 0.003, "cool cap {lv}");

        // The blend point is the one colour that delivers full brightness.
        let m_blend = M_6500K + K_C / (K_W + K_C) * M_SPAN;
        let (w, c) = mix(1.0, m_blend, 85.0);
        assert!(w > 0.999, "warm {w} at blend");
        assert!(c > 0.999, "cool {c} at blend");
        let (lv, _) = delivered(w, c);
        assert!((lv - 1.0).abs() < 0.002, "blend delivers full brightness, got {lv}");
    }

    #[test]
    fn colour_invariance_and_level_roundtrip() {
        for b16 in [0u16, 1, 100, 1 << 12, 1 << 15, 50_000, 65_535] {
            for m in [120.0, M_6500K, 209.31, 300.0, M_2700K, 450.0] {
                for t in [85.0, 96.0, 200.0] {
                    let b = brightness(b16);
                    let (w, c) = mix(b, m, t);
                    assert!((0.0..=1.0).contains(&w) && (0.0..=1.0).contains(&c));
                    let (db, dm) = delivered(w, c);
                    if w != 0.0 || c != 0.0 {
                        // 3: colour invariance, to f32 rounding.
                        let m_exp = m.clamp(M_6500K, M_2700K);
                        assert!((dm - m_exp).abs() <= 0.01, "mireds {m} -> {dm} at b16 {b16}");
                    }
                    // 4: brightness roundtrips unless pinned; the derate
                    // can only lower it.
                    if t < 96.0 && w < 1.0 - 1e-6 && c < 1.0 - 1e-6 {
                        assert!((db - b).abs() * WIRE <= 1.0, "brightness {b16} -> {db}");
                    } else {
                        assert!(db <= b + 1.0 / WIRE, "brightness {b16} -> {db} (pinned/derated)");
                    }
                }
            }
        }
    }

    #[test]
    fn thermal_derate() {
        let (w0, c0) = mix(0.5, 209.31, 85.0);
        let (w1, c1) = mix(0.5, 209.31, 96.0);
        // One degree into the band: 0.9 of the 85 °C output.
        assert!((w1 - 0.9 * w0).abs() < 1e-3);
        assert!((c1 - 0.9 * c0).abs() < 1e-3);
        let (wz, cz) = mix(0.5, 209.31, T_MAX);
        assert_eq!((wz, cz), (0.0, 0.0), "cutoff at T_MAX");
        let (wz, cz) = mix(0.5, 209.31, 200.0);
        assert_eq!((wz, cz), (0.0, 0.0), "beyond the cutoff");
    }

    #[test]
    fn cct_range() {
        assert!(check_cct(153.0876).is_ok());
        assert!(check_cct(366.9585).is_ok());
        assert!(check_cct(153.08).is_err());
        assert!(check_cct(366.96).is_err());
        assert!(check_cct(f32::NAN).is_err());
    }

    #[test]
    fn off_contract_saturates() {
        assert_eq!(mix(-1.0, 300.0, 85.0), (0.0, 0.0), "negative brightness is dark");
        let _ = mix(2.0, 655.35, 200.0);
        let (_, c) = mix(1.0, 655.35, 85.0);
        assert_eq!(c, 0.0, "past the warm end is the warm end");
        let (wz, cz) = mix(1.0, 655.35, 200.0);
        assert_eq!((wz, cz), (0.0, 0.0), "past T_MAX is the cutoff");
        let _ = delivered(7.3, -1.0);
        let _ = flux_to_brightness(f32::MAX);
        let _ = flux_to_brightness(-1.0);
    }
}
