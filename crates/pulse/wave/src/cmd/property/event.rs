use super::expr::{
    ast::Expr,
    parser,
    stdlib::{self, Function},
    walk,
};
use crate::WaveError;
use std::collections::BTreeMap;

#[derive(Default, PartialEq, Eq)]
pub(crate) struct Bindings {
    defs: BTreeMap<String, Expr>,
    functions: BTreeMap<String, Function>,
    scopes: BTreeMap<String, String>,
}

impl Bindings {
    pub(crate) fn load(tokens: &[String]) -> Result<Self, WaveError> {
        let mut bindings = Self::default();
        for def in crate::command::EventDef::from_tokens(tokens).map_err(WaveError::Parse)? {
            let content = if std::path::Path::new(&def.source).is_file() {
                std::fs::read_to_string(&def.source).map_err(WaveError::Io)?
            } else {
                def.source.clone()
            };
            bindings.parse(&def.source, &content, &def.name)?;
            bindings.scopes.insert(def.name, def.scope);
        }
        Ok(bindings)
    }

    pub(crate) fn program(
        tokens: &[String],
        script: Option<&str>,
        extra: &[String],
    ) -> Result<(Self, Vec<String>), WaveError> {
        let mut bindings = Self::load(tokens)?;
        let mut outputs = if let Some(path) = script {
            bindings.parse(
                path,
                &std::fs::read_to_string(path).map_err(WaveError::Io)?,
                "",
            )?
        } else {
            Vec::new()
        };
        outputs.extend_from_slice(extra);
        Ok((bindings, outputs))
    }

    fn parse(&mut self, source: &str, content: &str, ns: &str) -> Result<Vec<String>, WaveError> {
        let mut outputs = Vec::new();
        for (i, line) in content.lines().map(str::trim).enumerate() {
            if line.is_empty() || line.starts_with("--") {
                continue;
            }
            let err = |msg: String| WaveError::Parse(format!("{source}:{}: {msg}", i + 1));
            if let Some(text) = line.strip_prefix("emit ") {
                if !ns.is_empty() {
                    return Err(err("emit belongs in a script, not an event module".into()));
                }
                outputs.push(text.trim().to_owned());
            } else if let Some(text) = line.strip_prefix("fn ") {
                let (name, f) = Function::parse(text).map_err(err)?;
                if self.functions.insert(format!("{ns}.{name}"), f).is_some() {
                    return Err(err(format!("duplicate function '{name}'")));
                }
            } else {
                let (name, body) = line
                    .split_once('=')
                    .ok_or_else(|| err("expected name = expression".into()))?;
                let name = name.trim();
                if !stdlib::identifier(name) {
                    return Err(err(format!("invalid event name '{name}'")));
                }
                let expr = parser::parse(body).map_err(|e| err(e.to_string()))?;
                if self.defs.insert(format!("{ns}.{name}"), expr).is_some() {
                    return Err(err(format!("duplicate definition '{name}'")));
                }
            }
        }
        Ok(outputs)
    }

    pub(crate) fn expand(&self, expr: &Expr, ns: &str) -> Result<Expr, WaveError> {
        self.expand_in(expr, ns, &[], &[], &mut Vec::new())
            .map_err(WaveError::Parse)
    }

    fn expand_in(
        &self,
        expr: &Expr,
        ns: &str,
        params: &[String],
        args: &[Expr],
        path: &mut Vec<String>,
    ) -> Result<Expr, String> {
        if path.len() >= 64 {
            return Err("definition nesting limit reached".into());
        }
        let qualify = |s: &str| {
            if s.contains('.') {
                s.to_owned()
            } else {
                format!("{ns}.{s}")
            }
        };
        walk::transform(expr, &mut |node| match node {
            Expr::Signal(name) => {
                if let Some(i) = params.iter().position(|p| p == &name) {
                    return Ok(args[i].clone());
                }
                let key = qualify(&name);
                if let Some(body) = self.defs.get(&key)
                    && !path.contains(&key)
                {
                    path.push(key.clone());
                    let result =
                        self.expand_in(body, key.split_once('.').unwrap().0, &[], &[], path);
                    path.pop();
                    return result;
                }
                Ok(Expr::Signal(if ns.is_empty() { name } else { key }))
            }
            Expr::Call(name, actuals) => {
                let key = qualify(&name);
                let (function, scope, label) = if let Some(f) = self.functions.get(&key) {
                    (f, key.split_once('.').unwrap().0, format!("{key}()"))
                } else if let Some(f) = stdlib::stdlib().get(&name) {
                    (f, "@std", format!("@std.{name}()"))
                } else {
                    return Ok(Expr::Call(name, actuals));
                };
                stdlib::arity(&name, function.params.len(), actuals.len())?;
                if path.contains(&label) {
                    return Err(format!("recursive function '{name}'"));
                }
                path.push(label);
                let result =
                    self.expand_in(&function.body, scope, &function.params, &actuals, path);
                path.pop();
                result
            }
            other => Ok(other),
        })
    }

