use std::ops::Range;
use std::sync::Arc;

use colored::Colorize;
use remu_fmt::ByteGuesser;
use remu_isa::isa::{
    IsaSpec,
    reg::{Fpr, Gpr},
};
use remu_types::{AllUsize, DynDiagError, StatGroup, Tracer};
use tabled::{
    Table, Tabled,
    settings::{Color, Style, object::Columns},
};

pub(crate) type TracerSink = Arc<dyn Fn(&str) + Send + Sync>;

pub(crate) struct CLITracer {
    guesser: ByteGuesser,
    sink: TracerSink,
}

fn fmt_range_begin_end(r: &Range<usize>) -> String {
    format!("0x{:08x}:0x{:08x}", r.start as u64, r.end as u64)
}

#[derive(Tabled)]
pub(crate) struct MemMapTable {
    name: String,
    #[tabled(display = "fmt_range_begin_end")]
    range: Range<usize>,
}

fn display_address(val: &u32) -> String {
    format!("0x{:08x}", val).to_string()
}

fn display_bytes4(val: &String) -> String {
    val.clone()
}

fn display_data_masked(value: &u32, row: &MemTable) -> String {
    // Render like "0x????????" but replace missing bytes (outside the requested print range)
    // with spaces (2 spaces per missing byte).
    //
    // NOTE: We print MSB first to match conventional hex formatting.
    let bytes = value.to_le_bytes();
    let mut out = String::from("0x");
    for i in (0..4).rev() {
        let bit = 1u8 << i;
        if (row.byte_mask & bit) != 0 {
            out.push_str(&format!("{:02x}", bytes[i]));
        } else {
            out.push_str("  ");
        }
    }
    out
}

#[derive(Tabled)]
pub(crate) struct MemTable {
    #[tabled(display = "display_address")]
    address: u32,
    #[tabled(display("display_data_masked", self))]
    data: u32,
    #[tabled(display = "display_bytes4")]
    bytes: String,
    interpretation: String,

    #[tabled(skip)]
    byte_mask: u8,
}

fn fmt_hex(v: &AllUsize) -> String {
    format!("{v}")
}

fn fmt_hex_u32(v: &u32) -> String {
    format!("0x{v:08x}")
}

#[derive(Tabled)]
pub(crate) struct RegTable {
    #[tabled()]
    register: Gpr,
    #[tabled(display = "fmt_hex")]
    data: AllUsize,
}

#[derive(Tabled)]
pub(crate) struct FprTable {
    register: String,
    #[tabled(display = "fmt_hex_u32")]
    data: u32,
}

#[derive(Tabled)]
pub(crate) struct VrTable {
    register: String,
    data: String,
}

fn fmt_vr_hex(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "(no V)".to_string();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
}

impl CLITracer {
    fn mem_rows_32(&self, begin: usize, data: &[u8]) -> Vec<MemTable> {
        let mut rows = Vec::new();

        // Align rendering to 4-byte boundaries, even if `begin` is unaligned.
        //
        // We treat the printed region as [begin, begin + data.len()).
        // Rows are 4-byte aligned addresses covering that region, and each row shows up to 4 bytes.
        // Bytes outside the requested region are shown as blanks (not zeros) to avoid implying data.
        let start = begin;
        let end = begin.saturating_add(data.len());

        let aligned_start = start & !0x3;
        let aligned_end = (end + 3) & !0x3;

        let mut addr = aligned_start;
        while addr < aligned_end {
            let mut bytes_for_word = [0u8; 4];

            // byte_mask bit i means byte[i] is in-range for this row (little-endian byte index)
            let mut byte_mask: u8 = 0;

            for j in 0..4 {
                let a = addr + j;
                if a >= start && a < end {
                    let idx = a - start;
                    if let Some(b) = data.get(idx).copied() {
                        bytes_for_word[j] = b;
                        byte_mask |= 1u8 << j;
                    }
                }
            }

            // Build bytes column with blanks for out-of-range bytes.
            let mut b0 = "  ".to_string();
            let mut b1 = "  ".to_string();
            let mut b2 = "  ".to_string();
            let mut b3 = "  ".to_string();

            for j in 0..4 {
                let a = addr + j;
                if a >= start && a < end {
                    let idx = a - start;
                    if let Some(b) = data.get(idx).copied() {
                        let s = format!("{:02x}", b);
                        match j {
                            0 => b0 = s,
                            1 => b1 = s,
                            2 => b2 = s,
                            3 => b3 = s,
                            _ => {}
                        }
                    }
                }
            }

            let bytes_str = format!("[{:>2} {:>2} {:>2} {:>2}]", b0, b1, b2, b3);

            // Word is still computed as LE from the (possibly partial) bytes.
            // The display layer will mask missing bytes in the hex rendering.
            let word = u32::from_le_bytes(bytes_for_word);

            // If there are no in-range bytes for this row, skip it entirely.
            // (This should not normally occur, but keeps the output logically consistent.)
            if byte_mask == 0 {
                addr += 4;
                continue;
            }

            rows.push(MemTable {
                address: addr as u32,
                data: word,
                bytes: bytes_str,
                interpretation: self.guesser.guess(addr as u64, word),
                byte_mask,
            });

            addr += 4;
        }

        rows
    }
}

