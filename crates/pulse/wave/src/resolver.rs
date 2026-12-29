use crate::WaveError;
use std::collections::BTreeMap;

pub trait Resolver: Send + Sync {
    fn symbols(
        &self,
        path: &str,
        component: Option<&str>,
        module: Option<&str>,
    ) -> Result<Option<Symbols>, WaveError>;
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Symbols {
    pub signals: BTreeMap<String, SignalAlias>,
    pub constants: BTreeMap<String, BTreeMap<String, u64>>,
    pub calls: BTreeMap<String, StdCall>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SignalAlias {
    pub physical: String,
    pub width: u32,
}

#[derive(Clone, PartialEq, Eq)]
pub struct StdCall {
    pub function: String,
    pub signals: Vec<String>,
}
