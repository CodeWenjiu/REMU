use super::{CmpOp, Column, Evaluator, Expr, apply_cmp};
use crate::cmd::property::expr::walk;

pub(super) fn numeric(f: &str) -> bool {
    matches!(f, "add" | "sub" | "mul" | "div" | "rem" | "select")
}

#[derive(Clone, Copy)]
pub(crate) enum Scope {
    Signal,
    Item,
    Update,
}

pub(crate) fn validate(e: &Expr, scope: Scope) -> Result<(), String> {
    match e {
        Expr::Call(f, _) if f == "state" => {
            return if matches!(scope, Scope::Update) {
                Ok(())
            } else {
                Err("state() requires a scan update".into())
            };
        }
        Expr::Call(f, _) if f == "item" => {
            return if matches!(scope, Scope::Signal) {
                Err("item() requires a row or scan update".into())
            } else {
                Ok(())
            };
        }
        Expr::Call(f, args) if f == "scan" => {
            validate(&args[0], Scope::Signal)?;
            return validate(&args[2], Scope::Update);
        }
        _ => {}
    }
    let inner = match e {
        Expr::Call(f, _) if numeric(f) || f == "is_x" => scope,
        Expr::And(..) | Expr::Or(..) | Expr::Not(..) | Expr::Cmp(..) => scope,
        _ => Scope::Signal,
    };
    walk::children(e, &mut |child| validate(child, inner))
}

type Number = Option<u64>;
type Binary = fn(u64, u64) -> Number;

pub(crate) enum Scalar<'a> {
    State,
    Item,
    Input(Column<'a>),
    Select(Box<Self>, Box<Self>, Box<Self>),
    Arithmetic(Binary, Box<Self>, Box<Self>),
    Compare(CmpOp, Box<Self>, Box<Self>),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    Not(Box<Self>),
    Unknown(Box<Self>),
}

impl<'a> Scalar<'a> {
    pub(crate) fn compile(e: &Expr, engine: &mut Evaluator<'a>) -> Self {
        Self::operand(e, engine, false)
    }
    fn operand(e: &Expr, engine: &mut Evaluator<'a>, boolean: bool) -> Self {
        if boolean && matches!(e, Expr::Signal(_)) {
            return Self::Input(Column::Bits(engine.mask(e)));
        }
        let mut child = |v: &Expr, b| Box::new(Self::operand(v, engine, b));
        match e {
            Expr::Call(f, _) if f == "state" => Self::State,
            Expr::Call(f, _) if f == "item" => Self::Item,
            Expr::Call(f, args) if f == "select" => Self::Select(
                child(&args[0], true),
                child(&args[1], false),
                child(&args[2], false),
            ),
            Expr::Call(f, args) if numeric(f) => {
                let op: Binary = match f.as_str() {
                    "add" => |a, b| Some(a.wrapping_add(b)),
                    "sub" => |a, b| Some(a.wrapping_sub(b)),
                    "mul" => |a, b| Some(a.wrapping_mul(b)),
                    "div" => u64::checked_div,
                    "rem" => u64::checked_rem,
                    _ => unreachable!(),
                };
                Self::Arithmetic(op, child(&args[0], false), child(&args[1], false))
            }
            Expr::Call(f, args) if f == "is_x" => Self::Unknown(child(&args[0], false)),
            Expr::Cmp(a, op, b) => Self::Compare(*op, child(a, false), child(b, false)),
            Expr::And(a, b) => Self::And(child(a, true), child(b, true)),
            Expr::Or(a, b) => Self::Or(child(a, true), child(b, true)),
            Expr::Not(a) => Self::Not(child(a, true)),
            _ => Self::Input(engine.column(e)),
        }
    }
    pub(crate) fn eval(&self, i: usize, state: Number, item: Number) -> Number {
        let get = |x: &Self| x.eval(i, state, item);
        let test = |x: &Self| get(x).is_some_and(|v| v != 0);
        match self {
            Self::State => state,
            Self::Item => item,
            Self::Input(col) => col.get(i),
            Self::Select(c, a, b) => get(if test(c) { a } else { b }),
            Self::Arithmetic(op, a, b) => op(get(a)?, get(b)?),
            Self::Compare(op, a, b) => Some(
                get(a)
                    .zip(get(b))
                    .is_some_and(|(x, y)| apply_cmp(*op, x, y)) as u64,
            ),
            Self::And(a, b) => Some((test(a) && test(b)) as u64),
            Self::Or(a, b) => Some((test(a) || test(b)) as u64),
            Self::Not(a) => Some((!test(a)) as u64),
            Self::Unknown(a) => Some(get(a).is_none() as u64),
        }
    }
}
