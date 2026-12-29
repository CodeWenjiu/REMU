use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn wave_option_overrides_the_environment() {
    let info = |wave: &str, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_pulse_cli"))
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests"))
            .env("PULSE_WAVE", wave)
            .args(args)
            .output()
            .unwrap()
    };
    let default = info("reversed.vcd", &["info"]);
    assert!(default.status.success());
    for args in [
        ["--wave", "reversed.vcd", "info"],
        ["info", "--wave", "reversed.vcd"],
    ] {
        let explicit = info("missing.vcd", &args);
        assert!(explicit.status.success());
        assert_eq!(explicit.stdout, default.stdout);
    }
}

#[test]
fn each_query_returns_before_stdin_closes() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_pulse_cli"))
        .args([
            "--json",
            "--wave",
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reversed.vcd"),
            "batch",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in output.lines() {
            tx.send(line.unwrap()).unwrap();
        }
    });
    for (tag, start, end) in [(3, 0, 4), (4, 1, 3)] {
        writeln!(
            input,
            "property --scope tb --eval '(req && req_tag == {tag}) ~~ (rsp && rsp_tag == {tag})'"
        )
        .unwrap();
        let reply = rx.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|e| {
            let _ = child.kill();
            let _ = child.wait();
            panic!("no reply for tag {tag} with stdin open: {e}");
        });
        let result: serde_json::Value = serde_json::from_str(&reply).unwrap();
        let matches = result["matches"].as_array().unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0]["from"]["cycle"], start);
        assert_eq!(matches[0]["to"]["cycle"], end);
    }
    drop(input);
    assert!(child.wait().unwrap().success());
    reader.join().unwrap();
}
