//! Byte-in, SVG-out waveform figures for the Typst report plugin.
//!
//! Typst's wasm sandbox cannot open files, so the report reads the dump and
//! passes the bytes here; the rendered figure mirrors `plot --at` (tick
//! window, no marks).

use std::io::Cursor;

use crate::{SerdeRange, WaveError};

use super::svg::{PlotData, PlotDomain};
use super::{sample, tick_points};

/// Render one figure from an in-memory VCD/FST dump.
pub fn render_figure(
    bytes: Vec<u8>,
    scope_path: &str,
    signal_names: &[String],
    at: Option<SerdeRange<u64>>,
    px_per_sample: f64,
) -> Result<String, WaveError> {
    if !(px_per_sample.is_finite() && px_per_sample > 0.0) {
        return Err(WaveError::Parse(format!(
            "figure px must be positive, got {px_per_sample}"
        )));
    }

    let mut wav = wellen::simple::read_from_reader(Cursor::new(bytes))?;
    let name_to_sref = crate::cmd::hierarchy::resolve_and_load(&mut wav, scope_path, signal_names)?;

    let win = match at {
        Some(range) => tick_points(&wav, &range),
        None => wav.time_table().iter().copied().enumerate().collect(),
    };
    if win.is_empty() {
        return Err(WaveError::Parse(format!(
            "empty tick window in scope '{scope_path}'"
        )));
    }

    let signals: Vec<&wellen::Signal> = signal_names
        .iter()
        .map(|name| {
            let sref = name_to_sref[name];
            wav.get_signal(sref).expect("signal not loaded")
        })
        .collect();
    let samples: Vec<Vec<_>> = signals
        .iter()
        .map(|sig| {
            win.iter()
                .map(|&(tt_idx, _)| sample(sig, tt_idx as u32))
                .collect()
        })
        .collect();

    let data = PlotData {
        title: scope_path.to_string(),
        signals: signal_names.to_vec(),
        cycles: win,
        samples,
        marks: Vec::new(),
        mark_names: Vec::new(),
        domain: PlotDomain::Tick,
        px_per_sample,
    };
    Ok(super::svg::render_svg(&data))
}

#[cfg(test)]
mod tests {
    use super::render_figure;
    use crate::SerdeRange;

    const VCD: &str = "\
$timescale 1ns $end\n\
$scope module top $end\n\
$var wire 1 ! clk $end\n\
$var wire 8 \" data $end\n\
$upscope $end\n\
$enddefinitions $end\n\
#0\n\
0!\n\
#10\n\
1!\n\
b00101010 \"\n\
#20\n\
0!\n";

    #[test]
    fn renders_from_bytes_with_a_tick_window() {
        let svg = render_figure(
            VCD.as_bytes().to_vec(),
            "top",
            &["clk".to_string(), "data".to_string()],
            Some(SerdeRange(0..=20)),
            10.0,
        )
        .unwrap();
        assert!(svg.starts_with("<svg xmlns="));
        assert!(svg.contains(">clk<"));
        assert!(svg.contains(">data<"));
        assert!(svg.contains("2a"));
        assert!(svg.contains("</svg>"));
    }
}
