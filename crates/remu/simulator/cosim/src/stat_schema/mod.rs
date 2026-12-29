//! Load the generated stats file and select and render metrics for `stat`.

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use remu_simulator::{StatCmd, StatEntry, StatGroup};
use remu_stat::CompiledSchema as StatSchema;
use remu_stat::{FILE_SUFFIX, StatDerived, Unavailable};

use crate::ffi::CosimApi;

remu_macro::mod_prv!(sample);

fn render(derived: &StatDerived, value: &Result<f64, Unavailable>) -> String {
    match value {
        Ok(v) if v.is_finite() => format!("{:.*}{}", derived.digits as usize, v, derived.unit),
        Ok(_) => format!("n/a ({})", Unavailable::Overflow),
        Err(u) => format!("n/a ({u})"),
    }
}

/// One region's slice of a `stat` selection: entry indices into the schema's
/// `counters`/`derived` vectors, in display order within the region.
#[derive(Debug)]
struct RegionPlan {
    /// Index into the schema’s `regions` (the group's declaration position).
    region: usize,
    counters: Vec<usize>,
    derived: Vec<usize>,
}

pub(crate) struct Stats(Result<StatSchema, String>);

impl Stats {
    pub(crate) fn load(dir: &Path, design: &str) -> Self {
        Self(load(dir, design))
    }

    /// # Safety
    /// `sim` must be a live instance created by `api`.
    pub(crate) unsafe fn query(
        &self,
        api: &CosimApi,
        sim: *mut c_void,
        cmd: &StatCmd,
    ) -> Result<Vec<StatGroup>, String> {
        let schema = self.0.as_ref().map_err(Clone::clone)?;
        let counters = unsafe { sample::read(api, sim, schema)? };
        let values = schema.eval_derived(&counters);
        let counter_entry = |i: usize| StatEntry::Counter {
            name: schema.counters[i].name.clone(),
            value: counters[&schema.counters[i].name],
        };
        let derived_entry = |i: usize| StatEntry::Derived {
            name: schema.derived[i].name.clone(),
            value: values[i]
                .as_ref()
                .ok()
                .copied()
                .filter(|value| value.is_finite()),
            unit: schema.derived[i].unit.clone(),
            digits: schema.derived[i].digits,
            display: render(&schema.derived[i], &values[i]),
        };

        let mut out = Vec::new();
        for p in plan(schema, cmd)? {
            let region = &schema.regions[p.region];
            let mut entries = Vec::new();
            for i in p.counters {
                entries.push(counter_entry(i));
            }
            for i in p.derived {
                entries.push(derived_entry(i));
            }
            out.push(StatGroup {
                name: region.name.clone(),
                doc: region.doc.clone(),
                entries,
            });
        }
        Ok(out)
    }
}

fn load(dir: &Path, design: &str) -> Result<StatSchema, String> {
    let Some(path) = find_schema_file(dir, design)? else {
        return Err(
            "this build exposes no stats (no <Design>.stats.toml next to filelist.f)".into(),
        );
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_schema(&path, &text)
}

fn parse_schema(path: &Path, text: &str) -> Result<StatSchema, String> {
    let design = path
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|n| n.strip_suffix(FILE_SUFFIX))
        .unwrap_or_default();
    StatSchema::from_toml(text, design).map_err(|e| format!("{}: {e}", path.display()))
}

