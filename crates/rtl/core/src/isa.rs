use remu_macro::require;
use std::{fmt, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Xlen {
    Rv32,
    Rv64,
}

impl Xlen {
    pub const fn width(self) -> u32 {
        match self {
            Self::Rv32 => 32,
            Self::Rv64 => 64,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Isa {
    pub xlen: Xlen,
    pub has_m: bool,
    pub has_f: bool,
    pub has_c: bool,
}

impl Isa {
    pub const fn i(xlen: Xlen) -> Self {
        Self {
            xlen,
            has_m: false,
            has_f: false,
            has_c: false,
        }
    }

    pub(crate) const fn instruction_shift(self) -> u32 {
        if self.has_c { 1 } else { 2 }
    }

    pub fn validate(self) -> Result<(), String> {
        require!(
            !self.has_f || self.xlen == Xlen::Rv32,
            "the FPU supports only RV32"
        );
        Ok(())
    }
}

impl FromStr for Isa {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        let (xlen, extensions) = if let Some(rest) = name.strip_prefix("riscv32i") {
            (Xlen::Rv32, rest)
        } else if let Some(rest) = name.strip_prefix("riscv64i") {
            (Xlen::Rv64, rest)
        } else {
            return Err(format!(
                "expected riscv32i or riscv64i with optional extensions, got '{name}'"
            ));
        };
        let mut isa = Self::i(xlen);
        for extension in extensions.chars() {
            let enabled = match extension {
                'm' => &mut isa.has_m,
                'f' => &mut isa.has_f,
                'c' => &mut isa.has_c,
                _ => return Err(format!("unsupported ISA extension '{extension}'")),
            };
            require!(!*enabled, "duplicate ISA extension '{extension}'");
            *enabled = true;
        }
        isa.validate()?;
        require!(isa.to_string() == name, "use canonical ISA order '{isa}'");
        Ok(isa)
    }
}

impl fmt::Display for Isa {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "riscv{}i", self.xlen.width())?;
        for (enabled, name) in [(self.has_m, "m"), (self.has_f, "f"), (self.has_c, "c")] {
            if enabled {
                f.write_str(name)?;
            }
        }
        Ok(())
    }
}
