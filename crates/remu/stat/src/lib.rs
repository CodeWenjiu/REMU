//! The versioned statistics contract shared by RTL generators and consumers.

use std::collections::{HashMap, HashSet};
use std::ops::Deref;

remu_macro::mod_pub!(expr);
remu_macro::mod_prv!(format);

pub use expr::Unavailable;

pub const SCHEMA_VERSION: i32 = 2;
pub const COUNTER_PREFIX: &str = "stat_";
pub const FILE_SUFFIX: &str = ".stats.toml";
pub const MAX_COUNTER_WIDTH: u32 = 64;
pub const MAX_DIGITS: u32 = 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatRegion {
    pub name: String,
    pub doc: String,
}

impl StatRegion {
    pub fn new(name: impl Into<String>, doc: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            doc: doc.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatCounter {
    pub name: String,
    pub width: u32,
    pub source: String,
    pub region: StatRegion,
    pub doc: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatDerived {
    pub name: String,
    pub expr: String,
    pub source: String,
    pub region: StatRegion,
    pub unit: String,
    pub digits: u32,
    pub doc: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct StatSchema {
    pub regions: Vec<StatRegion>,
    pub counters: Vec<StatCounter>,
    pub derived: Vec<StatDerived>,
}

fn valid_source(source: &str) -> bool {
    let mut chars = source.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[derive(Debug)]
pub struct CompiledSchema {
    schema: StatSchema,
    nodes: Vec<expr::Node>,
}

impl Deref for CompiledSchema {
    type Target = StatSchema;

    fn deref(&self) -> &StatSchema {
        &self.schema
    }
}

impl StatSchema {
    pub fn validate(&self) -> Result<(), String> {
        self.checked_nodes().map(|_| ())
    }

    pub fn compile(self) -> Result<CompiledSchema, String> {
        let nodes = self.checked_nodes()?;
        Ok(CompiledSchema {
            schema: self,
            nodes,
        })
    }

    fn checked_nodes(&self) -> Result<Vec<expr::Node>, String> {
        let mut regions = HashSet::new();
        for (i, region) in self.regions.iter().enumerate() {
            if region.name.trim().is_empty() {
                return Err(format!("region[{i}]: empty region name"));
            }
            if !regions.insert(region.name.as_str()) {
                return Err(format!(
                    "region[{i}]: duplicate region name `{}`",
                    region.name
                ));
            }
        }

        let check_entry = |name: &str, source: &str, region: &StatRegion| {
            if !valid_source(source) {
                return Err(format!(
                    "`{name}` declares invalid source `{source}` (expected [a-z][a-z0-9_]*)"
                ));
            }
            if !regions.contains(region.name.as_str()) {
                return Err(format!(
                    "`{name}` declares unknown region `{}`",
                    region.name
                ));
            }
            Ok(())
        };
        let mut known = HashSet::new();
        for (i, c) in self.counters.iter().enumerate() {
            check_entry(&c.name, &c.source, &c.region).map_err(|e| format!("counter[{i}]: {e}"))?;
            if !c.name.starts_with(COUNTER_PREFIX) {
                return Err(format!(
                    "counter[{i}]: counter name `{}` must start with `{COUNTER_PREFIX}`",
                    c.name
                ));
            }
            if !(1..=MAX_COUNTER_WIDTH).contains(&c.width) {
                return Err(width_error(i, &c.name, c.width.into()));
            }
            if !known.insert(c.name.as_str()) {
                return Err(format!("counter[{i}]: duplicate counter name `{}`", c.name));
            }
        }

        let mut nodes = Vec::with_capacity(self.derived.len());
        for (i, d) in self.derived.iter().enumerate() {
            check_entry(&d.name, &d.source, &d.region).map_err(|e| format!("derived[{i}]: {e}"))?;
            if known.contains(d.name.as_str()) {
                return Err(format!("derived[{i}]: duplicate entry name `{}`", d.name));
            }
            if d.digits > MAX_DIGITS {
                return Err(digits_error(i, &d.name, d.digits.into()));
            }
            let node = expr::parse(&d.expr)
                .map_err(|e| format!("derived[{i}]: `{}` expression `{}`: {e}", d.name, d.expr))?;
            for name in node.references() {
                if !known.contains(name) {
                    return Err(format!(
                        "derived[{i}]: `{name}` is not a declared counter or earlier derived entry"
                    ));
                }
            }
            known.insert(d.name.as_str());
            nodes.push(node);
        }
        Ok(nodes)
    }

    pub fn evaluate(&self, values: &HashMap<String, u64>) -> HashMap<String, Option<f64>> {
        let nodes = self.checked_nodes().expect("validated stat schema");
        let derived = self.evaluate_nodes(&nodes, values);
        let mut out: HashMap<_, _> = values
            .iter()
            .map(|(name, value)| (name.clone(), Some(*value as f64)))
            .collect();
        out.extend(
            self.derived
                .iter()
                .zip(derived)
                .map(|(d, v)| (d.name.clone(), v.ok())),
        );
        out
    }

    fn evaluate_nodes(
        &self,
        nodes: &[expr::Node],
        raw: &HashMap<String, u64>,
    ) -> Vec<Result<f64, Unavailable>> {
        let mut values: HashMap<&str, f64> = self
            .counters
            .iter()
            .filter_map(|c| raw.get(&c.name).map(|&v| (c.name.as_str(), v as f64)))
            .collect();
        self.derived
            .iter()
            .zip(nodes)
            .map(|(d, node)| {
                let result = node.evaluate(|name| values.get(name).copied());
                if let Ok(value) = result {
                    values.insert(d.name.as_str(), value);
                }
                result
            })
            .collect()
    }

    pub fn counter_index(&self, name: &str) -> Option<usize> {
        self.counters.iter().position(|c| c.name == name)
    }

    pub fn derived_index(&self, name: &str) -> Option<usize> {
        self.derived.iter().position(|d| d.name == name)
    }

    pub fn has_region(&self, name: &str) -> bool {
        self.regions.iter().any(|r| r.name == name)
    }
}

impl CompiledSchema {
    pub fn eval_derived(&self, raw: &HashMap<String, u64>) -> Vec<Result<f64, Unavailable>> {
        self.evaluate_nodes(&self.nodes, raw)
    }

    /// Which entries a derived entry (transitively) depends on, as index sets.
    /// The entry itself is always included in `derived_set`.
    pub fn dependency_closure(&self, root: usize) -> (Vec<bool>, Vec<bool>) {
        let mut counter_set = vec![false; self.counters.len()];
        let mut derived_set = vec![false; self.derived.len()];
        self.walk_deps(root, &mut counter_set, &mut derived_set);
        (counter_set, derived_set)
    }

    fn walk_deps(&self, idx: usize, counter_set: &mut [bool], derived_set: &mut [bool]) {
        if derived_set[idx] {
            return;
        }
        derived_set[idx] = true;
        for r in self.nodes[idx].references() {
            if let Some(ci) = self.counter_index(r) {
                counter_set[ci] = true;
            } else if let Some(di) = self.derived_index(r) {
                self.walk_deps(di, counter_set, derived_set);
            }
        }
    }
}

fn width_error(i: usize, name: &str, width: i64) -> String {
    format!(
        "counter[{i}]: counter `{name}` declares width {width}; supported range is 1..={MAX_COUNTER_WIDTH}"
    )
}

fn digits_error(i: usize, name: &str, digits: i64) -> String {
    format!("derived[{i}]: `{name}` declares digits {digits}; supported range is 0..={MAX_DIGITS}")
}
