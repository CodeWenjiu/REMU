use super::{
    event,
    expr::{ast::Expr, eval, parser},
};
use crate::{WaveError, cmd::engine::compile_event, cycle::CycleTick};
use serde::Serialize;

remu_macro::mod_prv!(aggregate, pipeline, plan);
use aggregate::Reduction;
use pipeline::{BoundStage, Stage};
pub(crate) use plan::Plan;

pub(crate) struct Query {
    pub name: String,
    pub event: Expr,
    projection: Projection,
    stages: Vec<Stage>,
    group: Option<Field>,
    reduction: Option<Reduction>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    pub from: CycleTick,
    pub to: CycleTick,
    pub values: Vec<Option<u64>>,
}

#[derive(Eq, PartialEq, Hash)]
enum Projection {
    Events,
    Duration,
    Fields(Vec<Field>),
}

#[derive(Eq, PartialEq, Hash)]
struct Field {
    expr: Expr,
    at_end: bool,
}
impl Field {
    fn compile(expr: &Expr) -> Result<Self, WaveError> {
        if let Expr::Call(name, args) = expr
            && name == "at_end"
        {
            let [expr] = args.as_slice() else {
                return Err(WaveError::Parse("expected at_end(field)".into()));
            };
            return Ok(Self {
                expr: compile_event(expr)?,
                at_end: true,
            });
        }
        Ok(Self {
            expr: compile_event(expr)?,
            at_end: false,
        })
    }
    fn label(&self) -> String {
        if self.at_end {
            format!("at_end({})", self.expr)
        } else {
            self.expr.to_string()
        }
    }
}

impl Query {
    pub(crate) fn compile(name: &str, defs: &event::Bindings) -> Result<Self, WaveError> {
        Self::lower(name, &defs.expand(&parser::parse(name)?, "")?)
    }
    fn lower(name: &str, ast: &Expr) -> Result<Self, WaveError> {
        let (reduction, mut input) = Reduction::parse(ast)?;
        let mut group = None;
        if let Expr::Call(f, args) = input
            && f == "group_by"
        {
            let [rows, key] = args.as_slice() else {
                return Err(WaveError::Parse("expected group_by(rows, key)".into()));
            };
            if reduction.is_none() {
                return Err(WaveError::Parse(
                    "group_by requires an outer reduction".into(),
                ));
            }
            group = Some(Field::compile(key)?);
            input = rows;
        }
        let (input, stages) = Stage::lower(input)?;
        let (event, projection) = match input {
            Expr::Call(f, args) if f == "sample" => {
                if args.len() < 2 {
                    return Err(WaveError::Parse(
                        "expected sample(event, field, ...)".into(),
                    ));
                }
                (
                    compile_event(&args[0])?,
                    Projection::Fields(
                        args[1..]
                            .iter()
                            .map(Field::compile)
                            .collect::<Result<Vec<_>, _>>()?,
                    ),
                )
            }
            Expr::Call(f, args) if f == "duration" => {
                let [span] = args.as_slice() else {
                    return Err(WaveError::Parse("expected duration(span)".into()));
                };
                let span = compile_event(span)?;
                if !eval::is_span(&span) {
                    return Err(WaveError::Parse(
                        "duration requires a ~~ or pair(...) interval".into(),
                    ));
                }
                (span, Projection::Duration)
            }
            _ => (compile_event(input)?, Projection::Events),
        };
        if (!stages.is_empty()
            || reduction
                .as_ref()
                .is_some_and(|op| !matches!(op, Reduction::Count)))
            && !matches!(&projection, Projection::Duration)
            && !matches!(&projection, Projection::Fields(fs) if fs.len() == 1)
        {
            return Err(WaveError::Parse(
                "row transforms and numeric reductions require duration(...) or a single sample field".into(),
            ));
        }
        Ok(Self {
            name: name.into(),
            event,
            projection,
            stages,
            group,
            reduction,
        })
    }

