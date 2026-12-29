use std::cell::RefCell;
use std::fs;
use std::io::{self, ErrorKind};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;

use nzea::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbePlace {
    Leaf,
    Instance(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeEntry {
    pub name: String,
    pub width: u32,
    pub place: ProbePlace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeTable {
    entries: Vec<ProbeEntry>,
    clock_kept: bool,
    core_name: String,
    depth: u32,
}

struct Session {
    patterns: Vec<String>,
    declared: Vec<(String, u32)>,
    entries: Vec<ProbeEntry>,
    clock_kept: bool,
}

thread_local! {
    static SESSIONS: RefCell<Vec<Session>> = const { RefCell::new(Vec::new()) };
}

const ARTIFACTS: [&str; 3] = ["ila_debug.tcl", "ila_capture.tcl", "ila_probes.map"];

fn parse_patterns(patterns: &str) -> Vec<String> {
    patterns
        .split(|ch: char| ch == ',' || ch.is_whitespace())
        .map(str::trim)
        .filter(|pattern| !pattern.is_empty())
        .map(str::to_owned)
        .collect()
}

fn glob_match(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let mut position = 0;
    if !parts[0].is_empty() {
        if !name.starts_with(parts[0]) {
            return false;
        }
        position = parts[0].len();
    }
    for part in &parts[1..parts.len() - 1] {
        if part.is_empty() {
            continue;
        }
        let Some(offset) = name[position..].find(part) else {
            return false;
        };
        position += offset + part.len();
    }
    let last = parts[parts.len() - 1];
    if last.is_empty() {
        return true;
    }
    name.len() >= position + last.len() && name[position..].ends_with(last)
}

impl Session {
    fn new(patterns: Vec<String>) -> Self {
        Self {
            patterns,
            declared: Vec::new(),
            entries: Vec::new(),
            clock_kept: false,
        }
    }

    fn watching(&self, name: &str) -> bool {
        self.patterns
            .iter()
            .any(|pattern| glob_match(pattern, name))
    }
}

fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    SESSIONS.with(|sessions| sessions.borrow_mut().last_mut().map(f))
}

pub fn with_probes<T>(patterns: &str, f: impl FnOnce() -> T) -> (T, ProbeTable) {
    let session = Session::new(parse_patterns(patterns));
    SESSIONS.with(|sessions| sessions.borrow_mut().push(session));
    let outcome = catch_unwind(AssertUnwindSafe(f));
    let session = SESSIONS.with(|sessions| {
        sessions
            .borrow_mut()
            .pop()
            .expect("probe session stack underflow")
    });
    match outcome {
        Ok(value) => (
            value,
            ProbeTable {
                entries: session.entries,
                clock_kept: session.clock_kept,
                core_name: ProbeTable::CORE_NAME.to_owned(),
                depth: ProbeTable::DEPTH,
            },
        ),
        Err(payload) => resume_unwind(payload),
    }
}

pub fn mark(name: &str, value: Value<'_>) {
    with_session(|session| {
        if !session.watching(name) {
            return;
        }
        assert!(
            !session
                .declared
                .iter()
                .any(|(existing, _)| existing == name),
            "'{name}' is declared watchable twice — a declaration's name is what a binding searches for, so it names one signal"
        );
        if let Some((other, _)) = session
            .declared
            .iter()
            .find(|(other, _)| other.contains(name) || name.contains(other))
        {
            panic!(
                "'{name}' and '{other}' cannot both name a declared net: each is searched for by leaf name, and one name contains the other, so the search for '*probe_{other}*' would find 'probe_{name}' as well"
            );
        }
        let width = value.width();
        let _ = value.node_with_attributes(
            &format!("probe_{name}"),
            &[("mark_debug", Some("\"true\""))],
        );
        session.declared.push((name.to_owned(), width));
        session.entries.push(ProbeEntry {
            name: name.to_owned(),
            width,
            place: ProbePlace::Leaf,
        });
    });
}

pub fn clock(value: Value<'_>) {
    with_session(|session| {
        if session.patterns.is_empty() {
            return;
        }
        assert!(
            !session.clock_kept,
            "the ILA samples one clock; ila_clock is already kept"
        );
        let _ = value.node_with_attributes("ila_clock", &[("keep", None)]);
        session.clock_kept = true;
    });
}

enum Resolve {
    Leaf,
    Path,
}

struct ProbeView {
    resolve: Resolve,
    pattern: String,
    semantic: String,
    width: u32,
    net_keys: Vec<String>,
}

impl ProbeTable {
    pub const CORE_NAME: &'static str = "u_ila_0";
    pub const DEPTH: u32 = 1024;

    pub fn entries(&self) -> &[ProbeEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn core_name(&self) -> &str {
        &self.core_name
    }

    pub fn depth(&self) -> u32 {
        self.depth
    }

    fn views(&self) -> Vec<ProbeView> {
        self.entries
            .iter()
            .map(|entry| {
                let net = format!("probe_{}", entry.name);
                match &entry.place {
                    ProbePlace::Leaf => ProbeView {
                        resolve: Resolve::Leaf,
                        pattern: format!("*{net}*"),
                        semantic: entry.name.clone(),
                        width: entry.width,
                        net_keys: vec![net],
                    },
                    ProbePlace::Instance(instance) => ProbeView {
                        resolve: Resolve::Path,
                        pattern: format!("*{instance}/{net}*"),
                        semantic: format!("{instance}_{}", entry.name),
                        width: entry.width,
                        net_keys: vec![format!("{instance}/{net}")],
                    },
                }
            })
            .collect()
    }

    pub fn names(&self) -> Vec<String> {
        self.views().into_iter().map(|view| view.semantic).collect()
    }

    pub fn widths(&self) -> Vec<u32> {
        self.entries.iter().map(|entry| entry.width).collect()
    }

    pub fn patterns(&self) -> Vec<String> {
        self.views().into_iter().map(|view| view.pattern).collect()
    }

    pub fn debug_tcl(&self) -> io::Result<String> {
        if !self.clock_kept {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "the ILA's clock was never kept — call ila::clock",
            ));
        }
        let views = self.views();
        let mut text = DEBUG_HEADER.replace("@CORE@", &self.core_name);
        text.push_str(&format!("create_debug_core {} ila\n", self.core_name));
        for _ in 1..views.len() {
            text.push_str(&format!("create_debug_port {} probe\n", self.core_name));
        }
        text.push_str(&format!(
            "set_property C_DATA_DEPTH {} [get_debug_cores {}]\n",
            self.depth, self.core_name
        ));
        text.push('\n');
        text.push_str(&format!(
            "set_property port_width 1 [get_debug_ports {}/clk]\n",
            self.core_name
        ));
        text.push_str(&format!(
            "connect_debug_port {}/clk [ila_leaf {{*ila_clock*}} 1]\n",
            self.core_name
        ));
        for (index, view) in views.iter().enumerate() {
            let resolve = match view.resolve {
                Resolve::Leaf => "ila_leaf",
                Resolve::Path => "ila_path",
            };
            text.push_str(&format!(
                "set_property port_width {} [get_debug_ports {}/probe{index}]\n",
                view.width, self.core_name
            ));
            text.push_str(&format!(
                "connect_debug_port {}/probe{index} [{resolve} {{{}}} {}]\n",
                self.core_name, view.pattern, view.width
            ));
        }
        text.push('\n');
        text.push_str(&format!(
            "puts \"ILA: {} created with {} probes, connected to the declared nets\"\n",
            self.core_name,
            views.len()
        ));
        Ok(text)
    }

    pub fn probe_map(&self) -> String {
        let views = self.views();
        let mut lines = Vec::new();
        for view in &views {
            for key in &view.net_keys {
                lines.push(format!("{key} {}", view.semantic));
            }
        }
        for (index, view) in views.iter().enumerate() {
            lines.push(format!("probe{index} {}", view.semantic));
        }
        if lines.is_empty() {
            String::new()
        } else {
            let mut text = lines.join("\n");
            text.push('\n');
            text
        }
    }

    pub fn capture_tcl(&self) -> String {
        CAPTURE_TEMPLATE.replace("@TRIGGER@", &(self.depth / 4).to_string())
    }

    pub fn emit(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        if self.entries.is_empty() {
            for name in ARTIFACTS {
                let path = dir.join(name);
                match fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
            return Ok(());
        }
        let debug = self.debug_tcl()?;
        let capture = self.capture_tcl();
        let map = self.probe_map();
        fs::write(dir.join("ila_debug.tcl"), debug)?;
        fs::write(dir.join("ila_capture.tcl"), capture)?;
        fs::write(dir.join("ila_probes.map"), map)?;
        Ok(())
    }
}

const DEBUG_HEADER: &str = r##"# The ILA debug core — generated by Ila.emit, do not edit.
#
# Sourced before opt_design, where the design is the synthesized netlist and create_debug_core — which only
# exists after synthesis — builds the core the probes below are connected to. write_bitstream writes the core's
# .ltx beside the bitstream, which is what the capture attaches.

# A declared bus survives synthesis bit by bit, each named '<name>[i]': one probe is that bus, so the bits are
# collected in index order.
proc ila_bits {nets count pattern} {
  if {[llength $nets] != $count} {
    error "ILA: '$pattern' matched [llength $nets] nets, expected $count: $nets"
  }
  if {$count == 1} { return [lindex $nets 0] }
  set indexed {}
  foreach net $nets {
    if {![regexp {\[([0-9]+)\]$} $net -> index]} { error "ILA: '$net' is not a bit of a bus" }
    lappend indexed [list $index $net]
  }
  set ordered {}
  foreach pair [lsort -integer -index 0 $indexed] { lappend ordered [lindex $pair 1] }
  return $ordered
}

# A marked signal: the declaration names the signal, not a place. The design's own level is tried first — a
# marked wire is the net where it was declared — and the rest is found through the hierarchy instead. A kept
# net may be copied deeper by implementation (a copy inside the cell that drives it), so when the search finds
# more than the declaration's own, the shallowest level is the declaration's and the copies are dropped.
# The core's own nets are excluded (`NAME !~ <core>*`): connecting a probe makes the tool insert a net named
# after it (`<core>_<net>`), and a declared name is a prefix of a longer one (`probe_locked` of
# `probe_lockedPlane`), so an unfiltered search would find the core's net for it as well — which depends on
# the probe order, and is not what the declaration named.
proc ila_shallow {nets} {
  set min 0
  foreach net $nets {
    set depth [llength [split $net /]]
    if {$min == 0 || $depth < $min} { set min $depth }
  }
  set shallow {}
  foreach net $nets {
    if {[llength [split $net /]] == $min} { lappend shallow $net }
  }
  return $shallow
}
proc ila_leaf {pattern count} {
  set nets [get_nets -quiet -filter "NAME !~ @CORE@*" $pattern]
  if {[llength $nets] != $count} {
    set nets [get_nets -hier -quiet -filter "NAME !~ @CORE@*" $pattern]
  }
  if {[llength $nets] > $count} { set nets [ila_shallow $nets] }
  ila_bits $nets $count $pattern
}

# A bound signal: the instance's own level in the netlist, addressed by its path from the design top. The path
# is searched through the hierarchy — the instance sits wherever its parent put it — and `*` in a plain glob
# does not cross a `/`, so the search needs the name filter. The shallowest matches are the instance's own, the
# way the leaf search takes the declaration's; the core's own nets are excluded there for the same reason.
proc ila_path {pattern count} {
  set nets [get_nets -hier -quiet -filter "NAME =~ $pattern && NAME !~ @CORE@*" ]
  if {[llength $nets] > $count} { set nets [ila_shallow $nets] }
  ila_bits $nets $count $pattern
}

"##;

const CAPTURE_TEMPLATE: &str = r##"# ILA capture for the board top — generated by Ila.emit, do not edit.
#
# Usage: vivado -mode batch -source ila_capture.tcl -tclargs <part> [trigger]
#   part     the FPGA's part, e.g. xc7a200tfbg484-2
#   trigger  empty or `snapshot`: trigger immediately and capture one window
#            `<probe>`:            arm on <probe> == 1
#            `<probe>=<value>`:    arm on <probe> == <value> (decimal or 0x…)
#            (the probe is the semantic name — what the waveforms show)
#
# The capture lands in the working directory as capture.vcd; ila-capture.nu renames its probes and writes
# capture.named.vcd.
set part [lindex $argv 0]
set trigger [lindex $argv 1]
set map [file join [file dirname [file normalize [info script]]] ila_probes.map]

# A probe's compare value is set through the hardware manager object, so a semantic name must be resolved to
# the name the manager shows: the map's net keys are those names (a marked net as its leaf name, a bound one
# by path); its probeN keys are the VCD export's fallback, not manager names.
proc ila_keys {map semantic} {
  set f [open $map r]
  set keys {}
  foreach line [split [read $f] "
"] {
    set line [string trim $line]
    if {$line eq ""} { continue }
    lassign [split $line] key name
    if {$name eq $semantic && ![regexp {^probe[0-9]+$} $key]} { lappend keys $key }
  }
  close $f
  return $keys
}

# The semantic names a capture can arm on are the map's own.
proc ila_semantics {map} {
  set f [open $map r]
  set names {}
  foreach line [split [read $f] "
"] {
    set line [string trim $line]
    if {$line eq ""} { continue }
    lassign [split $line] key name
    if {![regexp {^probe[0-9]+$} $key] && [lsearch -exact $names $name] < 0} { lappend names $name }
  }
  close $f
  return $names
}

proc ila_probe {hw_ila map semantic} {
  set keys [ila_keys $map $semantic]
  if {[llength $keys] == 0} {
    error "ILA: no probe '$semantic' — this capture can arm on: [join [ila_semantics $map] {, }]"
  }
  foreach probe [get_hw_probes -of_objects $hw_ila] {
    if {[lsearch -exact $keys [get_property NAME $probe]] >= 0} { return $probe }
  }
  foreach probe [get_hw_probes -of_objects $hw_ila] {
    foreach key $keys { if {[string match *$key* [get_property NAME $probe]]} { return $probe } }
  }
  error "ILA: nothing in the hardware manager matches [join $keys {, }]"
}

open_hw_manager
connect_hw_server
open_hw_target
set hw_dev_found 0
foreach hw_dev [get_hw_devices] {
  if {[string first [get_property PART $hw_dev] $part] == 0} {
    current_hw_device $hw_dev
    set hw_dev_found 1
    break
  }
}
if {!$hw_dev_found} { error "no hw device of part $part found — program the board first" }
# The probes file is generated by implementation beside the bitstream; without it the ILA core is invisible.
set ltx [glob -nocomplain [pwd]/nzea_fpga.runs/impl_1/*.ltx]
if {[llength $ltx] > 0} { set_property PROBES.FILE [lindex $ltx 0] [current_hw_device] }
refresh_hw_device [current_hw_device]
if {[llength [get_hw_ilas]] == 0} {
  error "no ILA core in the programmed device — rebuild and reprogram"
}
set hw_ila [lindex [get_hw_ilas] 0]
set_property CONTROL.TRIGGER_POSITION @TRIGGER@ $hw_ila
if {$trigger eq "" || $trigger eq "snapshot"} {
  run_hw_ila -trigger_now $hw_ila
} else {
  lassign [split $trigger "="] semantic raw
  set probe [ila_probe $hw_ila $map $semantic]
  set width [get_property WIDTH $probe]
  set value 1
  if {$raw ne ""} { set value [expr $raw] }
  if {$value < 0 || $value >= (1 << $width)} {
    error "ILA: $value does not fit '$semantic' ($width bits)"
  }
  set literal "eq${width}'h[format %0*x [expr {(($width + 3) / 4)}] $value]"
  set_property TRIGGER_COMPARE_VALUE $literal $probe
  puts "ILA: armed on $semantic == $value ($width bits)"
  run_hw_ila $hw_ila
}
wait_on_hw_ila $hw_ila
write_hw_ila_data -force -vcd_file capture.vcd [upload_hw_ila_data $hw_ila]

close_hw_target
close_hw_manager
puts "ILA capture written to [pwd]/capture.vcd"
"##;
