#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddrRange {
    base: u64,
    size: u64,
}

impl AddrRange {
    #[track_caller]
    pub fn new(base: u64, size: u64) -> Self {
        assert!(size > 0, "range size must be positive");
        Self { base, size }
    }

    pub fn base(self) -> u64 {
        self.base
    }

    pub fn size(self) -> u64 {
        self.size
    }

    pub fn end_exclusive(self) -> u128 {
        self.base as u128 + self.size as u128
    }

    pub fn contains(self, addr: u64) -> bool {
        let addr = addr as u128;
        addr >= self.base as u128 && addr < self.end_exclusive()
    }

    pub fn overlaps(self, other: Self) -> bool {
        (self.base as u128) < other.end_exclusive() && (other.base as u128) < self.end_exclusive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlaveKind {
    Memory,
    Local,
    Mmio,
    ReadSideEffect,
}

impl SlaveKind {
    pub fn is_device(self) -> bool {
        matches!(self, Self::Mmio | Self::ReadSideEffect)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MasterPort {
    pub name: String,
    pub user_width: u32,
    pub id_width: u32,
    pub fetch: bool,
}

impl MasterPort {
    #[track_caller]
    pub fn new(name: impl Into<String>, user_width: u32, id_width: u32, fetch: bool) -> Self {
        assert!(user_width >= 1, "user width must be >= 1");
        assert!(id_width >= 1, "id width must be >= 1");
        Self {
            name: name.into(),
            user_width,
            id_width,
            fetch,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlavePort {
    pub name: String,
    pub range: AddrRange,
    pub kind: SlaveKind,
    pub outstanding: u32,
}

impl SlavePort {
    #[track_caller]
    pub fn new(
        name: impl Into<String>,
        range: AddrRange,
        kind: SlaveKind,
        outstanding: u32,
    ) -> Self {
        assert!(outstanding >= 1, "slave outstanding must be >= 1");
        Self {
            name: name.into(),
            range,
            kind,
            outstanding,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddressMap {
    pub masters: Vec<MasterPort>,
    pub slaves: Vec<SlavePort>,
}

impl AddressMap {
    #[track_caller]
    pub fn new(masters: Vec<MasterPort>, slaves: Vec<SlavePort>) -> Self {
        let map = Self { masters, slaves };
        map.validate();
        map
    }

    #[track_caller]
    pub fn validate(&self) {
        assert!(
            !self.masters.is_empty(),
            "an address map needs at least one master"
        );
        assert!(
            !self.slaves.is_empty(),
            "an address map needs at least one slave"
        );
        for (i, master) in self.masters.iter().enumerate() {
            assert!(
                master.user_width >= 1,
                "master '{}' has zero user width",
                master.name
            );
            assert!(
                master.id_width >= 1,
                "master '{}' has zero id width",
                master.name
            );
            for other in &self.masters[i + 1..] {
                assert!(
                    master.name != other.name,
                    "master names must be unique: '{}'",
                    master.name
                );
            }
        }
        for (i, slave) in self.slaves.iter().enumerate() {
            assert!(
                slave.outstanding >= 1,
                "slave '{}' has zero outstanding",
                slave.name
            );
            for other in &self.slaves[i + 1..] {
                assert!(
                    slave.name != other.name,
                    "slave names must be unique: '{}'",
                    slave.name
                );
                assert!(
                    !slave.range.overlaps(other.range),
                    "slave windows overlap: '{}' and '{}'",
                    slave.name,
                    other.name
                );
            }
        }
    }

    pub fn user_width(&self) -> u32 {
        self.masters
            .iter()
            .map(|master| master.user_width)
            .max()
            .expect("address map has no masters")
    }

    pub fn id_width(&self) -> u32 {
        self.masters
            .iter()
            .map(|master| master.id_width)
            .max()
            .expect("address map has no masters")
    }

    pub fn ranges(&self) -> Vec<AddrRange> {
        self.slaves.iter().map(|slave| slave.range).collect()
    }

    pub fn mmio_ranges(&self) -> Vec<AddrRange> {
        self.slaves
            .iter()
            .filter(|slave| slave.kind.is_device())
            .map(|slave| slave.range)
            .collect()
    }

    #[track_caller]
    pub fn master(&self, name: &str) -> &MasterPort {
        let index = self.master_index(name);
        &self.masters[index]
    }

    #[track_caller]
    pub fn slave(&self, name: &str) -> &SlavePort {
        let index = self.slave_index(name);
        &self.slaves[index]
    }

    #[track_caller]
    pub fn master_index(&self, name: &str) -> usize {
        self.masters
            .iter()
            .position(|master| master.name == name)
            .unwrap_or_else(|| {
                panic!(
                    "{}",
                    unknown(
                        name,
                        "master",
                        &self
                            .masters
                            .iter()
                            .map(|m| m.name.clone())
                            .collect::<Vec<_>>()
                    )
                )
            })
    }

    #[track_caller]
    pub fn slave_index(&self, name: &str) -> usize {
        self.slaves
            .iter()
            .position(|slave| slave.name == name)
            .unwrap_or_else(|| {
                panic!(
                    "{}",
                    unknown(
                        name,
                        "slave",
                        &self
                            .slaves
                            .iter()
                            .map(|s| s.name.clone())
                            .collect::<Vec<_>>()
                    )
                )
            })
    }
}

fn unknown(name: &str, kind: &str, known: &[String]) -> String {
    format!(
        "no {kind} '{name}' in this address map; known: {}",
        known.join(", ")
    )
}
