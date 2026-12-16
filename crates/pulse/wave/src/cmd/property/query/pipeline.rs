use super::{
    Expr, WaveError,
    eval::{self, Evaluator, Scalar, Scope},
};
use crate::cmd::property::expr::stdlib;

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
enum Operation {
    Map,
    Filter,
    Scan(u64),
}

#[derive(Eq, PartialEq, Hash)]
pub(super) struct Stage {
    op: Operation,
    pub(super) expr: Expr,
}

impl Stage {
    pub(super) fn lower(mut input: &Expr) -> Result<(&Expr, Vec<Self>), WaveError> {
        let original = input;
        let mut pending = Vec::new();
        while let Expr::Call(f, args) = input {
            let (op, source, body) = match (f.as_str(), args.as_slice()) {
                ("map", [source, body]) => (Operation::Map, source, body),
                ("filter", [source, body]) => (Operation::Filter, source, body),
                ("scan", [source, Expr::Const(initial), body]) => {
                    (Operation::Scan(*initial), source, body)
                }
                _ => break,
            };
            pending.push((op, body));
            input = source;
        }
        if !matches!(input, Expr::Call(f, _) if matches!(f.as_str(), "sample" | "duration")) {
            return Ok((original, Vec::new()));
        }
        let stages = pending
            .into_iter()
            .rev()
            .map(|(op, body)| {
                let scope = if matches!(op, Operation::Scan(_)) {
                    Scope::Update
                } else {
                    Scope::Item
                };
                stdlib::check_functions(body)
                    .and_then(|()| eval::validate(body, scope))
                    .map_err(WaveError::Parse)?;
                Ok(Self {
                    op,
                    expr: body.clone(),
                })
            })
            .collect::<Result<_, WaveError>>()?;
        Ok((input, stages))
    }
    pub(super) fn filters(&self) -> bool {
        matches!(self.op, Operation::Filter)
    }
    pub(super) fn label(&self) -> Option<String> {
        match self.op {
            Operation::Map => Some(format!("map({})", self.expr)),
            Operation::Scan(initial) => Some(format!("scan({initial}, {})", self.expr)),
            Operation::Filter => None,
        }
    }
}

pub(super) struct BoundStage<'a> {
    op: Operation,
    expr: Scalar<'a>,
    state: Option<u64>,
}

impl Stage {
    pub(super) fn bind<'a>(&self, engine: &mut Evaluator<'a>) -> BoundStage<'a> {
        BoundStage {
            op: self.op,
            expr: Scalar::compile(&self.expr, engine),
            state: match self.op {
                Operation::Scan(v) => Some(v),
                _ => None,
            },
        }
    }
}

impl BoundStage<'_> {
    pub(super) fn apply(&mut self, i: usize, item: Option<u64>) -> Option<Option<u64>> {
        let value = self.expr.eval(i, self.state, item);
        match self.op {
            Operation::Filter => (value.unwrap_or(0) != 0).then_some(item),
            Operation::Map => Some(value),
            Operation::Scan(_) => {
                self.state = value;
                Some(value)
            }
        }
    }
}
