remu_macro::mod_prv!(common);

use common::{pulse, query};
use serde_json::{Value, json};
use std::process::Command;

fn native_wave() -> Result<pulse_wave::Pulse, pulse_wave::WaveError> {
    pulse_wave::Pulse::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reversed.vcd"))
}

#[test]
fn native_queries_match_cli_samples_counts_and_intervals() -> Result<(), pulse_wave::WaveError> {
    let reply = query(&[
        "--wave",
        "reversed.vcd",
        "eval",
        "--eval",
        "sample(req, req_tag)",
        "--eval",
        "req ~~ rsp",
        "--eval",
        "count(req)",
        "--eval",
        "sample(req, div(1, 0))",
    ]);
    let results = &reply["results"];
    let mut wave = native_wave()?;
    let mut scope = wave
        .scope("*b")?
        .events("accepted = req\ntransaction = accepted ~~ rsp")?;
    let samples = scope.rows("sample(accepted, req_tag)")?;
    assert_eq!(samples[0].values, [Some(3)]);
    assert_eq!(samples[1].values, [Some(4)]);
    assert_eq!(json!(samples), results[0]["rows"]);
    let spans = scope.rows("transaction")?;
    assert_eq!((spans[0].from.cycle, spans[0].to.cycle), (0, 3));
    assert_eq!((spans[1].from.tick, spans[1].to.tick), (3, 9));
    assert_eq!(json!(spans), results[1]["rows"]);
    assert_eq!(scope.count("transaction")?, 2);
    assert_eq!(scope.count("accepted")?, results[2]["value"]);
    assert_eq!(scope.cycles("accepted")?, [0, 1]);
    let undefined = scope.rows("sample(accepted, div(1, 0))")?;
    assert_eq!(undefined[0].values, [None]);
    assert_eq!(json!(undefined), results[3]["rows"]);
    Ok(())
}

#[test]
fn native_windows_keep_absolute_cycles_and_reject_invalid_queries()
-> Result<(), pulse_wave::WaveError> {
    let mut wave = native_wave()?;
    assert!(wave.scope("missing").is_err());
    assert!(wave.scope("tb")?.events("emit req").is_err());
    assert!(wave.scope("tb")?.events("a = req\na = rsp").is_err());
    assert!(wave.scope("tb")?.clocked_by("tb", "missing").is_err());
    assert!(wave.scope("tb")?.window(2..2).is_err());
    assert!(wave.scope("tb")?.window(0..6).is_err());
    let mut scope = wave.scope("tb")?.window(1..4)?.clocked_by("tb", "clock")?;
    assert_eq!(scope.cycles("req")?, [1]);
    assert_eq!(scope.cycles("rsp")?, [3]);
    assert!(scope.cycles("req ~~ rsp").is_err());
    assert!(scope.count("sample(req, req_tag)").is_err());
    assert!(scope.rows("count(req)").is_err());
    assert!(scope.count("missing").is_err());
    assert_eq!(scope.count("req")?, 1);
    assert_eq!(wave.scope("tb")?.cycles("rsp")?, [3, 4]);
    Ok(())
}

#[test]
fn named_keyed_intervals_compose_with_sampling_and_reductions() {
    let reply = query(&[
        "--wave",
        "reversed.vcd",
        "property",
        "--event",
        "tx = pair(req, Bus.done, req_tag, Bus.rsp_tag)",
        "tb",
        "Source",
        "--event",
        "done = fire(rsp, 1)",
        "tb",
        "Bus",
        "--event",
        "delay = duration(tx)",
        "tb",
        "Source",
        "--eval",
        "Source.delay",
        "--eval",
        "mean(Source.delay)",
        "--eval",
        "histogram(Source.delay)",
        "--eval",
        "percentile(Source.delay, 99)",
        "--eval",
        "sum(group_by(Source.delay, req_tag))",
        "--eval",
        "sample(Source.tx, req_tag, req_tag == 4)",
        "--eval",
        "count(unpaired_starts(req, Source.tx))",
        "--eval",
        "count(unpaired_ends(rsp, Source.tx))",
    ]);
    let r = &reply["results"];
    assert_eq!(r[0]["rows"][0]["values"], json!([2]));
    assert_eq!(r[0]["rows"][1]["values"], json!([4]));
    assert_eq!(r[1]["value"], 3.0);
    assert_eq!(r[2]["value"], json!({"2":1,"4":1}));
    assert_eq!(r[3]["value"], 4);
    assert_eq!(
        r[4]["groups"],
        json!([{"key":3,"count":1,"value":4},{"key":4,"count":1,"value":2}])
    );
    assert_eq!(r[5]["rows"][0]["values"], json!([4, 1]));
    assert_eq!(r[6]["value"], 0);
    assert_eq!(r[7]["value"], 0);
}