impl Tracer for CLITracer {
    fn print(&self, message: &str) {
        self.emit(message);
    }

    fn mem_print(&self, begin: usize, data: &[u8], result: Result<(), Box<dyn DynDiagError>>) {
        match result {
            Ok(_) => {
                let rows = self.mem_rows_32(begin, data);
                let mut table = Table::new(rows);
                table.with(Style::rounded());
                table.modify(Columns::one(0), Color::FG_YELLOW);
                table.modify(Columns::one(1), Color::FG_CYAN);
                table.modify(Columns::one(2), Color::FG_BLUE);
                table.modify(Columns::one(3), Color::FG_BRIGHT_WHITE);
                self.emit(&format!("{table}"));
            }
            Err(err) => self.deal_error(err),
        }
    }

    fn mem_show(&self, begin: usize, data: Result<remu_isa::AllUsize, Box<dyn DynDiagError>>) {
        match data {
            Ok(value) => self.emit(&format!(
                "{}: {}",
                format!("0x{:08x}", begin).yellow(),
                format!("{}", value).blue()
            )),
            Err(err) => self.deal_error(err),
        }
    }

    fn mem_show_map(&self, map: Vec<(String, Range<usize>)>) {
        let rows = map
            .into_iter()
            .map(|(name, range)| MemMapTable { name, range });

        let mut table = Table::new(rows);
        table.with(Style::rounded());
        table.modify(Columns::one(0), Color::FG_YELLOW);
        table.modify(Columns::one(1), Color::FG_CYAN);
        self.emit(&format!("{table}"));
    }

    fn reg_print(&self, regs: &[(Gpr, remu_isa::AllUsize); 32], range: Range<usize>) {
        let start = range.start.min(regs.len());
        let end = range.end.min(regs.len());

        let mut table = Table::new(regs[start..end].iter().map(|&(reg, ref data)| RegTable {
            register: reg,
            data: data.clone(),
        }));
        table.with(Style::rounded());
        table.modify(Columns::one(0), Color::FG_YELLOW);
        table.modify(Columns::one(1), Color::FG_CYAN);
        self.emit(&format!("{table}"));
    }

    fn reg_show(&self, index: Gpr, data: remu_isa::AllUsize) {
        self.emit(&format!(
            "index: {}, data: {}",
            format!("{}", index).yellow(),
            format!("{}", data).blue()
        ));
    }

    fn reg_show_pc(&self, data: remu_isa::AllUsize) {
        self.emit(&format!("pc: {}", format!("{}", data).blue()));
    }

    fn reg_show_fpr(&self, index: usize, data: u32) {
        let name = Fpr::from_repr(index)
            .map(|f| f.to_string())
            .unwrap_or_else(|| format!("f{index}"));
        self.emit(&format!(
            "{}: {}",
            name.yellow(),
            format!("0x{:08x}", data).blue()
        ));
    }

    fn reg_print_fpr(&self, regs: &[(usize, u32)], _range: Range<usize>) {
        let rows: Vec<FprTable> = regs
            .iter()
            .map(|(i, data)| FprTable {
                register: Fpr::from_repr(*i)
                    .map(|f| f.to_string())
                    .unwrap_or_else(|| format!("f{i}")),
                data: *data,
            })
            .collect();
        let mut table = Table::new(rows);
        table.with(Style::rounded());
        table.modify(Columns::one(0), Color::FG_YELLOW);
        table.modify(Columns::one(1), Color::FG_CYAN);
        self.emit(&format!("{table}"));
    }

