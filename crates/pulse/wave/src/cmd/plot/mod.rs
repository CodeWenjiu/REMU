//! `pulse plot` — render a waveform window as SVG.
//!
//! Samples signal values per cycle (posedges of `clock`, or every time-table
//! entry when the scope has no clock — same convention as `property`) or per
//! raw tick (`--at FROM-TO`), and renders a step waveform with optional event
//! mark lines (`--mark EXPR`, repeatable, same expression language as
//! `--eval`). The preparation helpers here (`PreparedWave`, `sample`) are
//! shared with `pulse diff`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use crate::SerdeRange;
use crate::WaveError;

mod figure;
mod svg;

pub(crate) use self::svg::Val;
use self::svg::{PlotData, PlotDomain};
pub use figure::render_figure;

/// Resolved signals + full cycle list for one waveform (shared by plot/diff).
pub(crate) struct PreparedWave {
    /// Alphabetical order (BTreeMap), not the order the signals were requested
    /// in.
    pub name_to_sref: BTreeMap<String, wellen::SignalRef>,
    pub cycles: crate::cycle::TimeBase,
}

pub(crate) use crate::cycle::slice_cycles;

pub(crate) fn sample(sig: &wellen::Signal, tt_idx: u32) -> Val {
    use crate::read::SignalValue;
    match crate::read::classify(sig, tt_idx) {
        SignalValue::Bit(true) => Val::High,
        SignalValue::Bit(false) => Val::Low,
        SignalValue::Vector { value, .. } => Val::Vector(value),
        SignalValue::X(_) | SignalValue::Missing => Val::Unknown,
    }
}

/// One plot point per raw tick in `range`; the stored index is the time-table
/// entry at or before the tick (the sample `value --at` would read).
fn tick_points(wav: &wellen::simple::Waveform, range: &SerdeRange<u64>) -> Vec<(usize, u64)> {
    let last_tick = wav.time_table().last().copied().unwrap_or(0);
    let ticks = crate::time_spec::resolve_tick_range(range, last_tick);
    let tt = wav.time_table();
    ticks
        .into_iter()
        .map(|t| {
            let ti = tt.binary_search(&t).unwrap_or_else(|i| i.saturating_sub(1));
            (ti, t)
        })
        .collect()
}

/// Match ranges are in ticks; a tick-domain plot indexes points, so clamp each
/// range to the first/last point inside it.
fn map_tick_ranges(win: &[(usize, u64)], ranges: &[SerdeRange<u64>]) -> Vec<SerdeRange<u64>> {
    ranges
        .iter()
        .filter_map(|r| {
            let start = win.iter().position(|&(_, t)| t >= *r.0.start())?;
            let end = win.iter().rposition(|&(_, t)| t <= *r.0.end())?;
            (start <= end).then_some(SerdeRange(start as u64..=end as u64))
        })
        .collect()
}

