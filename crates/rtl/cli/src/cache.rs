use remu_macro::require;
use rtl_cache::{CacheAccess, CacheConfig, Replacement, WritePolicy};

const MAX_SETS: u32 = 1024;
const MAX_WAYS: u32 = 64;
const MAX_LINE_BYTES: u32 = 1024;
const MAX_CACHE_BYTES: u64 = 1 << 20;

#[derive(Clone, Copy, Debug)]
pub(super) struct Cache(Option<CacheConfig>);

const ICACHE_BASELINE: CacheConfig = CacheConfig {
    sets: 64,
    ways: 4,
    line_bytes: 16,
    replacement: Replacement::Plru,
    access: CacheAccess::ReadOnly,
};

const DCACHE_BASELINE: CacheConfig = CacheConfig {
    access: CacheAccess::ReadWrite(WritePolicy::WriteThrough),
    ..ICACHE_BASELINE
};

impl Cache {
    pub(super) const ICACHE: Self = Self(Some(ICACHE_BASELINE));
    pub(super) const DCACHE: Self = Self(Some(DCACHE_BASELINE));

    pub(super) fn parse_icache(s: &str) -> Result<Self, String> {
        Self::parse(s, ICACHE_BASELINE)
    }

    pub(super) fn parse_dcache(s: &str) -> Result<Self, String> {
        Self::parse(s, DCACHE_BASELINE)
    }

    fn parse(s: &str, baseline: CacheConfig) -> Result<Self, String> {
        let token = s.trim().to_ascii_lowercase();
        let config = match token.as_str() {
            "none" => return Ok(Self(None)),
            "baseline" => baseline,
            "write-back" => CacheConfig {
                access: parse_access(baseline.access, &token)?,
                ..baseline
            },
            _ => parse_scala(&token, baseline.access)?,
        };
        Ok(Self(Some(config)))
    }

    pub(super) fn resolve(self, width: u32) -> Result<Option<CacheConfig>, String> {
        let Some(config) = self.0 else {
            return Ok(None);
        };
        config.validate(width)?;
        validate_limits(&config)?;
        Ok(Some(config))
    }
}

fn parse_access(access: CacheAccess, token: &str) -> Result<CacheAccess, String> {
    let policy = match token {
        "wt" | "write-through" => WritePolicy::WriteThrough,
        "wb" | "write-back" => WritePolicy::WriteBack,
        other => return Err(format!("unknown write policy '{other}'; known: wt, wb")),
    };
    match access {
        CacheAccess::ReadOnly => {
            require!(
                policy == WritePolicy::WriteThrough,
                "write-back is a data cache option"
            );
            Ok(CacheAccess::ReadOnly)
        }
        CacheAccess::ReadWrite(_) => Ok(CacheAccess::ReadWrite(policy)),
    }
}

fn parse_scala(token: &str, access: CacheAccess) -> Result<CacheConfig, String> {
    let parts: Vec<_> = token.split(':').collect();
    let (geometry, replacement, storage, access) = match parts.as_slice() {
        [geometry, replacement, storage] => (*geometry, *replacement, *storage, access),
        [geometry, replacement, storage, policy] => (
            *geometry,
            *replacement,
            *storage,
            parse_access(access, policy)?,
        ),
        _ => {
            return Err(format!(
                "expected 'setsxwaysxlineBytes:replacement:registers[:wt|wb]', got '{token}'"
            ));
        }
    };
    let geometry_parts: Vec<_> = geometry.split('x').collect();
    let [sets, ways, line_bytes] = geometry_parts.as_slice() else {
        return Err(format!(
            "geometry wants 'setsxwaysxlineBytes', got '{geometry}'"
        ));
    };
    let sets = parse_u32(sets, "sets")?;
    let ways = parse_u32(ways, "ways")?;
    let line_bytes = parse_u32(line_bytes, "lineBytes")?;
    let replacement = match replacement {
        "plru" => Replacement::Plru,
        "random" => Replacement::Random,
        "nmru" => Replacement::Nmru,
        other => {
            return Err(format!(
                "unknown replacement '{other}'; known: plru, random, nmru"
            ));
        }
    };
    match storage {
        "registers" => {}
        "1rw" | "1r1w" | "1r1rw" | "1w1rw" | "2rw" => {
            return Err(format!(
                "macro storage '{storage}' is not supported by the native cache; use registers"
            ));
        }
        other => {
            return Err(format!("unknown storage '{other}'; known: registers"));
        }
    }
    Ok(CacheConfig {
        sets,
        ways,
        line_bytes,
        replacement,
        access,
    })
}

