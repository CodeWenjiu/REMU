use super::event::Bindings;
use super::expr::{ast::Expr, stdlib};
use crate::{Resolver, WaveError, cmd::hierarchy};
use std::collections::BTreeMap;
use wellen::{Hierarchy, SignalRef};

fn qualified(ns: &str, name: &str) -> String {
    if ns.is_empty() {
        name.to_owned()
    } else {
        format!("{ns}.{name}")
    }
}

impl Bindings {
    pub(crate) fn bind(
        &mut self,
        h: &Hierarchy,
        main: &str,
        resolver: Option<&dyn Resolver>,
        module: Option<&str>,
    ) -> Result<(), WaveError> {
        let Some(resolver) = resolver else {
            if module.is_some() {
                return Err(WaveError::Parse(
                    "module binding requires a resolver".into(),
                ));
            }
            return Ok(());
        };
        let main_scope = hierarchy::find_scope_unique(h, main)?;
        let scopes = std::iter::once(("", main)).chain(
            self.scopes
                .iter()
                .map(|(ns, scope)| (ns.as_str(), scope.as_str())),
        );
        for (ns, path) in scopes {
            let scope = hierarchy::find_scope_unique(h, path)?;
            let selected = if scope == main_scope { module } else { None };
            if let Some(symbols) =
                resolver.symbols(&h[scope].full_name(h), h[scope].component(h), selected)?
            {
                self.symbols.insert(ns.to_owned(), symbols);
            }
        }
        Ok(())
    }

    pub(super) fn split_name<'a>(&self, ns: &'a str, name: &'a str) -> (&'a str, &'a str) {
        match name.split_once('.') {
            Some((prefix, rest)) if self.scopes.contains_key(prefix) => (prefix, rest),
            _ => (ns, name),
        }
    }

    pub(super) fn expand_symbol(
        &self,
        ns: &str,
        name: &str,
        path: &mut Vec<String>,
    ) -> Result<Expr, String> {
        let (ns, local) = self.split_name(ns, name);
        let signal = |name: &str| Expr::Signal(qualified(ns, name));
        let Some(symbols) = self.symbols.get(ns) else {
            return Ok(signal(local));
        };
        if let Some((base, member)) = local.rsplit_once('.')
            && let Some(constants) = symbols.constants.get(base)
        {
            return constants
                .get(member)
                .copied()
                .map(Expr::Const)
                .ok_or_else(|| format!("unknown variant '{member}' of {base}"));
        }
        if let Some(call) = symbols.calls.get(local) {
            let function = stdlib::stdlib()
                .get(&call.function)
                .ok_or_else(|| format!("unknown standard function '{}'", call.function))?;
            stdlib::arity(&call.function, function.params.len(), call.signals.len())?;
            let args = call
                .signals
                .iter()
                .map(|name| signal(name))
                .collect::<Vec<_>>();
            return self.expand_in(&function.body, "@std", &function.params, &args, path);
        }
        Ok(signal(local))
    }

    pub(super) fn lookup_scope(
        &self,
        h: &Hierarchy,
        scope: &str,
        ns: &str,
        names: &[&str],
        mapping: &mut BTreeMap<String, SignalRef>,
    ) -> Result<(), WaveError> {
        let symbols = self.symbols.get(ns);
        let leaves = names.iter().map(|&name| {
            let field = symbols.and_then(|m| m.signals.get(name));
            let physical = field.map_or(name, |s| s.physical.as_str());
            (name, physical, field)
        });
        let resolved = hierarchy::find_signals(h, scope, leaves.clone().map(|(_, rtl, _)| rtl))?;
        for (name, physical, field) in leaves {
            let Some(&sr) = resolved.get(physical) else {
                let message = match (field, name.split_once('.')) {
                    (Some(_), _) => format!(
                        "trace signal '{scope}.{name}' maps to '{physical}', which is absent from the waveform. Check the build and whether the signal was optimized away"
                    ),
                    (None, Some(_)) if symbols.is_some() => {
                        format!("unknown trace field or event '{name}' in scope '{scope}'")
                    }
                    (None, Some((prefix, _))) => format!(
                        "undefined event set '{prefix}' or signal '{name}' in scope '{scope}'"
                    ),
                    _ => format!("signal '{name}' not found in scope '{scope}'"),
                };
                return Err(WaveError::Parse(message));
            };
            if let Some(field) = field {
                let width = h.get_signal_tpe(sr).and_then(|ty| ty.length());
                if width != Some(field.width) {
                    let actual =
                        width.map_or_else(|| "non-bit value".into(), |w| format!("{w} bits"));
                    return Err(WaveError::Parse(format!(
                        "trace width mismatch for '{scope}.{name}' ({physical}): expected {} bits, found {actual}",
                        field.width
                    )));
                }
            }
            mapping.insert(qualified(ns, name), sr);
        }
        Ok(())
    }
}
