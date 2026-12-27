pub(crate) fn log2_ceil(n: u32) -> u32 {
    assert!(n > 0, "log2_ceil of zero");
    if n <= 1 {
        0
    } else {
        u32::BITS - (n - 1).leading_zeros()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replacement {
    Plru,
    Random,
    Nmru,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WritePolicy {
    WriteThrough,
    WriteBack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheConfig {
    pub sets: u32,
    pub ways: u32,
    pub line_bytes: u32,
    pub replacement: Replacement,
    pub write_policy: WritePolicy,
}

impl CacheConfig {
    pub fn index_bits(&self) -> u32 {
        self.sets.ilog2()
    }

    pub fn offset_bits(&self) -> u32 {
        self.line_bytes.ilog2()
    }

    pub fn way_bits(&self) -> u32 {
        self.ways.ilog2()
    }

    pub fn line_bits(&self) -> u32 {
        self.line_bytes * 8
    }

    pub fn tag_bits(&self, addr_width: u32) -> u32 {
        addr_width
            .checked_sub(self.index_bits() + self.offset_bits())
            .expect("address has no room for a tag")
    }

    pub fn line_beats(&self, data_width: u32) -> u32 {
        self.line_bytes / (data_width / 8)
    }

    pub fn word_off_bits(&self, data_width: u32) -> u32 {
        self.offset_bits()
            .checked_sub(log2_ceil(data_width / 8))
            .expect("a cache line has no room for a word")
    }

    pub fn row_width(&self, addr_width: u32) -> u32 {
        self.tag_bits(addr_width) + self.line_bits()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddrRange {
    pub base: u64,
    pub size: u64,
}

impl AddrRange {
    pub fn new(base: u64, size: u64) -> Self {
        assert!(size > 0, "an address window needs a positive size");
        Self { base, size }
    }

    pub fn end_exclusive(&self) -> u64 {
        self.base
            .checked_add(self.size)
            .expect("address window overflows u64")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheParameter {
    pub addr_width: u32,
    pub data_width: u32,
    pub user_width: u32,
    pub id_width: u32,
    pub config: CacheConfig,
    pub cacheable: Vec<AddrRange>,
    pub outstanding: u32,
}