fn parse_u32(value: &str, name: &str) -> Result<u32, String> {
    value
        .parse()
        .map_err(|_| format!("{name} must be a number, got '{value}'"))
}

fn validate_limits(config: &CacheConfig) -> Result<(), String> {
    for (name, value, limit) in [
        ("sets", config.sets, MAX_SETS),
        ("ways", config.ways, MAX_WAYS),
        ("lineBytes", config.line_bytes, MAX_LINE_BYTES),
    ] {
        require!(
            value <= limit,
            "{name} {value} exceeds the safe limit of {limit}"
        );
    }
    let bytes = u64::from(config.sets) * u64::from(config.ways) * u64::from(config.line_bytes);
    require!(
        bytes <= MAX_CACHE_BYTES,
        "cache size {bytes} bytes exceeds the safe limit of {MAX_CACHE_BYTES} bytes"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(cache: Result<Cache, String>, width: u32) -> Option<CacheConfig> {
        cache.unwrap().resolve(width).unwrap()
    }

    #[test]
    fn aliases_match_baseline_geometry_and_access() {
        assert_eq!(resolve(Cache::parse_icache("none"), 32), None);
        assert_eq!(resolve(Cache::parse_dcache("none"), 32), None);
        assert_eq!(
            resolve(Cache::parse_icache("baseline"), 32),
            Some(ICACHE_BASELINE)
        );
        assert_eq!(
            resolve(Cache::parse_dcache("baseline"), 32),
            Some(DCACHE_BASELINE)
        );
        assert_eq!(
            resolve(Cache::parse_dcache("write-back"), 32),
            Some(CacheConfig {
                access: CacheAccess::ReadWrite(WritePolicy::WriteBack),
                ..DCACHE_BASELINE
            })
        );
    }

    #[test]
    fn scala_grammar_preserves_access_for_each_port() {
        for suffix in ["", ":wt", ":write-through"] {
            let token = format!("2x2x8:random:registers{suffix}");
            let icache = resolve(Cache::parse_icache(&token), 32).unwrap();
            assert_eq!(
                icache,
                CacheConfig {
                    sets: 2,
                    ways: 2,
                    line_bytes: 8,
                    replacement: Replacement::Random,
                    access: CacheAccess::ReadOnly,
                }
            );
            let dcache = resolve(Cache::parse_dcache(&token), 32).unwrap();
            assert_eq!(
                dcache.access,
                CacheAccess::ReadWrite(WritePolicy::WriteThrough)
            );
        }
        for policy in ["wb", "write-back"] {
            let token = format!("4x2x16:nmru:registers:{policy}");
            assert!(Cache::parse_icache(&token).is_err());
            let dcache = resolve(Cache::parse_dcache(&token), 64).unwrap();
            assert_eq!(
                dcache.access,
                CacheAccess::ReadWrite(WritePolicy::WriteBack)
            );
            assert_eq!(dcache.replacement, Replacement::Nmru);
        }
    }

    #[test]
    fn parsing_rejects_malformed_cache_options() {
        for token in [
            "2x2:plru:registers",
            "2x2xword:plru:registers",
            "2x2x8:lru:registers",
            "2x2x8:plru:1rw",
            "2x2x8:plru:1r1w",
            "2x2x8:plru:sram",
            "2x2x8:plru:registers:wt:extra",
            "2x2x8:plru:registers:foo",
        ] {
            assert!(Cache::parse_dcache(token).is_err(), "accepted {token}");
        }
    }

    #[test]
    fn resolution_checks_geometry_bus_width_and_cli_limits() {
        for (token, width) in [
            ("3x2x8:plru:registers", 32),
            ("2x3x8:plru:registers", 32),
            ("2x2x6:plru:registers", 32),
            ("2x2x4:plru:registers", 64),
            ("2048x2x8:plru:registers", 32),
            ("1024x64x1024:plru:registers", 32),
        ] {
            assert!(
                Cache::parse_dcache(token).unwrap().resolve(width).is_err(),
                "accepted {token}"
            );
        }
    }
}
