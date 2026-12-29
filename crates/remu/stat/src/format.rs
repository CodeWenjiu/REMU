use std::fmt::Write as _;

use crate::{
    CompiledSchema, SCHEMA_VERSION, StatCounter, StatDerived, StatRegion, StatSchema, digits_error,
    width_error,
};

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_ascii_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

impl StatSchema {
    pub fn to_toml(&self, design: &str) -> String {
        let mut text = String::new();
        let _ = writeln!(text, "schema = {SCHEMA_VERSION}");
        let _ = writeln!(text, "design = \"{}\"", escape(design));
        for region in &self.regions {
            text.push_str("\n[[region]]\n");
            let _ = writeln!(text, "name = \"{}\"", escape(&region.name));
            let _ = writeln!(text, "doc = \"{}\"", escape(&region.doc));
        }
        for counter in &self.counters {
            text.push_str("\n[[counter]]\n");
            let _ = writeln!(text, "name = \"{}\"", escape(&counter.name));
            let _ = writeln!(text, "width = {}", counter.width);
            let _ = writeln!(text, "source = \"{}\"", escape(&counter.source));
            let _ = writeln!(text, "region = \"{}\"", escape(&counter.region.name));
            let _ = writeln!(text, "doc = \"{}\"", escape(&counter.doc));
        }
        for derived in &self.derived {
            text.push_str("\n[[derived]]\n");
            let _ = writeln!(text, "name = \"{}\"", escape(&derived.name));
            let _ = writeln!(text, "expr = \"{}\"", escape(&derived.expr));
            let _ = writeln!(text, "source = \"{}\"", escape(&derived.source));
            let _ = writeln!(text, "region = \"{}\"", escape(&derived.region.name));
            let _ = writeln!(text, "unit = \"{}\"", escape(&derived.unit));
            let _ = writeln!(text, "digits = {}", derived.digits);
            let _ = writeln!(text, "doc = \"{}\"", escape(&derived.doc));
        }
        text
    }
}

impl CompiledSchema {
    pub fn from_toml(text: &str, expected_design: &str) -> Result<Self, String> {
        let table = text
            .parse::<toml::Table>()
            .map_err(|e| format!("invalid TOML: {e}"))?;
        let version = table
            .get("schema")
            .and_then(toml::Value::as_integer)
            .ok_or("top level: missing or invalid key `schema`")?;
        if version != i64::from(SCHEMA_VERSION) {
            return Err(format!(
                "unsupported schema version {version} (this remu supports {SCHEMA_VERSION})"
            ));
        }
        let design = table
            .get("design")
            .and_then(toml::Value::as_str)
            .ok_or("top level: missing or invalid key `design`")?;
        if design != expected_design {
            return Err(format!("design \"{design}\" does not match the file name"));
        }

        let mut schema = StatSchema::default();
        for (i, value) in entries(&table, "region")?.iter().enumerate() {
            let loc = format!("region[{i}]");
            schema.regions.push(StatRegion {
                name: str_key(value, "name", &loc)?,
                doc: str_key(value, "doc", &loc)?,
            });
        }
        let region = |name: String| {
            schema
                .regions
                .iter()
                .find(|r| r.name == name)
                .cloned()
                .unwrap_or_else(|| StatRegion::new(name, ""))
        };
        for (i, value) in entries(&table, "counter")?.iter().enumerate() {
            let loc = format!("counter[{i}]");
            let name = str_key(value, "name", &loc)?;
            let width = int_key(value, "width", &loc)?;
            schema.counters.push(StatCounter {
                width: u32::try_from(width).map_err(|_| width_error(i, &name, width))?,
                name,
                source: str_key(value, "source", &loc)?,
                region: region(str_key(value, "region", &loc)?),
                doc: str_key(value, "doc", &loc)?,
            });
        }
        for (i, value) in entries(&table, "derived")?.iter().enumerate() {
            let loc = format!("derived[{i}]");
            let name = str_key(value, "name", &loc)?;
            let digits = int_key(value, "digits", &loc)?;
            schema.derived.push(StatDerived {
                digits: u32::try_from(digits).map_err(|_| digits_error(i, &name, digits))?,
                name,
                expr: str_key(value, "expr", &loc)?,
                source: str_key(value, "source", &loc)?,
                region: region(str_key(value, "region", &loc)?),
                unit: str_key(value, "unit", &loc)?,
                doc: str_key(value, "doc", &loc)?,
            });
        }
        schema.compile()
    }
}

fn entries<'a>(table: &'a toml::Table, key: &str) -> Result<&'a [toml::Value], String> {
    match table.get(key) {
        None => Ok(&[]),
        Some(v) => v
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| format!("key `{key}` must be an array of tables")),
    }
}

fn str_key(v: &toml::Value, key: &str, loc: &str) -> Result<String, String> {
    v.get(key)
        .and_then(toml::Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("{loc}: missing or invalid key `{key}`"))
}

fn int_key(v: &toml::Value, key: &str, loc: &str) -> Result<i64, String> {
    v.get(key)
        .and_then(toml::Value::as_integer)
        .ok_or_else(|| format!("{loc}: missing or invalid key `{key}`"))
}
