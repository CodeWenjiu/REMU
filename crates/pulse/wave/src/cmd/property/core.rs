use super::query::Query;

use crate::WaveError;

impl crate::Pulse {
    pub fn property(
        &mut self,
        args: crate::command::PropertyArgs,
        module: Option<&str>,
    ) -> Result<(), WaveError> {
        let crate::command::PropertyArgs {
            script,
            scope,
            on,
            eval,
            event,
            cycles,
            max,
            count,
            sample,
            radix,
        } = args;
        let scope_path = scope.as_deref();
        let on = on.as_deref();
        let samples = &sample;
        let mut profile = super::profile::Profile::start();
        let (mut bindings, evals) =
            super::event::Bindings::program(&event, script.as_deref(), &eval)?;
        if evals.is_empty() {
            return Err(WaveError::Parse(
                "expected at least one emit or --eval".into(),
            ));
        }
        if count && max.is_some() {
            return Err(WaveError::Parse(
                "--count and --max are mutually exclusive".into(),
            ));
        }
        if !samples.is_empty() && count {
            return Err(WaveError::Parse(
                "--count and --sample are mutually exclusive".into(),
            ));
        }
        if !samples.is_empty() && evals.len() > 1 {
            return Err(WaveError::Parse(
                "--sample requires exactly one --eval (multi-column sampling is ambiguous)".into(),
            ));
        }
        let radix = crate::radix::Radix::from_str(&radix)?;

        // `--on` defaults to "posedge clock"; when the user did not pass it
        // explicitly and the scope has no clock signal, every time-table entry
        // becomes one cycle. This is the natural semantic for ILA VCD exports
        // (timestamps = sample indices, no clock in the dump).
        let explicit_on = on.is_some();
        let on = on.unwrap_or("posedge clock");
        let clock_name = super::clock::parse_clock(on)?;
        let scope_path = match scope_path {
            Some(p) => p.to_string(),
            None => super::super::hierarchy::top_scope(self.wav.hierarchy())?,
        };
        bindings.bind(
            self.wav.hierarchy(),
            &scope_path,
            self.resolver.as_deref(),
            module,
        )?;

        profile.mark("source");
        let (bindings, plan) = self.session.compile(&evals, bindings, &mut profile)?;
        let queries = &plan.queries;
        let structured = queries.iter().any(|q| !q.is_event());
        if structured && (count || !samples.is_empty()) {
            return Err(WaveError::Parse(
                "use count(...) or sample(...) inside a structured query".into(),
            ));
        }
        if max.is_some() && queries.iter().any(Query::is_summary) {
            return Err(WaveError::Parse(
                "--max only limits rows, use --cycles to limit an aggregate".into(),
            ));
        }

        let mut sample_specs = Vec::new();
        for s in samples {
            if s.contains(',') && !s.contains('(') {
                return Err(WaveError::Parse(format!(
                    "--sample takes one name per occurrence, but '{s}' contains a comma; \
                     pass --sample once per signal (--sample does not split on commas, \
                     unlike --signals)"
                )));
            }
            let ast = crate::cmd::engine::compile(s, bindings, "")?;
            sample_specs.push((s, ast));
        }

        let mut refs = plan.refs.clone();
        for (_, ast) in &sample_specs {
            super::event::collect_signal_refs(ast, &mut refs);
        }
        profile.mark("compile");
        if !plan.unused.is_empty() {
            bindings.lookup(&self.wav, &scope_path, plan.unused.clone())?;
        }
        let name_to_sref = bindings.resolve(&mut self.wav, &scope_path, refs)?;
        let all_cycles = self.time_base(&scope_path, clock_name, explicit_on)?;

        let (from, to) = crate::cycle::window_bounds(all_cycles.len(), cycles.as_ref());
        if from >= all_cycles.len() || from >= to {
            return Err(WaveError::Parse(format!(
                "--cycles {from}-{to}: empty window (trace has {} cycles)",
                all_cycles.len()
            )));
        }
        let cycles = &all_cycles[from..to];

        profile.mark("bind");
        let mut engine = super::expr::eval::Evaluator::bind(from, cycles, &self.wav, &name_to_sref);
        engine.cache = self.session.take(&all_cycles, from..to, &name_to_sref);
        if structured {
            let results = plan.execute(&mut engine, max)?;
            self.session
                .save(&all_cycles, from..to, name_to_sref, engine.cache);
            profile.mark("execute");
            self.emit(&super::query::Report { from, to, results });
            profile.mark("output");
            return Ok(());
        }
        if count {
            let counts = queries
                .iter()
                .map(|q| (q.name.clone(), engine.events(&q.event).count()))
                .collect::<Vec<_>>();
            self.session
                .save(&all_cycles, from..to, name_to_sref, engine.cache);
            profile.mark("execute");
            self.emit(&super::output::counts(
                counts,
                crate::SerdeRange(from..=to),
                all_cycles.len(),
            ));
            profile.mark("output");
            return Ok(());
        }
        let columns: Vec<_> = queries
            .iter()
            .map(|q| {
                let events = engine.events(&q.event);
                let matches = events
                    .iter()
                    .take(max.unwrap_or(usize::MAX))
                    .map(|(a, b)| crate::SerdeRange(engine.time(a)..=engine.time(b)))
                    .collect::<Vec<_>>();
                (q.name.clone(), matches)
            })
            .collect();

        let mut sample_rows: Vec<(
            crate::SerdeRange<crate::cycle::CycleTick>,
            super::output::SampleOut,
        )> = Vec::new();
        if !sample_specs.is_empty() {
            let readers: Vec<_> = sample_specs
                .iter()
                .map(|(name, ast)| {
                    let signal = match ast {
                        super::expr::ast::Expr::Signal(name) => {
                            self.wav.get_signal(name_to_sref[name])
                        }
                        _ => None,
                    };
                    let get = engine.column(ast);
                    (*name, signal, get)
                })
                .collect();
            for r in &columns[0].1 {
                let ct = *r.0.start();
                let ci = ct.cycle as usize - from;
                let (tt_idx, tick) = cycles[ci];
                let values = readers
                    .iter()
                    .map(|(label, signal, get)| {
                        let value = match signal {
                            Some(sig) => sample_value(sig, tt_idx as u32, radix),
                            None => get.get(ci).map_or_else(|| "?".into(), |v| v.to_string()),
                        };
                        ((*label).clone(), value)
                    })
                    .collect();
                sample_rows.push((
                    r.clone(),
                    super::output::SampleOut {
                        cycle: ct.cycle,
                        tick,
                        values,
                    },
                ));
            }
        }

        let out = super::output::render(
            &columns,
            crate::SerdeRange(from..=to),
            all_cycles.len(),
            max,
            &sample_rows,
        );
        self.session
            .save(&all_cycles, from..to, name_to_sref, engine.cache);
        profile.mark("execute");
        self.emit(&out);
        profile.mark("output");

        Ok(())
    }
}

