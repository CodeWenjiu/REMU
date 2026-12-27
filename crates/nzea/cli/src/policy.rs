use super::Target;
use nzea_core::{
    BpuConfig, BypassLevel, CorePolicy, Direction, Predecode, TaggedTable, TargetPolicy,
    back::int::{AluStyle, DivStyle, MulStyle},
};
use std::{collections::HashMap, io};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Profile {
    Baseline,
    Area,
    Ppa,
    Freq,
    Ipc,
}

impl Profile {
    fn parse(token: &str) -> io::Result<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "baseline" => Ok(Self::Baseline),
            "area" => Ok(Self::Area),
            "ppa" => Ok(Self::Ppa),
            "freq" => Ok(Self::Freq),
            "ipc" => Ok(Self::Ipc),
            _ => Err(bpu_error(format!(
                "unknown profile '{token}'; known: baseline, area, ppa, freq, ipc"
            ))),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Area => "area",
            Self::Ppa => "ppa",
            Self::Freq => "freq",
            Self::Ipc => "ipc",
        }
    }
}

#[derive(clap::Args)]
pub(super) struct PolicyArgs {
    #[arg(long, value_name = "baseline|area|ppa|freq|ipc")]
    profile: Option<String>,
    #[arg(long, value_parser = ["compact", "carry", "fast"])]
    alu: Option<String>,
    #[arg(long, value_parser = ["balanced", "deep-pipe", "dsp", "iterative"])]
    mul: Option<String>,
    #[arg(long, value_parser = ["restoring1b", "early-out", "radix4"])]
    div: Option<String>,
    #[arg(long, value_parser = ["execute", "commit", "none"])]
    bypass: Option<String>,
    #[arg(long, alias = "lsqDepth", value_name = "0|2|4|8")]
    lsq_depth: Option<u32>,
    #[arg(long, value_name = "none|isolate")]
    power: Option<String>,
    #[arg(
        long = "csrPath",
        alias = "csr-path",
        value_name = "per-entry|sideband"
    )]
    csr_path: Option<String>,
    #[arg(long, value_name = "sb<0|2|4>:<lsu|cq>")]
    mem: Option<String>,
    #[arg(long, value_name = "serial|pipelined")]
    fpu: Option<String>,
    #[arg(long, value_name = "coupled|ibuf0|ibuf2|ibuf4|ibuf8")]
    front: Option<String>,
    #[arg(long, value_name = "single")]
    issue: Option<String>,
    #[arg(long, value_name = "off|bimodal|gshare|tage[+option:value]*")]
    bpu: Option<String>,
}

impl PolicyArgs {
    pub(super) fn profile_name(&self) -> &str {
        match self.profile.as_deref() {
            None => Profile::Baseline.name(),
            Some(token) => Profile::parse(token)
                .map(Profile::name)
                .unwrap_or_else(|_| Profile::Baseline.name()),
        }
    }

