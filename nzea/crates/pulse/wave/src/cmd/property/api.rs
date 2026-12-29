use super::{
    event::Bindings,
    expr::eval::{Evaluator, is_span},
    query::{Query, Row},
};
use crate::{Pulse, WaveError, cmd::hierarchy, cycle::TimeBase};
use std::ops::Range;

pub struct Scope<'a> {
    pulse: &'a mut Pulse,
    path: String,
    bindings: Bindings,
    clock: TimeBase,
    window: Option<Range<usize>>,
}

impl Pulse {
    pub fn scope(&mut self, path: &str) -> Result<Scope<'_>, WaveError> {
        self.bind_scope(path, None)
    }

    pub fn scope_as(&mut self, path: &str, module: &str) -> Result<Scope<'_>, WaveError> {
        self.bind_scope(path, Some(module))
    }

    fn bind_scope(&mut self, path: &str, module: Option<&str>) -> Result<Scope<'_>, WaveError> {
        let h = self.wav.hierarchy();
        let path = h[hierarchy::find_scope_unique(h, path)?].full_name(h);
        let mut bindings = Bindings::default();
        bindings.bind(h, &path, self.resolver.as_deref(), module)?;
        let clock = self.time_base(&path, "clock", false)?;
        Ok(Scope {
            pulse: self,
            path,
            bindings,
            window: None,
            clock,
        })
    }
}

impl Scope<'_> {
    pub fn events(mut self, definitions: &str) -> Result<Self, WaveError> {
        let outputs = self.bindings.parse("events", definitions, "")?;
        if !outputs.is_empty() {
            return Err(WaveError::Parse(
                "event definitions cannot contain emit".into(),
            ));
        }
        Ok(self)
    }

    pub fn clocked_by(mut self, scope: &str, signal: &str) -> Result<Self, WaveError> {
        self.clock = self.pulse.time_base(scope, signal, true)?;
        if let Some(range) = self.window.take() {
            return self.window(range);
        }
        Ok(self)
    }

    pub fn window(mut self, range: Range<usize>) -> Result<Self, WaveError> {
        if range.is_empty() || range.end > self.clock.len() {
            return Err(WaveError::Parse(format!(
                "invalid cycle window {range:?} for {} cycles",
                self.clock.len()
            )));
        }
        self.window = Some(range);
        Ok(self)
    }

    pub fn count(&mut self, event: &str) -> Result<usize, WaveError> {
        self.evaluate(event, |query, engine| {
            if !query.is_event() {
                return Err(WaveError::Parse(
                    "count expects an event or interval".into(),
                ));
            }
            Ok(engine.events(&query.event).count())
        })
    }

    pub fn cycles(&mut self, event: &str) -> Result<Vec<u64>, WaveError> {
        self.evaluate(event, |query, engine| {
            if !query.is_event() || is_span(&query.event) {
                return Err(WaveError::Parse(
                    "cycles expects a point event, use rows for intervals or samples".into(),
                ));
            }
            Ok(engine
                .events(&query.event)
                .iter()
                .map(|(i, _)| engine.time(i).cycle)
                .collect())
        })
    }

    pub fn rows(&mut self, expression: &str) -> Result<Vec<Row>, WaveError> {
        self.evaluate(expression, |query, engine| {
            Ok(query.evaluate(engine).rows(engine).collect())
        })
    }

    fn evaluate<T>(
        &mut self,
        expression: &str,
        run: impl FnOnce(&Query, &mut Evaluator<'_>) -> Result<T, WaveError>,
    ) -> Result<T, WaveError> {
        let query = Query::compile(expression, &self.bindings)?;
        if query.is_summary() {
            return Err(WaveError::Parse(
                "expected an event or row stream, use count(event) on the scope to count matches"
                    .into(),
            ));
        }
        let range = self.window.clone().unwrap_or(0..self.clock.len());
        if range.is_empty() {
            return Err(WaveError::Parse("empty cycle window".into()));
        }
        let mut refs = Vec::new();
        query.collect_refs(&mut refs);
        let signals = self
            .bindings
            .resolve(&mut self.pulse.wav, &self.path, refs)?;
        let mut engine = Evaluator::bind(
            range.start,
            &self.clock[range.clone()],
            &self.pulse.wav,
            &signals,
        );
        let session = &mut self.pulse.session;
        engine.cache = session.take(&self.clock, range.clone(), &signals);
        let result = run(&query, &mut engine);
        session.save(&self.clock, range, signals, engine.cache);
        result
    }
}
