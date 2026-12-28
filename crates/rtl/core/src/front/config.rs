use crate::Predecode;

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

impl Direction {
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

    pub(super) fn validate(self) {
        let size = |n: u32| n.is_power_of_two() && (2..=4096).contains(&n);
        assert!(size(self.entries) && size(self.targets) && size(self.snapshots));
        assert!(self.ways.is_power_of_two() && self.ways <= self.targets / 2);
        assert!(!self.piped_fill || self.ways > 1);
        assert!(self.ways == 1 || self.protection == 0);
        assert!(
            self.ras_depth
                .is_none_or(|depth| (1..=4096).contains(&depth))
        );
        assert!(
            self.return_entries == 0 || (size(self.return_entries) && self.ras_depth.is_some())
        );
        assert!(!self.early_restart || self.staged || self.predecode != Predecode::Off);
        assert!(!self.compact_target || self.target_policy == TargetPolicy::Conditional);
        assert!(
            self.target_policy != TargetPolicy::Conditional
                || self.ras_depth.is_none()
                || self.return_entries > 0
        );
        assert!(!self.speculative || self.direction != Direction::Bimodal);
        assert!(self.direction == Direction::Bimodal || self.target_policy != TargetPolicy::Shared);
        if let Direction::Tage {
            tables,
            counter_bits,
            useful_bits,
        } = self.direction
        {
            assert!((2..=8).contains(&counter_bits) && (1..=8).contains(&useful_bits));
            let mut previous = 0;
            for bank in tables.into_iter().flatten() {
                assert!(size(bank.entries) && (2..=30).contains(&bank.tag));
                assert!(bank.history > previous && bank.history <= 256);
                previous = bank.history;
            }
            assert!(previous > 0);
        } else {
            assert!(!self.staged && !self.pipelined);
            if let Direction::GShare { history } = self.direction {
                assert!((1..=256).contains(&history));
            }
        }
    }
}
