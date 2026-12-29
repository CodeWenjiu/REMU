use nzea_macro::{require, require_power_of_two};

pub(crate) const LFSR_BITS: u32 = 16;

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
pub enum CacheAccess {
    ReadOnly,
    ReadWrite(WritePolicy),
}

impl CacheAccess {
    pub fn is_writable(self) -> bool {
        matches!(self, Self::ReadWrite(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheConfig {
    pub sets: u32,
    pub ways: u32,
    pub line_bytes: u32,
    pub replacement: Replacement,
    pub access: CacheAccess,
}

impl CacheConfig {
    pub fn validate(&self, width: u32) -> Result<(), String> {
        require_power_of_two!("sets", self.sets, 2);
        require_power_of_two!("ways", self.ways, 2);
        require_power_of_two!("lineBytes", self.line_bytes, 4);
        require!(
            self.line_bytes.checked_mul(8).is_some(),
            "lineBytes {} overflows the line bit width",
            self.line_bytes
        );
        let replacement = match self.replacement {
            Replacement::Plru => None,
            Replacement::Random => Some("random"),
            Replacement::Nmru => Some("nmru"),
        };
        if let Some(replacement) = replacement {
            let max_ways = 1u32 << LFSR_BITS;
            require!(
                self.ways <= max_ways,
                "{replacement} replacement needs ways <= {max_ways}, got {}",
                self.ways
            );
        }
        require_power_of_two!("cache width in bits", width, 8);
        let word_bytes = width / 8;
        require!(
            self.line_bytes.is_multiple_of(word_bytes),
            "lineBytes {} must be a positive whole multiple of the {word_bytes}-byte bus word",
            self.line_bytes
        );
        require!(
            width > self.index_bits() + self.offset_bits(),
            "address width {width} has no room for a tag with {} sets and {}-byte lines",
            self.sets,
            self.line_bytes
        );
        Ok(())
    }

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
        let range = Self { base, size };
        range.checked_end().expect("invalid cache address window");
        range
    }

    fn checked_end(&self) -> Result<u64, String> {
        require!(self.size > 0, "an address window needs a positive size");
        self.base
            .checked_add(self.size)
            .ok_or_else(|| "address window overflows u64".to_owned())
    }

    pub fn end_exclusive(&self) -> u64 {
        self.checked_end().expect("invalid cache address window")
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

impl CacheParameter {
    pub fn validate(&self) -> Result<(), String> {
        require!(
            self.addr_width == self.data_width,
            "lite_bus uses one width for both address and data"
        );
        self.config.validate(self.data_width)?;
        require!(self.user_width >= 1, "user_width must be >= 1");
        require!(self.id_width >= 1, "id_width must be >= 1");
        require!(self.outstanding >= 1, "outstanding must be >= 1");
        require!(
            !self.cacheable.is_empty(),
            "a cache needs at least one cacheable window"
        );
        for range in &self.cacheable {
            range.checked_end()?;
        }
        Ok(())
    }
}
