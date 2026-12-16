use crate::WaveError;

use super::property::expr::ast::Expr;

pub(crate) fn compile(
    expr: &str,
    events: &super::property::event::Bindings,
    ns: &str,
) -> Result<Expr, WaveError> {
    let ast = super::property::expr::parser::parse(expr)?;
    let ast = events.expand(&ast, ns)?;
    compile_event(&ast)
}

pub(crate) fn compile_event(ast: &Expr) -> Result<Expr, WaveError> {
    super::property::expr::stdlib::check_functions(ast).map_err(WaveError::Parse)?;
    super::property::expr::eval::validate(ast, super::property::expr::eval::Scope::Signal)
        .map_err(WaveError::Parse)?;
    Ok(ast.clone())
}

#[cfg(test)]
pub(crate) fn eval_matches(
    wav: &wellen::simple::Waveform,
    win: &[(usize, u64)],
    name_to_sref: &std::collections::BTreeMap<String, wellen::SignalRef>,
    expr: &str,
    events: &super::property::event::Bindings,
    ns: &str,
) -> Result<Vec<crate::SerdeRange<u64>>, WaveError> {
    let ast = compile(expr, events, ns)?;
    let mut engine = super::property::expr::eval::Evaluator::bind(0, win, wav, name_to_sref);
    Ok(engine
        .events(&ast)
        .iter()
        .map(|(a, b)| crate::SerdeRange(win[a].1..=win[b].1))
        .collect())
}