impl crate::Pulse {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn plot(
        &mut self,
        scope_path: &str,
        signal_names: &[String],
        cycles: Option<SerdeRange<u64>>,
        at: Option<SerdeRange<u64>>,
        marks: &[String],
        out: Option<&Path>,
        px_per_sample: f64,
    ) -> Result<(), WaveError> {
        if !(px_per_sample.is_finite() && px_per_sample > 0.0) {
            return Err(WaveError::Parse(format!(
                "--px-per-sample must be positive, got {px_per_sample}"
            )));
        }

        let mut names = signal_names.to_vec();
        let mut refs = Vec::new();
        let expressions = marks
            .iter()
            .map(|expr| {
                let ast = super::engine::compile(expr, &Default::default(), "")?;
                super::property::event::collect_signal_refs(&ast, &mut refs);
                Ok(ast)
            })
            .collect::<Result<Vec<_>, WaveError>>()?;
        for (ns, name) in refs {
            if ns.is_some() {
                return Err(WaveError::Parse("plot marks require local signals".into()));
            }
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let prepared = PreparedWave {
            name_to_sref: crate::cmd::hierarchy::resolve_and_load(
                &mut self.wav,
                scope_path,
                &names,
            )?,
            cycles: if at.is_none() || !marks.is_empty() {
                self.time_base(scope_path, "clock", false)?
            } else {
                Default::default()
            },
        };

        let (win, domain, unit) = match at {
            Some(range) => {
                let win = tick_points(&self.wav, &range);
                if win.is_empty() {
                    return Err(WaveError::Parse(format!("--at {range}: empty tick window")));
                }
                (win, PlotDomain::Tick, "ticks")
            }
            None => (
                slice_cycles(&prepared.cycles, cycles)?,
                PlotDomain::Cycle,
                "cycles",
            ),
        };

        let signals: Vec<&wellen::Signal> = signal_names
            .iter()
            .map(|name| {
                let sr = prepared.name_to_sref[name];
                self.wav.get_signal(sr).expect("signal not loaded")
            })
            .collect();

        let samples: Vec<Vec<Val>> = signals
            .iter()
            .map(|sig| win.iter().map(|&(ti, _)| sample(sig, ti as u32)).collect())
            .collect();

        let mut mark_data: Vec<(String, Vec<SerdeRange<u64>>)> = Vec::new();
        let base = match domain {
            PlotDomain::Cycle => win.as_slice(),
            PlotDomain::Tick => prepared.cycles.as_slice(),
        };
        let mut engine = super::property::expr::eval::Evaluator::bind(
            0,
            base,
            &self.wav,
            &prepared.name_to_sref,
        );
        for (expr, ast) in marks.iter().zip(&expressions) {
            let events = engine.events(ast);
            let ranges = match domain {
                PlotDomain::Cycle => events
                    .iter()
                    .map(|(a, b)| SerdeRange(a as u64..=b as u64))
                    .collect(),
                PlotDomain::Tick => {
                    let matches = events
                        .iter()
                        .map(|(a, b)| SerdeRange(base[a].1..=base[b].1))
                        .collect::<Vec<_>>();
                    map_tick_ranges(&win, &matches)
                }
            };
            mark_data.push((expr.clone(), ranges));
        }

        let n_points = win.len();
        let has_marks = !mark_data.is_empty();
        let data = PlotData {
            title: scope_path.to_string(),
            signals: signal_names.to_vec(),
            cycles: win,
            samples,
            marks: mark_data.iter().map(|(_, m)| m.clone()).collect(),
            mark_names: mark_data.iter().map(|(n, _)| n.clone()).collect(),
            domain,
            px_per_sample,
        };
        let svg = self::svg::render_svg(&data);

        match out {
            Some(path) => {
                std::fs::write(path, svg).map_err(|e| {
                    WaveError::Io(std::io::Error::new(
                        e.kind(),
                        format!("{}: {e}", path.display()),
                    ))
                })?;
                println!(
                    "wrote {} ({} {}, {} signals, {}×{} px)",
                    path.display(),
                    n_points,
                    unit,
                    signal_names.len(),
                    layout_size(n_points, signal_names.len(), px_per_sample, has_marks).0,
                    layout_size(n_points, signal_names.len(), px_per_sample, has_marks).1,
                );
            }
            None => {
                let stdout = std::io::stdout();
                let mut lock = stdout.lock();
                lock.write_all(svg.as_bytes())?;
            }
        }
        Ok(())
    }
}

fn layout_size(
    n_points: usize,
    n_signals: usize,
    px_per_sample: f64,
    has_marks: bool,
) -> (u32, u32) {
    let w = (svg::LEFT + n_points.max(1) as f64 * px_per_sample + svg::RIGHT) as u32;
    let plot_top = 18.0 + if has_marks { 16.0 } else { 0.0 };
    let h = (plot_top + n_signals as f64 * svg::ROW_H + svg::AXIS_H) as u32;
    (w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_mark_ranges_clip_and_drop() {
        let win = vec![(0, 100), (1, 110), (2, 120), (3, 130)];
        let ranges = vec![
            SerdeRange(90..=115),
            SerdeRange(125..=200),
            SerdeRange(0..=50),
            SerdeRange(200..=300),
        ];
        let out = map_tick_ranges(&win, &ranges);
        assert_eq!(out.len(), 2);
        assert_eq!((*out[0].0.start(), *out[0].0.end()), (0, 1));
        assert_eq!((*out[1].0.start(), *out[1].0.end()), (3, 3));
    }
}
