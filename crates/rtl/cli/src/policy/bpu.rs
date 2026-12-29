use crate::invalid;
use remu_macro::require;
use rtl_core::{BpuConfig, Direction, Predecode, TaggedTable, TargetPolicy};
use std::{collections::HashMap, io, num::NonZeroU32};

pub(super) fn bpu_name(bpu: BpuConfig) -> String {
    let base_pht_regs = bpu.entries <= 64;
    let base_protection = if bpu.targets <= 4 && bpu.ways == 1 {
        15
    } else {
        0
    };
    let base_returns = if bpu.targets <= 4 && bpu.ras_depth.is_some() {
        bpu.targets
    } else {
        0
    };
    let base_targets = if bpu.direction == Direction::Bimodal {
        TargetPolicy::Shared
    } else {
        TargetPolicy::Split
    };
    let mut parts = vec![match bpu.direction {
        Direction::Bimodal => format!("bimodal:{}:{}", bpu.entries, bpu.targets),
        Direction::GShare { history } => {
            format!("gshare:{}:{}:{}", bpu.entries, bpu.targets, history)
        }
        Direction::Tage {
            tables,
            counter_bits,
            useful_bits,
        } => {
            let tables = tables
                .iter()
                .flatten()
                .map(|table| format!("{}/{}/{}", table.entries, table.history, table.tag))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "tage:{}:{}:{}:{}:{}",
                bpu.entries, bpu.targets, counter_bits, useful_bits, tables
            )
        }
    }];
    if let Some(depth) = bpu.ras_depth {
        parts.push(format!("ras:{depth}"));
    }
    if bpu.pht_regs != base_pht_regs {
        parts.push(format!("pht:{}", if bpu.pht_regs { "regs" } else { "ram" }));
    }
    if bpu.btb_regs {
        parts.push("btb:regs".to_owned());
    }
    if bpu.protection != base_protection {
        parts.push(format!("protect:{}", bpu.protection));
    }
    if bpu.return_entries != base_returns {
        let returns = if bpu.return_entries == 0 {
            "btb".to_owned()
        } else {
            bpu.return_entries.to_string()
        };
        parts.push(format!("returns:{returns}"));
    }
    if bpu.target_policy != base_targets {
        let targets = match bpu.target_policy {
            TargetPolicy::Shared => "shared",
            TargetPolicy::Split => "split",
            TargetPolicy::Conditional => "conditional",
        };
        parts.push(format!("targets:{targets}"));
    }
    if bpu.ways > 1 {
        parts.push(format!("ways:{}", bpu.ways));
    }
    if bpu.piped_fill {
        parts.push("fill:pipe".to_owned());
    }
    if bpu.early_restart {
        parts.push("restart:early".to_owned());
    }
    if bpu.ahead {
        parts.push("read:ahead".to_owned());
    }
    if bpu.compact_target {
        parts.push("target:page".to_owned());
    }
    if bpu.staged {
        parts.push("lookup:staged".to_owned());
    }
    if bpu.pipelined {
        parts.push("train:pipe".to_owned());
    }
    if bpu.speculative {
        parts.push("history:spec".to_owned());
    }
    if bpu.hash {
        parts.push("index:xor".to_owned());
    }
    if bpu.snapshots != 8 {
        parts.push(format!("snapshots:{}", bpu.snapshots));
    }
    if bpu.predecode != Predecode::Off {
        let predecode = match bpu.predecode {
            Predecode::Off => "off",
            Predecode::Jal => "jal",
            Predecode::Pair => "pair",
            Predecode::Both => "both",
        };
        parts.push(format!("predecode:{predecode}"));
    }
    parts.join("+")
}

const BPU_SYNTAX: &str = "expected off or bimodal:entries:targets, gshare:entries:targets:history or tage:entries:targets:counter:useful:tables";

const BPU_OPTIONS: [&str; 17] = [
    "ras",
    "pht",
    "btb",
    "protect",
    "returns",
    "predecode",
    "targets",
    "index",
    "snapshots",
    "ways",
    "fill",
    "restart",
    "read",
    "target",
    "lookup",
    "train",
    "history",
];

fn bpu_size(text: &str) -> io::Result<u32> {
    text.parse()
        .map_err(|_| invalid("BPU sizes must be powers of two from 2 to 4096"))
}

