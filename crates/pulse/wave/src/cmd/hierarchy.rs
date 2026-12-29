use std::collections::BTreeMap;

use wellen::ItemRef;

use crate::WaveError;

pub(super) fn top_scope(h: &wellen::Hierarchy) -> Result<String, WaveError> {
    let scopes: Vec<String> = h
        .items()
        .filter_map(|r| {
            if matches!(r, ItemRef::Scope(_)) {
                Some(r.name(h).to_string())
            } else {
                None
            }
        })
        .collect();
    match scopes.len() {
        0 => Err(WaveError::Parse("no top-level scope found".into())),
        1 => Ok(scopes.into_iter().next().unwrap()),
        n => Err(WaveError::Parse(format!(
            "expected exactly 1 top-level scope, found {n}: {}",
            scopes.join(", ")
        ))),
    }
}

pub(super) fn find_scope(h: &wellen::Hierarchy, path: &str) -> Option<wellen::ScopeRef> {
    let parts: Vec<&str> = path.split('.').collect();
    find_scope_inner(h, h.items(), &parts, 0)
}

/// Resolve a scope path to a `ScopeRef`, either by exact dot-path or, when the
/// path contains `*`, by a glob pattern that must match **exactly one** scope
/// in the whole hierarchy — scope references then survive hierarchy changes
/// (tile-level vs. core-level dumps) without hardcoding paths.
pub(super) fn find_scope_unique(
    h: &wellen::Hierarchy,
    path: &str,
) -> Result<wellen::ScopeRef, WaveError> {
    if path.contains('*') {
        let mut paths = Vec::new();
        collect_scope_paths(h, h.items(), String::new(), &mut paths);
        let hits: Vec<&String> = paths.iter().filter(|p| glob_match(path, p)).collect();
        match hits.len() {
            0 => Err(WaveError::Parse(format!(
                "no scope matches pattern '{path}'"
            ))),
            1 => find_scope(h, hits[0]).ok_or_else(|| {
                WaveError::Parse(format!("scope '{}' matched but not found", hits[0]))
            }),
            n => Err(WaveError::Parse(format!(
                "scope pattern '{path}' matches {n} scopes: {}",
                hits.iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
        }
    } else {
        find_scope(h, path).ok_or_else(|| {
            WaveError::Parse(format!(
                "scope '{path}' not found (use '*' for pattern matching)"
            ))
        })
    }
}

fn collect_scope_paths(
    h: &wellen::Hierarchy,
    items: impl Iterator<Item = ItemRef>,
    prefix: String,
    out: &mut Vec<String>,
) {
    for r in items {
        if let ItemRef::Scope(sr) = r {
            let name = r.name(h).to_string();
            let full = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            out.push(full.clone());
            let children = h[sr].items(h);
            collect_scope_paths(h, children, full, out);
        }
    }
}

/// Glob match supporting `*` (any run of characters) only.
fn glob_match(pattern: &str, s: &str) -> bool {
    let mut segments = pattern.split('*').peekable();
    let first = segments.next().unwrap_or("");
    if !s.starts_with(first) {
        return false;
    }
    let mut rest = &s[first.len()..];
    while let Some(seg) = segments.next() {
        if seg.is_empty() {
            continue; // consecutive or trailing '*' — no constraint
        }
        if segments.peek().is_none() {
            return rest.ends_with(seg);
        }
        match rest.find(seg) {
            Some(idx) => rest = &rest[idx + seg.len()..],
            None => return false,
        }
    }
    true
}

fn find_scope_inner(
    h: &wellen::Hierarchy,
    items: impl Iterator<Item = ItemRef>,
    parts: &[&str],
    idx: usize,
) -> Option<wellen::ScopeRef> {
    if idx >= parts.len() {
        return None;
    }
    for r in items {
        let name = r.name(h);
        if name == parts[idx]
            && let ItemRef::Scope(sr) = r
        {
            if idx == parts.len() - 1 {
                return Some(sr);
            }
            let children = h[sr].items(h);
            return find_scope_inner(h, children, parts, idx + 1);
        }
    }
    None
}

pub(crate) fn find_signals<'a>(
    h: &wellen::Hierarchy,
    scope_path: &str,
    names: impl Iterator<Item = &'a str>,
) -> Result<BTreeMap<String, wellen::SignalRef>, WaveError> {
    let target = find_scope_unique(h, scope_path)?;
    let wanted: std::collections::BTreeSet<_> = names.collect();
    let mut map = BTreeMap::new();
    for var in h[target].vars(h) {
        let name = h[var].name(h);
        if wanted.contains(name) {
            map.insert(name.to_owned(), h[var].signal_ref());
        }
    }
    Ok(map)
}

pub(crate) fn resolve_signals(
    h: &wellen::Hierarchy,
    scope_path: &str,
    names: &[String],
) -> Result<BTreeMap<String, wellen::SignalRef>, WaveError> {
    let map = find_signals(h, scope_path, names.iter().map(String::as_str))?;
    let missing: Vec<String> = names
        .iter()
        .filter(|s| !map.contains_key(*s))
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(WaveError::Parse(format!(
            "signal(s) not found in scope '{scope_path}': {}",
            missing.join(", ")
        )));
    }

    Ok(map)
}

pub(crate) fn resolve_and_load(
    wav: &mut wellen::simple::Waveform,
    scope_path: &str,
    names: &[String],
) -> Result<BTreeMap<String, wellen::SignalRef>, WaveError> {
    let map = resolve_signals(wav.hierarchy(), scope_path, names)?;
    load_missing(wav, map.values().copied());
    Ok(map)
}

pub(crate) fn load_missing(
    wav: &mut wellen::simple::Waveform,
    refs: impl Iterator<Item = wellen::SignalRef>,
) {
    let mut ids: Vec<_> = refs.filter(|&id| wav.get_signal(id).is_none()).collect();
    if !ids.is_empty() {
        ids.sort_unstable();
        ids.dedup();
        wav.load_signals(&ids);
    }
}

#[cfg(test)]
mod tests {
    use super::glob_match;

    #[test]
    fn glob() {
        assert!(glob_match("*icache", "TOP.dut.icache"));
        assert!(glob_match("*.core.*", "TOP.dut.core.ifu"));
        assert!(glob_match("TOP.*", "TOP.dut"));
        assert!(glob_match("*", "TOP"));
        assert!(glob_match("a*b", "axxxb"));
        assert!(!glob_match("*dcache", "TOP.dut.icache"));
        assert!(!glob_match("*.core.*", "TOP.dut.icache"));
        assert!(!glob_match("TOP.*", "TOP"));
        assert!(!glob_match("a*b", "axxxbyyy"));
    }
}
