//! Generic AST traversal for event expressions: normalization, stdlib
//! desugaring, function validation and signal collection all share the same
//! node skeleton, so a pass only states what it does *to a node*.

use super::ast::{Expr, SequenceStep};

pub(crate) fn transform(
    expr: &Expr,
    f: &mut dyn FnMut(Expr) -> Result<Expr, String>,
) -> Result<Expr, String> {
    let boxed =
        |a: &Expr, f: &mut dyn FnMut(Expr) -> Result<Expr, String>| transform(a, f).map(Box::new);
    let mapped = match expr {
        Expr::And(a, b) => Expr::And(boxed(a, f)?, boxed(b, f)?),
        Expr::Or(a, b) => Expr::Or(boxed(a, f)?, boxed(b, f)?),
        Expr::Not(a) => Expr::Not(boxed(a, f)?),
        Expr::Signal(_) | Expr::Const(_) => expr.clone(),
        Expr::Repeat(a, n) => Expr::Repeat(boxed(a, f)?, *n),
        Expr::FirstAfter(a, b) => Expr::FirstAfter(boxed(a, f)?, boxed(b, f)?),
        Expr::FixedDelay(a, n, b) => Expr::FixedDelay(boxed(a, f)?, *n, boxed(b, f)?),
        Expr::Window(a, n, m, b) => Expr::Window(boxed(a, f)?, *n, *m, boxed(b, f)?),
        Expr::Overlapping(a, b) => Expr::Overlapping(boxed(a, f)?, boxed(b, f)?),
        Expr::Interval(a, b) => Expr::Interval(boxed(a, f)?, boxed(b, f)?),
        Expr::Implication(a, b) => Expr::Implication(boxed(a, f)?, boxed(b, f)?),
        Expr::Cmp(a, op, b) => Expr::Cmp(boxed(a, f)?, *op, boxed(b, f)?),
        Expr::Call(name, args) => Expr::Call(
            name.clone(),
            args.iter()
                .map(|a| transform(a, f))
                .collect::<Result<_, _>>()?,
        ),
        Expr::Sequence(steps) => Expr::Sequence(
            steps
                .iter()
                .map(|s| {
                    Ok(SequenceStep {
                        expr: boxed(&s.expr, f)?,
                        delay: s.delay,
                    })
                })
                .collect::<Result<_, String>>()?,
        ),
    };
    f(mapped)
}

/// Pre-order visit: `f` is applied to every node before its children and may
/// reject the tree by returning an error.
pub(crate) fn visit(
    expr: &Expr,
    f: &mut dyn FnMut(&Expr) -> Result<(), String>,
) -> Result<(), String> {
    f(expr)?;
    children(expr, &mut |child| visit(child, f))
}

pub(crate) fn children(
    expr: &Expr,
    f: &mut dyn FnMut(&Expr) -> Result<(), String>,
) -> Result<(), String> {
    match expr {
        Expr::And(a, b)
        | Expr::Or(a, b)
        | Expr::FirstAfter(a, b)
        | Expr::Overlapping(a, b)
        | Expr::Interval(a, b)
        | Expr::Implication(a, b)
        | Expr::Cmp(a, _, b) => {
            f(a)?;
            f(b)
        }
        Expr::Not(a) | Expr::Repeat(a, _) => f(a),
        Expr::FixedDelay(a, _, b) | Expr::Window(a, _, _, b) => {
            f(a)?;
            f(b)
        }
        Expr::Sequence(steps) => {
            for s in steps {
                f(&s.expr)?;
            }
            Ok(())
        }
        Expr::Call(_, args) => {
            for a in args {
                f(a)?;
            }
            Ok(())
        }
        Expr::Signal(_) | Expr::Const(_) => Ok(()),
    }
}