#[test]
fn diff_distinguishes_cycles_values_and_missing_rows() {
    let reply = query(&[
        "diff",
        "--wave-a",
        "reversed.vcd",
        "--wave-b",
        "retimed.vcd",
        "--event",
        "retired = sample(req, req_tag)",
        "tb",
        "T",
        "--eval",
        "req",
        "--eval",
        "T.retired",
        "--eval",
        "sample(req, rsp)",
        "--eval",
        "sample(rsp, 1)",
    ]);
    assert_eq!(reply["evals"][0]["first_divergence"]["cycle"], 0);
    let seq = &reply["sequences"];
    assert_eq!(seq[0]["rows_a"], 2);
    assert_eq!(seq[0]["rows_b"], 2);
    assert!(seq[0]["first_divergence"].is_null());
    let d = &seq[1]["first_divergence"];
    assert_eq!(d["index"], 1);
    assert_eq!(d["fields"], json!(["rsp"]));
    assert_eq!(d["a"]["from"], json!({"cycle":1,"tick":3}));
    assert_eq!(d["b"]["from"], json!({"cycle":3,"tick":14}));
    assert_eq!(seq[2]["first_divergence"]["index"], 1);
    assert_eq!(seq[2]["first_divergence"]["reason"], "missing_row");
    assert!(seq[2]["first_divergence"]["b"].is_null());
}

#[test]
fn window_metadata_uses_global_cycles_and_local_pairing() {
    let r = query(&[
        "--wave",
        "reversed.vcd",
        "property",
        "--cycles",
        "1-5",
        "--eval",
        "duration(pair(req,rsp,req_tag,rsp_tag))",
        "--eval",
        "count(blocked(rsp,req))",
        "--eval",
        "min(duration(req ~~ rsp))",
        "--eval",
        "max(sample(req, req_tag))",
        "--eval",
        "mean(sample(0,req_tag))",
        "--eval",
        "histogram(sample(req,req_tag),3)",
    ]);
    let rows = &r["results"];
    assert_eq!(rows[0]["count"], 1);
    assert_eq!(rows[0]["rows"][0]["from"]["cycle"], 1);
    assert_eq!(rows[1]["value"], 2);
    assert_eq!(rows[2]["value"], 2);
    assert_eq!(rows[3]["value"], 4);
    assert!(rows[4]["value"].is_null());
    assert_eq!(rows[5]["value"], json!({"3":1}));
}

#[test]
fn unknowns_and_type_errors_never_silently_compare_equal() {
    let r = query(&[
        "diff",
        "--wave-a",
        "retimed.vcd",
        "--wave-b",
        "retimed.vcd",
        "--eval",
        "sample(1,req_tag)",
    ]);
    assert_eq!(r["sequences"][0]["first_divergence"]["index"], 0);
    for expr in [
        "mean(sample(1,req_tag))",
        "duration(req)",
        "mean(req)",
        "pair(req,rsp)",
        "histogram(sample(req,req_tag),0)",
        "percentile(duration(req ~~ rsp),101)",
        "sample(req)",
        "req && count(rsp)",
    ] {
        let output = pulse(&["--wave", "retimed.vcd", "property", "--eval", expr]);
        assert!(!output.status.success(), "{expr}");
        assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));
    }
}

#[test]
fn filter_preserves_the_original_end_and_its_payload() {
    let r = query(&[
        "--wave",
        "reversed.vcd",
        "property",
        "--event",
        "chosen = filter(pair(req, rsp, req_tag, rsp_tag), req_tag == 3)",
        "tb",
        "T",
        "--eval",
        "sample(T.chosen, req_tag, at_end(rsp_tag), at_end(rsp))",
        "--eval",
        "duration(T.chosen)",
    ]);
    let rows = &r["results"][0]["rows"];
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["values"], json!([3, 3, 1]));
    assert_eq!(r["results"][1]["rows"][0]["values"], json!([4]));
}

#[test]
fn shared_expressions_load_all_inputs_and_accept_template_arguments() {
    let r = query(&[
        "--wave",
        "reversed.vcd",
        "property",
        "--eval",
        "req",
        "--sample",
        "fire(req, 1)",
    ]);
    assert_eq!(r["samples"][0]["fire(req, 1)"], "1");
    let output = pulse(&[
        "diff",
        "--wave-a",
        "reversed.vcd",
        "--wave-b",
        "retimed.vcd",
        "--eval",
        "sample(req, missing_tag)",
    ]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing_tag"));
}

#[test]
fn packaged_skill_matches_project_instructions() {
    let output = pulse(&["skill"]);
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        include_bytes!("../../../../.agents/skills/pulse/SKILL.md")
    );
}