fn sample_value(sig: &wellen::Signal, tt_idx: u32, radix: crate::radix::Radix) -> String {
    match crate::read::classify(sig, tt_idx) {
        crate::read::SignalValue::Bit(true) => "1".into(),
        crate::read::SignalValue::Bit(false) => "0".into(),
        crate::read::SignalValue::Vector { value, width } => radix.render(width, value),
        crate::read::SignalValue::X(_) | crate::read::SignalValue::Missing => "?".into(),
    }
}

#[cfg(test)]
mod tests {

    /// An ILA-style flat export: one scope, every variable named by its path
    /// inside it (`ddr3/state`), and the ids Vivado's exporter actually writes —
    /// including ids that start with VCD's own structural characters (`#0`,
    /// `$0`), ids that differ only in case (`A/` vs `a/`), a punctuation id
    /// (`;/`), a quote inside an id (`V"`), and a one-character id (`&`).
    ///
    /// This is the file class the board's captures are: a reading that confuses
    /// a name with its neighbour, or an id with a timestamp, produces a silently
    /// wrong value — the one failure mode a debugging tool cannot afford.
    const FLAT_EXPORT: &str = r#"$date
        2026-Oct-17 00:00:00
$end
$version
        pulse fixture: an ILA-style flat export
$end
$timescale
        1ps
$end
$scope module dut $end
$var reg 1 #0 soak/done $end
$var reg 6 ;/ soak/step $end
$var reg 3 8/ soak/phase $end
$var reg 32 A/ ddr3/issued $end
$var reg 32 a/ ddr3/errors $end
$var reg 32 $0 ddr3/firstBadAddr $end
$var reg 6 & ddr3/state $end
$var reg 1 + ddr3/respValid $end
$var reg 64 V" ddr3/captured $end
$var reg 1 b3 _TRIGGER $end
$enddefinitions $end
#0
$dumpvars
0#0
b1010 ;/
b000 8/
b0 A/
b0 a/
b0 $0
b001 &
0+
b0 V"
0b3
$end
#3
b1100 ;/
b001 8/
b10 A/
b011 &
b10101111 V"
1+
#4
b11 A/
#5
b011 8/
#6
b1101 ;/
1#0
b100 A/
b11110000 V"
0+
1b3
#7
b101 A/
"#;

