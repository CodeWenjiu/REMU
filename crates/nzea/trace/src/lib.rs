use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::Path;

pub const FILE: &str = "trace.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Format {
    #[serde(rename = "nzea-trace/1")]
    V1,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trace {
    format: Format,
    pub roots: BTreeSet<String>,
    pub modules: BTreeMap<String, Module>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Module {
    pub instances: BTreeMap<String, String>,
    pub signals: BTreeMap<String, Signal>,
    pub channels: BTreeMap<String, Protocol>,
    pub enums: BTreeMap<String, Encoding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signal {
    pub rtl: String,
    pub width: u32,
    pub direction: Direction,
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub enum_name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Input,
    Output,
    Internal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    Valid,
    Decoupled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Encoding {
    pub width: u32,
    pub variants: BTreeMap<String, u64>,
}

impl Trace {
    pub fn new(root: &str) -> Self {
        Self {
            format: Format::V1,
            roots: BTreeSet::from([root.to_owned()]),
            modules: BTreeMap::new(),
        }
    }

    pub fn merge(&mut self, other: Self) -> io::Result<()> {
        for (name, module) in other.modules {
            if let Some(prev) = self.modules.get(&name)
                && *prev != module
            {
                return Err(io::Error::other(format!("conflicting trace module {name}")));
            }
            self.modules.insert(name, module);
        }
        self.roots.extend(other.roots);
        Ok(())
    }

    pub fn write(&self, dir: &Path) -> io::Result<()> {
        let mut file = io::BufWriter::new(std::fs::File::create(dir.join(FILE))?);
        serde_json::to_writer_pretty(&mut file, self)?;
        writeln!(file)?;
        file.flush()
    }

    pub fn read(path: &Path) -> io::Result<Self> {
        Ok(serde_json::from_slice(&std::fs::read(path)?)?)
    }

    pub fn module_for(&self, scope: &str, component: Option<&str>) -> Option<&Module> {
        if let Some(module) = component.and_then(|name| self.modules.get(name)) {
            return Some(module);
        }
        let mut parts = scope.split('.');
        let root = parts.find(|part| self.roots.contains(*part))?;
        let mut module = self.modules.get(root)?;
        for instance in parts {
            module = self.modules.get(module.instances.get(instance)?)?;
        }
        Some(module)
    }
}
