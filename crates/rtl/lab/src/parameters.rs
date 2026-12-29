use std::collections::HashMap;

#[derive(Clone, Copy)]
pub(crate) enum ParamKind {
    Int,
}

impl ParamKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Int => "Int",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ParamSpec {
    pub(crate) name: &'static str,
    pub(crate) kind: ParamKind,
    pub(crate) doc: &'static str,
}

pub(crate) struct ParamValues {
    values: HashMap<String, String>,
}

impl ParamValues {
    pub(crate) fn parse(args: &[String]) -> Result<Self, String> {
        let mut values = HashMap::new();
        let mut index = 0;
        while index < args.len() {
            let raw = &args[index];
            if let Some(key) = raw.strip_prefix("--") {
                if index + 1 >= args.len() {
                    return Err(format!("parameter '{key}' needs a value"));
                }
                let value = &args[index + 1];
                if !value.starts_with("--") {
                    values.insert(key.to_owned(), value.clone());
                    index += 2;
                    continue;
                }
            }
            return Err(format!("expected '--name value', got '{raw}'"));
        }
        Ok(Self { values })
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn required(&self, name: &str) -> Result<&str, String> {
        self.get(name)
            .ok_or_else(|| format!("missing parameter '{name}'"))
    }

    pub(crate) fn int(&self, name: &str) -> Result<i32, String> {
        let text = self.required(name)?;
        text.parse::<i32>()
            .map_err(|_| format!("parameter '{name}' is not an integer: '{text}'"))
    }
}