/// Human-readable list for error messages (`stat <unknown>`).
fn available_names(schema: &StatSchema) -> String {
    let join = |names: Vec<&str>| {
        names
            .iter()
            .map(|n| format!("`{n}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "counters: {}; derived: {}; regions: {}",
        join(schema.counters.iter().map(|c| c.name.as_str()).collect()),
        join(schema.derived.iter().map(|d| d.name.as_str()).collect()),
        join(schema.regions.iter().map(|r| r.name.as_str()).collect()),
    )
}

/// Which entries a `stat` command selects, grouped by region in declaration
/// order (counters before derived within a region). Groups with no selected
/// entry are dropped; an unknown query is an error naming the alternatives.
fn plan(schema: &StatSchema, cmd: &StatCmd) -> Result<Vec<RegionPlan>, String> {
    let (counter_sel, derived_sel) = match cmd {
        StatCmd::Raw => (
            vec![true; schema.counters.len()],
            vec![false; schema.derived.len()],
        ),
        StatCmd::All => (
            vec![true; schema.counters.len()],
            vec![true; schema.derived.len()],
        ),
        StatCmd::Query(q) => {
            if let Some(i) = schema.counter_index(q) {
                let mut sel = vec![false; schema.counters.len()];
                sel[i] = true;
                (sel, vec![false; schema.derived.len()])
            } else if let Some(i) = schema.derived_index(q) {
                schema.dependency_closure(i)
            } else if schema.has_region(q) {
                (
                    schema
                        .counters
                        .iter()
                        .map(|c| c.region.name == *q)
                        .collect(),
                    schema.derived.iter().map(|d| d.region.name == *q).collect(),
                )
            } else {
                return Err(format!(
                    "unknown statistic `{q}`; available — {}",
                    available_names(schema)
                ));
            }
        }
    };

    let mut out = Vec::new();
    for (ri, r) in schema.regions.iter().enumerate() {
        let counters: Vec<usize> = (0..schema.counters.len())
            .filter(|&i| counter_sel[i] && schema.counters[i].region.name == r.name)
            .collect();
        let derived: Vec<usize> = (0..schema.derived.len())
            .filter(|&i| derived_sel[i] && schema.derived[i].region.name == r.name)
            .collect();
        if !(counters.is_empty() && derived.is_empty()) {
            out.push(RegionPlan {
                region: ri,
                counters,
                derived,
            });
        }
    }
    Ok(out)
}

/// Locate the schema file: `<design>.stats.toml`, else the single
/// `*.stats.toml` in the directory, else nothing.
fn find_schema_file(dir: &Path, design: &str) -> Result<Option<PathBuf>, String> {
    let direct = dir.join(format!("{design}{FILE_SUFFIX}"));
    if direct.is_file() {
        return Ok(Some(direct));
    }
    let mut found: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let is_schema = p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(FILE_SUFFIX));
            if is_schema {
                found.push(p);
            }
        }
    }
    found.sort();
    match found.len() {
        0 => Ok(None),
        1 => Ok(Some(found.remove(0))),
        n => Err(format!(
            "{}: {n} `*{FILE_SUFFIX}` files found; cannot pick one",
            dir.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    /// The NzeaCore schema (v2 shape): the v1 entries plus their declaring
    /// blocks (`source`).
    const CORE_SCHEMA: &str = r#"
schema = 2
design = "NzeaCore"

[[region]]
name = "throughput"
doc = "Retire throughput"

[[region]]
name = "bp"
doc = "Branch prediction"

[[counter]]
name = "stat_cycle"
width = 64
source = "middle"
region = "throughput"
doc = "core clock cycles"

[[counter]]
name = "stat_inst_commit"
width = 64
source = "middle"
region = "throughput"
doc = "retired instructions"

[[counter]]
name = "stat_bp_branch"
width = 32
source = "bru"
region = "bp"
doc = "resolved branches"

[[counter]]
name = "stat_bp_mispred"
width = 32
source = "bru"
region = "bp"
doc = "branches whose prediction was wrong"

[[counter]]
name = "stat_bp_actual_taken"
width = 32
source = "bru"
region = "bp"
doc = "branches actually taken"

[[derived]]
name = "ipc"
expr = "stat_inst_commit / stat_cycle"
source = "middle"
region = "throughput"
unit = ""
digits = 4
doc = "instructions per cycle"

[[derived]]
name = "cpi"
expr = "1 / ipc"
source = "middle"
region = "throughput"
unit = ""
digits = 4
doc = "cycles per instruction"

[[derived]]
name = "mispredict_rate"
expr = "stat_bp_mispred / stat_bp_branch * 100"
source = "bru"
region = "bp"
unit = "%"
digits = 2
doc = "share of resolved branches predicted wrongly"

[[derived]]
name = "taken_rate"
expr = "stat_bp_actual_taken / stat_bp_branch * 100"
source = "bru"
region = "bp"
unit = "%"
digits = 2
doc = "share of resolved branches actually taken"
"#;

    fn core_schema() -> StatSchema {
        parse_schema(Path::new("NzeaCore.stats.toml"), CORE_SCHEMA).expect("schema")
    }

    fn raw(vars: &[(&str, u64)]) -> HashMap<String, u64> {
        vars.iter().map(|(n, v)| (n.to_string(), *v)).collect()
    }

    #[test]
    fn schema_declaration_order_is_kept() {
        let s = core_schema();
        let names: Vec<&str> = s.counters.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "stat_cycle",
                "stat_inst_commit",
                "stat_bp_branch",
                "stat_bp_mispred",
                "stat_bp_actual_taken"
            ]
        );
        let names: Vec<&str> = s.derived.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["ipc", "cpi", "mispredict_rate", "taken_rate"]);
        assert_eq!(
            s.regions
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["throughput", "bp"]
        );
    }

    /// The acceptance numbers from the handoff document (§8, hello_world run).
    #[test]
    fn evaluates_acceptance_values() {
        let s = core_schema();
        let values = s.eval_derived(&raw(&[
            ("stat_cycle", 1703),
            ("stat_inst_commit", 392),
            ("stat_bp_branch", 84),
            ("stat_bp_mispred", 66),
            ("stat_bp_actual_taken", 67),
        ]));
        assert_eq!(render(&s.derived[0], &values[0]), "0.2302"); // ipc
        assert_eq!(render(&s.derived[1], &values[1]), "4.3444"); // cpi = 1703/392
        assert_eq!(render(&s.derived[2], &values[2]), "78.57%"); // mispredict_rate
        assert_eq!(render(&s.derived[3], &values[3]), "79.76%"); // taken_rate
    }

    #[test]
    fn unavailable_renders_as_n_a_with_reason() {
        let s = core_schema();
        let values = s.eval_derived(&raw(&[
            ("stat_cycle", 0),
            ("stat_inst_commit", 392),
            ("stat_bp_branch", 0),
            ("stat_bp_mispred", 66),
            ("stat_bp_actual_taken", 67),
        ]));
        assert_eq!(
            render(&s.derived[0], &values[0]),
            "n/a (div by zero: stat_cycle)"
        );
        // cpi references the (unavailable) ipc entry.
        assert_eq!(render(&s.derived[1], &values[1]), "n/a (missing: ipc)");
        assert_eq!(
            render(&s.derived[2], &values[2]),
            "n/a (div by zero: stat_bp_branch)"
        );
        // Overflowing arithmetic renders `n/a (overflow)`; the renderer enforces
        // that on its own too, for a non-finite value handed to it directly.
        assert_eq!(
            render(&s.derived[0], &Err(Unavailable::Overflow)),
            "n/a (overflow)"
        );
        assert_eq!(render(&s.derived[0], &Ok(f64::INFINITY)), "n/a (overflow)");
        assert_eq!(render(&s.derived[0], &Ok(f64::NAN)), "n/a (overflow)");
    }

    #[test]
    fn dependency_closure_covers_counters_and_derived() {
        let s = core_schema();
        // ipc depends on stat_inst_commit + stat_cycle.
        let (cset, dset) = s.dependency_closure(0);
        assert!(cset[0] && cset[1] && !cset[2] && !cset[3] && !cset[4]);
        assert_eq!(dset, [true, false, false, false]);
        // cpi depends on ipc, hence transitively on both throughput counters.
        let (cset, dset) = s.dependency_closure(1);
        assert!(cset[0] && cset[1] && !cset[2]);
        assert_eq!(dset, [true, true, false, false]);
    }

    #[test]
    fn source_is_retained() {
        let s = core_schema();
        assert_eq!(s.counters[0].source, "middle");
        assert_eq!(s.counters[2].source, "bru");
    }

    #[test]
    fn source_is_required() {
        let text = CORE_SCHEMA.replacen("source = \"middle\"\n", "", 1);
        let err = parse_schema(Path::new("NzeaCore.stats.toml"), &text).unwrap_err();
        assert!(err.contains("counter[0]"), "{err}");
        assert!(err.contains("missing or invalid key `source`"), "{err}");
        // The requirement covers derived entries as well.
        let text = CORE_SCHEMA.replacen(
            "expr = \"stat_inst_commit / stat_cycle\"\nsource = \"middle\"\n",
            "expr = \"stat_inst_commit / stat_cycle\"\n",
            1,
        );
        let err = parse_schema(Path::new("NzeaCore.stats.toml"), &text).unwrap_err();
        assert!(err.contains("derived[0]"), "{err}");
        assert!(err.contains("missing or invalid key `source`"), "{err}");
    }

    #[test]
    fn invalid_source_is_rejected() {
        for bad_source in ["Middle", "1middle", "_middle", "mid-dle", ""] {
            for pattern in [
                "width = 64\nsource = \"middle\"",
                "expr = \"stat_inst_commit / stat_cycle\"\nsource = \"middle\"",
            ] {
                let text = CORE_SCHEMA.replacen(
                    pattern,
                    &pattern.replace("source = \"middle\"", &format!("source = \"{bad_source}\"")),
                    1,
                );
                let err = parse_schema(Path::new("NzeaCore.stats.toml"), &text).unwrap_err();
                assert!(
                    err.contains("invalid source"),
                    "{bad_source:?} in {pattern:?}: {err}"
                );
            }
        }
    }

    #[test]
    fn schema_validation_errors() {
        let bad = |text: &str| parse_schema(Path::new("NzeaCore.stats.toml"), text).unwrap_err();
        assert!(
            bad("schema = 3\ndesign = \"NzeaCore\"\n").contains("unsupported schema version 3")
        );
        assert!(bad("design = \"NzeaCore\"\n").contains("`schema`"));
        // v1 dumps are rejected loudly: the reader supports schema 2 only.
        assert!(
            bad("schema = 1\ndesign = \"NzeaCore\"\n")
                .contains("unsupported schema version 1 (this remu supports 2)")
        );
        assert!(bad("schema = 2\ndesign = \"Other\"\n").contains("does not match the file name"));
        assert!(
            bad(r#"
schema = 2
design = "NzeaCore"
[[counter]]
name = "stat_wide"
width = 128
source = "x"
region = "r"
doc = "x"
[[region]]
name = "r"
doc = "x"
"#)
            .contains("supported range is 1..=64")
        );
        assert!(
            bad(r#"
schema = 2
design = "NzeaCore"
[[region]]
name = "r"
doc = "x"
[[derived]]
name = "rate"
expr = "nosuch / stat_a"
source = "x"
region = "r"
unit = ""
digits = 2
doc = "x"
"#)
            .contains("is not a declared counter or earlier derived entry")
        );
        assert!(
            bad(r#"
schema = 2
design = "NzeaCore"
[[region]]
name = "r"
doc = "x"
[[counter]]
name = "stat_a"
width = 32
source = "x"
region = "nowhere"
doc = "x"
"#)
            .contains("unknown region")
        );
        assert!(
            bad(r#"
schema = 2
design = "NzeaCore"
[[region]]
name = "r"
doc = "x"
[[derived]]
name = "rate"
expr = "1 +"
source = "x"
region = "r"
unit = ""
digits = 2
doc = "x"
"#)
            .contains("unexpected end of expression")
        );
    }

    #[test]
    fn plan_groups_by_region_with_counters_first() {
        let s = core_schema();
        let plan = plan(&s, &StatCmd::All).expect("plan");
        let name = |p: &RegionPlan| s.regions[p.region].name.as_str();
        assert_eq!(plan.len(), 2);
        assert_eq!(name(&plan[0]), "throughput");
        assert_eq!(plan[0].counters, [0, 1]);
        assert_eq!(plan[0].derived, [0, 1]);
        assert_eq!(name(&plan[1]), "bp");
        assert_eq!(plan[1].counters, [2, 3, 4]);
        assert_eq!(plan[1].derived, [2, 3]);
    }

    #[test]
    fn plan_raw_keeps_counters_only() {
        let s = core_schema();
        let plan = plan(&s, &StatCmd::Raw).expect("plan");
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].counters, [0, 1]);
        assert!(plan.iter().all(|p| p.derived.is_empty()));
    }

    #[test]
    fn plan_region_query_is_one_group() {
        let s = core_schema();
        let plan = plan(&s, &StatCmd::Query("bp".to_string())).expect("plan");
        assert_eq!(plan.len(), 1);
        assert_eq!(s.regions[plan[0].region].name, "bp");
        assert_eq!(plan[0].counters, [2, 3, 4]);
        assert_eq!(plan[0].derived, [2, 3]);
    }

    #[test]
    fn plan_entry_query_groups_its_dependencies() {
        let s = core_schema();
        let plan = plan(&s, &StatCmd::Query("ipc".to_string())).expect("plan");
        assert_eq!(plan.len(), 1);
        assert_eq!(s.regions[plan[0].region].name, "throughput");
        assert_eq!(plan[0].counters, [0, 1]);
        assert_eq!(plan[0].derived, [0]);
    }

    #[test]
    fn plan_unknown_query_is_an_error() {
        let s = core_schema();
        let err = plan(&s, &StatCmd::Query("nosuch".to_string())).unwrap_err();
        assert!(err.contains("unknown statistic"), "{err}");
    }
}
