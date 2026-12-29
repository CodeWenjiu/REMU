remu_macro::mod_prv!(common);

use common::{pulse, query};
use pulse_nzea::{PulseExt, Trace};
use pulse_wave::{Pulse, WaveError};
use serde_json::{Value, json};
use std::path::PathBuf;

fn trace_description(root: &str, code: u64) -> Value {
    json!({
        "format": "nzea-trace/1",
        "roots": [root],
        "modules": {
            (root): {
                "instances": {},
                "signals": {
                    "top.req.valid": {"rtl": "req", "width": 1, "direction": "Input"},
                    "top.req.ready": {"rtl": "clock", "width": 1, "direction": "Output"},
                    "top.req.bits.tag": {"rtl": "req_tag", "width": 3, "direction": "Input", "enum": "Tag"},
                    "top.resp.valid": {"rtl": "rsp", "width": 1, "direction": "Output"},
                    "top.resp.ready": {"rtl": "req", "width": 1, "direction": "Input"},
                    "top.missing": {"rtl": "optimized_away", "width": 1, "direction": "Internal"},
                    "top.stale": {"rtl": "rsp_tag", "width": 7, "direction": "Internal"}
                },
                "channels": {"top.req": "Decoupled", "top.resp": "Decoupled"},
                "enums": {"Tag": {"width": 3, "variants": {"Load": code}}}
            }
        }
    })
}

struct Fixture {
    dir: PathBuf,
    wave: String,
    trace: String,
}

