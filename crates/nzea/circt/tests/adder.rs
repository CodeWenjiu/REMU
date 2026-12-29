use std::io::Write;
use std::process::{Command, Stdio};

use nzea_circt::{
    Circuit,
    UIntPort::{Input, Output},
};

#[test]
fn inferred_add_width_survives_lowering() {
    let design = Circuit::new("Adder", &[Input("a", 8), Input("b", 8), Output("y", 9)]);
    let sum = design.port(0) + design.port(1);
    assert_eq!(sum.width(), 9);
    design.port(2).connect(sum);
    assert!(design.verify());
    assert!(design.mlir().contains("firrtl.add"));
    let bytecode = design.bytecode();
    drop(design);

    let mut child = Command::new("firtool")
        .arg("--format=mlir")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("firtool is required in PATH");
    child.stdin.take().unwrap().write_all(&bytecode).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    let rtl = String::from_utf8(result.stdout).unwrap();
    assert!(
        rtl.contains("module Adder") && rtl.contains("[8:0]") && rtl.contains(" + "),
        "{rtl}"
    );
}

#[test]
#[should_panic(expected = "values belong to different circuits")]
fn reject_cross_context_operands() {
    let a = Circuit::new("A", &[Input("a", 8)]);
    let b = Circuit::new("B", &[Input("b", 8)]);
    let _ = a.port(0) + b.port(0);
}

#[test]
#[should_panic(expected = "invalid port index")]
fn reject_out_of_range_port_before_ffi() {
    let design = Circuit::new("Empty", &[]);
    design.port(0);
}
