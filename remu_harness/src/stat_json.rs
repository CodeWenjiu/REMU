use std::path::Path;

use serde::Serialize;

use remu_types::{StatEntry, StatGroup};

const SCHEMA: &str = "remu-stat/1";

#[derive(Serialize)]
struct Document<'a> {
    schema: &'static str,
    groups: Vec<Group<'a>>,
}

#[derive(Serialize)]
struct Group<'a> {
    name: &'a str,
    doc: &'a str,
    entries: Vec<Entry<'a>>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Entry<'a> {
    Counter {
        name: &'a str,
        value: u64,
    },
    Derived {
        name: &'a str,
        value: Option<f64>,
        unit: &'a str,
        digits: u32,
        display: &'a str,
    },
}

impl<'a> From<&'a StatEntry> for Entry<'a> {
    fn from(entry: &'a StatEntry) -> Self {
        match entry {
            StatEntry::Counter { name, value } => Self::Counter {
                name,
                value: *value,
            },
            StatEntry::Derived {
                name,
                value,
                unit,
                digits,
                display,
            } => Self::Derived {
                name,
                value: *value,
                unit,
                digits: *digits,
                display,
            },
        }
    }
}

fn document(groups: &[StatGroup]) -> Document<'_> {
    Document {
        schema: SCHEMA,
        groups: groups
            .iter()
            .map(|group| Group {
                name: &group.name,
                doc: &group.doc,
                entries: group.entries.iter().map(Entry::from).collect(),
            })
            .collect(),
    }
}

pub(crate) fn snapshot(groups: &[StatGroup]) -> Result<serde_json::Value, String> {
    serde_json::to_value(document(groups)).map_err(|e| e.to_string())
}

pub(crate) fn write(path: &Path, groups: &[StatGroup]) -> Result<(), String> {
    let mut json = serde_json::to_vec_pretty(&document(groups))
        .map_err(|e| format!("cannot serialize statistics: {e}"))?;
    json.push(b'\n');
    std::fs::write(path, json)
        .map_err(|e| format!("cannot write statistics JSON to {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<StatGroup> {
        vec![StatGroup {
            name: "core".to_string(),
            doc: "Core execution".to_string(),
            entries: vec![
                StatEntry::Counter {
                    name: "stat_cycle".to_string(),
                    value: 42,
                },
                StatEntry::Derived {
                    name: "ipc".to_string(),
                    value: Some(0.5),
                    unit: String::new(),
                    digits: 4,
                    display: "0.5000".to_string(),
                },
                StatEntry::Derived {
                    name: "rate".to_string(),
                    value: None,
                    unit: "%".to_string(),
                    digits: 2,
                    display: "n/a (div by zero: x)".to_string(),
                },
            ],
        }]
    }

    #[test]
    fn document_keeps_values_typed() {
        let value = serde_json::to_value(document(&sample())).unwrap();
        assert_eq!(value["schema"], "remu-stat/1");
        assert_eq!(value["groups"][0]["entries"][0]["kind"], "counter");
        assert_eq!(
            value["groups"][0]["entries"][0]["value"],
            serde_json::json!(42)
        );
        assert_eq!(value["groups"][0]["entries"][1]["kind"], "derived");
        assert_eq!(
            value["groups"][0]["entries"][1]["value"],
            serde_json::json!(0.5)
        );
        assert_eq!(
            value["groups"][0]["entries"][1]["digits"],
            serde_json::json!(4)
        );
        assert_eq!(
            value["groups"][0]["entries"][2]["value"],
            serde_json::Value::Null
        );
        assert_eq!(
            value["groups"][0]["entries"][2]["display"],
            "n/a (div by zero: x)"
        );
    }

    #[test]
    fn writes_the_document_to_disk() {
        let path = std::env::temp_dir().join(format!("remu-stat-{}.json", std::process::id()));
        write(&path, &sample()).unwrap();
        let parsed: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(parsed["schema"], "remu-stat/1");
        std::fs::remove_file(path).unwrap();
    }
}
