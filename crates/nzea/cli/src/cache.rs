use std::str::FromStr;

use nzea_cache::{CacheConfig, Replacement, WritePolicy};

const MAX_SETS: u32 = 1024;
const MAX_WAYS: u32 = 64;
const MAX_LINE_BYTES: u32 = 1024;
const MAX_CACHE_BYTES: u64 = 1 << 20;

#[derive(Clone, Copy, Debug)]
pub(super) struct Cache(pub(super) Option<CacheConfig>);

const BASELINE_CONFIG: CacheConfig = CacheConfig {
    sets: 64,
    ways: 4,
    line_bytes: 16,
    replacement: Replacement::Plru,
    write_policy: WritePolicy::WriteThrough,
};

impl Cache {
    pub(super) const NONE: Self = Self(None);
    pub(super) const BASELINE: Self = Self(Some(BASELINE_CONFIG));

    pub(super) fn resolve(
        self,
        width: u32,
        instruction: bool,
    ) -> Result<Option<CacheConfig>, String> {
        let Some(config) = self.0 else {
            return Ok(None);
        };
        validate_geometry(&config)?;
        if width < 8 || !width.is_multiple_of(8) || !(width / 8).is_power_of_two() {
            return Err(format!(
                "cache width must be a power of two whole bytes >= 8 bits, got {width}"
            ));
        }
        let word_bytes = width / 8;
        if config.line_bytes < word_bytes || !config.line_bytes.is_multiple_of(word_bytes) {
            return Err(format!(
                "lineBytes {} must be a positive whole multiple of the {word_bytes}-byte bus word",
                config.line_bytes
            ));
        }
        let index_and_offset = config.index_bits() + config.offset_bits();
        if width <= index_and_offset {
            return Err(format!(
                "address width {width} has no room for a tag with {} sets and {}-byte lines",
                config.sets, config.line_bytes
            ));
        }
        if instruction && config.write_policy == WritePolicy::WriteBack {
            return Err("write-back is a data cache option".to_string());
        }
        validate_limits(&config)?;
        Ok(Some(config))
    }
}

impl FromStr for Cache {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let token = s.trim().to_ascii_lowercase();
        match token.as_str() {
            "none" => Ok(Self::NONE),
            "baseline" => Ok(Self::BASELINE),
            "write-back" => Ok(Self(Some(CacheConfig {
                write_policy: WritePolicy::WriteBack,
                ..BASELINE_CONFIG
            }))),
            _ => parse_scala(&token).map(|config| Self(Some(config))),
        }
    }
}