#[test]
fn scripts_share_the_same_stream_across_eval_and_diff() {
    let path = std::env::temp_dir().join(format!("pulse-observer-{}.pulse", std::process::id()));
    std::fs::write(&path,"fn accumulate(xs) = scan(xs, 10, state() + item())\ntx = pair(req, rsp, req_tag, rsp_tag)\nlatency = duration(tx)\nemit accumulate(map(latency, item() * 2 + 1))\nemit filter(latency, item() > 2)\n").unwrap();
    let script = path.to_str().unwrap();
    let reply = query(&[
        "--wave",
        "reversed.vcd",
        "eval",
        script,
        "--eval",
        "sum(filter(latency, item() > 2))",
        "--eval",
        "running_sum(sample(req,req_tag))",
    ]);
    let results = &reply["results"];
    assert_eq!(results[0]["rows"][0]["values"], json!([15]));
    assert_eq!(results[0]["rows"][1]["values"], json!([24]));
    assert_eq!(results[1]["count"], 1);
    assert_eq!(results[1]["rows"][0]["from"]["cycle"], 0);
    assert_eq!(results[1]["rows"][0]["to"]["cycle"], 4);
    assert_eq!(results[2]["value"], 4);
    assert_eq!(results[3]["rows"][1]["values"], json!([7]));
    let diff = query(&[
        "diff",
        script,
        "--wave-a",
        "reversed.vcd",
        "--wave-b",
        "reversed.vcd",
    ]);
    assert_eq!(diff["sequences"][1]["rows_a"], 1);
    assert!(diff["sequences"][0]["first_divergence"].is_null());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn clocked_observers_and_window_boundaries() {
    let reply = query(&[
        "--wave",
        "reversed.vcd",
        "eval",
        "--eval",
        "sample(1, prev(req_tag), streak(req), hold(req,req_tag,0), running_count(req), window_sum(req,1,1), scan(req,0,select(rsp,0,state()+item())))",
        "--eval",
        "count(1 >>2 1)",
        "--eval",
        "count(1 >>1 1 >>2 1)",
        "--eval",
        "sum(group_by(duration(pair(req,rsp,req_tag,rsp_tag)),at_end(rsp_tag)))",
    ]);
    let r = &reply["results"];
    let rows = &r[0]["rows"];
    assert_eq!(rows[0]["values"], json!([null, 1, 3, 1, 2, 1]));
    assert_eq!(rows[1]["values"], json!([3, 2, 4, 2, 2, 2]));
    assert_eq!(rows[2]["values"], json!([4, 0, 4, 2, 1, 2]));
    assert_eq!(rows[4]["values"], json!([4, 0, 4, 2, 0, 0]));
    assert_eq!(r[1]["value"], 3);
    assert_eq!(r[2]["value"], 2);
    assert_eq!(r[3]["groups"][0], json!({"key":3,"count":1,"value":4}));
    let cut = query(&[
        "--wave",
        "reversed.vcd",
        "eval",
        "--cycles",
        "1-4",
        "--eval",
        "sample(1,running_count(req),prev(req),hold(req,req_tag,9))",
    ]);
    assert_eq!(cut["results"][0]["rows"][0]["values"], json!([1, null, 4]));
}

#[test]
fn lexical_function_arguments_keep_the_callers_scope() {
    let r = query(&[
        "--wave",
        "reversed.vcd",
        "eval",
        "--event",
        "fn compare(tag) = sample(req, tag, req_tag)",
        "tb",
        "Bus",
        "--event",
        "req_tag = 99",
        "tb",
        "Other",
        "--eval",
        "Bus.compare(Other.req_tag)",
    ]);
    assert_eq!(r["results"][0]["rows"][0]["values"], json!([99, 3]));
    for expr in [
        "state()",
        "item()",
        "scan(req,0,prev(state()))",
        "scan(item(),0,item())",
        "scan(req,req_tag,state())",
        "map(sample(req,req_tag,rsp),item())",
        "map(req,item())",
        "filter(sample(req,req_tag),state())",
        "delay(req,rsp)",
        "Bus.loop(req)",
        "Bus.loop()",
    ] {
        let bad = pulse(&[
            "--wave",
            "reversed.vcd",
            "eval",
            "--event",
            "fn loop(x) = loop(x)",
            "tb",
            "Bus",
            "--eval",
            expr,
        ]);
        assert!(!bad.status.success(), "{expr}");
        assert!(
            !String::from_utf8_lossy(&bad.stderr).contains("panicked"),
            "{expr}"
        );
    }
}

#[test]
fn arithmetic_unknowns_and_row_order() {
    let r = query(&[
        "--wave",
        "reversed.vcd",
        "eval",
        "--eval",
        "sample(req, 1 + 2 * 3, 0-1, div(req_tag,0), req_tag % 2, select(0,div(1,0),9))",
        "--eval",
        "running_sum(filter(sample(req,req_tag),item() > 3))",
        "--eval",
        "filter(running_sum(sample(req,req_tag)),item() > 3)",
    ]);
    let results = &r["results"];
    assert_eq!(
        results[0]["rows"][0]["values"],
        json!([7, u64::MAX, null, 1, 9])
    );
    assert_eq!(results[1]["rows"][0]["values"], json!([4]));
    assert_eq!(results[2]["rows"][0]["values"], json!([7]));
}

#[test]
fn value_plot_and_eval_share_the_observer_and_clock_semantics() {
    let expr = "running_count(req) == 1";
    let r = query(&[
        "--wave",
        "reversed.vcd",
        "value",
        "--scope",
        "tb",
        "--at",
        &format!("match({expr})"),
        "--signals",
        "rsp",
    ]);
    assert_eq!(r["samples"], json!([{"time":1,"rsp":0}]));
    let output = pulse(&[
        "--wave",
        "reversed.vcd",
        "plot",
        "--scope",
        "tb",
        "--signals",
        "rsp",
        "--mark",
        expr,
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let r = query(&[
        "--wave",
        "reversed.vcd",
        "eval",
        "--on",
        "posedge req",
        "--eval",
        "1",
        "--count",
    ]);
    assert_eq!(r["total_cycles"], 1);
    assert!(
        !pulse(&[
            "--wave",
            "reversed.vcd",
            "eval",
            "--on",
            "posedge absent",
            "--eval",
            "1"
        ])
        .status
        .success()
    );
}

#[test]
fn interleaved_outputs_share_the_input_and_preserve_order() {
    let args = [
        "sum(running_sum(sample(req,req_tag)))",
        "sum(group_by(duration(pair(req,rsp,req_tag,rsp_tag)),at_end(rsp_tag)))",
        "filter(running_sum(sample(req,req_tag)),item()>3)",
        "running_sum(filter(sample(req,req_tag),item()>3))",
        "sum(running_sum(sample(req,req_tag)))",
        "count(filter(sample(req,prev(req_tag)),is_x(item())))",
        "sample(req,prev(req_tag))",
    ];
    let mut cmd = vec!["--wave", "reversed.vcd", "eval"];
    for expr in args {
        cmd.extend(["--eval", expr]);
    }
    let reply = query(&cmd);
    let r = &reply["results"];
    for (i, name) in args.iter().enumerate() {
        assert_eq!(r[i]["expr"], *name);
    }
    assert_eq!(r[0]["value"], 10);
    assert_eq!(
        r[1]["groups"],
        json!([{"key":3,"count":1,"value":4},{"key":4,"count":1,"value":2}])
    );
    assert_eq!(r[2]["rows"][0]["values"], json!([7]));
    assert_eq!(r[3]["rows"][0]["values"], json!([4]));
    assert_eq!(r[4], r[0]);
    assert_eq!(r[5]["value"], 1);
    assert_eq!(r[6]["rows"][0]["values"], json!([null]));
}

#[test]
fn batch_resets_state_and_rebinds_program_clock_and_window() {
    use std::{io::Write, process::Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_pulse_cli"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests"))
        .args(["--json", "--wave", "reversed.vcd", "batch", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for (def, opts) in [
        ("req", ""),
        ("req", ""),
        ("req", "--cycles 1-3"),
        ("req", "--cycles 0-2"),
        ("req", "--cycles 0-1"),
        ("req", "--on 'posedge rsp'"),
        ("rsp", ""),
        ("req", ""),
    ] {
        writeln!(
            stdin,
            "eval {opts} --event 'e = {def}' tb T --eval 'sum(running_sum(sample(T.e,req_tag)))'"
        )
        .unwrap();
    }
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let sums = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| {
            serde_json::from_str::<Value>(s).unwrap()["results"][0]["value"]
                .as_u64()
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(sums, [10, 10, 4, 10, 3, 0, 12, 10]);
}

#[test]
fn pruned_fields_still_require_valid_signal_names() {
    let output = pulse(&[
        "--wave",
        "reversed.vcd",
        "eval",
        "--eval",
        "count(sample(req,absent))",
    ]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("absent"));
}
