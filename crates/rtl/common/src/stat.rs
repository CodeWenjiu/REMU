use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;

use nzea::{Circuit, Type, Value};

remu_macro::mod_prv!(events);
pub use events::{ChannelEvents, StatEvent, channel, rule, sample, stats};

pub const SCHEMA_VERSION: i32 = 2;
pub const COUNTER_PREFIX: &str = "stat_";
pub const FILE_SUFFIX: &str = ".stats.toml";
pub const MAX_COUNTER_WIDTH: u32 = 64;
pub const MAX_DIGITS: u32 = 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatRegion {
    pub name: String,
    pub doc: String,
}

impl StatRegion {
    pub fn new(name: impl Into<String>, doc: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            doc: doc.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatCounter {
    pub name: String,
    pub width: u32,
    pub source: String,
    pub region: StatRegion,
    pub doc: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatDerived {
    pub name: String,
    pub expr: String,
    pub source: String,
    pub region: StatRegion,
    pub unit: String,
    pub digits: u32,
    pub doc: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct StatSchema {
    pub regions: Vec<StatRegion>,
    pub counters: Vec<StatCounter>,
    pub derived: Vec<StatDerived>,
}

fn valid_source(source: &str) -> bool {
    let mut chars = source.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

impl StatSchema {
    pub fn validate(&self) -> Result<(), String> {
        for region in &self.regions {
            if region.name.trim().is_empty() {
                return Err("invalid stat schema: empty region name".into());
            }
        }
        let mut seen_regions = HashSet::new();
        for region in &self.regions {
            if !seen_regions.insert(region.name.as_str()) {
                return Err(format!(
                    "invalid stat schema: duplicate region '{}'",
                    region.name
                ));
            }
        }

        let mut seen_counters = HashSet::new();
        for counter in &self.counters {
            if !counter.name.starts_with(COUNTER_PREFIX) {
                return Err(format!(
                    "invalid stat schema: counter '{}' must use the {COUNTER_PREFIX} prefix",
                    counter.name
                ));
            }
            if counter.width == 0 || counter.width > MAX_COUNTER_WIDTH {
                return Err(format!(
                    "invalid stat schema: counter '{}' width must be in 1..{MAX_COUNTER_WIDTH}",
                    counter.name
                ));
            }
            if !valid_source(&counter.source) {
                return Err(format!(
                    "invalid stat schema: counter '{}' declares source '{}', which must match ^[a-z][a-z0-9_]*$",
                    counter.name, counter.source
                ));
            }
            if !self.regions.iter().any(|r| r.name == counter.region.name) {
                return Err(format!(
                    "invalid stat schema: counter '{}' references unknown region '{}'",
                    counter.name, counter.region.name
                ));
            }
            if !seen_counters.insert(counter.name.as_str()) {
                return Err(format!(
                    "invalid stat schema: duplicate counter '{}'",
                    counter.name
                ));
            }
        }

        let mut seen_derived = HashSet::new();
        for derived in &self.derived {
            if !valid_source(&derived.source) {
                return Err(format!(
                    "invalid stat schema: derived '{}' declares source '{}', which must match ^[a-z][a-z0-9_]*$",
                    derived.name, derived.source
                ));
            }
            if !self.regions.iter().any(|r| r.name == derived.region.name) {
                return Err(format!(
                    "invalid stat schema: derived '{}' references unknown region '{}'",
                    derived.name, derived.region.name
                ));
            }
            if derived.digits > MAX_DIGITS {
                return Err(format!(
                    "invalid stat schema: derived '{}' digits must be in 0..{MAX_DIGITS}",
                    derived.name
                ));
            }
            if self.counters.iter().any(|c| c.name == derived.name) {
                return Err(format!(
                    "invalid stat schema: derived '{}' shadows a counter",
                    derived.name
                ));
            }
            if !seen_derived.insert(derived.name.as_str()) {
                return Err(format!(
                    "invalid stat schema: duplicate derived '{}'",
                    derived.name
                ));
            }
        }

        let mut known: HashSet<&str> = self.counters.iter().map(|c| c.name.as_str()).collect();
        for derived in &self.derived {
            let node = expr::parse(&derived.expr)
                .map_err(|e| format!("invalid stat schema: derived '{}': {e}", derived.name))?;
            for reference in expr::refs(&node) {
                if !known.contains(reference.as_str()) {
                    return Err(format!(
                        "invalid stat schema: derived '{}' references '{reference}', which is neither a counter nor an earlier derived entry",
                        derived.name
                    ));
                }
            }
            known.insert(derived.name.as_str());
        }
        Ok(())
    }

    pub fn evaluate(&self, values: &HashMap<String, u64>) -> HashMap<String, Option<f64>> {
        let mut acc: HashMap<String, Option<f64>> = values
            .iter()
            .map(|(name, value)| (name.clone(), Some(*value as f64)))
            .collect();
        for derived in &self.derived {
            let node = expr::parse(&derived.expr).expect("validated schema expression");
            let value = expr::eval(&node, &|name| acc.get(name).copied().flatten());
            acc.insert(derived.name.clone(), value);
        }
        acc
    }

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

pub struct StatBox;

impl StatBox {
    pub const WIDTH: u32 = 64;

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

pub mod expr {
    use std::collections::HashSet;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Node {
        Num(f64),
        Ref(String),
        Neg(Box<Node>),
        Bin(char, Box<Node>, Box<Node>),
        Call(String, Vec<Node>),
    }

    fn arity(name: &str) -> Option<usize> {
        match name {
            "abs" | "floor" => Some(1),
            "max" | "min" => Some(2),
            _ => None,
        }
    }

    pub fn parse(source: &str) -> Result<Node, String> {
        Parser::new(source).parse_all()
    }

    pub fn refs(node: &Node) -> HashSet<String> {
        let mut out = HashSet::new();
        collect_refs(node, &mut out);
        out
    }

    fn collect_refs(node: &Node, out: &mut HashSet<String>) {
        match node {
            Node::Num(_) => {}
            Node::Ref(name) => {
                out.insert(name.clone());
            }
            Node::Neg(arg) => collect_refs(arg, out),
            Node::Bin(_, lhs, rhs) => {
                collect_refs(lhs, out);
                collect_refs(rhs, out);
            }
            Node::Call(_, args) => {
                for arg in args {
                    collect_refs(arg, out);
                }
            }
        }
    }

    pub fn eval(node: &Node, lookup: &dyn Fn(&str) -> Option<f64>) -> Option<f64> {
        match node {
            Node::Num(value) => Some(*value),
            Node::Ref(name) => lookup(name),
            Node::Neg(arg) => eval(arg, lookup).map(|value| -value),
            Node::Bin(op, lhs, rhs) => {
                let lhs = eval(lhs, lookup);
                let rhs = eval(rhs, lookup);
                match op {
                    '+' => Some(lhs? + rhs?),
                    '-' => Some(lhs? - rhs?),
                    '*' => Some(lhs? * rhs?),
                    '/' => {
                        let lhs = lhs?;
                        let rhs = rhs?;
                        if rhs == 0.0 { None } else { Some(lhs / rhs) }
                    }
                    _ => panic!("unknown operator '{op}'"),
                }
            }
            Node::Call(name, args) => {
                let values: Option<Vec<f64>> = args.iter().map(|arg| eval(arg, lookup)).collect();
                let values = values?;
                match (name.as_str(), values.as_slice()) {
                    ("abs", [a]) => Some(a.abs()),
                    ("floor", [a]) => Some(a.floor()),
                    ("max", [a, b]) => Some(a.max(*b)),
                    ("min", [a, b]) => Some(a.min(*b)),
                    _ => panic!("unknown function '{name}'"),
                }
            }
        }
    }

    struct Parser<'a> {
        source: &'a str,
        chars: Vec<char>,
        pos: usize,
    }

    impl<'a> Parser<'a> {
        fn new(source: &'a str) -> Self {
            Self {
                source,
                chars: source.chars().collect(),
                pos: 0,
            }
        }

        fn parse_all(mut self) -> Result<Node, String> {
            let node = self.expr()?;
            if self.peek().is_some() {
                return Err(self.fail("unexpected trailing input"));
            }
            Ok(node)
        }

        fn fail(&self, msg: &str) -> String {
            format!("{msg} (at offset {} of \"{}\")", self.pos, self.source)
        }

        fn skip_ws(&mut self) {
            while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
                self.pos += 1;
            }
        }

        fn peek(&mut self) -> Option<char> {
            self.skip_ws();
            self.chars.get(self.pos).copied()
        }

        fn accept(&mut self, c: char) -> bool {
            if self.peek() == Some(c) {
                self.pos += 1;
                true
            } else {
                false
            }
        }

        fn expect(&mut self, c: char) -> Result<(), String> {
            if self.accept(c) {
                Ok(())
            } else {
                Err(self.fail(&format!("expected '{c}'")))
            }
        }

        fn expr(&mut self) -> Result<Node, String> {
            let mut node = self.term()?;
            while let Some(c @ ('+' | '-')) = self.peek() {
                self.pos += 1;
                let rhs = self.term()?;
                node = Node::Bin(c, Box::new(node), Box::new(rhs));
            }
            Ok(node)
        }

        fn term(&mut self) -> Result<Node, String> {
            let mut node = self.factor()?;
            while let Some(c @ ('*' | '/')) = self.peek() {
                self.pos += 1;
                let rhs = self.factor()?;
                node = Node::Bin(c, Box::new(node), Box::new(rhs));
            }
            Ok(node)
        }

        fn factor(&mut self) -> Result<Node, String> {
            match self.peek() {
                Some('-') => {
                    self.pos += 1;
                    Ok(Node::Neg(Box::new(self.factor()?)))
                }
                Some('(') => {
                    self.pos += 1;
                    let inner = self.expr()?;
                    self.expect(')')?;
                    Ok(inner)
                }
                Some(c) if c.is_ascii_digit() || c == '.' => self.number(),
                Some(c) if c.is_alphabetic() || c == '_' => self.reference(),
                None => Err(self.fail("unexpected end of expression")),
                Some(c) => Err(self.fail(&format!("unexpected character '{c}'"))),
            }
        }

        fn number(&mut self) -> Result<Node, String> {
            let start = self.pos;
            while self.pos < self.chars.len()
                && (self.chars[self.pos].is_ascii_digit() || self.chars[self.pos] == '.')
            {
                self.pos += 1;
            }
            let text: String = self.chars[start..self.pos].iter().collect();
            text.parse::<f64>()
                .map(Node::Num)
                .map_err(|_| self.fail(&format!("invalid number '{text}'")))
        }

        fn reference(&mut self) -> Result<Node, String> {
            let start = self.pos;
            while self.pos < self.chars.len() {
                let c = self.chars[self.pos];
                if c.is_alphabetic() || c.is_ascii_digit() || c == '_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            let name: String = self.chars[start..self.pos].iter().collect();
            if self.peek() != Some('(') {
                return Ok(Node::Ref(name));
            }
            self.pos += 1;
            let mut args = Vec::new();
            if self.peek() != Some(')') {
                args.push(self.expr()?);
                while self.accept(',') {
                    args.push(self.expr()?);
                }
            }
            self.expect(')')?;
            let Some(expected) = arity(&name) else {
                return Err(self.fail(&format!("unknown function '{name}'")));
            };
            if expected != args.len() {
                return Err(self.fail(&format!(
                    "function '{name}' takes {expected} argument(s), got {}",
                    args.len()
                )));
            }
            Ok(Node::Call(name, args))
        }
    }
}
