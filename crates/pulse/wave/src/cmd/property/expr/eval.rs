use super::ast::{CmpOp, Expr};
#[cfg(test)]
use crate::SerdeRange;
use crate::cycle::CycleTick;
use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

remu_macro::mod_prv!(scalar);
pub(crate) use scalar::{Scalar, Scope, validate};

type Mask = Arc<Vec<bool>>;
type Spans = Arc<Vec<(usize, usize)>>;
#[cfg(test)]
type Reader<'a> = dyn Fn(&str, usize) -> Option<u64> + 'a;

#[derive(Clone)]
pub(crate) enum Column<'a> {
    Number(u64),
    #[cfg(test)]
    Raw(String, &'a Reader<'a>),
    Signal(crate::read::Cursor<'a>, &'a [(usize, u64)]),
    Bits(Mask),
    Computed(Rc<Scalar<'a>>),
    Delay(Rc<Column<'a>>, usize),
    Values(Rc<Vec<Option<u64>>>),
}
impl Column<'_> {
    pub(crate) fn get(&self, i: usize) -> Option<u64> {
        match self {
            Self::Number(v) => Some(*v),
            #[cfg(test)]
            Self::Raw(name, get) => get(name, i),
            Self::Signal(sig, cycles) => sig.number(cycles[i].0 as u32),
            Self::Computed(expr) => expr.eval(i, None, None),
            Self::Delay(x, d) => i.checked_sub(*d).and_then(|j| x.get(j)),
            Self::Bits(bits) => Some(bits[i] as u64),
            Self::Values(v) => v[i],
        }
    }
}

pub(crate) enum Events {
    Points(Mask),
    Intervals(Spans),
}
impl Events {
    pub(crate) fn iter(&self) -> impl Iterator<Item = (usize, usize)> {
        let (bits, spans): (&[bool], &[(usize, usize)]) = match self {
            Self::Points(b) => (b, &[]),
            Self::Intervals(s) => (&[], s),
        };
        bits.iter()
            .enumerate()
            .filter(|(_, v)| **v)
            .map(|(i, _)| (i, i))
            .chain(spans.iter().copied())
    }
    pub(crate) fn count(&self) -> usize {
        match self {
            Self::Points(b) => b.iter().map(|&v| v as usize).sum(),
            Self::Intervals(s) => s.len(),
        }
    }
}

enum Source<'a> {
    Wave(std::collections::BTreeMap<String, &'a wellen::Signal>),
    #[cfg(test)]
    Synthetic(&'a dyn Fn(&str, usize) -> bool, &'a Reader<'a>),
}

#[derive(Default)]
pub(crate) struct Window {
    masks: HashMap<Expr, Mask>,
    spans: HashMap<Expr, Spans>,
}
impl Window {
    pub(crate) fn fits(&self) -> bool {
        self.masks.len() + self.spans.len() <= 256
            && self.masks.values().map(|v| v.capacity()).sum::<usize>()
                + self
                    .spans
                    .values()
                    .map(|v| v.capacity() * size_of::<(usize, usize)>())
                    .sum::<usize>()
                <= 16 * 1024 * 1024
    }
}

pub(crate) struct Evaluator<'a> {
    cycles: &'a [(usize, u64)],
    offset: usize,
    source: Source<'a>,
    pub(crate) cache: Window,
    numeric: HashMap<Expr, Column<'a>>,
}

pub(crate) fn is_span(expr: &Expr) -> bool {
    match expr {
        Expr::Interval(..) => true,
        Expr::Call(name, _) if name == "pair" => true,
        Expr::Call(name, args) if name == "filter" => is_span(&args[0]),
        _ => false,
    }
}