fn bpu_choice(
    options: &HashMap<String, &str>,
    key: &str,
    default: bool,
    choices: &[(&str, bool)],
    message: &str,
) -> io::Result<bool> {
    let Some(&text) = options.get(key) else {
        return Ok(default);
    };
    choices
        .iter()
        .copied()
        .find(|&(name, _)| name == text)
        .map(|(_, value)| value)
        .ok_or_else(|| invalid(message))
}

fn bpu_storage(options: &HashMap<String, &str>, key: &str, default: bool) -> io::Result<bool> {
    match options.get(key).copied() {
        None => Ok(default),
        Some("regs") => Ok(true),
        Some("ram") => Ok(false),
        Some(_) => Err(invalid(format!("{key} must be regs or ram"))),
    }
}

fn bpu_predecode(options: &HashMap<String, &str>) -> io::Result<Predecode> {
    match options.get("predecode").copied() {
        None => Ok(Predecode::Off),
        Some("off") => Ok(Predecode::Off),
        Some("jal") => Ok(Predecode::Jal),
        Some("pair") => Ok(Predecode::Pair),
        Some("both") => Ok(Predecode::Both),
        Some(_) => Err(invalid("predecode must be off, jal, pair or both")),
    }
}

fn bpu_target_policy(
    options: &HashMap<String, &str>,
    default: TargetPolicy,
) -> io::Result<TargetPolicy> {
    match options.get("targets").copied() {
        None => Ok(default),
        Some("shared") => Ok(TargetPolicy::Shared),
        Some("split") => Ok(TargetPolicy::Split),
        Some("conditional") => Ok(TargetPolicy::Conditional),
        Some(_) => Err(invalid("targets must be shared, split or conditional")),
    }
}

fn bpu_options<'a>(fields: impl Iterator<Item = &'a str>) -> io::Result<HashMap<String, &'a str>> {
    let mut options = HashMap::new();
    for modifier in fields {
        let mut parts = modifier.split(':');
        let (Some(key), Some(value), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(invalid(format!("malformed bpu modifier '{modifier}'")));
        };
        require!(
            BPU_OPTIONS.contains(&key),
            invalid(format!(
                "unknown bpu option '{key}' (unsupported by the native BPU)"
            ))
        );
        let previous = options.insert(key.to_owned(), value);
        require!(
            previous.is_none(),
            invalid(format!("duplicate bpu option '{key}'"))
        );
    }
    Ok(options)
}

fn bpu_strategy(head: &str) -> io::Result<(u32, u32, Direction)> {
    let parts: Vec<_> = head.split(':').collect();
    match parts.as_slice() {
        ["bimodal", entries, targets] => {
            Ok((bpu_size(entries)?, bpu_size(targets)?, Direction::Bimodal))
        }
        ["gshare", entries, targets, history] => {
            let history = history
                .parse()
                .map_err(|_| invalid("gshare history must be from 1 to 256"))?;
            Ok((
                bpu_size(entries)?,
                bpu_size(targets)?,
                Direction::GShare { history },
            ))
        }
        ["tage", entries, targets, counter, useful, banks] => {
            let counter_bits = counter
                .parse()
                .map_err(|_| invalid("TAGE counter bits must be from 2 to 8"))?;
            let useful_bits = useful
                .parse()
                .map_err(|_| invalid("TAGE useful bits must be from 1 to 8"))?;
            let mut tables = [None; 8];
            for (index, bank) in banks.split(',').enumerate() {
                require!(
                    index < tables.len(),
                    invalid(format!("TAGE supports at most {} tables", tables.len()))
                );
                let table: Vec<_> = bank.split('/').collect();
                let [size, history, tag] = table.as_slice() else {
                    return Err(invalid(format!(
                        "malformed TAGE table '{bank}', expected entries/history/tag"
                    )));
                };
                tables[index] = Some(TaggedTable {
                    entries: bpu_size(size)?,
                    history: history
                        .parse()
                        .map_err(|_| invalid("TAGE table history must be from 1 to 256"))?,
                    tag: tag
                        .parse()
                        .map_err(|_| invalid("TAGE table tag must be from 2 to 30"))?,
                });
            }
            Ok((
                bpu_size(entries)?,
                bpu_size(targets)?,
                Direction::Tage {
                    tables,
                    counter_bits,
                    useful_bits,
                },
            ))
        }
        _ => Err(invalid(BPU_SYNTAX)),
    }
}