    pub(super) fn resolve(
        &self,
        target: Target,
        has_m: bool,
        has_c: bool,
    ) -> io::Result<CorePolicy> {
        let invalid = |s| io::Error::new(io::ErrorKind::InvalidInput, s);
        let profile = match self.profile.as_deref() {
            None => Profile::Baseline,
            Some(token) => Profile::parse(token)?,
        };
        let cpu = matches!(target, Target::Core | Target::Tile | Target::Fpga);
        if profile != Profile::Baseline && !cpu {
            return Err(invalid("--profile requires a processor target"));
        }
        if !cpu
            && (self.bypass.is_some()
                || self.lsq_depth.is_some()
                || self.bpu.is_some()
                || self.power.is_some()
                || self.csr_path.is_some()
                || self.mem.is_some()
                || self.fpu.is_some()
                || self.issue.is_some())
        {
            return Err(invalid(
                "bypass, LSQ, BPU, power, CSR, mem, FPU and issue require a processor target",
            ));
        }
        if (self.mul.is_some() || self.div.is_some())
            && (!has_m || !(cpu || target == Target::IntPath))
        {
            return Err(invalid("mul and div require an M-enabled integer path"));
        }
        if self.alu.is_some() && !(cpu || matches!(target, Target::Alu | Target::IntPath)) {
            return Err(invalid("alu requires a target containing an ALU"));
        }
        let mut policy = profile_preset(profile)?;
        if !cpu {
            policy.alu = AluStyle::Carry;
        }
        if let Some(alu) = self.alu.as_deref() {
            policy.alu = match alu {
                "compact" => AluStyle::Compact,
                "carry" => AluStyle::Carry,
                "fast" => AluStyle::Fast,
                other => {
                    return Err(bpu_error(format!(
                        "unknown alu style '{other}'; known: compact, carry, fast"
                    )));
                }
            };
        }
        if let Some(mul) = self.mul.as_deref() {
            policy.mul = match mul {
                "balanced" => MulStyle::Balanced,
                "deep-pipe" => MulStyle::DeepPipe,
                "dsp" => MulStyle::Dsp,
                "iterative" => MulStyle::Iterative,
                other => {
                    return Err(bpu_error(format!(
                        "unknown mul style '{other}'; known: balanced, deep-pipe, dsp, iterative"
                    )));
                }
            };
        }
        if let Some(div) = self.div.as_deref() {
            policy.div = match div {
                "restoring1b" => DivStyle::Restoring1b,
                "early-out" => DivStyle::EarlyOut,
                "radix4" => DivStyle::Radix4,
                other => {
                    return Err(bpu_error(format!(
                        "unknown div style '{other}'; known: restoring1b, early-out, radix4"
                    )));
                }
            };
        }
        if let Some(bypass) = self.bypass.as_deref() {
            policy.bypass = match bypass {
                "none" => BypassLevel::None,
                "commit" => BypassLevel::Commit,
                "execute" => BypassLevel::Execute,
                other => {
                    return Err(bpu_error(format!(
                        "unknown bypass level '{other}'; known: none, commit, execute"
                    )));
                }
            };
        }
        if let Some(depth) = self.lsq_depth {
            if !(depth == 0 || (depth >= 2 && depth.is_power_of_two())) {
                return Err(invalid(
                    "LSQ depth must be 0 or a power of two of at least 2",
                ));
            }
            policy.lsq_depth = depth;
        }
        if let Some(front) = &self.front {
            if !cpu {
                return Err(invalid("--front requires a processor target"));
            }
            policy.ibuf_depth = parse_front(front)?;
        }
        policy.bpu = match self.bpu.as_deref().map(str::trim) {
            Some(value) if value.eq_ignore_ascii_case("off") => None,
            None if has_c => None,
            None => policy.bpu,
            Some(_) if has_c => return Err(invalid("compressed fetch requires --bpu off")),
            Some(value) => Some(parse_bpu(value)?),
        };
        if let Some(power) = self.power.as_deref() {
            policy.operand_isolation = parse_power(power)?;
        }
        if let Some(csr) = self.csr_path.as_deref() {
            policy.per_entry_csr = parse_csr_path(csr)?;
        }
        if let Some(mem) = self.mem.as_deref() {
            let (depth, lsu) = parse_mem(mem)?;
            policy.store_buffer_depth = depth;
            policy.lsu_format_in_lsu = lsu;
        }
        if let Some(fpu) = self.fpu.as_deref() {
            policy.pipelined_fpu = parse_fpu(fpu)?;
        }
        if let Some(issue) = self.issue.as_deref() {
            parse_issue(issue)?;
        }
        if target == Target::Fpga {
            policy.alu = AluStyle::Carry;
            if policy.mul == MulStyle::Balanced && has_m {
                policy.mul = MulStyle::Dsp;
            }
            if let Some(bpu) = policy.bpu.as_mut()
                && bpu.targets <= 4
            {
                bpu.btb_regs = true;
            }
            if policy.lsq_depth > 0 && policy.store_buffer_depth == 0 {
                policy.lsu_format_in_lsu = false;
            }
        }
        if policy.store_buffer_depth > 0 && policy.lsq_depth == 0 {
            return Err(invalid(
                "store buffer requires a completion queue (lsqDepth > 0)",
            ));
        }
        if has_c && policy.ibuf_depth != 0 {
            return Err(invalid("compressed fetch requires a coupled frontend"));
        }
        Ok(policy)
    }

