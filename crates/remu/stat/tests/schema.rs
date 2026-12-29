use std::collections::HashMap;

use remu_stat::{CompiledSchema, StatCounter, StatDerived, StatRegion, StatSchema, Unavailable};

fn schema() -> StatSchema {
    let region = StatRegion::new("run", "A \"quoted\" group\nwith a \\ and a tab\t\u{7f}");
    let counter = |name: &str| StatCounter {
        name: name.into(),
        width: 64,
        source: "middle".into(),
        region: region.clone(),
        doc: String::new(),
    };
    let derived = |name: &str, expr: &str| StatDerived {
        name: name.into(),
        expr: expr.into(),
        source: "core_0".into(),
        region: region.clone(),
        unit: "%".into(),
        digits: 2,
        doc: "Derived value".into(),
    };
    StatSchema {
        counters: vec![counter("stat_n"), counter("stat_total")],
        derived: vec![
            derived("ratio", "stat_n / stat_total"),
            derived("percent", "ratio * 100"),
        ],
        regions: vec![region],
    }
}

#[test]
fn generator_and_reader_agree_on_v2() {
    let schema = schema();
    schema.validate().unwrap();
    let text = schema.to_toml("Core");
    assert!(text.starts_with("schema = 2\ndesign = \"Core\"\n"));
    let compiled = CompiledSchema::from_toml(&text, "Core").unwrap();
    assert_eq!(*compiled, schema);
    assert_eq!(compiled.to_toml("Core"), text);
    let raw = HashMap::from([("stat_n".into(), 1), ("stat_total".into(), 4)]);
    assert_eq!(compiled.eval_derived(&raw), [Ok(0.25), Ok(25.0)]);
    assert_eq!(schema.evaluate(&raw)["percent"], Some(25.0));
    assert_eq!(
        compiled.dependency_closure(1),
        (vec![true; 2], vec![true; 2])
    );
}

#[test]
fn failed_values_do_not_leak_between_samples() {
    let compiled = schema().compile().unwrap();
    let mut raw = HashMap::from([("stat_n".into(), 1), ("stat_total".into(), 0)]);
    assert_eq!(
        compiled.eval_derived(&raw),
        [
            Err(Unavailable::DivByZero("stat_total".into())),
            Err(Unavailable::Missing("ratio".into())),
        ]
    );
    raw.insert("stat_total".into(), 2);
    assert_eq!(compiled.eval_derived(&raw), [Ok(0.5), Ok(50.0)]);
    raw.remove("stat_n");
    assert_eq!(
        compiled.eval_derived(&raw)[0],
        Err(Unavailable::Missing("stat_n".into()))
    );
}

#[test]
fn invalid_declarations_fail_identically_in_memory_and_on_disk() {
    let check = |schema: StatSchema, expected: &str| {
        let error = schema.validate().unwrap_err();
        assert!(error.contains(expected), "{error}");
        let read_error = CompiledSchema::from_toml(&schema.to_toml("Core"), "Core").unwrap_err();
        assert_eq!(error, read_error);
    };
    let mut bad = schema();
    bad.derived.swap(0, 1);
    check(bad, "earlier derived entry");
    let mut bad = schema();
    bad.derived[0].expr = "ratio + 1".into();
    check(bad, "earlier derived entry");
    let mut bad = schema();
    bad.derived[0].name = "stat_n".into();
    check(bad, "duplicate entry");
    let mut bad = schema();
    bad.counters[1].width = 0;
    check(bad, "1..=64");
    let mut bad = schema();
    bad.derived[0].source = "Core".into();
    check(bad, "invalid source");
    let mut bad = schema();
    bad.counters[0].region.name = "absent".into();
    check(bad, "unknown region");
    let mut bad = schema();
    bad.regions[0].name = " ".into();
    check(bad, "empty region");
}

#[test]
fn signed_toml_numbers_cannot_wrap_into_valid_fields() {
    let text = schema().to_toml("Core");
    for (field, value, range) in [
        ("width = 64", "width = 4294967297", "1..=64"),
        ("width = 64", "width = -1", "1..=64"),
        ("digits = 2", "digits = 4294967296", "0..=30"),
        ("digits = 2", "digits = -1", "0..=30"),
    ] {
        let error = CompiledSchema::from_toml(&text.replace(field, value), "Core").unwrap_err();
        assert!(error.contains(range), "{error}");
    }
}
