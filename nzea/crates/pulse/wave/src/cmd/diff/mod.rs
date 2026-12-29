use super::property::{
    event::Bindings,
    query::{Query, Row},
};
use crate::WaveError;
use serde_json::json;

use super::plot::{self, Val};

pub fn diff(
    json: bool,
    args: &crate::command::DiffArgs,
    resolver_a: Option<&dyn crate::Resolver>,
    resolver_b: Option<&dyn crate::Resolver>,
    module: Option<&str>,
) -> Result<(), WaveError> {
    let (bindings, outputs) = Bindings::program(&args.event, args.script.as_deref(), &args.eval)?;
    if args.signals.is_empty() && outputs.is_empty() {
        return Err(WaveError::Parse(
            "expected --signals, emit or --eval".into(),
        ));
    }

    let mut wav_a = crate::load_waveform(&args.wave_a)?;
    let mut wav_b = crate::load_waveform(&args.wave_b)?;
    let prepare = |wav: &mut wellen::simple::Waveform,
                   resolver: Option<&dyn crate::Resolver>|
     -> Result<_, WaveError> {
        let scope = match &args.scope {
            Some(s) => s.clone(),
            None => super::hierarchy::top_scope(wav.hierarchy())?,
        };
        let mut bindings = bindings.clone();
        bindings.bind(wav.hierarchy(), &scope, resolver, module)?;
        let queries = outputs
            .iter()
            .map(|name| Query::compile(name, &bindings))
            .collect::<Result<Vec<_>, _>>()?;
        if queries.iter().any(Query::is_summary) {
            return Err(WaveError::Parse(
                "diff expects events or ordered rows; evaluate reductions with eval".into(),
            ));
        }
        let mut refs = args.signals.clone();
        for q in &queries {
            q.collect_refs(&mut refs);
        }
        let name_to_sref = bindings.resolve(wav, &scope, refs)?;
        let cycles = crate::cycle::build_cycles(wav, &scope, Some("clock"), false)?;
        Ok((
            scope,
            plot::PreparedWave {
                name_to_sref,
                cycles: cycles.into(),
            },
            queries,
        ))
    };
    let (scope_path, prep_a, queries_a) = prepare(&mut wav_a, resolver_a)?;
    let (scope_b, prep_b, queries_b) = prepare(&mut wav_b, resolver_b)?;
    let win_a = plot::slice_cycles(&prep_a.cycles, args.cycles.clone())?;
    let win_b = plot::slice_cycles(&prep_b.cycles, args.cycles.clone())?;

    let n = win_a.len().min(win_b.len());
    if n == 0 {
        return Err(WaveError::Parse(
            "empty comparison window on one or both waveforms".into(),
        ));
    }

    let signals: Option<SignalOutcome> = if args.signals.is_empty() {
        None
    } else {
        let sigs_a: Vec<&wellen::Signal> = args
            .signals
            .iter()
            .map(|name| {
                let sr = prep_a.name_to_sref[name];
                wav_a.get_signal(sr).expect("signal not loaded")
            })
            .collect();
        let sigs_b: Vec<&wellen::Signal> = args
            .signals
            .iter()
            .map(|name| {
                let sr = prep_b.name_to_sref[name];
                wav_b.get_signal(sr).expect("signal not loaded")
            })
            .collect();

        let mut first: Option<SignalOutcome> = None;
        for ci in 0..n {
            let mut diverged = Vec::new();
            for (i, name) in args.signals.iter().enumerate() {
                let va = plot::sample(sigs_a[i], win_a[ci].0 as u32);
                let vb = plot::sample(sigs_b[i], win_b[ci].0 as u32);
                if va != vb {
                    diverged.push(SignalDiff {
                        name: name.clone(),
                        a: val_str(va),
                        b: val_str(vb),
                    });
                }
            }
            if !diverged.is_empty() {
                first = Some(SignalOutcome {
                    cycle: ci,
                    tick_a: win_a[ci].1,
                    tick_b: win_b[ci].1,
                    diverged,
                });
                break;
            }
        }
        first
    };

    let offset = |prep: &plot::PreparedWave| {
        crate::cycle::window_bounds(prep.cycles.len(), args.cycles.as_ref()).0
    };
    use super::property::expr::eval::Evaluator;
    let mut left = Evaluator::bind(offset(&prep_a), &win_a, &wav_a, &prep_a.name_to_sref);
    let mut right = Evaluator::bind(offset(&prep_b), &win_b, &wav_b, &prep_b.name_to_sref);
    let mut sequences = Vec::new();
    let pairs = queries_a.iter().zip(&queries_b);
    for (q, other) in pairs.clone().filter(|(q, _)| !q.is_event()) {
        let mut a = q.evaluate(&mut left);
        let mut b = other.evaluate(&mut right);
        sequences.push(compare_rows(q, a.rows(&left), b.rows(&right)));
    }
    let evals: Vec<EvalOutcome> = pairs
        .filter(|(q, _)| q.is_event())
        .map(|(q, other)| {
            let ba = matches_to_bool(left.events(&q.event).iter(), n);
            let bb = matches_to_bool(right.events(&other.event).iter(), n);
            let first = (0..n).find(|&ci| ba[ci] != bb[ci]);
            Ok(EvalOutcome {
                expr: q.name.clone(),
                first_divergence: first.map(|ci| CycleDiverge {
                    cycle: ci,
                    a: ba[ci],
                    b: bb[ci],
                }),
            })
        })
        .collect::<Result<Vec<_>, WaveError>>()?;

    if json {
        let sigs = match &signals {
            Some(s) => json!({
                "first_divergence": {
                    "cycle": s.cycle,
                    "tick_a": s.tick_a,
                    "tick_b": s.tick_b,
                    "diverged": s.diverged.iter().map(|d| json!({
                        "signal": d.name,
                        "a": d.a,
                        "b": d.b,
                    })).collect::<Vec<_>>(),
                }
            }),
            None => json!({"first_divergence": null}),
        };
        let evals_json: Vec<serde_json::Value> = evals
            .iter()
            .map(|e| match &e.first_divergence {
                Some(f) => json!({
                    "expr": e.expr,
                    "first_divergence": {"cycle": f.cycle, "a": f.a, "b": f.b},
                }),
                None => json!({"expr": e.expr, "first_divergence": null}),
            })
            .collect();
        let mut out = json!({
            "wave_a": args.wave_a.to_string_lossy(),
            "wave_b": args.wave_b.to_string_lossy(),
            "cycles_a": win_a.len(),
            "cycles_b": win_b.len(),
            "compared_cycles": n,
            "signals": sigs,
            "evals": evals_json,
        });
        if !sequences.is_empty() {
            out["sequences"] = sequences.into();
        }
        println!("{out}");
    } else {
        println!("wave A: {} ({} cycles)", args.wave_a.display(), win_a.len());
        println!("wave B: {} ({} cycles)", args.wave_b.display(), win_b.len());
        println!("scopes: {scope_path} / {scope_b}  ({n} shared cycles)");
        for result in sequences {
            println!(
                "{} ({} vs {} rows) {}",
                result["expr"], result["rows_a"], result["rows_b"], result["fields"]
            );
            if result["first_divergence"].is_null() {
                println!("  identical");
            } else {
                println!("  first divergence {}", result["first_divergence"]);
            }
        }
        match &signals {
            Some(s) => {
                let desc: Vec<String> = s
                    .diverged
                    .iter()
                    .map(|d| format!("{} ({} vs {})", d.name, d.a, d.b))
                    .collect();
                println!(
                    "signals: first divergence at cycle {} (tick {} vs {}): {}",
                    s.cycle,
                    s.tick_a,
                    s.tick_b,
                    desc.join(", ")
                );
            }
            None if !args.signals.is_empty() => println!("signals: identical"),
            None => (),
        }
        for e in &evals {
            match &e.first_divergence {
                Some(f) => println!(
                    "eval {:?}: first divergence at cycle {} (A={}, B={})",
                    e.expr, f.cycle, f.a, f.b
                ),
                None => println!("eval {:?}: identical", e.expr),
            }
        }
    }
    Ok(())
}

