use super::Predecode;
use nzea_macro::require;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetPolicy {
    Shared,
    Split,
    Conditional,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaggedTable {
    pub entries: u32,
    pub history: u32,
    pub tag: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Bimodal,
    GShare {
        history: u32,
    },
    Tage {
        tables: [Option<TaggedTable>; 8],
        counter_bits: u32,
        useful_bits: u32,
    },
}

fn is_table_size(n: u32) -> bool {
    n.is_power_of_two() && (2..=4096).contains(&n)
}

fn validate_table_size(entries: u32) -> Result<(), String> {
    require!(
        is_table_size(entries),
        "BPU sizes must be powers of two from 2 to 4096"
    );
    Ok(())
}

impl Direction {
    fn validate(self) -> Result<(), String> {
        match self {
            Direction::Bimodal => {}
            Direction::GShare { history } => {
                require!(
                    (1..=256).contains(&history),
                    "gshare history must be from 1 to 256"
                );
            }
            Direction::Tage {
                tables,
                counter_bits,
                useful_bits,
            } => {
                require!(
                    (2..=8).contains(&counter_bits),
                    "TAGE counter bits must be from 2 to 8"
                );
                require!(
                    (1..=8).contains(&useful_bits),
                    "TAGE useful bits must be from 1 to 8"
                );
                let mut previous = 0;
                for table in tables.into_iter().flatten() {
                    validate_table_size(table.entries)?;
                    require!(
                        (1..=256).contains(&table.history),
                        "TAGE table history must be from 1 to 256"
                    );
                    require!(
                        (2..=30).contains(&table.tag),
                        "TAGE table tag must be from 2 to 30"
                    );
                    require!(
                        table.history > previous,
                        "TAGE table histories must strictly increase"
                    );
                    previous = table.history;
                }
                require!(previous > 0, "TAGE requires at least one table");
            }
        }
        Ok(())
    }

    pub fn history_bits(self) -> u32 {
        match self {
            Self::Bimodal => 0,
            Self::GShare { history } => history,
            Self::Tage { tables, .. } => {
                tables
                    .iter()
                    .flatten()
                    .next_back()
                    .expect("empty TAGE")
                    .history
            }
        }
    }

    pub(super) fn evidence_bits(self) -> u32 {
        self.history_bits()
            + match self {
                Self::Tage { tables, .. } => 2 * tables.iter().flatten().count() as u32,
                _ => 0,
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BpuConfig {
    pub entries: u32,
    pub targets: u32,
    pub ras_depth: Option<u32>,
    pub return_entries: u32,
    pub predecode: Predecode,
    pub btb_regs: bool,
    pub pht_regs: bool,
    pub protection: u32,
    pub direction: Direction,
    pub target_policy: TargetPolicy,
    pub hash: bool,
    pub speculative: bool,
    pub pipelined: bool,
    pub ways: u32,
    pub piped_fill: bool,
    pub staged: bool,
    pub snapshots: u32,
    pub early_restart: bool,
    pub ahead: bool,
    pub compact_target: bool,
}

impl BpuConfig {
    pub const BASELINE: Self = Self {
        entries: 64,
        targets: 4,
        ras_depth: None,
        return_entries: 0,
        predecode: Predecode::Off,
        btb_regs: false,
        pht_regs: true,
        protection: 15,
        direction: Direction::Bimodal,
        target_policy: TargetPolicy::Shared,
        hash: false,
        speculative: false,
        pipelined: false,
        ways: 1,
        piped_fill: false,
        staged: false,
        snapshots: 8,
        early_restart: false,
        ahead: false,
        compact_target: false,
    };

    pub fn validate(self) -> Result<(), String> {
        validate_table_size(self.entries)?;
        validate_table_size(self.targets)?;
        self.direction.validate()?;
        if let Some(depth) = self.ras_depth {
            require!(
                (1..=4096).contains(&depth),
                "bad ras depth '{depth}': depth must be from 1 to 4096"
            );
        }
        if self.return_entries != 0 {
            validate_table_size(self.return_entries)?;
            require!(self.ras_depth.is_some(), "returns requires ras");
        }
        require!(
            self.ways == 1 || is_table_size(self.ways),
            "ways must be 1 or a power of two from 2 to 4096"
        );
        require!(
            is_table_size(self.snapshots),
            "snapshots must be a power of two from 2 to 4096"
        );
        let has_history = self.direction != Direction::Bimodal;
        require!(
            !has_history || self.target_policy != TargetPolicy::Shared,
            "history requires conditional training"
        );
        require!(
            !self.speculative || has_history,
            "speculation requires history"
        );
        require!(
            matches!(self.direction, Direction::Tage { .. }) || !(self.pipelined || self.staged),
            "staged lookup and pipelined training require TAGE"
        );
        require!(self.ways <= self.targets / 2, "BTB needs at least two sets");
        require!(
            !self.piped_fill || self.ways > 1,
            "pipelined fills require a multiway BTB"
        );
        require!(
            !self.early_restart || self.staged || self.predecode != Predecode::Off,
            "early restart requires a correction source"
        );
        require!(
            !self.compact_target || self.target_policy == TargetPolicy::Conditional,
            "page-relative BTB targets require conditional branches"
        );
        require!(
            self.ways == 1 || self.protection == 0,
            "multiway BTB requires zero protection"
        );
        require!(
            self.target_policy != TargetPolicy::Conditional
                || self.ras_depth.is_none()
                || self.return_entries > 0,
            "conditional targets require separate return tags with a RAS"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bpu_geometry_requires_whole_sets_and_consistent_returns() {
        let config = BpuConfig {
            entries: 2,
            targets: 4096,
            ways: 2048,
            protection: 0,
            piped_fill: true,
            ras_depth: Some(1),
            return_entries: 2,
            target_policy: TargetPolicy::Conditional,
            ..BpuConfig::BASELINE
        };
        config.validate().unwrap();
        for invalid in [
            BpuConfig { ways: 0, ..config },
            BpuConfig {
                ways: 4096,
                ..config
            },
            BpuConfig { ways: 1, ..config },
            BpuConfig {
                protection: 1,
                ..config
            },
            BpuConfig {
                ras_depth: None,
                ..config
            },
            BpuConfig {
                return_entries: 0,
                ..config
            },
        ] {
            assert!(invalid.validate().is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn tage_validates_tables_before_deriving_history_width() {
        let config = |tables| BpuConfig {
            direction: Direction::Tage {
                tables,
                counter_bits: 2,
                useful_bits: 1,
            },
            target_policy: TargetPolicy::Split,
            staged: true,
            early_restart: true,
            snapshots: 2,
            ..BpuConfig::BASELINE
        };
        let mut tables = [None; 8];
        assert!(config(tables).validate().is_err());
        let first = TaggedTable {
            entries: 2,
            history: 1,
            tag: 2,
        };
        tables[0] = Some(first);
        tables[1] = Some(first);
        assert!(config(tables).validate().is_err());
        tables[1] = Some(TaggedTable {
            entries: 4096,
            history: 256,
            tag: 30,
        });
        config(tables).validate().unwrap();
    }
}
