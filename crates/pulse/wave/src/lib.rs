use std::sync::Arc;
use wellen::simple;

remu_macro::mod_pub!(cmd);
remu_macro::mod_prv!(
    command, cycle, error, radix, read, resolver, time_spec, tree
);

pub use cmd::{Row, Scope, diff};
pub use command::{DiffArgs, EventDef, PlotArgs, PropertyArgs, ValueArgs};
pub use cycle::CycleTick;
pub use error::WaveError;
pub use resolver::{Resolver, SignalAlias, StdCall, Symbols};
pub use time_spec::SerdeRange;
pub use tree::{Tree, TreeIter};

/// Load a waveform, turning the reader's failures — including panics — into
/// `WaveError`s.
///
/// wellen's FST reader `assert!`s on malformed blocks (typically the
/// half-written tail of a dump whose writer was killed) instead of returning an
/// error; the release profile therefore must keep `panic = "unwind"` so that a
/// bad dump cannot abort the whole process. The hook is silenced while parsing
/// but the payload text is kept in the error.
pub fn load_waveform(path: &std::path::Path) -> Result<simple::Waveform, WaveError> {
    read_waveform(path, true)
}

fn read_waveform(path: &std::path::Path, quiet: bool) -> Result<simple::Waveform, WaveError> {
    if !path.is_file() {
        return Err(WaveError::NotAFile {
            path: path.display().to_string(),
        });
    }
    let read = || simple::read(path);
    let result = if quiet {
        catch_unwind_quietly(read)
    } else {
        std::panic::catch_unwind(read).map_err(|payload| panic_text(payload.as_ref()))
    };
    match result {
        Ok(Ok(wav)) => Ok(wav),
        Ok(Err(e)) => Err(WaveError::unreadable(path, e)),
        Err(panic) => Err(WaveError::unreadable(
            path,
            format!("the waveform reader panicked: {panic}"),
        )),
    }
}

fn catch_unwind_quietly<T>(f: impl FnOnce() -> T + std::panic::UnwindSafe) -> Result<T, String> {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let r = std::panic::catch_unwind(f);
    std::panic::set_hook(hook);
    r.map_err(|payload| panic_text(payload.as_ref()))
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "<non-string panic payload>".to_string()
    }
}

pub struct Pulse {
    wav: simple::Waveform,
    resolver: Option<Arc<dyn Resolver>>,
    session: cmd::Session,
    clock_cache: Option<(Option<wellen::SignalRef>, cycle::TimeBase)>,
    json: bool,
}

impl Pulse {
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self, WaveError> {
        Ok(Self::from_waveform(read_waveform(path.as_ref(), false)?))
    }

    pub fn from_waveform(wav: simple::Waveform) -> Self {
        Self {
            wav,
            resolver: None,
            clock_cache: None,
            session: Default::default(),
            json: false,
        }
    }

    pub fn with_resolver(mut self, resolver: impl Resolver + 'static) -> Self {
        self.resolver = Some(Arc::new(resolver));
        self
    }

    pub fn set_resolver(&mut self, resolver: Option<Arc<dyn Resolver>>) {
        self.resolver = resolver;
    }

    pub fn set_json(&mut self, json: bool) {
        self.json = json;
    }

    fn emit<T: serde::Serialize + std::fmt::Display>(&self, out: &T) {
        if self.json {
            println!("{}", serde_json::to_string(out).unwrap_or_default());
        } else {
            println!("{out}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{catch_unwind_quietly, load_waveform};

    #[test]
    fn reader_panics_become_errors() {
        let msg = catch_unwind_quietly(|| panic!("assertion failed: left == right"))
            .expect_err("a panic must not escape the waveform loader");
        assert!(msg.contains("assertion failed"), "unexpected text: {msg}");
    }

    #[test]
    fn an_unreadable_dump_reports_the_truncation_hint() {
        let path = std::env::temp_dir().join("pulse-test-unreadable.fst");
        std::fs::write(&path, [0u8; 9]).unwrap();
        let msg = load_waveform(&path).unwrap_err().to_string();
        let _ = std::fs::remove_file(&path);
        assert!(msg.contains("truncated"), "unexpected message: {msg}");
    }

    #[test]
    fn a_missing_file_is_reported_as_such() {
        let path = std::path::Path::new("/nonexistent/pulse-test/wave.fst");
        let msg = load_waveform(path).unwrap_err().to_string();
        assert!(
            msg.contains("not a readable waveform file"),
            "unexpected message: {msg}"
        );
    }
}