pub(super) fn parse_bpu(value: &str, isa: rtl_core::Isa) -> io::Result<BpuConfig> {
    let token = value.trim().to_ascii_lowercase();
    let mut fields = token.split('+');
    let head = fields.next().unwrap_or_default();
    let (entries, targets, direction) = bpu_strategy(head)?;
    let options = bpu_options(fields)?;
    let ras_depth = options
        .get("ras")
        .map(|text| {
            text.parse().map_err(|_| {
                invalid(format!(
                    "bad ras depth '{text}': depth must be from 1 to 4096"
                ))
            })
        })
        .transpose()?;
    let return_entries = match options.get("returns").copied() {
        None if ras_depth.is_some() && targets <= 4 => targets,
        None => 0,
        Some("btb") => {
            require!(ras_depth.is_some(), invalid("returns requires ras"));
            0
        }
        Some(text) => text
            .parse::<NonZeroU32>()
            .map(NonZeroU32::get)
            .map_err(|_| invalid("BPU sizes must be powers of two from 2 to 4096"))?,
    };
    let ways = match options.get("ways") {
        None => 1,
        Some(text) => text
            .parse()
            .map_err(|_| invalid("ways must be 1 or a power of two from 2 to 4096"))?,
    };
    let protection = match options.get("protect").copied() {
        None if targets <= 4 && ways == 1 => 15,
        None => 0,
        Some(text) => text
            .parse::<u32>()
            .map_err(|_| invalid("protect must be a non-negative integer"))?,
    };
    let pht_regs = bpu_storage(&options, "pht", entries <= 64)?;
    let btb_regs = bpu_storage(&options, "btb", false)?;
    let predecode = bpu_predecode(&options)?;
    let target_policy = bpu_target_policy(
        &options,
        if direction == Direction::Bimodal {
            TargetPolicy::Shared
        } else {
            TargetPolicy::Split
        },
    )?;
    let hash = bpu_choice(
        &options,
        "index",
        false,
        &[("low", false), ("xor", true)],
        "index must be low or xor",
    )?;
    let snapshots = match options.get("snapshots").copied() {
        None => 8,
        Some(text) => {
            require!(
                direction != Direction::Bimodal,
                invalid("snapshots require history")
            );
            require!(
                !isa.has_c,
                invalid("compressed fetch has no per-request snapshot queue")
            );
            bpu_size(text)
                .map_err(|_| invalid("snapshots must be a power of two from 2 to 4096"))?
        }
    };
    let piped_fill = bpu_choice(
        &options,
        "fill",
        false,
        &[("direct", false), ("pipe", true)],
        "fill must be direct or pipe",
    )?;
    let early_restart = bpu_choice(
        &options,
        "restart",
        false,
        &[("registered", false), ("early", true)],
        "restart must be registered or early",
    )?;
    let ahead = bpu_choice(
        &options,
        "read",
        false,
        &[("next", false), ("ahead", true)],
        "read must be next or ahead",
    )?;
    let compact_target = bpu_choice(
        &options,
        "target",
        false,
        &[("full", false), ("page", true)],
        "target must be full or page",
    )?;
    let staged = bpu_choice(
        &options,
        "lookup",
        false,
        &[("inline", false), ("staged", true)],
        "lookup must be inline or staged",
    )?;
    let pipelined = bpu_choice(
        &options,
        "train",
        false,
        &[("direct", false), ("pipe", true)],
        "train must be direct or pipe",
    )?;
    let speculative = bpu_choice(
        &options,
        "history",
        false,
        &[("resolved", false), ("spec", true)],
        "history must be resolved or spec",
    )?;
    let config = BpuConfig {
        entries,
        targets,
        ras_depth,
        return_entries,
        predecode,
        btb_regs,
        pht_regs,
        protection,
        direction,
        target_policy,
        hash,
        speculative,
        pipelined,
        ways,
        piped_fill,
        staged,
        snapshots,
        early_restart,
        ahead,
        compact_target,
    };
    config.validate().map_err(invalid)?;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_bpu(token: &str) -> io::Result<BpuConfig> {
        super::parse_bpu(token, rtl_core::Isa::i(rtl_core::Xlen::Rv32))
    }

    fn parse(token: &str) -> BpuConfig {
        let config = parse_bpu(token).unwrap();
        assert_eq!(parse_bpu(&bpu_name(config)).unwrap(), config, "{token}");
        config
    }

    fn tage_tables(tables: &[(u32, u32, u32)]) -> [Option<TaggedTable>; 8] {
        std::array::from_fn(|index| {
            tables
                .get(index)
                .map(|&(entries, history, tag)| TaggedTable {
                    entries,
                    history,
                    tag,
                })
        })
    }

    #[test]
    fn bpu_parses_strategy_defaults_and_modifiers() {
        assert_eq!(parse("bimodal:64:4"), BpuConfig::BASELINE);
        assert_eq!(
            parse("bimodal:64:4+ras:8"),
            BpuConfig {
                ras_depth: Some(8),
                return_entries: 4,
                ..BpuConfig::BASELINE
            }
        );
        assert_eq!(parse("bimodal:64:8+ras:4").return_entries, 0);
        assert_eq!(parse("bimodal:64:8+ras:4").protection, 0);
        assert_eq!(parse("bimodal:64:4+ras:4+returns:btb").return_entries, 0);
        assert_eq!(
            parse("bimodal:64:4+returns:16+ras:4"),
            BpuConfig {
                ras_depth: Some(4),
                return_entries: 16,
                ..BpuConfig::BASELINE
            }
        );
        assert_eq!(
            parse(
                "bimodal:64:4+ras:4096+returns:2+predecode:both+btb:regs+pht:regs+index:xor+targets:conditional+ways:2+fill:pipe+restart:early"
            ),
            BpuConfig {
                ras_depth: Some(4096),
                return_entries: 2,
                predecode: Predecode::Both,
                btb_regs: true,
                protection: 0,
                target_policy: TargetPolicy::Conditional,
                hash: true,
                ways: 2,
                piped_fill: true,
                early_restart: true,
                ..BpuConfig::BASELINE
            }
        );
        assert_eq!(
            parse(
                "bimodal:64:4+index:low+targets:shared+history:resolved+train:direct+ways:1+fill:direct+lookup:inline+restart:registered+pht:regs+btb:ram+protect:15+read:next+target:full"
            ),
            BpuConfig::BASELINE
        );
        assert_eq!(parse("bimodal:64:32+ways:8").ways, 8);
        assert_eq!(
            parse(
                "gshare:64:32:6+ras:2+returns:4+predecode:both+index:xor+targets:conditional+history:spec"
            ),
            BpuConfig {
                targets: 32,
                ras_depth: Some(2),
                return_entries: 4,
                predecode: Predecode::Both,
                protection: 0,
                direction: Direction::GShare { history: 6 },
                target_policy: TargetPolicy::Conditional,
                hash: true,
                speculative: true,
                ..BpuConfig::BASELINE
            }
        );
        assert_eq!(
            parse("gshare:32:8:16"),
            BpuConfig {
                entries: 32,
                targets: 8,
                protection: 0,
                direction: Direction::GShare { history: 16 },
                target_policy: TargetPolicy::Split,
                ..BpuConfig::BASELINE
            }
        );
        assert_eq!(
            parse(
                "tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+pht:regs+ras:2+returns:4+predecode:both+btb:regs+protect:0+index:xor+targets:conditional+history:spec+train:pipe+ways:4+fill:pipe+lookup:staged+snapshots:4+restart:early+read:ahead+target:page"
            ),
            BpuConfig {
                targets: 32,
                ras_depth: Some(2),
                return_entries: 4,
                predecode: Predecode::Both,
                btb_regs: true,
                protection: 0,
                ahead: true,
                compact_target: true,
                direction: Direction::Tage {
                    tables: tage_tables(&[(16, 4, 6), (16, 8, 7), (16, 16, 8), (16, 32, 9),]),
                    counter_bits: 3,
                    useful_bits: 2,
                },
                target_policy: TargetPolicy::Conditional,
                hash: true,
                speculative: true,
                pipelined: true,
                ways: 4,
                piped_fill: true,
                staged: true,
                snapshots: 4,
                early_restart: true,
                ..BpuConfig::BASELINE
            }
        );
        assert_eq!(
            parse("tage:64:8:3:2:8/4/5,8/8/6"),
            BpuConfig {
                targets: 8,
                protection: 0,
                direction: Direction::Tage {
                    tables: tage_tables(&[(8, 4, 5), (8, 8, 6)]),
                    counter_bits: 3,
                    useful_bits: 2,
                },
                target_policy: TargetPolicy::Split,
                ..BpuConfig::BASELINE
            }
        );
    }

    #[test]
    fn bpu_parses_storage_protection_read_and_page_target() {
        assert!(parse("bimodal:64:4").pht_regs);
        assert!(!parse("bimodal:128:4").pht_regs);
        assert_eq!(parse("bimodal:128:4").protection, 15);
        assert!(!parse("gshare:128:128:6").pht_regs);
        assert_eq!(parse("gshare:128:128:6").protection, 0);

        let pht_ram = parse("bimodal:32:8+pht:ram+btb:regs");
        assert!(!pht_ram.pht_regs);
        assert!(pht_ram.btb_regs);
        let pht_regs = parse("bimodal:128:8+pht:regs+btb:ram");
        assert!(pht_regs.pht_regs);
        assert!(!pht_regs.btb_regs);

        assert_eq!(parse("bimodal:32:8+protect:3").protection, 3);
        assert_eq!(parse("bimodal:32:8+protect:0").protection, 0);
        assert_eq!(parse("bimodal:32:4").protection, 15);
        assert_eq!(parse("bimodal:32:4+protect:0").protection, 0);
        assert_eq!(parse("bimodal:32:4+ways:2").protection, 0);

        assert!(!parse("bimodal:32:8").ahead);
        assert!(parse("bimodal:32:8+read:ahead").ahead);
        assert!(!parse("bimodal:32:8+read:next").ahead);

        assert!(!parse("bimodal:32:8+targets:conditional").compact_target);
        assert!(parse("bimodal:32:8+targets:conditional+target:page").compact_target);
        assert!(!parse("bimodal:32:8+targets:conditional+target:full").compact_target);
        assert!(parse("gshare:64:32:6+targets:conditional+target:page").compact_target);
    }

    #[test]
    fn bpu_parses_predecode_modes() {
        for (token, mode) in [
            ("bimodal:32:8+predecode:off", Predecode::Off),
            ("bimodal:32:8+predecode:jal", Predecode::Jal),
            ("bimodal:32:8+predecode:pair", Predecode::Pair),
            ("bimodal:32:8+predecode:both", Predecode::Both),
        ] {
            assert_eq!(parse(token).predecode, mode);
        }
    }

    #[test]
    fn bpu_rejects_malformed_unsupported_and_duplicate_modifiers() {
        for token in [
            "bimodal",
            "bimodal:32",
            "bimodal:32:8:16",
            "gshare",
            "gshare:64:32",
            "gshare:64:32:6:1",
            "tage:64:32:3:2",
            "bimodal:32:8+",
            "bimodal:32:8++ras:4",
            "bimodal:32:8+ras",
            "bimodal:32:8+ras:",
            "bimodal:32:8+ras:4:5",
            "bimodal:32:8+ras:0",
            "bimodal:32:8+ras:4097",
            "bimodal:1:8",
            "bimodal:32:3",
            "bimodal:8192:8",
            "bimodal:32:8+returns:btb",
            "bimodal:32:8+returns:8",
            "bimodal:32:8+ras:4+returns:0",
            "bimodal:32:8+ras:4+returns:3",
            "bimodal:32:8+ras:4+returns:8192",
            "bimodal:32:8+predecode:maybe",
            "bimodal:32:8+btb:other",
            "bimodal:32:8+pht:other",
            "bimodal:32:8+protect:-1",
            "bimodal:32:8+protect:abc",
            "bimodal:32:8+protect:",
            "bimodal:32:8+read:later",
            "bimodal:32:8+target:page",
            "bimodal:32:8+targets:split+target:page",
            "bimodal:32:8+target:partial",
            "bimodal:32:8+read:next+read:next",
            "bimodal:32:8+target:full+target:full",
            "bimodal:32:8+index:hash",
            "bimodal:32:8+targets:local",
            "bimodal:32:8+history:always",
            "bimodal:32:8+train:always",
            "bimodal:32:8+fill:always",
            "bimodal:32:8+lookup:always",
            "bimodal:32:8+restart:always",
            "bimodal:32:8+ways:0",
            "bimodal:32:8+ways:3",
            "bimodal:32:8+ways:8192",
            "bimodal:32:8+ways:2+protect:1",
            "bimodal:32:4+ways:2+protect:15",
            "bimodal:32:8+snapshots:4",
            "bimodal:32:8+snapshots:8",
            "gshare:64:32:0",
            "gshare:64:32:257",
            "gshare:64:32:6+target:page",
            "tage:64:32:1:2:16/4/6",
            "tage:64:32:9:2:16/4/6",
            "tage:64:32:3:0:16/4/6",
            "tage:64:32:3:9:16/4/6",
            "tage:64:32:3:2:",
            "tage:64:32:3:2:16/4",
            "tage:64:32:3:2:1/4/6",
            "tage:64:32:3:2:8192/4/6",
            "tage:64:32:3:2:16/0/6",
            "tage:64:32:3:2:16/257/6",
            "tage:64:32:3:2:16/4/1",
            "tage:64:32:3:2:16/4/31",
            "tage:64:32:3:2:16/8/6,16/4/6",
            "tage:64:32:3:2:8/4/5,8/4/6",
            "tage:64:32:3:2:16/4/6+snapshots:1",
            "tage:64:32:3:2:16/4/6+snapshots:3",
            "tage:64:32:3:2:16/4/6+snapshots:8192",
            "bimodal:32:8+history:spec",
            "gshare:64:32:6+targets:shared",
            "bimodal:32:8+lookup:staged",
            "bimodal:32:8+train:pipe",
            "gshare:64:32:6+lookup:staged",
            "bimodal:32:8+fill:pipe",
            "bimodal:32:8+restart:early",
            "bimodal:32:8+ways:16",
            "bimodal:32:2+ways:2",
            "bimodal:64:8+ras:2+targets:conditional",
            "bimodal:64:8+ras:2+returns:btb+targets:conditional",
            "bimodal:32:8+ras:4+ras:8",
            "bimodal:32:8+ras:4+returns:btb+returns:8",
            "bimodal:32:8+predecode:jal+predecode:pair",
            "bimodal:32:8+btb:regs+btb:regs",
            "bimodal:32:8+pht:regs+pht:regs",
            "bimodal:32:8+protect:1+protect:2",
        ] {
            assert!(parse_bpu(token).is_err(), "accepted {token}");
        }
        for (option, first, second) in [
            ("index", "xor", "low"),
            ("protect", "1", "2"),
            ("targets", "split", "conditional"),
            ("history", "spec", "resolved"),
            ("train", "pipe", "direct"),
            ("ways", "2", "4"),
            ("fill", "pipe", "direct"),
            ("lookup", "staged", "inline"),
            ("snapshots", "4", "2"),
            ("restart", "early", "registered"),
            ("read", "next", "ahead"),
            ("target", "full", "page"),
        ] {
            let token = format!("tage:64:32:3:2:16/4/6+{option}:{first}+{option}:{second}");
            let error = parse_bpu(&token).unwrap_err().to_string();
            assert!(error.contains("duplicate bpu option"), "{token}: {error}");
        }
        let many = (1..=9)
            .map(|history| format!("8/{history}/5"))
            .collect::<Vec<_>>()
            .join(",");
        let error = parse_bpu(&format!("tage:64:32:3:2:{many}"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("at most 8 tables"), "{error}");
    }

    #[test]
    fn bpu_rejection_messages_identify_the_constraint() {
        for (token, message) in [
            ("bimodal:32:8+returns:8", "returns requires ras"),
            ("bimodal:32:8+ras:0", "ras depth"),
            ("bimodal:32:8+predecode:maybe", "predecode must be"),
            ("bimodal:32:8+btb:other", "btb must be regs or ram"),
            ("bimodal:32:8+pht:other", "pht must be regs or ram"),
            ("bimodal:32:8+pht:regs+pht:regs", "duplicate bpu option"),
            ("bimodal:32:8+ras:4+ras:8", "duplicate bpu option"),
            ("bimodal:32:8+protect:-1", "non-negative"),
            ("bimodal:32:8+protect:abc", "non-negative"),
            ("bimodal:32:8+read:later", "read must be next or ahead"),
            ("bimodal:32:8+target:page", "conditional branches"),
            ("bimodal:32:8+target:partial", "target must be full or page"),
            ("bimodal:32:8+ways:2+protect:1", "zero protection"),
            ("bimodal:32:8+snapshots:4", "snapshots require history"),
            ("bimodal:32:8+history:spec", "speculation requires history"),
            ("gshare:64:32:6+targets:shared", "history requires"),
            ("bimodal:32:8+lookup:staged", "require TAGE"),
            ("bimodal:32:8+fill:pipe", "multiway BTB"),
            ("bimodal:32:8+restart:early", "correction source"),
            ("bimodal:32:8+ways:16", "at least two sets"),
            (
                "bimodal:64:8+ras:2+returns:btb+targets:conditional",
                "conditional targets require",
            ),
            ("tage:64:32:3:2:16/8/7,16/4/6", "strictly increase"),
            ("gshare:64:32:257", "gshare history"),
            ("tage:64:32:3:2:16/4/6+snapshots:3", "power of two"),
            ("bimodal:32", "expected off or bimodal:entries:targets"),
        ] {
            let error = parse_bpu(token).unwrap_err().to_string();
            assert!(error.contains(message), "{token}: {error}");
        }
    }
}