impl<'a> Evaluator<'a> {
    pub(crate) fn bind(
        offset: usize,
        cycles: &'a [(usize, u64)],
        wave: &'a wellen::simple::Waveform,
        refs: &std::collections::BTreeMap<String, wellen::SignalRef>,
    ) -> Self {
        let signals = refs
            .iter()
            .map(|(name, id)| (name.clone(), wave.get_signal(*id).expect("resolved signal")))
            .collect();
        Self::new(offset, cycles, Source::Wave(signals))
    }
    fn new(offset: usize, cycles: &'a [(usize, u64)], source: Source<'a>) -> Self {
        Self {
            cycles,
            offset,
            source,
            cache: Window::default(),
            numeric: HashMap::new(),
        }
    }
    pub(crate) fn time(&self, i: usize) -> CycleTick {
        CycleTick {
            cycle: (self.offset + i) as u64,
            tick: self.cycles[i].1,
        }
    }
    pub(crate) fn events(&mut self, e: &Expr) -> Events {
        if is_span(e) {
            Events::Intervals(self.intervals(e))
        } else {
            Events::Points(self.mask(e))
        }
    }
    fn intervals(&mut self, e: &Expr) -> Spans {
        if let Some(s) = self.cache.spans.get(e) {
            return s.clone();
        }
        let spans = match e {
            Expr::Interval(a, b) => self.pair(a, b, &[]),
            Expr::Call(f, args) if f == "pair" => self.pair(&args[0], &args[1], &args[2..]),
            Expr::Call(_, args) => {
                let keep = self.mask(&args[1]);
                self.intervals(&args[0])
                    .iter()
                    .copied()
                    .filter(|&(i, _)| keep[i])
                    .collect()
            }
            _ => unreachable!(),
        };
        let spans = Arc::new(spans);
        self.cache.spans.insert(e.clone(), spans.clone());
        spans
    }
    fn pair(&mut self, a: &Expr, b: &Expr, keys: &[Expr]) -> Vec<(usize, usize)> {
        let from = self.mask(a);
        let to = self.mask(b);
        let mut keys = keys.iter();
        let start = keys.next().map_or(Column::Number(0), |e| self.column(e));
        let end = keys.next().map_or(Column::Number(0), |e| self.column(e));
        let clear = keys.next().map(|e| self.mask(e));
        let mut open = HashMap::<u64, (usize, VecDeque<usize>)>::new();
        let mut spans = Vec::new();
        for i in 0..from.len() {
            if clear.as_ref().is_some_and(|v| v[i]) {
                open.clear();
                continue;
            }
            if from[i]
                && let Some(key) = start.get(i)
            {
                open.entry(key)
                    .and_modify(|(_, tail)| tail.push_back(i))
                    .or_insert_with(|| (i, VecDeque::new()));
            }
            if to[i]
                && let Some(key) = end.get(i)
                && let std::collections::hash_map::Entry::Occupied(mut entry) = open.entry(key)
            {
                let (head, tail) = entry.get_mut();
                spans.push((*head, i));
                if let Some(next) = tail.pop_front() {
                    *head = next;
                } else {
                    entry.remove();
                }
            }
        }
        spans
    }
    pub(crate) fn column(&mut self, e: &Expr) -> Column<'a> {
        match e {
            Expr::Const(v) => return Column::Number(*v),
            Expr::Signal(s) => {
                return match &self.source {
                    Source::Wave(signals) => {
                        Column::Signal(crate::read::Cursor::new(signals[s]), self.cycles)
                    }
                    #[cfg(test)]
                    Source::Synthetic(_, get) => Column::Raw(s.clone(), *get),
                };
            }
            _ => {}
        }
        if let Some(col) = self.numeric.get(e) {
            return col.clone();
        }
        let n = self.cycles.len();
        let col = match e {
            Expr::Call(f, args) if f == "scan" => {
                let input = self.column(&args[0]);
                let mut state = Some(constant(&args[1]));
                let update = Scalar::compile(&args[2], self);
                Column::Values(Rc::new(
                    (0..n)
                        .map(|i| {
                            state = update.eval(i, state, input.get(i));
                            state
                        })
                        .collect(),
                ))
            }
            Expr::Call(f, args) if f == "delay" => {
                Column::Delay(Rc::new(self.column(&args[0])), constant(&args[1]) as usize)
            }
            Expr::Call(f, args) if f == "window_sum" => {
                let x = self.column(&args[0]);
                let (before, after) = (constant(&args[1]) as usize, constant(&args[2]) as usize);
                let (mut lo, mut hi, mut sum, mut unknown) = (0, 0, 0u64, 0usize);
                Column::Values(Rc::new(
                    (0..n)
                        .map(|i| {
                            while hi < n && hi <= i.saturating_add(after) {
                                if let Some(v) = x.get(hi) {
                                    sum = sum.wrapping_add(v);
                                } else {
                                    unknown += 1;
                                }
                                hi += 1;
                            }
                            while lo < i.saturating_sub(before) {
                                if let Some(v) = x.get(lo) {
                                    sum = sum.wrapping_sub(v);
                                } else {
                                    unknown -= 1;
                                }
                                lo += 1;
                            }
                            (unknown == 0).then_some(sum)
                        })
                        .collect(),
                ))
            }
            Expr::Call(f, _) if scalar::numeric(f) => {
                Column::Computed(Rc::new(Scalar::compile(e, self)))
            }
            _ => return Column::Bits(self.mask(e)),
        };
        self.numeric.insert(e.clone(), col.clone());
        col
    }
    fn mask(&mut self, e: &Expr) -> Mask {
        if let Some(m) = self.cache.masks.get(e) {
            return m.clone();
        }
        let n = self.cycles.len();
        let bits = match e {
            Expr::Const(v) => vec![*v != 0; n],
            Expr::Signal(s) => match &self.source {
                Source::Wave(signals) => crate::read::bits(signals[s], self.cycles),
                #[cfg(test)]
                Source::Synthetic(bit, _) => (0..n).map(|i| bit(s, i)).collect(),
            },
            Expr::Not(a) => self.mask(a).iter().map(|v| !*v).collect(),
            Expr::And(a, b)
            | Expr::Implication(a, b)
            | Expr::Or(a, b)
            | Expr::FirstAfter(a, b)
            | Expr::Overlapping(a, b)
            | Expr::FixedDelay(a, _, b)
            | Expr::Window(a, _, _, b) => {
                let x = self.mask(a);
                let y = self.mask(b);
                match e {
                    Expr::Or(..) => (0..n).map(|i| x[i] || y[i]).collect(),
                    Expr::FirstAfter(..) | Expr::Overlapping(..) => {
                        let mut pending = 0;
                        (0..n)
                            .map(|i| {
                                pending += x[i] as usize;
                                let matched = pending > 0 && y[i];
                                if matched && matches!(e, Expr::FirstAfter(..)) {
                                    pending -= 1;
                                }
                                matched
                            })
                            .collect()
                    }
                    Expr::FixedDelay(_, d, _) => (0..n)
                        .map(|i| y[i] && i.checked_sub(*d as usize).is_some_and(|j| x[j]))
                        .collect(),
                    Expr::Window(_, before, after, _) => {
                        let mut j = 0;
                        (0..n)
                            .map(|i| {
                                if !x[i] {
                                    return false;
                                }
                                j = j.max(i.saturating_sub(*before as usize));
                                while j < n && !y[j] {
                                    j += 1;
                                }
                                j < n && j <= i.saturating_add(*after as usize)
                            })
                            .collect()
                    }
                    _ => (0..n).map(|i| x[i] && y[i]).collect(),
                }
            }
            Expr::Repeat(a, count) => {
                let mut run = 0;
                self.mask(a)
                    .iter()
                    .map(|&v| {
                        run = if v { run + 1 } else { 0 };
                        run >= *count as usize
                    })
                    .collect()
            }
            Expr::Sequence(steps) => {
                let mut delay = 0usize;
                let mut out = vec![true; n];
                for step in steps.iter().rev() {
                    let bits = self.mask(&step.expr);
                    for (i, v) in out.iter_mut().enumerate() {
                        *v &= i >= delay && bits[i - delay];
                    }
                    delay = delay.saturating_add(step.delay as usize);
                }
                out
            }
            Expr::Cmp(a, op, b) => {
                let x = self.column(a);
                let y = self.column(b);
                (0..n)
                    .map(|i| {
                        x.get(i)
                            .zip(y.get(i))
                            .is_some_and(|(a, b)| apply_cmp(*op, a, b))
                    })
                    .collect()
            }
            _ if is_span(e) => {
                let mut out = vec![false; n];
                for &(_, i) in self.intervals(e).iter() {
                    out[i] = true;
                }
                out
            }
            Expr::Call(f, args) if f == "starts" || f == "ends" => {
                let mut out = vec![false; n];
                for (a, b) in self.events(&args[0]).iter() {
                    out[if f == "starts" { a } else { b }] = true;
                }
                out
            }
            Expr::Call(f, args) if f == "filter" => {
                let x = self.mask(&args[0]);
                let y = self.mask(&args[1]);
                (0..n).map(|i| x[i] && y[i]).collect()
            }
            Expr::Call(f, args) if f == "change" || f == "is_x" => {
                let col = self.column(&args[0]);
                let mut prev = None;
                (0..n)
                    .map(|i| {
                        let v = col.get(i);
                        let hit = if f == "change" {
                            prev.zip(v).is_some_and(|(a, b)| a != b)
                        } else {
                            v.is_none()
                        };
                        prev = v;
                        hit
                    })
                    .collect()
            }
            Expr::Call(..) => {
                let x = self.column(e);
                (0..n).map(|i| x.get(i).is_some_and(|v| v != 0)).collect()
            }
            Expr::Interval(..) => unreachable!(),
        };
        let bits = Arc::new(bits);
        self.cache.masks.insert(e.clone(), bits.clone());
        bits
    }
}