fn parse_scala(token: &str) -> Result<CacheConfig, String> {
    let parts: Vec<_> = token.split(':').collect();
    let (geometry, replacement, storage, policy) = match parts.as_slice() {
        [geometry, replacement, storage] => (*geometry, *replacement, *storage, "wt"),
        [geometry, replacement, storage, policy] => (*geometry, *replacement, *storage, *policy),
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
    let write_policy = match policy {
        "wt" | "write-through" => WritePolicy::WriteThrough,
        "wb" | "write-back" => WritePolicy::WriteBack,
        other => {
            return Err(format!("unknown write policy '{other}'; known: wt, wb"));
        }
    };
    let config = CacheConfig {
        sets,
        ways,
        line_bytes,
        replacement,
        write_policy,
    };
    validate_geometry(&config)?;
    Ok(config)
}

fn parse_u32(value: &str, name: &str) -> Result<u32, String> {
    value
        .parse()
        .map_err(|_| format!("{name} must be a number, got '{value}'"))
}

fn validate_geometry(config: &CacheConfig) -> Result<(), String> {
    if config.sets < 2 || !config.sets.is_power_of_two() {
        return Err(format!(
            "sets must be a power of two >= 2, got {}",
            config.sets
        ));
    }
    if config.ways < 2 || !config.ways.is_power_of_two() {
        return Err(format!(
            "ways must be a power of two >= 2, got {}",
            config.ways
        ));
    }
    if config.line_bytes < 4 || !config.line_bytes.is_power_of_two() {
        return Err(format!(
            "lineBytes must be a power of two >= 4, got {}",
            config.line_bytes
        ));
    }
    if matches!(config.replacement, Replacement::Random | Replacement::Nmru)
        && config.way_bits() > 16
    {
        return Err(format!(
            "{} replacement needs ways <= 65536, got {}",
            match config.replacement {
                Replacement::Random => "random",
                Replacement::Nmru => "nmru",
                Replacement::Plru => unreachable!(),
            },
            config.ways
        ));
    }
    Ok(())
}

fn validate_limits(config: &CacheConfig) -> Result<(), String> {
    if config.sets > MAX_SETS {
        return Err(format!(
            "sets {} exceeds the safe limit of {MAX_SETS}",
            config.sets
        ));
    }
    if config.ways > MAX_WAYS {
        return Err(format!(
            "ways {} exceeds the safe limit of {MAX_WAYS}",
            config.ways
        ));
    }
    if config.line_bytes > MAX_LINE_BYTES {
        return Err(format!(
            "lineBytes {} exceeds the safe limit of {MAX_LINE_BYTES}",
            config.line_bytes
        ));
    }
    let bytes = u64::from(config.sets) * u64::from(config.ways) * u64::from(config.line_bytes);
    if bytes > MAX_CACHE_BYTES {
        return Err(format!(
            "cache size {bytes} bytes exceeds the safe limit of {MAX_CACHE_BYTES} bytes"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_match_baseline_geometry() {
        assert!(Cache::NONE.resolve(32, true).unwrap().is_none());
        assert_eq!("none".parse::<Cache>().unwrap().0, None);
        let baseline = "baseline"
            .parse::<Cache>()
            .unwrap()
            .resolve(32, true)
            .unwrap();
        assert_eq!(baseline, Some(BASELINE_CONFIG));
        let write_back = "write-back"
            .parse::<Cache>()
            .unwrap()
            .resolve(32, false)
            .unwrap();
        assert_eq!(
            write_back,
            Some(CacheConfig {
                write_policy: WritePolicy::WriteBack,
                ..BASELINE_CONFIG
            })
        );
        assert!(
            "write-back"
                .parse::<Cache>()
                .unwrap()
                .resolve(32, true)
                .is_err()
        );
    }

    #[test]
    fn scala_grammar_parses_and_resolves() {
        let config = "2x2x8:random:registers"
            .parse::<Cache>()
            .unwrap()
            .resolve(32, false)
            .unwrap()
            .unwrap();
        assert_eq!(
            config,
            CacheConfig {
                sets: 2,
                ways: 2,
                line_bytes: 8,
                replacement: Replacement::Random,
                write_policy: WritePolicy::WriteThrough,
            }
        );
        let config = "4x2x16:nmru:registers:wb"
            .parse::<Cache>()
            .unwrap()
            .resolve(64, false)
            .unwrap()
            .unwrap();
        assert_eq!(config.write_policy, WritePolicy::WriteBack);
        assert_eq!(config.replacement, Replacement::Nmru);
    }

    #[test]
    fn rejects_invalid_geometry_storage_policy_and_limits() {
        for token in [
            "3x2x8:plru:registers",
            "2x3x8:plru:registers",
            "2x2x6:plru:registers",
            "2x2x8:lru:registers",
            "2x2x8:plru:1rw",
            "2x2x8:plru:1r1w",
            "2x2x8:plru:sram",
            "2x2x8:plru:registers:wt:extra",
            "2x2x8:plru:registers:foo",
        ] {
            assert!(token.parse::<Cache>().is_err(), "accepted {token}");
        }
        assert!(
            "2x2x4:plru:registers"
                .parse::<Cache>()
                .unwrap()
                .resolve(64, false)
                .is_err()
        );
        assert!(
            "2048x2x8:plru:registers"
                .parse::<Cache>()
                .unwrap()
                .resolve(32, false)
                .is_err()
        );
        assert!(
            "1024x64x1024:plru:registers"
                .parse::<Cache>()
                .unwrap()
                .resolve(32, false)
                .is_err()
        );
    }
}