fn compare_rows(
    query: &Query,
    mut a: impl Iterator<Item = Row>,
    mut b: impl Iterator<Item = Row>,
) -> serde_json::Value {
    let fields = query.labels();
    let mut index = 0;
    let (first, na, nb) = loop {
        let (x, y) = (a.next(), b.next());
        let diff = match (&x, &y) {
            (None, None) => break (None, index, index),
            (Some(left), Some(right)) => {
                let different: Vec<_> = fields
                    .iter()
                    .zip(left.values.iter().zip(&right.values))
                    .filter_map(|(name, (x, y))| (x.is_none() || x != y).then_some(name))
                    .collect();
                if different.is_empty() {
                    index += 1;
                    continue;
                }
                json!({"index":index,"fields":different,"a":x,"b":y})
            }
            _ => json!({"index":index,"reason":"missing_row","a":x,"b":y}),
        };
        break (
            Some(diff),
            index + usize::from(x.is_some()) + a.count(),
            index + usize::from(y.is_some()) + b.count(),
        );
    };
    json!({"expr":query.name,"fields":fields,"rows_a":na,"rows_b":nb,"first_divergence":first})
}

fn val_str(v: Val) -> String {
    v.to_string()
}

fn matches_to_bool(ranges: impl IntoIterator<Item = (usize, usize)>, n: usize) -> Vec<bool> {
    let mut arr = vec![false; n];
    if n == 0 {
        return arr;
    }
    for (from, to) in ranges {
        let lo = from.min(n - 1);
        let hi = to.min(n - 1);
        if from > hi {
            continue; // entire range lies past the array end
        }
        arr[lo..=hi].fill(true);
    }
    arr
}

#[derive(Debug)]
struct SignalDiff {
    name: String,
    a: String,
    b: String,
}

#[derive(Debug)]
struct SignalOutcome {
    cycle: usize,
    tick_a: u64,
    tick_b: u64,
    diverged: Vec<SignalDiff>,
}

#[derive(Debug)]
struct CycleDiverge {
    cycle: usize,
    a: bool,
    b: bool,
}

#[derive(Debug)]
struct EvalOutcome {
    expr: String,
    first_divergence: Option<CycleDiverge>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bool_array_from_cycle_ranges() {
        let ranges = [(2, 3), (7, 7), (20, 21)];
        let arr = matches_to_bool(ranges, 10);
        let want: Vec<bool> = (0..10).map(|i| matches!(i, 2 | 3 | 7)).collect();
        assert_eq!(arr, want);
    }

    #[test]
    fn bool_array_clamps_past_end() {
        let ranges = [(8, 30)];
        let arr = matches_to_bool(ranges, 10);
        assert!(arr[8]);
        assert!(arr[9]);
        assert_eq!(arr.iter().filter(|&&v| v).count(), 2);
    }
}
