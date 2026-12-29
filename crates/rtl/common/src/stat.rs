use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;

use nzea::{Circuit, Type, Value};

remu_macro::mod_prv!(events);
pub use events::{ChannelEvents, StatEvent, channel, rule, sample, stats};

pub use remu_stat::{
    COUNTER_PREFIX, FILE_SUFFIX, MAX_COUNTER_WIDTH, MAX_DIGITS, SCHEMA_VERSION, StatCounter,
    StatDerived, StatRegion, StatSchema, expr,
};

pub struct StatBox;

impl StatBox {
    pub const WIDTH: u32 = MAX_COUNTER_WIDTH;

    pub fn verilog(module_name: &str, counter: &StatCounter) -> String {
        format!(
            "module {module_name}(\n  input clock,\n  input reset_n,\n  input en,\n  input [{}:0] data,\n  output [{}:0] value\n);\n  reg [{}:0] {} /*verilator public_flat_rd*/;\n  assign value = {};\n  always @(posedge clock) begin\n    if (!reset_n) {} <= '0;\n    else if (en) {} <= data;\n  end\nendmodule\n",
            Self::WIDTH - 1,
            Self::WIDTH - 1,
            counter.width - 1,
            counter.name,
            counter.name,
            counter.name,
            counter.name
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatScope {
    pub path: Vec<String>,
}

impl StatScope {
    pub fn root() -> Self {
        Self { path: Vec::new() }
    }

    pub fn new(path: Vec<String>) -> Self {
        Self { path }
    }

    pub fn child(&self, segment: &str) -> Self {
        let mut path = self.path.clone();
        path.push(segment.to_owned());
        Self { path }
    }

    pub fn name(&self) -> String {
        if self.path.is_empty() {
            "root".to_owned()
        } else {
            self.path.join(".")
        }
    }

    pub fn stat<'a>(
        &self,
        c: &'a Circuit,
        clock: Value<'a>,
        reset_n: Value<'a>,
        local: &str,
        region: &StatRegion,
        doc: &str,
    ) -> StatHandle<'a> {
        let width = StatBox::WIDTH;
        assert!(
            !self.path.is_empty(),
            "stat '{local}' is declared from a block, which has to have a name"
        );
        assert!(
            active(),
            "stat '{local}' must be declared inside with_stats"
        );

        let name = format!("{COUNTER_PREFIX}{}_{local}", self.path.join("_"));
        let counter = StatCounter {
            name: name.clone(),
            width,
            source: self.path.last().expect("non-empty scope").clone(),
            region: region.clone(),
            doc: doc.to_owned(),
        };
        declare_counter(counter.clone());
        let definition = c.ext_module(&name, &name, &StatCounterIo::ports(), &[]);
        let instance = StatCounterIo::instance(&c.instance(&name, &definition));
        instance.clock.connect(clock);
        instance.reset_n.connect(reset_n);
        StatHandle {
            counter,
            en: instance.en,
            data: instance.data,
            value: instance.value,
        }
    }

    fn counter_in_domain<'a>(
        &self,
        c: &'a Circuit,
        local: &str,
        region: &StatRegion,
        doc: &str,
    ) -> StatHandle<'a> {
        let domain = c.current_domain();
        self.stat(c, domain.clock(), domain.reset_n(), local, region, doc)
    }

    #[track_caller]
    pub fn count<'a>(
        &self,
        local: &str,
        event: Value<'a>,
        region: &StatRegion,
        doc: &str,
    ) -> StatHandle<'a> {
        assert_eq!(event.ty(), Type::UInt(1), "stat '{local}' requires a Bool");
        let counter = self.counter_in_domain(event.circuit(), local, region, doc);
        counter.inc(event);
        counter
    }

    pub fn rule(
        &self,
        name: &str,
        expr: &str,
        region: &StatRegion,
        unit: &str,
        digits: u32,
        doc: &str,
    ) {
        assert!(
            !self.path.is_empty(),
            "rule '{name}' is declared from a block, which has to have a name"
        );
        assert!(active(), "rule '{name}' must be declared inside with_stats");
        declare_rule(StatDerived {
            name: name.to_owned(),
            expr: expr.to_owned(),
            source: self.path.last().expect("non-empty scope").clone(),
            region: region.clone(),
            unit: unit.to_owned(),
            digits,
            doc: doc.to_owned(),
        });
    }
}

nzea::interface! {
    struct StatCounterIo() {
        clock: Input(Type::Clock),
        reset_n: Input(Type::Bool),
        en: Input(Type::Bool),
        data: Input(Type::UInt(StatBox::WIDTH)),
        value: Output(Type::UInt(StatBox::WIDTH)),
    }
}

pub struct StatHandle<'a> {
    pub counter: StatCounter,
    en: Value<'a>,
    data: Value<'a>,
    value: Value<'a>,
}