    pub(crate) fn is_event(&self) -> bool {
        matches!(self.projection, Projection::Events) && !self.is_summary()
    }
    pub(crate) fn is_summary(&self) -> bool {
        self.reduction.is_some()
    }
    fn fields(&self) -> &[Field] {
        if let Projection::Fields(fields) = &self.projection {
            fields
        } else {
            &[]
        }
    }
    pub(crate) fn labels(&self) -> Vec<String> {
        if let Some(label) = self.stages.iter().rev().find_map(Stage::label) {
            return vec![label];
        }
        if matches!(self.projection, Projection::Duration) {
            vec!["duration".into()]
        } else {
            self.fields().iter().map(Field::label).collect()
        }
    }
    fn prune(&mut self) {
        if matches!(self.reduction, Some(Reduction::Count)) {
            let needed = self
                .stages
                .iter()
                .rposition(Stage::filters)
                .map_or(0, |i| i + 1);
            self.stages.truncate(needed);
            if needed == 0 {
                self.projection = Projection::Events;
            }
        }
    }
    pub(crate) fn collect_refs(&self, refs: &mut Vec<String>) {
        event::collect_signal_refs(&self.event, refs);
        for stage in &self.stages {
            event::collect_signal_refs(&stage.expr, refs);
        }
        for f in self.fields().iter().chain(&self.group) {
            event::collect_signal_refs(&f.expr, refs);
        }
    }
    fn project<'a>(&self, engine: &mut eval::Evaluator<'a>) -> Projector<'a> {
        Projector {
            fields: self.fields().iter().map(|f| f.bind(engine)).collect(),
            duration: matches!(self.projection, Projection::Duration),
        }
    }
    pub(crate) fn evaluate<'a>(&self, engine: &mut eval::Evaluator<'a>) -> Stream<'a> {
        Stream {
            events: engine.events(&self.event),
            projection: self.project(engine),
            stages: self.stages.iter().map(|s| s.bind(engine)).collect(),
        }
    }
}

struct BoundField<'a> {
    at_end: bool,
    column: eval::Column<'a>,
}
impl Field {
    fn bind<'a>(&self, engine: &mut eval::Evaluator<'a>) -> BoundField<'a> {
        BoundField {
            at_end: self.at_end,
            column: engine.column(&self.expr),
        }
    }
}
impl BoundField<'_> {
    fn get(&self, a: usize, b: usize) -> Option<u64> {
        self.column.get(if self.at_end { b } else { a })
    }
}
pub(crate) struct Stream<'a> {
    events: eval::Events,
    projection: Projector<'a>,
    stages: Vec<BoundStage<'a>>,
}
struct Projector<'a> {
    fields: Vec<BoundField<'a>>,
    duration: bool,
}
impl Projector<'_> {
    fn value(&self, a: usize, b: usize) -> Option<u64> {
        if self.duration {
            Some((b - a) as u64)
        } else {
            self.fields.first().and_then(|f| f.get(a, b))
        }
    }
    fn row(&self, engine: &eval::Evaluator, a: usize, b: usize, value: Option<u64>) -> Row {
        let mut values = Vec::with_capacity(self.fields.len() + self.duration as usize);
        if self.duration || !self.fields.is_empty() {
            values.push(value);
        }
        values.extend(self.fields.iter().skip(1).map(|field| field.get(a, b)));
        Row {
            from: engine.time(a),
            to: engine.time(b),
            values,
        }
    }
}
impl Stream<'_> {
    pub(crate) fn rows(&mut self, engine: &eval::Evaluator) -> impl Iterator<Item = Row> {
        let stages = &mut self.stages;
        let projection = &self.projection;
        self.events.iter().filter_map(move |(a, b)| {
            let value = stages
                .iter_mut()
                .try_fold(projection.value(a, b), |v, s| s.apply(a, v))?;
            Some(projection.row(engine, a, b, value))
        })
    }
}

#[derive(Serialize)]
pub(crate) struct Report {
    pub from: usize,
    pub to: usize,
    pub results: Vec<serde_json::Value>,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for result in &self.results {
            write!(
                f,
                "{} ({} matches)",
                result["expr"].as_str().unwrap_or_default(),
                result["count"]
            )?;
            if let Some(rows) = result["rows"].as_array() {
                writeln!(f, "  {}", result["fields"])?;
                for row in rows {
                    writeln!(
                        f,
                        "  {}..{}  {}",
                        row["from"]["cycle"], row["to"]["cycle"], row["values"]
                    )?;
                }
            } else if let Some(groups) = result["groups"].as_array() {
                writeln!(f)?;
                for g in groups {
                    writeln!(f, "  {}  {}", g["key"], g["value"])?;
                }
            } else {
                writeln!(f, "  {}", result["value"])?;
            }
        }
        Ok(())
    }
}
