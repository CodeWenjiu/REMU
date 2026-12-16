#![cfg(any(unix, windows))]

const MAX_J7_RAD: f64 = 1.28349200494;
const PIN_RADIUS_M: f64 = 0.02761645554994;
const PIN_PHASE_RAD: f64 = -0.8522394844610207;
const BAR_LENGTH_M: f64 = 0.035;
const SLIDE_HEIGHT_M: f64 = -0.014000001;
const PAD_OFFSET_M: f64 = 0.01895;

/// Both sides use the same joint values in the tree URDF. In MJCF they are passive.
#[derive(Debug)]
pub(super) struct Geometry {
    pub(super) bar_rad: f64,
    pub(super) slide_m: f64,
    pub(super) gap_mm: f64,
}

fn linkage(j7_rad: f64) -> (f64, f64) {
    let (sin, cos) = (PIN_PHASE_RAD - j7_rad).sin_cos();
    let dz = SLIDE_HEIGHT_M - PIN_RADIUS_M * sin;
    let dx = (BAR_LENGTH_M * BAR_LENGTH_M - dz * dz).sqrt();
    (PIN_RADIUS_M * cos + dx, dz.atan2(dx))
}

pub(super) fn geometry(j7_rad: f64) -> Option<Geometry> {
    if !(0.0..=MAX_J7_RAD).contains(&j7_rad) {
        return None;
    }
    let (open, beta0) = linkage(0.0);
    let (position, beta) = linkage(j7_rad);
    Some(Geometry {
        bar_rad: beta0 - beta - j7_rad,
        slide_m: open - position,
        gap_mm: (2000.0 * (position - PAD_OFFSET_M)).max(0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_cad_inspect_demo_and_closure() {
        for (q, bar, slide, gap) in [
            (0.0, 0.0, 0.0, 67.130484230),
            (0.55, -0.74228963945, 0.015477102781, 36.176278667),
            (1.1, -1.24358156003, 0.029785063747, 7.560356737),
            (MAX_J7_RAD, -1.35799930472, 0.033565242115, 0.0),
        ] {
            let g = geometry(q).unwrap();
            assert!((g.bar_rad - bar).abs() < 1e-10, "{q}: {g:?}");
            assert!((g.slide_m - slide).abs() < 1e-11, "{q}: {g:?}");
            assert!((g.gap_mm - gap).abs() < 1e-8, "{q}: {g:?}");
        }
    }

    #[test]
    fn rejects_invalid_angles() {
        for q in [
            -0.01,
            MAX_J7_RAD + 0.01,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ] {
            assert!(geometry(q).is_none());
        }
    }
}
