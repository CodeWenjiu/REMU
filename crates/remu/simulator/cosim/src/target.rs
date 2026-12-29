use std::path::PathBuf;
use std::str::FromStr;

use remu_simulator::workspace_root;

/// What a cosim run loads: one of the generator's levels, or an external
/// design assembled behind the same boundary (`subjects/<name>`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) enum RtlTarget {
    #[default]
    Core,
    Tile,
    Subject(Subject),
}

/// An external design: the name it is described under and the module the
/// Verilator build takes as its top.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Subject {
    pub(crate) name: String,
    pub(crate) top: String,
    pub(crate) isa: String,
    pub(crate) entry: u64,
}

impl RtlTarget {
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Core => "core",
            Self::Tile => "tile",
            Self::Subject(subject) => subject.name.as_str(),
        }
    }

    pub(crate) fn top_module(&self) -> &str {
        match self {
            Self::Core => "NzeaCore",
            Self::Tile => "NzeaTile",
            Self::Subject(subject) => subject.top.as_str(),
        }
    }

    pub(crate) fn subject(&self) -> Option<&Subject> {
        match self {
            Self::Subject(subject) => Some(subject),
            _ => None,
        }
    }

    pub(crate) fn subject_dir(&self) -> Option<PathBuf> {
        self.subject()
            .map(|subject| workspace_root().join("subjects").join(&subject.name))
    }
}

impl FromStr for RtlTarget {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let name = s.trim().to_ascii_lowercase();
        match name.as_str() {
            "core" => Ok(Self::Core),
            "tile" => Ok(Self::Tile),
            other => read_subject(other).map(Self::Subject).ok_or_else(|| {
                format!(
                    "invalid cosim target {other:?} (expected core, tile, or a name under \
                     {}/subjects)",
                    workspace_root().display()
                )
            }),
        }
    }
}

/// Read `subjects/<name>/subject.toml` into the fields the runner needs. `None`
/// when the directory or the file is missing, so an unknown target stays an
/// unknown target rather than an error about TOML keys.
fn read_subject(name: &str) -> Option<Subject> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    let dir = workspace_root().join("subjects").join(name);
    let text = std::fs::read_to_string(dir.join("subject.toml")).ok()?;
    let table: toml::Table = text.parse().ok()?;
    let field = |key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    if field("name")? != name {
        return None;
    }
    Some(Subject {
        name: name.to_owned(),
        top: field("top")?,
        isa: field("isa")?,
        entry: table.get("entry")?.as_integer()?.try_into().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subject_is_a_single_workspace_design() {
        let ibex = "ibex".parse::<RtlTarget>().unwrap();
        assert_eq!(ibex.top_module(), "IbexSubject");
        assert!("../subjects/ibex".parse::<RtlTarget>().is_err());
    }
}