    pub(crate) fn resolve(
        &self,
        wav: &mut wellen::simple::Waveform,
        main: &str,
        refs: Vec<(Option<String>, String)>,
    ) -> Result<BTreeMap<String, wellen::SignalRef>, WaveError> {
        let mapping = self.lookup(wav, main, refs)?;
        crate::cmd::hierarchy::load_missing(wav, mapping.values().copied());
        Ok(mapping)
    }
    pub(super) fn lookup(
        &self,
        wav: &wellen::simple::Waveform,
        main: &str,
        refs: Vec<(Option<String>, String)>,
    ) -> Result<BTreeMap<String, wellen::SignalRef>, WaveError> {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for (ns, name) in refs {
            groups.entry(ns).or_default().push(name);
        }
        let mut mapping = BTreeMap::new();
        for (ns, mut names) in groups {
            names.sort();
            names.dedup();
            let scope = match &ns {
                None => main,
                Some(n) => self
                    .scopes
                    .get(n)
                    .ok_or_else(|| WaveError::Parse(format!("undefined event set '{n}'")))?,
            };
            for (name, sr) in
                crate::cmd::hierarchy::resolve_signals(wav.hierarchy(), scope, &names)?
            {
                let full = match &ns {
                    None => name,
                    Some(n) => format!("{n}.{name}"),
                };
                mapping.insert(full, sr);
            }
        }
        Ok(mapping)
    }
}

/// Collect (namespace, signal name) pairs from a normalized AST.
/// `namespace` is `None` for the main scope, `Some(set)` for event sets.
pub(crate) fn collect_signal_refs(expr: &Expr, out: &mut Vec<(Option<String>, String)>) {
    super::expr::walk::visit(expr, &mut |e| {
        if let Expr::Signal(name) = e {
            if let Some((ns, local)) = name.split_once('.') {
                out.push((Some(ns.to_string()), local.to_string()));
            } else {
                out.push((None, name.clone()));
            }
        }
        Ok(())
    })
    .expect("collect_signal_refs callback is infallible")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normalize(expr: &Expr, ns: &str, defs: &BTreeMap<String, Expr>) -> Expr {
        Bindings {
            defs: defs.clone(),
            ..Default::default()
        }
        .expand(expr, ns)
        .unwrap()
    }

    fn sig(name: &str) -> Expr {
        Expr::Signal(name.to_string())
    }

    fn defs(entries: &[(&str, Expr)]) -> BTreeMap<String, Expr> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn self_named_definition_resolves_to_a_signal() {
        // `flushing = flushing`: the natural alias for the set scope's own
        // signal, not a reason to expand forever.
        let events = defs(&[("W.flushing", sig("flushing"))]);
        assert_eq!(
            normalize(&sig("W.flushing"), "", &events),
            sig("W.flushing")
        );
    }

    #[test]
    fn definition_cycle_terminates() {
        // `a = b`, `b = a`: the back-edge (`W.a` reached from inside `W.b`)
        // resolves as the signal instead of recursing.
        let events = defs(&[("W.a", sig("b")), ("W.b", sig("a"))]);
        assert_eq!(normalize(&sig("W.a"), "", &events), sig("W.a"));
    }

    #[test]
    fn definitions_still_expand_and_qualify() {
        // `taken = resolved && W.mispred` with `mispred = mispred_valid`: one
        // definition expands into another, and bare signals get the set's
        // namespace.
        let events = defs(&[
            (
                "W.taken",
                Expr::And(Box::new(sig("resolved")), Box::new(sig("W.mispred"))),
            ),
            ("W.mispred", sig("mispred_valid")),
        ]);
        let want = Expr::And(
            Box::new(sig("W.resolved")),
            Box::new(sig("W.mispred_valid")),
        );
        assert_eq!(normalize(&sig("W.taken"), "", &events), want);
    }

    #[test]
    fn namespace_qualification_matches_the_reading_scope() {
        let events = defs(&[]);
        assert_eq!(normalize(&sig("flushing"), "W", &events), sig("W.flushing"));
        assert_eq!(normalize(&sig("flushing"), "", &events), sig("flushing"));
    }
}