impl Fixture {
    fn new(tag: &str, metadata: Value) -> Self {
        let dir = std::env::temp_dir().join(format!("pulse-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wave = dir.join("fixture.vcd");
        let trace = dir.join("trace.json");
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reversed.vcd"),
            &wave,
        )
        .unwrap();
        std::fs::write(&trace, metadata.to_string()).unwrap();
        Self {
            dir,
            wave: wave.to_str().unwrap().to_owned(),
            trace: trace.to_str().unwrap().to_owned(),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn trace_fields_expand_in_local_queries_event_modules_and_clocked_observers() {
    let fixture = Fixture::new("trace", trace_description("tb", 3));
    let (wave, trace) = (fixture.wave.as_str(), fixture.trace.as_str());
    let result = query(&[
        "--wave",
        wave,
        "eval",
        "--trace",
        trace,
        "--event",
        "load = top.req.fire && top.req.bits.tag == Tag.Load",
        "*tb",
        "Bus",
        "--eval",
        "count(Bus.load)",
        "--eval",
        "count(top.req.fire && top.req.blocked)",
        "--eval",
        "count(Bus.top.resp.blocked)",
        "--eval",
        "sample(top.req.fire, top.req.bits.tag)",
        "--eval",
        "count(top.req.bits.tag != req_tag)",
    ]);
    let r = &result["results"];
    assert_eq!(r[0]["value"], 1);
    assert_eq!(r[1]["value"], 0);
    assert_eq!(r[2]["value"], 2);
    assert_eq!(r[3]["fields"], json!(["top.req.bits.tag"]));
    assert_eq!(r[3]["rows"][1]["values"], json!([4]));
    assert_eq!(r[4]["value"], 0);
    let values = query(&[
        "--wave",
        wave,
        "value",
        "--trace",
        trace,
        "--scope",
        "tb",
        "--at",
        "match(top.req.fire && top.req.bits.tag == Tag.Load)",
        "--signals",
        "top.resp.valid",
    ]);
    assert_eq!(values["samples"], json!([{"time":1,"top.resp.valid":0}]));
    let plot = pulse(&[
        "--wave",
        wave,
        "plot",
        "--trace",
        trace,
        "--scope",
        "tb",
        "--signals",
        "top.req.bits.tag",
        "--mark",
        "top.req.fire",
    ]);
    assert!(
        plot.status.success(),
        "{}",
        String::from_utf8_lossy(&plot.stderr)
    );
    for (expr, expected) in [
        ("top.missing", "optimized_away"),
        ("top.stale", "width mismatch"),
        ("Tag.Store", "unknown variant"),
        ("top.req.invalid", "unknown trace field"),
    ] {
        let output = pulse(&["--wave", wave, "eval", "--trace", trace, "--eval", expr]);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && error.contains(expected),
            "{error}"
        );
    }
}

#[test]
fn diff_binds_each_builds_enum_encoding_to_the_renamed_instance() {
    let dir = std::env::temp_dir().join(format!("pulse-encoding-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.json");
    let b = dir.join("b.json");
    std::fs::write(&a, trace_description("Device", 3).to_string()).unwrap();
    std::fs::write(&b, trace_description("Device", 4).to_string()).unwrap();
    let diff = query(&[
        "diff",
        "--wave-a",
        "reversed.vcd",
        "--wave-b",
        "reversed.vcd",
        "--trace-a",
        a.to_str().unwrap(),
        "--trace-b",
        b.to_str().unwrap(),
        "--module",
        "Device",
        "--eval",
        "top.req.fire && top.req.bits.tag == Tag.Load",
        "--eval",
        "sample(top.req.fire, top.req.bits.tag == Tag.Load)",
    ]);
    assert_eq!(diff["evals"][0]["first_divergence"]["cycle"], 0);
    assert_eq!(diff["sequences"][0]["first_divergence"]["index"], 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ordinary_queries_ignore_adjacent_incompatible_metadata() -> Result<(), WaveError> {
    let mut metadata = trace_description("tb", 3);
    metadata["modules"]["tb"]["signals"]["req"] =
        json!({"rtl": "req", "width": 8, "direction": "Input"});
    let fixture = Fixture::new("stale", metadata);
    let (wave, trace) = (fixture.wave.as_str(), fixture.trace.as_str());

    let result = query(&["--wave", wave, "eval", "--eval", "count(req)"]);
    assert_eq!(result["results"][0]["value"], 2);
    let values = query(&[
        "--wave",
        wave,
        "value",
        "--scope",
        "tb",
        "--signals",
        "req",
        "--at",
        "match(req)",
    ]);
    assert_eq!(values["samples"].as_array().unwrap().len(), 2);
    let plot = pulse(&[
        "--wave",
        wave,
        "plot",
        "--scope",
        "tb",
        "--signals",
        "req",
        "--mark",
        "req",
    ]);
    assert!(
        plot.status.success(),
        "{}",
        String::from_utf8_lossy(&plot.stderr)
    );
    let diff = query(&[
        "diff",
        "--wave-a",
        wave,
        "--wave-b",
        wave,
        "--signals",
        "req",
        "--eval",
        "req",
    ]);
    assert_eq!(diff["signals"]["first_divergence"], Value::Null);
    assert_eq!(diff["evals"][0]["first_divergence"], Value::Null);
    let mut raw = Pulse::open(wave)?;
    assert_eq!(raw.scope("tb")?.cycles("req")?, [0, 1]);
    assert!(raw.scope("tb")?.count("top.req.fire").is_err());
    assert!(raw.scope_as("tb", "tb").is_err());

    let mut bound = raw.with_trace_file(trace)?;
    let mut scope = bound.scope("tb")?;
    assert_eq!(scope.count("top.req.fire")?, 2);
    assert!(
        scope
            .count("req")
            .unwrap_err()
            .to_string()
            .contains("width mismatch")
    );
    let output = pulse(&["--wave", wave, "eval", "--trace", trace, "--eval", "req"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("width mismatch"));
    Ok(())
}

#[test]
fn trace_errors_require_explicit_opt_in() {
    let fixture = Fixture::new("opt-in", trace_description("tb", 3));
    let (wave, trace) = (fixture.wave.as_str(), fixture.trace.as_str());
    for (args, expected) in [
        (vec!["--eval", "top.req.fire"], "undefined event set"),
        (vec!["--module", "tb", "--eval", "req"], "--trace"),
        (
            vec!["--trace", trace, "--module", "Bad", "--eval", "req"],
            "unknown nzea module",
        ),
    ] {
        let mut cmd = vec!["--wave", wave, "eval"];
        cmd.extend(args);
        let result = pulse(&cmd);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(expected));
    }
    for text in [Some("{"), None] {
        if let Some(text) = text {
            std::fs::write(trace, text).unwrap();
        } else {
            std::fs::remove_file(trace).unwrap();
        }
        let output = pulse(&["--wave", wave, "eval", "--trace", trace, "--eval", "req"]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(trace));
        assert!(Pulse::open(wave).unwrap().with_trace_file(trace).is_err());
        assert_eq!(
            query(&["--wave", wave, "eval", "--eval", "req", "--count"])["count"],
            2
        );
    }
}

#[test]
fn explicit_trace_is_local_to_each_batch_line_and_diff_input() -> Result<(), WaveError> {
    let mut metadata = trace_description("tb", 3);
    metadata["modules"]["tb"]["signals"]["req"] =
        json!({"rtl": "rsp", "width": 1, "direction": "Output"});
    let fixture = Fixture::new("remap", metadata);
    let (wave, trace) = (fixture.wave.as_str(), fixture.trace.as_str());
    let mut bound = Pulse::open(wave)?.with_trace(Trace::read(trace.as_ref())?);
    assert_eq!(bound.scope("tb")?.cycles("req")?, [3, 4]);

    let file = fixture.dir.join("selection.ppl");
    std::fs::write(
        &file,
        format!(
            "eval --trace '{trace}' --eval req\neval --eval req\neval --trace '{trace}' --eval req\n"
        ),
    )?;
    let result = pulse(&["--wave", wave, "batch", file.to_str().unwrap()]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let cycles = String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|s| {
            serde_json::from_str::<Value>(s).unwrap()["matches"][0]["cycle"]
                .as_u64()
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(cycles, [3, 0, 3]);

    for side in ["--trace-a", "--trace-b"] {
        let diff = query(&[
            "diff", "--wave-a", wave, "--wave-b", wave, side, trace, "--eval", "req",
        ]);
        let first = &diff["evals"][0]["first_divergence"];
        assert_eq!(first["cycle"], 0);
        assert_eq!(first["a"], side == "--trace-b");
        assert_eq!(first["b"], side == "--trace-a");
    }
    Ok(())
}