    fn reg_show_vr(&self, index: usize, data: &[u8]) {
        self.emit(&format!(
            "{}: {}",
            format!("v{index}").yellow(),
            format!("0x{}", fmt_vr_hex(data)).blue()
        ));
    }

    fn reg_print_vr(&self, regs: &[(usize, Vec<u8>)], _range: Range<usize>) {
        let rows: Vec<VrTable> = regs
            .iter()
            .map(|(i, data)| VrTable {
                register: format!("v{i}"),
                data: format!("0x{}", fmt_vr_hex(data)),
            })
            .collect();
        let mut table = Table::new(rows);
        table.with(Style::rounded());
        table.modify(Columns::one(0), Color::FG_YELLOW);
        table.modify(Columns::one(1), Color::FG_CYAN);
        self.emit(&format!("{table}"));
    }

    fn disasm(&self, pc: u64, inst: u32) {
        let result = match self.guesser.disassemble(pc, inst) {
            Ok(disasm) => disasm,
            Err(_) => String::from("unknown"),
        };
        self.emit(&format!(
            "pc: {}, inst: {}, disasm: {}",
            format!("0x{:08x}", pc).blue(),
            format!("0x{:08x}", inst).cyan(),
            result.bright_white()
        ));
    }

    fn breakpoint_print(&self, addrs: &[u32]) {
        if addrs.is_empty() {
            self.emit(&format!("{}", "no breakpoints".yellow()));
            return;
        }
        #[derive(Tabled)]
        struct BreakpointRow {
            #[tabled(display = "display_index")]
            index: usize,
            #[tabled(display = "display_addr")]
            address: u32,
        }
        fn display_index(i: &usize) -> String {
            format!("{}", i + 1)
        }
        fn display_addr(addr: &u32) -> String {
            format!("0x{:08x}", addr)
        }
        let rows: Vec<BreakpointRow> = addrs
            .iter()
            .enumerate()
            .map(|(i, &address)| BreakpointRow { index: i, address })
            .collect();
        let mut table = Table::new(rows);
        table.with(Style::rounded());
        table.modify(Columns::one(0), Color::FG_YELLOW);
        table.modify(Columns::one(1), Color::FG_CYAN);
        self.emit(&format!("{table}"));
    }

    fn stat_output(&self, groups: &[StatGroup]) {
        self.stat_table(groups);
    }
}

impl CLITracer {
    fn emit(&self, message: &str) {
        (self.sink)(message);
    }

    fn stat_table(&self, groups: &[StatGroup]) {
        if groups.is_empty() {
            self.emit(&format!("{}", "no statistics".yellow()));
            return;
        }
        #[derive(Tabled)]
        struct StatRow {
            name: String,
            value: String,
        }
        for group in groups {
            if group.entries.is_empty() {
                continue;
            }
            let title = match (group.name.is_empty(), group.doc.is_empty()) {
                (true, _) => None,
                (false, true) => Some(group.name.clone()),
                (false, false) => Some(format!("{} — {}", group.name, group.doc)),
            };
            if let Some(title) = title {
                self.emit(&format!("{}", title.cyan().bold()));
            }
            let rows: Vec<StatRow> = group
                .entries
                .iter()
                .map(|entry| StatRow {
                    name: entry.name(),
                    value: entry.format(),
                })
                .collect();
            let mut table = Table::new(rows);
            table.with(Style::rounded());
            table.modify(Columns::one(0), Color::FG_YELLOW);
            table.modify(Columns::one(1), Color::FG_CYAN);
            self.emit(&format!("{table}"));
        }
    }

    fn deal_error(&self, error: Box<dyn DynDiagError>) {
        self.emit(&format!("{}: {}", "error".red(), error));
    }
}

impl CLITracer {
    pub(crate) fn new(isa: IsaSpec) -> Self {
        Self::with_sink(isa, Arc::new(|msg| println!("{msg}")))
    }

    pub(crate) fn with_sink(isa: IsaSpec, sink: TracerSink) -> Self {
        CLITracer {
            guesser: ByteGuesser::new(isa),
            sink,
        }
    }
}
