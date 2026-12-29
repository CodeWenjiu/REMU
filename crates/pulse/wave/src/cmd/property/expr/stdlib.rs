use super::{ast::Expr, parser, walk};
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Function {
    pub params: Vec<String>,
    pub body: Expr,
}

pub(crate) fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Function {
    pub(crate) fn parse(line: &str) -> Result<(String, Self), String> {
        let (head, body) = line
            .split_once('=')
            .ok_or("expected fn name(args) = expression")?;
        let (name, args) = head
            .trim()
            .strip_suffix(')')
            .and_then(|h| h.split_once('('))
            .ok_or("expected function parameters")?;
        let name = name.trim();
        if !identifier(name) {
            return Err(format!("invalid function name '{name}'"));
        }
        let mut params = Vec::new();
        if !args.trim().is_empty() {
            for param in args.split(',').map(str::trim) {
                if !identifier(param) || params.iter().any(|p| p == param) {
                    return Err(format!("invalid or duplicate parameter '{param}'"));
                }
                params.push(param.to_string());
            }
        }
        Ok((
            name.into(),
            Self {
                params,
                body: parser::parse(body).map_err(|e| e.to_string())?,
            },
        ))
    }
}

pub(crate) fn stdlib() -> &'static BTreeMap<String, Function> {
    static LIB: OnceLock<BTreeMap<String, Function>> = OnceLock::new();
    LIB.get_or_init(|| {
        include_str!("std.pulse")
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with("--"))
            .map(|line| Function::parse(line.strip_prefix("fn ").unwrap()).unwrap())
            .collect()
    })
}

pub(crate) fn arity(name: &str, want: usize, got: usize) -> Result<(), String> {
    if want == got {
        Ok(())
    } else {
        Err(format!(
            "{name}: expected {want} argument{}, got {got}",
            if want == 1 { "" } else { "s" }
        ))
    }
}

pub(crate) fn check_functions(expr: &Expr) -> Result<(), String> {
    walk::visit(expr, &mut |e| {
        let Expr::Call(name, args) = e else {
            return Ok(());
        };
        let n = match name.as_str() {
            "state" | "item" => 0,
            "change" | "is_x" | "starts" | "ends" => 1,
            "filter" | "add" | "sub" | "mul" | "div" | "rem" | "delay" => 2,
            "select" | "scan" | "window_sum" => 3,
            "pair" if matches!(args.len(), 4 | 5) => return Ok(()),
            "pair" => return Err("expected pair(start, end, start_key, end_key[, clear])".into()),
            _ => stdlib()
                .get(name)
                .ok_or_else(|| format!("unknown function '{name}'"))?
                .params
                .len(),
        };
        arity(name, n, args.len())?;
        match name.as_str() {
            "delay" if !matches!(args[1], Expr::Const(_)) => {
                Err("delay requires a constant offset".into())
            }
            "window_sum" if !matches!(args[1..], [Expr::Const(_), Expr::Const(_)]) => {
                Err("window_sum requires constant bounds".into())
            }
            "scan" if !matches!(args[1], Expr::Const(_)) => {
                Err("scan requires a constant initial state".into())
            }
            _ => Ok(()),
        }
    })
}

#[cfg(test)]
pub(crate) fn desugar(ast: &Expr) -> Expr {
    super::super::event::Bindings::default()
        .expand(ast, "")
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Expr {
        super::super::parser::parse(s).unwrap()
    }

    #[test]
    fn stdlib_loads_templates() {
        let lib = stdlib();
        for (name, arity) in [
            ("rise", 1),
            ("fall", 1),
            ("stable", 1),
            ("fire", 2),
            ("blocked", 2),
        ] {
            let tmpl = &lib[name];
            assert_eq!(tmpl.params.len(), arity, "{name}");
        }
    }

    #[test]
    fn check_accepts_builtin_change() {
        assert!(check_functions(&p("change(a)")).is_ok());
        assert_eq!(
            check_functions(&p("change()")).unwrap_err(),
            "change: expected 1 argument, got 0"
        );
        assert_eq!(
            check_functions(&p("change(a, b)")).unwrap_err(),
            "change: expected 1 argument, got 2"
        );
    }

    #[test]
    fn check_accepts_valid_calls() {
        assert!(check_functions(&p("rise(a) && fall(b)")).is_ok());
        assert!(check_functions(&p("stable(a || b)")).is_ok());
    }

    #[test]
    fn check_rejects_unknown_and_bad_arity() {
        assert_eq!(
            check_functions(&p("foo(a)")).unwrap_err(),
            "unknown function 'foo'"
        );
        assert_eq!(
            check_functions(&p("rise()")).unwrap_err(),
            "rise: expected 1 argument, got 0"
        );
        // Nested calls are validated too.
        assert!(check_functions(&p("rise(stable(a))")).is_ok());
        assert_eq!(
            check_functions(&p("rise(foo(a))")).unwrap_err(),
            "unknown function 'foo'"
        );
    }

    #[test]
    fn desugar_rise() {
        let out = desugar(&p("rise(a)"));
        assert_eq!(out.to_string(), "(!a ->1 a)");
        assert!(check_functions(&out).is_ok());
    }

    #[test]
    fn desugar_fall() {
        let out = desugar(&p("fall(a)"));
        assert_eq!(out.to_string(), "(a ->1 !a)");
        assert!(check_functions(&out).is_ok());
    }

    #[test]
    fn desugar_stable() {
        let out = desugar(&p("stable(a)"));
        assert_eq!(out.to_string(), "((a ->1 a) || (!a ->1 !a))");
        assert!(check_functions(&out).is_ok());
    }

    #[test]
    fn desugar_change_is_builtin() {
        // change is evaluated (value-level), not template-expanded.
        let out = desugar(&p("change(a)"));
        assert_eq!(out, p("change(a)"));
        assert!(check_functions(&out).is_ok());

        // Template functions still expand inside built-in arguments.
        let out = desugar(&p("change(rise(a))"));
        assert_eq!(out.to_string(), "change((!a ->1 a))");
    }

    #[test]
    fn desugar_substitutes_composite_arguments() {
        let out = desugar(&p("rise(a && b)"));
        assert_eq!(out.to_string(), "(!(a && b) ->1 (a && b))");
        // Nested stdlib calls expand bottom-up.
        let out = desugar(&p("rise(stable(a))"));
        assert_eq!(
            out.to_string(),
            "(!((a ->1 a) || (!a ->1 !a)) ->1 ((a ->1 a) || (!a ->1 !a)))"
        );
    }

    #[test]
    fn desugar_is_idempotent_on_core_expressions() {
        let ast = p("(a && !b) ->3 (c || d)");
        assert_eq!(desugar(&ast), ast);
    }
}