    fn load_fixture(name: &str) -> (wellen::simple::Waveform, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("pulse-test-{name}.vcd"));
        std::fs::write(&path, FLAT_EXPORT).unwrap();
        let wav = crate::load_waveform(&path).expect("the fixture must load");
        (wav, path)
    }

    fn cell(wav: &wellen::simple::Waveform, sr: wellen::SignalRef, tt_idx: u32) -> u64 {
        let sig = wav.get_signal(sr).expect("signal not loaded");
        match crate::read::classify(sig, tt_idx) {
            crate::read::SignalValue::Bit(b) => u64::from(b),
            crate::read::SignalValue::Vector { value, .. } => value,
            other => panic!("tick {tt_idx}: unexpected sample {other:?}"),
        }
    }

    /// Every tick a match list covers, in order (the engine emits one range per
    /// matching cycle; a query's answer is the set of those cycles).
    fn matched_ticks(m: &[crate::SerdeRange<u64>]) -> Vec<u64> {
        m.iter().flat_map(|r| r.0.clone()).collect()
    }

    #[test]
    fn change_iteration_agrees_with_indexed_samples_for_arbitrary_windows() {
        let (mut wav, path) = load_fixture("sample-windows");
        let names = ["soak/done", "soak/step", "ddr3/issued", "ddr3/respValid"].map(String::from);
        let map = crate::cmd::hierarchy::resolve_and_load(&mut wav, "dut", &names).unwrap();
        let cycles = crate::cycle::build_cycles(&mut wav, "dut", None, false).unwrap();
        for id in map.values() {
            let sig = wav.get_signal(*id).unwrap();
            let cursor = crate::read::Cursor::new(sig);
            for &(t, _) in cycles.iter().chain(cycles.iter().rev()) {
                let expected = sig
                    .get_offset(t as u32)
                    .and_then(|off| u64::try_from(sig.get_value_at(&off, 0)).ok());
                assert_eq!(cursor.number(t as u32), expected);
            }
            for start in 0..=cycles.len() {
                for end in start..=cycles.len() {
                    let window = &cycles[start..end];
                    let expected: Vec<_> = window
                        .iter()
                        .map(|&(t, _)| crate::read::read_bit(sig, t as u32))
                        .collect();
                    assert_eq!(crate::read::bits(sig, window), expected);
                }
            }
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_flat_export_reads_back_exactly() {
        let (mut wav, path) = load_fixture("flat-export-reads");
        let names: Vec<String> = [
            "soak/done",
            "soak/step",
            "soak/phase",
            "ddr3/issued",
            "ddr3/errors",
            "ddr3/firstBadAddr",
            "ddr3/state",
            "ddr3/respValid",
            "ddr3/captured",
            "_TRIGGER",
        ]
        .map(String::from)
        .to_vec();
        let map = crate::cmd::hierarchy::resolve_and_load(&mut wav, "dut", &names).unwrap();

        // The fixture declares markers at 0, 3, 4, 5, 6 and 7 only, so those
        // are the export's samples: one per marker, not one per integer tick.
        assert_eq!(wav.time_table(), &[0, 3, 4, 5, 6, 7]);

        // One row per marker: the two never-changing signals, the case-only
        // pair, the `#`/`$`-leading ids and the one that changes last all have
        // to land in their own columns.
        let expect: [(&str, [u64; 6]); 10] = [
            ("soak/done", [0, 0, 0, 0, 1, 1]),
            ("soak/step", [10, 12, 12, 12, 13, 13]),
            ("soak/phase", [0, 1, 1, 3, 3, 3]),
            ("ddr3/issued", [0, 2, 3, 3, 4, 5]),
            ("ddr3/errors", [0; 6]),
            ("ddr3/firstBadAddr", [0; 6]),
            ("ddr3/state", [1, 3, 3, 3, 3, 3]),
            ("ddr3/respValid", [0, 1, 1, 1, 0, 0]),
            ("ddr3/captured", [0, 0xaf, 0xaf, 0xaf, 0xf0, 0xf0]),
            ("_TRIGGER", [0, 0, 0, 0, 1, 1]),
        ];
        for (name, want) in expect {
            let sr = map[name];
            for (i, w) in want.iter().enumerate() {
                assert_eq!(cell(&wav, sr, i as u32), *w, "{name} at tick {i}");
            }
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_flat_export_evaluates_by_its_path_names() {
        let (mut wav, path) = load_fixture("flat-export-eval");
        let names: Vec<String> = ["ddr3/state", "soak/done", "_TRIGGER"]
            .map(String::from)
            .to_vec();
        let map = crate::cmd::hierarchy::resolve_and_load(&mut wav, "dut", &names).unwrap();
        // No clock signal in a flat export: every time-table entry is a cycle.
        let cycles = crate::cycle::build_cycles(&mut wav, "dut", Some("clock"), false).unwrap();
        let none = Default::default();

        let m = crate::cmd::engine::eval_matches(
            &wav,
            &cycles,
            &map,
            "ddr3/state == 3 && soak/done == 0",
            &none,
            "",
        )
        .unwrap();
        assert_eq!(matched_ticks(&m), [3, 4, 5], "{m:?}");

        let m = crate::cmd::engine::eval_matches(
            &wav,
            &cycles,
            &map,
            "soak/done == 1 || _TRIGGER == 1",
            &none,
            "",
        )
        .unwrap();
        assert_eq!(matched_ticks(&m), [6, 7], "{m:?}");

        // The variable *is* the path: the leaf alone is not a name in a flat export.
        let h = wav.hierarchy();
        assert!(crate::cmd::hierarchy::resolve_signals(h, "dut", &["state".into()]).is_err());
        let _ = std::fs::remove_file(&path);
    }

    /// A long flat export with the same id shapes: 1024 markers (an ILA's
    /// 1024-sample window), every signal sparse except one, values that walk.
    /// A sample index resolved one step off reads here as a shifted column —
    /// this pins against an observed one-off mis-read on a real capture.
    #[test]
    fn a_long_flat_export_reads_back_exactly() {
        let ids = ["#0", ";/", "A/", "a/", "V\"", "b3"];
        let names = [
            "soak/done",
            "soak/step",
            "ddr3/issued",
            "ddr3/errors",
            "ddr3/captured",
            "_TRIGGER",
        ];
        let widths = [1, 6, 32, 32, 64, 1];
        let row = |t: u64| -> [u64; 6] {
            [
                u64::from(t >= 1000),
                10 + t / 64, // a 6-bit signal, changing every 64th sample
                t,
                0,
                t * 3,
                u64::from(t == 512),
            ]
        };
        let line = |i: usize, v: u64| -> String {
            if widths[i] == 1 {
                format!("{v}{}", ids[i])
            } else {
                format!("b{v:b} {}", ids[i])
            }
        };

        let mut text = String::from("$timescale\n        1ps\n$end\n$scope module dut $end\n");
        for (i, name) in names.iter().enumerate() {
            text.push_str(&format!("$var reg {} {} {name} $end\n", widths[i], ids[i]));
        }
        text.push_str("$enddefinitions $end\n");
        let mut prev: Option<[u64; 6]> = None;
        for t in 0..1024u64 {
            let now = row(t);
            text.push_str(&format!("#{t}\n"));
            if prev.is_none() {
                text.push_str("$dumpvars\n");
            }
            for i in 0..6 {
                if prev.is_none_or(|p| p[i] != now[i]) {
                    text.push_str(&line(i, now[i]));
                    text.push('\n');
                }
            }
            if prev.is_none() {
                text.push_str("$end\n");
            }
            prev = Some(now);
        }

        let path = std::env::temp_dir().join("pulse-test-flat-export-long.vcd");
        std::fs::write(&path, text).unwrap();
        let mut wav = crate::load_waveform(&path).expect("the long fixture must load");
        let names: Vec<String> = names.map(String::from).to_vec();
        let map = crate::cmd::hierarchy::resolve_and_load(&mut wav, "dut", &names).unwrap();
        assert_eq!(wav.time_table().len(), 1024, "one marker per sample");
        for t in 0..1024u64 {
            let want = row(t);
            for (i, name) in names.iter().enumerate() {
                assert_eq!(
                    cell(&wav, map[name], t as u32),
                    want[i],
                    "{name} at tick {t}"
                );
            }
        }
        let _ = std::fs::remove_file(&path);
    }
}
