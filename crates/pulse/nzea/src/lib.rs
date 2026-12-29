use nzea_trace::Protocol;
pub use nzea_trace::Trace;
pub use pulse_wave::{CycleTick, Pulse, Row, Scope, WaveError};
use pulse_wave::{Resolver, SignalAlias, StdCall, Symbols};
use std::path::Path;

pub struct NzeaTrace(Trace);

impl NzeaTrace {
    pub fn read(path: &Path) -> Result<Self, WaveError> {
        Trace::read(path).map(Self).map_err(|err| {
            WaveError::Parse(format!("cannot read nzea trace {}: {err}", path.display()))
        })
    }
}

impl Resolver for NzeaTrace {
    fn symbols(
        &self,
        path: &str,
        component: Option<&str>,
        module: Option<&str>,
    ) -> Result<Option<Symbols>, WaveError> {
        let module = match module {
            Some(name) => self
                .0
                .modules
                .get(name)
                .ok_or_else(|| WaveError::Parse(format!("unknown nzea module '{name}'")))?,
            None => match self.0.module_for(path, component) {
                Some(module) => module,
                None => return Ok(None),
            },
        };
        let mut symbols = Symbols::default();
        for (name, signal) in &module.signals {
            symbols.signals.insert(
                name.clone(),
                SignalAlias {
                    physical: signal.rtl.clone(),
                    width: signal.width,
                },
            );
        }
        for (name, encoding) in &module.enums {
            symbols
                .constants
                .insert(name.clone(), encoding.variants.clone());
        }
        for (name, protocol) in &module.channels {
            if *protocol == Protocol::Decoupled {
                for function in ["fire", "blocked"] {
                    symbols.calls.insert(
                        format!("{name}.{function}"),
                        StdCall {
                            function: function.into(),
                            signals: vec![format!("{name}.valid"), format!("{name}.ready")],
                        },
                    );
                }
            }
        }
        Ok(Some(symbols))
    }
}

pub trait PulseExt: Sized {
    fn with_trace(self, trace: Trace) -> Self;
    fn with_trace_file(self, path: impl AsRef<Path>) -> Result<Self, WaveError>;
}

impl PulseExt for Pulse {
    fn with_trace(self, trace: Trace) -> Self {
        self.with_resolver(NzeaTrace(trace))
    }

    fn with_trace_file(self, path: impl AsRef<Path>) -> Result<Self, WaveError> {
        Ok(self.with_resolver(NzeaTrace::read(path.as_ref())?))
    }
}