impl<'a> StatHandle<'a> {
    pub fn name(&self) -> &str {
        &self.counter.name
    }

    pub fn value(&self) -> Value<'a> {
        self.value
    }

    pub fn set(&self, cond: Value<'a>, data: Value<'a>) {
        let data = if data.width() == StatBox::WIDTH {
            data
        } else {
            assert!(
                data.width() < StatBox::WIDTH,
                "stat data is {} bits, box is {} bits",
                data.width(),
                StatBox::WIDTH
            );
            data.pad(StatBox::WIDTH)
        };
        self.en.connect(cond);
        self.data.connect(data);
    }

    pub fn inc(&self, cond: Value<'a>) {
        let one = self.value.one();
        let next = (self.value + one).bits(StatBox::WIDTH - 1, 0);
        self.set(cond, next);
    }
}

#[derive(Clone, Debug, Default)]
struct Session {
    counters: Vec<StatCounter>,
    derived: Vec<StatDerived>,
}

thread_local! {
    static SESSIONS: RefCell<Vec<Session>> = const { RefCell::new(Vec::new()) };
}

pub fn active() -> bool {
    SESSIONS.with(|sessions| !sessions.borrow().is_empty())
}

fn declare_counter(counter: StatCounter) {
    SESSIONS.with(|sessions| {
        let mut sessions = sessions.borrow_mut();
        let session = sessions
            .last_mut()
            .expect("stat declarations require with_stats");
        assert!(
            !session.counters.iter().any(|c| c.name == counter.name),
            "counter '{}' is declared twice (names are the VPI leaf names, so they have to be unique)",
            counter.name
        );
        session.counters.push(counter);
    });
}

fn declare_rule(derived: StatDerived) {
    SESSIONS.with(|sessions| {
        let mut sessions = sessions.borrow_mut();
        let session = sessions
            .last_mut()
            .expect("stat declarations require with_stats");
        session.derived.push(derived);
    });
}

#[derive(Clone, Debug, Default)]
pub struct StatTable {
    pub schema: StatSchema,
}

impl StatTable {
    pub fn schema(&self) -> &StatSchema {
        &self.schema
    }

    pub fn is_empty(&self) -> bool {
        self.schema.counters.is_empty() && self.schema.derived.is_empty()
    }

    pub fn counters(&self) -> &[StatCounter] {
        &self.schema.counters
    }

    pub fn derived(&self) -> &[StatDerived] {
        &self.schema.derived
    }

    pub fn regions(&self) -> &[StatRegion] {
        &self.schema.regions
    }

    pub fn emit(&self, dir: &Path, design: &str) -> io::Result<()> {
        self.schema
            .validate()
            .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
        fs::create_dir_all(dir)?;
        let toml_path = dir.join(format!("{design}{FILE_SUFFIX}"));
        fs::write(&toml_path, self.schema.to_toml(design))?;

        let mut names = Vec::with_capacity(self.schema.counters.len());
        for counter in &self.schema.counters {
            let file = format!("{}.sv", counter.name);
            fs::write(dir.join(&file), StatBox::verilog(&counter.name, counter))?;
            names.push(file);
        }
        if !names.is_empty() {
            append_filelist(dir, &names)?;
        }
        Ok(())
    }
}

fn append_filelist(dir: &Path, names: &[String]) -> io::Result<()> {
    let path = dir.join("filelist.f");
    let existing = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let present: HashSet<&str> = existing.lines().collect();
    let mut additions = String::new();
    for name in names {
        if !present.contains(name.as_str()) {
            additions.push_str(name);
            additions.push('\n');
        }
    }
    if additions.is_empty() && path.exists() {
        return Ok(());
    }
    let mut content = existing;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(&additions);
    fs::write(&path, content)
}

fn session_schema(session: Session) -> StatSchema {
    let mut regions: Vec<StatRegion> = Vec::new();
    for counter in &session.counters {
        if !regions.iter().any(|r| r.name == counter.region.name) {
            regions.push(counter.region.clone());
        }
    }
    for derived in &session.derived {
        if !regions.iter().any(|r| r.name == derived.region.name) {
            regions.push(derived.region.clone());
        }
    }
    StatSchema {
        regions,
        counters: session.counters,
        derived: session.derived,
    }
}

pub fn with_stats<T>(f: impl FnOnce() -> T) -> (T, StatTable) {
    SESSIONS.with(|sessions| sessions.borrow_mut().push(Session::default()));
    let outcome = catch_unwind(AssertUnwindSafe(f));
    let session = SESSIONS.with(|sessions| {
        sessions
            .borrow_mut()
            .pop()
            .expect("stat session stack underflow")
    });
    match outcome {
        Ok(value) => (
            value,
            StatTable {
                schema: session_schema(session),
            },
        ),
        Err(payload) => resume_unwind(payload),
    }
}