    pub(super) fn resolved_bpu(&self, default: Option<BpuConfig>) -> Option<String> {
        match self.bpu.as_deref() {
            Some(value) if value.trim().eq_ignore_ascii_case("off") => None,
            Some(value) => Some(value.to_owned()),
            None => default.map(bpu_name),
        }
    }
}

fn profile_preset(profile: Profile) -> io::Result<CorePolicy> {
    let baseline = CorePolicy::BASELINE;
    Ok(match profile {
        Profile::Baseline => baseline,
        Profile::Area => CorePolicy {
            bypass: BypassLevel::Commit,
            bpu: None,
            lsq_depth: 0,
            mul: MulStyle::Iterative,
            ..baseline
        },
        Profile::Ppa => CorePolicy {
            bpu: Some(parse_bpu(
                "bimodal:64:8+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional",
            )?),
            div: DivStyle::EarlyOut,
            store_buffer_depth: 2,
            pipelined_fpu: true,
            ..baseline
        },
        Profile::Freq => CorePolicy {
            bpu: Some(BpuConfig::BASELINE),
            alu: AluStyle::Fast,
            mul: MulStyle::DeepPipe,
            div: DivStyle::EarlyOut,
            operand_isolation: false,
            store_buffer_depth: 2,
            pipelined_fpu: true,
            ..baseline
        },
        Profile::Ipc => CorePolicy {
            bpu: Some(parse_bpu(
                "tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged+fill:pipe+restart:early+read:ahead",
            )?),
            lsq_depth: 8,
            alu: AluStyle::Fast,
            div: DivStyle::Radix4,
            store_buffer_depth: 4,
            ibuf_depth: 8,
            pipelined_fpu: true,
            ..baseline
        },
    })
}

fn parse_front(token: &str) -> io::Result<u32> {
    let norm = token.trim().to_ascii_lowercase();
    if norm == "coupled" || norm == "ibuf0" {
        return Ok(0);
    }
    if let Some(depth) = norm.strip_prefix("ibuf") {
        let depth = depth
            .parse::<u32>()
            .map_err(|_| bpu_error(format!("bad ibuf depth '{token}'")))?;
        if depth == 0 || (depth >= 2 && depth.is_power_of_two()) {
            return Ok(depth);
        }
        return Err(bpu_error(format!(
            "ibufDepth must be 0 or a power of two >= 2, got {depth}"
        )));
    }
    Err(bpu_error(format!(
        "invalid front policy '{token}', expected coupled or ibuf<2|4|8>"
    )))
}

fn parse_power(token: &str) -> io::Result<bool> {
    match token.trim().to_ascii_lowercase().as_str() {
        "none" | "false" | "off" => Ok(false),
        "isolate" | "true" | "on" => Ok(true),
        other => Err(bpu_error(format!(
            "unknown power policy '{other}'; known: none, isolate"
        ))),
    }
}

fn parse_csr_path(token: &str) -> io::Result<bool> {
    match token.trim().to_ascii_lowercase().as_str() {
        "per-entry" | "perentry" => Ok(true),
        "sideband" => Ok(false),
        _ => Err(bpu_error(format!(
            "unknown csr path '{token}'; known: per-entry, sideband"
        ))),
    }
}

fn parse_mem(token: &str) -> io::Result<(u32, bool)> {
    let normalized = token.trim().to_ascii_lowercase();
    let parts: Vec<&str> = normalized.split(':').collect();
    match parts.as_slice() {
        [sb, fmt] if sb.starts_with("sb") => {
            let depth = sb
                .strip_prefix("sb")
                .unwrap_or_default()
                .parse::<u32>()
                .map_err(|_| bpu_error(format!("bad store buffer depth '{sb}'")))?;
            let lsu = match *fmt {
                "lsu" => true,
                "cq" => false,
                other => {
                    return Err(bpu_error(format!(
                        "unknown lsu format location '{other}'; known: lsu, cq"
                    )));
                }
            };
            if !(depth == 0 || (depth >= 2 && depth.is_power_of_two())) {
                return Err(bpu_error(format!(
                    "storeBufferDepth must be 0 or a power of two >= 2, got {depth}"
                )));
            }
            Ok((depth, lsu))
        }
        _ => Err(bpu_error(format!(
            "invalid mem policy '{token}', expected sb<0|2|4>:<lsu|cq>"
        ))),
    }
}