fn constant(e: &Expr) -> u64 {
    let Expr::Const(v) = e else { unreachable!() };
    *v
}

#[cfg(test)]
fn eval_temporal(
    ast: &Expr,
    cycles: &[(usize, u64)],
    bit: &dyn Fn(&str, usize) -> bool,
    value: &dyn Fn(&str, usize) -> Option<u64>,
) -> Vec<SerdeRange<u64>> {
    Evaluator::new(0, cycles, Source::Synthetic(bit, value))
        .events(ast)
        .iter()
        .map(|(a, b)| SerdeRange(cycles[a].1..=cycles[b].1))
        .collect()
}

#[cfg(test)]
fn values<'a>(
    e: &Expr,
    cycles: &'a [(usize, u64)],
    bit: &'a dyn Fn(&str, usize) -> bool,
    value: &'a Reader<'a>,
) -> impl Fn(usize) -> Option<u64> {
    let col = Evaluator::new(0, cycles, Source::Synthetic(bit, value)).column(e);
    move |i| col.get(i)
}

fn apply_cmp(op: CmpOp, a: u64, b: u64) -> bool {
    match op {
        CmpOp::Eq => a == b,
        CmpOp::Ne => a != b,
        CmpOp::Lt => a < b,
        CmpOp::Le => a <= b,
        CmpOp::Gt => a > b,
        CmpOp::Ge => a >= b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmd::property::expr::stdlib;

    /// Full pipeline: parse → desugar → evaluate against a synthetic signal.
    /// Cycle `i` has timestamp `100*i`.
    fn eval_expr(expr: &str, sig: &[bool]) -> Vec<SerdeRange<u64>> {
        eval_expr_multi(expr, &[("a", sig)])
    }

    fn eval_expr_multi(expr: &str, sigs: &[(&str, &[bool])]) -> Vec<SerdeRange<u64>> {
        let ast = super::super::parser::parse(expr).expect("parse");
        let ast = stdlib::desugar(&ast);
        stdlib::check_functions(&ast).expect("check");
        let len = sigs.first().map_or(0, |(_, v)| v.len());
        let cycles: Vec<(usize, u64)> = (0..len).map(|i| (i, 100 * i as u64)).collect();
        let read_signal = |name: &str, ci: usize| -> bool {
            sigs.iter()
                .find(|(n, _)| *n == name)
                .is_some_and(|(_, v)| v[ci])
        };
        let read_value = |name: &str, ci: usize| -> Option<u64> {
            sigs.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v[ci] as u64)
        };
        eval_temporal(&ast, &cycles, &read_signal, &read_value)
    }

    fn ticks(ranges: &[SerdeRange<u64>]) -> Vec<u64> {
        ranges.iter().map(|r| *r.0.start()).collect()
    }

    #[test]
    fn shared_subexpressions_are_read_once_per_window() {
        let reads = std::cell::Cell::new(0);
        let cycles: Vec<_> = (0..8).map(|i| (i, i as u64)).collect();
        let bit = |_: &str, i: usize| {
            reads.set(reads.get() + 1);
            i.is_multiple_of(2)
        };
        let mut engine = Evaluator::new(0, &cycles, Source::Synthetic(&bit, &|_, _| None));
        for text in ["a ~~ !a", "ends(a ~~ !a)", "starts(a ~~ !a)", "a && a"] {
            let ast = crate::cmd::engine::compile(text, &Default::default(), "").unwrap();
            assert_eq!(engine.events(&ast).count(), 4);
        }
        assert_eq!(reads.get(), cycles.len());
        assert_eq!(engine.cache.spans.len(), 1);
    }

    #[test]
    fn sparse_arithmetic_only_reads_requested_cycles() {
        let cycles: Vec<_> = (0..128).map(|i| (i, i as u64)).collect();
        let reads = std::cell::Cell::new(0);
        let get = |_: &str, i: usize| {
            reads.set(reads.get() + 1);
            Some(i as u64)
        };
        let mut engine = Evaluator::new(0, &cycles, Source::Synthetic(&|_, _| false, &get));
        let expr = crate::cmd::engine::compile("delay(x + 1, 2)", &Default::default(), "").unwrap();
        let column = engine.column(&expr);
        assert_eq!(column.get(0), None);
        assert_eq!(column.get(100), Some(99));
        assert_eq!(column.get(5), Some(4));
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn pairing_is_fifo_per_key_and_clears_before_new_work() {
        let cycles: Vec<_> = (0..9).map(|i| (i, i as u64)).collect();
        let bit = |name: &str, i: usize| match name {
            "req" => matches!(i, 0 | 1 | 3 | 4 | 6 | 7 | 8),
            "rsp" => matches!(i, 1 | 2 | 4 | 5 | 6 | 7 | 8),
            "flush" => i == 4,
            _ => panic!("{name}"),
        };
        let key = |_: &str, i: usize| if i == 7 { None } else { Some(3) };
        let tx = "pair(req,rsp,a,b,flush)";
        let run = |expr: &str| {
            let ast = crate::cmd::engine::compile(expr, &Default::default(), "").unwrap();
            eval_temporal(&ast, &cycles, &bit, &key)
                .into_iter()
                .map(|r| r.0.into_inner())
                .collect::<Vec<_>>()
        };
        assert_eq!(run(tx), [(0, 1), (1, 2), (6, 6), (8, 8)]);
        assert_eq!(
            run(&format!("unpaired_starts(req,{tx})")),
            [(3, 3), (4, 4), (7, 7)]
        );
        assert_eq!(
            run(&format!("unpaired_ends(rsp,{tx})")),
            [(4, 4), (5, 5), (7, 7)]
        );
    }

    #[test]
    fn rise_edges() {
        // a = F T T F T → rising edges at ci=1 and ci=4.
        let out = eval_expr("rise(a)", &[false, true, true, false, true]);
        assert_eq!(ticks(&out), vec![100, 400]);
    }

    #[test]
    fn fall_edges() {
        // a = T T F T F → falling edges at ci=2 and ci=4.
        let out = eval_expr("fall(a)", &[true, true, false, true, false]);
        assert_eq!(ticks(&out), vec![200, 400]);
    }

    #[test]
    fn stable_cycles() {
        // a = T T F F → same as predecessor at ci=1 and ci=3.
        let out = eval_expr("stable(a)", &[true, true, false, false]);
        assert_eq!(ticks(&out), vec![100, 300]);
    }

    #[test]
    fn edges_compose_with_boolean_logic() {
        // rise(a) || fall(a) fires on every change.
        let out = eval_expr("rise(a) || fall(a)", &[true, false, true, true]);
        assert_eq!(ticks(&out), vec![100, 200]);
    }

    #[test]
    fn is_x_reports_unknown_cycles() {
        // a = [0, X, 1, X] → unknown at ci=1 and ci=3. Value-level read: for
        // named signals the read_value closure returns None exactly where the
        // sample is unknown.
        let ast = super::super::parser::parse("is_x(a)").expect("parse");
        let ast = stdlib::desugar(&ast);
        stdlib::check_functions(&ast).expect("check");
        let cycles: Vec<(usize, u64)> = (0..4).map(|i| (i, 100 * i as u64)).collect();
        let read_signal = |name: &str, ci: usize| -> bool { name == "a" && matches!(ci, 2) };
        let read_value = |name: &str, ci: usize| -> Option<u64> {
            if name != "a" {
                return None;
            }
            match ci {
                1 | 3 => None, // X
                2 => Some(1),
                _ => Some(0),
            }
        };
        let out = eval_temporal(&ast, &cycles, &read_signal, &read_value);
        assert_eq!(ticks(&out), vec![100, 300]);
    }

    #[test]
    fn is_x_of_composite_is_never_true() {
        let out = eval_expr_multi(
            "is_x(a && b)",
            &[("a", &[true, false]), ("b", &[false, true])],
        );
        assert!(out.is_empty());
    }

    #[test]
    fn is_x_composes_with_temporal_operators() {
        // X on a, then b in the same or next cycle: `is_x(a) ->1 b` fires on
        // the b cycle that follows an X cycle.
        // a = [0, X, 0], b = [0, 0, 1] → b at ci=2 follows X at ci=1.
        let ast = super::super::parser::parse("is_x(a) ->1 b").expect("parse");
        let ast = stdlib::desugar(&ast);
        stdlib::check_functions(&ast).expect("check");
        let cycles: Vec<(usize, u64)> = (0..3).map(|i| (i, 100 * i as u64)).collect();
        let read_signal = |name: &str, ci: usize| -> bool {
            name == "a" && matches!(ci, 1) || name == "b" && ci == 2
        };
        let read_value = |name: &str, ci: usize| -> Option<u64> {
            match (name, ci) {
                ("a", 1) => None, // X
                ("b", 2) => Some(1),
                _ => Some(0),
            }
        };
        let out = eval_temporal(&ast, &cycles, &read_signal, &read_value);
        assert_eq!(ticks(&out), vec![200]);
    }

    #[test]
    fn window_past_side() {
        // a at ci=2; b at ci=0 (2 before) and ci=1 (1 before).
        // a 2--0 b: window [0, 2] → both b hits match a's cycle 2.
        let a = [false, false, true, false];
        let b = [true, true, false, false];
        let out = eval_expr_multi("a 2--0 b", &[("a", &a), ("b", &b)]);
        assert_eq!(ticks(&out), vec![200]);
    }

    #[test]
    fn window_future_side() {
        // a at ci=1; b at ci=2 (1 after) and ci=4 (3 after).
        // a 0--3 b: window [1, 4] → both b hits match a's cycle 1.
        let a = [false, true, false, false, false];
        let b = [false, false, true, false, true];
        let out = eval_expr_multi("a 0--3 b", &[("a", &a), ("b", &b)]);
        assert_eq!(ticks(&out), vec![100]);
    }

    #[test]
    fn window_both_sides_bounds() {
        // a at ci=2; b at ci=0 (2 before), ci=4 (2 after), ci=5 (3 after).
        // a 2--2 b: window [0, 4] → b at 0 and 4 hit, b at 5 misses.
        let a = [false, false, true, false, false, false];
        let b = [true, false, false, false, true, true];
        let out = eval_expr_multi("a 2--2 b", &[("a", &a), ("b", &b)]);
        assert_eq!(ticks(&out), vec![200]);

        // a 2--1 b: window [0, 3] → b at 0 hits, b at 4/5 miss.
        let out = eval_expr_multi("a 2--1 b", &[("a", &a), ("b", &b)]);
        assert_eq!(ticks(&out), vec![200]);
    }

    #[test]
    fn window_future_clamped_at_trace_end() {
        // a at the last cycle with m > 0: the window must not run past the
        // trace end (no panic, no match beyond it).
        let a = [false, false, true];
        let b = [false, false, false];
        let out = eval_expr_multi("a 5--5 b", &[("a", &a), ("b", &b)]);
        assert!(out.is_empty());

        // Same shape but b inside the clamped window: b at ci=2 == a's cycle.
        let b = [false, false, true];
        let out = eval_expr_multi("a 5--5 b", &[("a", &a), ("b", &b)]);
        assert_eq!(ticks(&out), vec![200]);
    }

    #[test]
    fn eval_value_signal_constant_and_compare() {
        let ast = super::super::parser::parse("a == 5").expect("parse");
        let ast = stdlib::desugar(&ast);
        let cycles: Vec<(usize, u64)> = (0..2).map(|i| (i, 100 * i as u64)).collect();
        let read_signal = |_: &str, _: usize| false;
        let read_value = |name: &str, ci: usize| -> Option<u64> {
            if name == "a" {
                Some(if ci == 0 { 5 } else { 6 })
            } else {
                None
            }
        };
        assert_eq!(
            super::values(&ast, &cycles, &read_signal, &read_value)(0),
            Some(1)
        );
        assert_eq!(
            super::values(&ast, &cycles, &read_signal, &read_value)(1),
            Some(0)
        );

        let ast = super::super::parser::parse("a").expect("parse");
        assert_eq!(
            super::values(&ast, &cycles, &read_signal, &read_value)(0),
            Some(5)
        );
        // Unknown signal value (X) → None.
        let read_value_x = |name: &str, ci: usize| -> Option<u64> {
            if name == "a" && ci == 0 {
                None
            } else {
                Some(0)
            }
        };
        assert_eq!(
            super::values(&ast, &cycles, &read_signal, &read_value_x)(0),
            None
        );
    }
}
