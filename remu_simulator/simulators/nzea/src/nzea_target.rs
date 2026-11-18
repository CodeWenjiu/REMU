use std::path::PathBuf;
use std::str::FromStr;

use crate::runtime::nzea_dir;

/// What an nzea run loads: one of this repository's levels, or an external
/// design assembled behind the same boundary (`subjects/<name>`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum NzeaTarget {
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
}

impl Default for NzeaTarget {
    fn default() -> Self {
        Self::Core
    }
}

impl NzeaTarget {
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

    /// The directory a subject is described in: `subjects/<name>` under nzea.
    pub(crate) fn subject_dir(&self) -> Option<PathBuf> {
        self.subject()
            .map(|subject| nzea_dir().join("subjects").join(&subject.name))
    }
}

impl FromStr for NzeaTarget {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let name = s.trim().to_ascii_lowercase();
        match name.as_str() {
            "core" => Ok(Self::Core),
            "tile" => Ok(Self::Tile),
            other => read_subject(other).map(Self::Subject).ok_or_else(|| {
                format!(
                    "invalid nzea target {other:?} (expected core, tile, or a name under \
                     {}/subjects)",
                    nzea_dir().display()
                )
            }),
        }
    }
}

/// Read `subjects/<name>/subject.toml` into the fields the runner needs. `None`
/// when the directory or the file is missing, so an unknown target stays an
/// unknown target rather than an error about TOML keys.
fn read_subject(name: &str) -> Option<Subject> {
    let dir = nzea_dir().join("subjects").join(name);
    let text = std::fs::read_to_string(dir.join("subject.toml")).ok()?;
    let table: toml::Table = text.parse().ok()?;
    let field = |key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    Some(Subject {
        name: field("name")?,
        top: field("top")?,
        isa: field("isa")?,
    })
}