fn parse_fpu(token: &str) -> io::Result<bool> {
    match token.trim().to_ascii_lowercase().as_str() {
        "serial" => Ok(false),
        "pipelined" => Ok(true),
        _ => Err(bpu_error(format!(
            "unknown fpu style '{token}'; known: serial, pipelined"
        ))),
    }
}

fn parse_issue(token: &str) -> io::Result<()> {
    if token.trim().eq_ignore_ascii_case("single") {
        Ok(())
    } else {
        Err(bpu_error(format!(
            "unknown issue policy '{token}'; known: single"
        )))
    }
}

fn bpu_name(bpu: BpuConfig) -> String {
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
    let base_targets = if bpu.direction.history_bits() == 0 {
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

fn bpu_error(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn bpu_size(text: &str) -> io::Result<u32> {
    text.parse::<u32>()
        .ok()
        .filter(|value| value.is_power_of_two() && (2..=4096).contains(value))
        .ok_or_else(|| bpu_error("BPU sizes must be powers of two from 2 to 4096"))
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
        .ok_or_else(|| bpu_error(message))
}

fn bpu_storage(options: &HashMap<String, &str>, key: &str, default: bool) -> io::Result<bool> {
    match options.get(key).copied() {
        None => Ok(default),
        Some("regs") => Ok(true),
        Some("ram") => Ok(false),
        Some(_) => Err(bpu_error(format!("{key} must be regs or ram"))),
    }
}

fn bpu_predecode(options: &HashMap<String, &str>) -> io::Result<Predecode> {
    match options.get("predecode").copied() {
        None => Ok(Predecode::Off),
        Some("off") => Ok(Predecode::Off),
        Some("jal") => Ok(Predecode::Jal),
        Some("pair") => Ok(Predecode::Pair),
        Some("both") => Ok(Predecode::Both),
        Some(_) => Err(bpu_error("predecode must be off, jal, pair or both")),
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
        Some(_) => Err(bpu_error("targets must be shared, split or conditional")),
    }
}

fn bpu_options<'a>(fields: impl Iterator<Item = &'a str>) -> io::Result<HashMap<String, &'a str>> {
    let mut options = HashMap::new();
    for modifier in fields {
        let mut parts = modifier.split(':');
        let (Some(key), Some(value), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(bpu_error(format!("malformed bpu modifier '{modifier}'")));
        };
        if !BPU_OPTIONS.contains(&key) {
            return Err(bpu_error(format!(
                "unknown bpu option '{key}' (unsupported by the native BPU)"
            )));
        }
        if options.insert(key.to_owned(), value).is_some() {
            return Err(bpu_error(format!("duplicate bpu option '{key}'")));
        }
    }
    Ok(options)
}

fn bpu_strategy(head: &str) -> io::Result<(u32, u32, Direction)> {
    let parts: Vec<&str> = head.split(':').collect();
    match (parts.first().copied(), parts.len()) {
        (Some("bimodal"), 3) => Ok((bpu_size(parts[1])?, bpu_size(parts[2])?, Direction::Bimodal)),
        (Some("gshare"), 4) => {
            let history = parts[3]
                .parse::<u32>()
                .ok()
                .filter(|history| (1..=256).contains(history))
                .ok_or_else(|| bpu_error("gshare history must be from 1 to 256"))?;
            Ok((
                bpu_size(parts[1])?,
                bpu_size(parts[2])?,
                Direction::GShare { history },
            ))
        }
        (Some("tage"), 6) => {
            let counter_bits = parts[3]
                .parse::<u32>()
                .ok()
                .filter(|value| (2..=8).contains(value))
                .ok_or_else(|| bpu_error("TAGE counter bits must be from 2 to 8"))?;
            let useful_bits = parts[4]
                .parse::<u32>()
                .ok()
                .filter(|value| (1..=8).contains(value))
                .ok_or_else(|| bpu_error("TAGE useful bits must be from 1 to 8"))?;
            let mut tables: [Option<TaggedTable>; 8] = std::array::from_fn(|_| None);
            let mut previous_history = 0;
            for (index, bank) in parts[5].split(',').enumerate() {
                if index == tables.len() {
                    return Err(bpu_error("TAGE supports at most 8 tables"));
                }
                let table: Vec<&str> = bank.split('/').collect();
                if table.len() != 3 {
                    return Err(bpu_error(format!(
                        "malformed TAGE table '{bank}', expected entries/history/tag"
                    )));
                }
                let entries = bpu_size(table[0])?;
                let history = table[1]
                    .parse::<u32>()
                    .ok()
                    .filter(|history| (1..=256).contains(history))
                    .ok_or_else(|| bpu_error("TAGE table history must be from 1 to 256"))?;
                let tag = table[2]
                    .parse::<u32>()
                    .ok()
                    .filter(|tag| (2..=30).contains(tag))
                    .ok_or_else(|| bpu_error("TAGE table tag must be from 2 to 30"))?;
                if index > 0 && history <= previous_history {
                    return Err(bpu_error("TAGE table histories must strictly increase"));
                }
                previous_history = history;
                tables[index] = Some(TaggedTable {
                    entries,
                    history,
                    tag,
                });
            }
            Ok((
                bpu_size(parts[1])?,
                bpu_size(parts[2])?,
                Direction::Tage {
                    tables,
                    counter_bits,
                    useful_bits,
                },
            ))
        }
        _ => Err(bpu_error(BPU_SYNTAX)),
    }
}

fn parse_bpu(value: &str) -> io::Result<BpuConfig> {
    let token = value.trim().to_ascii_lowercase();
    let mut fields = token.split('+');
    let head = fields.next().unwrap_or_default();
    let (entries, targets, direction) = bpu_strategy(head)?;
    let options = bpu_options(fields)?;
    let history_bits = direction.history_bits();
    let is_tage = matches!(&direction, Direction::Tage { .. });
    let ras_depth = match options.get("ras").copied() {
        None => None,
        Some(text) => Some(
            text.parse::<u32>()
                .ok()
                .filter(|depth| (1..=4096).contains(depth))
                .ok_or_else(|| {
                    bpu_error(format!(
                        "bad ras depth '{text}': depth must be from 1 to 4096"
                    ))
                })?,
        ),
    };
    let explicit_returns = match options.get("returns").copied() {
        None => None,
        Some("btb") => Some(0),
        Some(text) => Some(bpu_size(text)?),
    };
    if explicit_returns.is_some() && ras_depth.is_none() {
        return Err(bpu_error("returns requires ras"));
    }
    let ways = match options.get("ways").copied() {
        None => 1,
        Some(text) => text
            .parse::<u32>()
            .ok()
            .filter(|count| *count == 1 || (count.is_power_of_two() && (2..=4096).contains(count)))
            .ok_or_else(|| bpu_error("ways must be 1 or a power of two from 2 to 4096"))?,
    };
    let protection = match options.get("protect").copied() {
        None if targets <= 4 && ways == 1 => 15,
        None => 0,
        Some(text) => text
            .parse::<u32>()
            .map_err(|_| bpu_error("protect must be a non-negative integer"))?,
    };
    let pht_regs = bpu_storage(&options, "pht", entries <= 64)?;
    let btb_regs = bpu_storage(&options, "btb", false)?;
    let return_entries = explicit_returns.unwrap_or(if ras_depth.is_some() && targets <= 4 {
        targets
    } else {
        0
    });
    let predecode = bpu_predecode(&options)?;
    let target_policy = bpu_target_policy(
        &options,
        if history_bits == 0 {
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
            if history_bits == 0 {
                return Err(bpu_error("snapshots require history"));
            }
            bpu_size(text)
                .map_err(|_| bpu_error("snapshots must be a power of two from 2 to 4096"))?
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
    if history_bits > 0 && target_policy == TargetPolicy::Shared {
        return Err(bpu_error("history requires conditional training"));
    }
    if speculative && history_bits == 0 {
        return Err(bpu_error("speculation requires history"));
    }
    if (pipelined || staged) && !is_tage {
        return Err(bpu_error(
            "staged lookup and pipelined training require TAGE",
        ));
    }
    if ways > targets / 2 {
        return Err(bpu_error("BTB needs at least two sets"));
    }
    if piped_fill && ways <= 1 {
        return Err(bpu_error("pipelined fills require a multiway BTB"));
    }
    if early_restart && !staged && predecode == Predecode::Off {
        return Err(bpu_error("early restart requires a correction source"));
    }
    if compact_target && target_policy != TargetPolicy::Conditional {
        return Err(bpu_error(
            "page-relative BTB targets require conditional branches",
        ));
    }
    if ways > 1 && protection != 0 {
        return Err(bpu_error("multiway BTB requires zero protection"));
    }
    if target_policy == TargetPolicy::Conditional && ras_depth.is_some() && return_entries == 0 {
        return Err(bpu_error(
            "conditional targets require separate return tags with a RAS",
        ));
    }
    Ok(BpuConfig {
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Target;

    fn args(bpu: Option<&str>) -> PolicyArgs {
        PolicyArgs {
            profile: None,
            alu: None,
            mul: None,
            div: None,
            bypass: None,
            lsq_depth: None,
            power: None,
            csr_path: None,
            mem: None,
            fpu: None,
            front: None,
            issue: None,
            bpu: bpu.map(str::to_owned),
        }
    }

    fn parse(token: &str) -> BpuConfig {
        parse_bpu(token).unwrap()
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

    #[test]
    fn front_requires_a_supported_depth_and_fetch_path() {
        let mut args = args(None);
        for (policy, depth) in [
            ("coupled", 0),
            ("ibuf0", 0),
            ("ibuf2", 2),
            ("ibuf4", 4),
            ("ibuf8", 8),
        ] {
            args.front = Some(policy.to_owned());
            assert_eq!(
                args.resolve(Target::Core, false, false).unwrap().ibuf_depth,
                depth
            );
            assert_eq!(args.resolve(Target::Tile, true, true).is_ok(), depth == 0);
            assert!(args.resolve(Target::IntPath, true, false).is_err());
        }
        args.front = Some("ibuf3".to_owned());
        assert!(args.resolve(Target::Core, false, false).is_err());
    }

    #[test]
    fn resolve_keeps_off_and_compressed_policy() {
        assert!(
            args(Some("off"))
                .resolve(Target::Core, false, false)
                .unwrap()
                .bpu
                .is_none()
        );
        assert!(
            args(Some("off"))
                .resolve(Target::Core, false, true)
                .unwrap()
                .bpu
                .is_none()
        );
        assert!(
            args(None)
                .resolve(Target::Core, false, true)
                .unwrap()
                .bpu
                .is_none()
        );
        assert!(
            args(Some("bimodal:32:8"))
                .resolve(Target::Core, false, true)
                .is_err()
        );
        let resolved = args(Some("gshare:32:8:6+ras:4+predecode:jal"))
            .resolve(Target::Core, false, false)
            .unwrap();
        let bpu = resolved.bpu.unwrap();
        assert_eq!(bpu.ras_depth, Some(4));
        assert_eq!(bpu.predecode, Predecode::Jal);
        assert_eq!(bpu.direction, Direction::GShare { history: 6 });
        assert!(bpu.pht_regs);
        assert_eq!(bpu.protection, 0);
        assert!(!bpu.ahead);
        assert!(!bpu.compact_target);
    }

    #[test]
    fn resolved_bpu_keeps_requested_configuration() {
        let default = CorePolicy::BASELINE.bpu;
        assert_eq!(
            args(None).resolved_bpu(default),
            Some("bimodal:64:4".to_owned())
        );
        assert_eq!(
            args(Some("bimodal:32:8+ras:4+predecode:both")).resolved_bpu(default),
            Some("bimodal:32:8+ras:4+predecode:both".to_owned())
        );
        assert_eq!(
            args(Some(
                "bimodal:64:8+targets:conditional+target:page+pht:ram+btb:regs+protect:0+read:ahead"
            ))
            .resolved_bpu(default),
            Some(
                "bimodal:64:8+targets:conditional+target:page+pht:ram+btb:regs+protect:0+read:ahead"
                    .to_owned()
            )
        );
        assert_eq!(
            args(Some(
                "tage:64:32:3:2:16/4/6,16/8/7+train:pipe+lookup:staged"
            ))
            .resolved_bpu(default),
            Some("tage:64:32:3:2:16/4/6,16/8/7+train:pipe+lookup:staged".to_owned())
        );
        assert_eq!(args(Some("off")).resolved_bpu(default), None);
    }
}
