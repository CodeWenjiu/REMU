use std::fmt::{self, Write as _};
use std::fs;
use std::path::Path;

use crate::error::Error;

pub(crate) fn scala_double_string(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

fn khz(mhz: f64) -> i64 {
    (mhz * 1000.0).round() as i64
}

fn on_khz_grid(value: f64) -> bool {
    format!("{value:.3}")
        .parse::<f64>()
        .is_ok_and(|rounded| rounded == value)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClockOut {
    mhz: f64,
    phase: f64,
}

impl ClockOut {
    pub fn new(mhz: f64, phase: f64) -> Result<Self, Error> {
        if !mhz.is_finite() || mhz <= 0.0 {
            return Err(Error::validation(format!(
                "every output must be positive, got {mhz}"
            )));
        }
        if !phase.is_finite() || !(0.0..360.0).contains(&phase) {
            return Err(Error::validation(format!(
                "phase is in degrees of the output's own period, in [0, 360), got {phase}"
            )));
        }
        Ok(Self { mhz, phase })
    }

    pub fn parse(token: &str) -> Result<Self, Error> {
        let parts: Vec<&str> = token.split('@').collect();
        match parts.as_slice() {
            [mhz] => {
                let freq = mhz
                    .parse::<f64>()
                    .map_err(|_| Error::validation(format!("output '{mhz}' is not a frequency")))?;
                Self::new(freq, 0.0)
            }
            [mhz, phase] => {
                let freq = mhz
                    .parse::<f64>()
                    .map_err(|_| Error::validation(format!("output '{mhz}' is not a frequency")))?;
                let deg = phase
                    .parse::<f64>()
                    .map_err(|_| Error::validation(format!("phase '{phase}' is not an angle")))?;
                Self::new(freq, deg)
            }
            _ => Err(Error::validation(format!(
                "expected outMHz or outMHz@deg, got '{token}'"
            ))),
        }
    }

    pub fn mhz(&self) -> f64 {
        self.mhz
    }

    pub fn phase(&self) -> f64 {
        self.phase
    }

    pub fn label(&self) -> String {
        format!(
            "{}@{}",
            scala_double_string(self.mhz),
            scala_double_string(self.phase)
        )
    }
}

impl fmt::Display for ClockOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClockPlan {
    input_mhz: f64,
    outputs: Vec<ClockOut>,
}

impl ClockPlan {
    pub fn new(input_mhz: f64, outputs: Vec<ClockOut>) -> Result<Self, Error> {
        if !input_mhz.is_finite() || input_mhz <= 0.0 {
            return Err(Error::validation(format!(
                "inputMHz must be positive, got {input_mhz}"
            )));
        }
        if outputs.is_empty() {
            return Err(Error::validation("a clock plan needs at least one output"));
        }
        if !on_khz_grid(input_mhz) || !outputs.iter().all(|out| on_khz_grid(out.mhz)) {
            return Err(Error::validation(format!(
                "frequencies are on the kHz grid (the IP's own three decimals): {input_mhz} -> {}",
                outputs
                    .iter()
                    .map(ClockOut::label)
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        Ok(Self { input_mhz, outputs })
    }

    pub fn parse(token: &str) -> Result<Self, Error> {
        let parts: Vec<&str> = token.split(':').collect();
        match parts.as_slice() {
            [input, outputs] => {
                let input_mhz = input.parse::<f64>().map_err(|_| {
                    Error::validation(format!("input '{input}' is not a frequency"))
                })?;
                let mut parsed = Vec::new();
                for output in outputs.split(',') {
                    parsed.push(ClockOut::parse(output)?);
                }
                Self::new(input_mhz, parsed)
            }
            _ => Err(Error::validation(format!(
                "expected inMHz:outMHz[@deg][,...], got '{token}'"
            ))),
        }
    }

    pub fn input_mhz(&self) -> f64 {
        self.input_mhz
    }

    pub fn outputs(&self) -> &[ClockOut] {
        &self.outputs
    }

    pub fn primitive(&self) -> ClockPrimitive {
        ClockPrimitive::for_plan(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockPrimitive {
    Mmcm,
    Pll,
}

impl ClockPrimitive {
    pub const PHASE_STEPS: i32 = 56;

    pub fn name(self) -> &'static str {
        match self {
            Self::Mmcm => "MMCM",
            Self::Pll => "PLL",
        }
    }

    pub fn outputs(self) -> usize {
        match self {
            Self::Mmcm => 7,
            Self::Pll => 4,
        }
    }

    pub fn for_plan(plan: &ClockPlan) -> Self {
        if plan.outputs.len() <= Self::Pll.outputs()
            && plan.outputs.iter().all(|out| out.phase == 0.0)
            && Self::pll_solution(plan).is_some()
        {
            Self::Pll
        } else {
            Self::Mmcm
        }
    }

    fn pll_solution(plan: &ClockPlan) -> Option<(i32, i32)> {
        let fin = khz(plan.input_mhz);
        let outs: Vec<i64> = plan.outputs.iter().map(|out| khz(out.mhz)).collect();
        for d in 1..=106i64 {
            if fin < 10_000 * d || fin > 450_000 * d {
                continue;
            }
            for m in 2..=64i64 {
                let vco = fin * m;
                if vco < 800_000 * d || vco > 1_600_000 * d {
                    continue;
                }
                if outs.iter().all(|out| {
                    let divisor = d * out;
                    divisor != 0 && vco % divisor == 0 && (1..=128).contains(&(vco / divisor))
                }) {
                    return Some((d as i32, m as i32));
                }
            }
        }
        None
    }

    pub fn fractional_core(plan: &ClockPlan) -> Option<(i32, f64, f64)> {
        if plan.outputs.len() != 1 || plan.outputs[0].phase != 0.0 {
            return None;
        }
        let fin = khz(plan.input_mhz);
        let fout = khz(plan.outputs[0].mhz);
        for d in 1..=106i64 {
            if fin < 10_000 * d || fin > 450_000 * d {
                continue;
            }
            for m8 in (16..=512i64).rev() {
                let vco8 = fin * m8;
                if vco8 < 600_000 * d * 8 || vco8 > 1_440_000 * d * 8 {
                    continue;
                }
                let divisor = d * fout;
                if divisor == 0 || vco8 % divisor != 0 {
                    continue;
                }
                let out8 = vco8 / divisor;
                if (16..=128 * 8).contains(&out8) {
                    return Some((d as i32, m8 as f64 / 8.0, out8 as f64 / 8.0));
                }
            }
        }
        None
    }

    pub fn mmcm_solution(plan: &ClockPlan) -> Option<MmcmSolution> {
        let fin = khz(plan.input_mhz);
        let phased = plan.outputs.iter().any(|out| out.phase != 0.0);
        let steps: Vec<(i64, i64, bool)> = plan
            .outputs
            .iter()
            .enumerate()
            .map(|(index, out)| {
                let khz = khz(out.mhz);
                let phase_milli_deg = (out.phase * 1000.0).round() as i64;
                let fractional = phased && index == 0 && out.phase == 0.0;
                (khz, phase_milli_deg, fractional)
            })
            .collect();
        for d in 1..=106i64 {
            if fin < 10_000 * d || fin > 450_000 * d {
                continue;
            }
            for m in (2..=64i64).rev() {
                let vco = fin * m;
                if vco < 600_000 * d || vco > 1_440_000 * d {
                    continue;
                }
                if !steps.iter().all(|(khz, _, fractional)| {
                    let factor = if *fractional { 8 } else { 1 };
                    vco * factor % (d * khz) == 0
                }) {
                    continue;
                }
                let outputs: Vec<(i64, i64)> = steps
                    .iter()
                    .map(|(khz, phase_milli_deg, _)| {
                        let divide8 = vco * 8 / (d * khz);
                        let numerator = *phase_milli_deg * divide8 * Self::PHASE_STEPS as i64;
                        (divide8, numerator)
                    })
                    .collect();
                let valid = outputs.iter().all(|(divide8, numerator)| {
                    (*divide8 == 8 || *divide8 >= 16)
                        && *divide8 <= 128 * 8
                        && numerator % (360_000 * 8) == 0
                        && *numerator < 360_000 * *divide8 * Self::PHASE_STEPS as i64
                });
                if valid {
                    let outputs = outputs
                        .into_iter()
                        .map(|(divide8, numerator)| MmcmOutput {
                            divide8: divide8 as i32,
                            phase_steps: (numerator / (360_000 * 8)) as i32,
                        })
                        .collect();
                    return Some(MmcmSolution {
                        input_divide: d as i32,
                        mult: m as i32,
                        outputs,
                    });
                }
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmcmOutput {
    pub divide8: i32,
    pub phase_steps: i32,
}

impl MmcmOutput {
    pub fn divide(&self) -> f64 {
        self.divide8 as f64 / 8.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MmcmSolution {
    pub input_divide: i32,
    pub mult: i32,
    pub outputs: Vec<MmcmOutput>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClockingWizardParameter {
    ip_name: String,
    plan: ClockPlan,
    external_buffer: bool,
}

impl ClockingWizardParameter {
    pub fn new(
        ip_name: impl Into<String>,
        plan: ClockPlan,
        external_buffer: bool,
    ) -> Result<Self, Error> {
        let ip_name = ip_name.into();
        if ip_name.is_empty() {
            return Err(Error::validation("ipName must not be empty"));
        }
        Ok(Self {
            ip_name,
            plan,
            external_buffer,
        })
    }

    pub fn ip_name(&self) -> &str {
        &self.ip_name
    }

    pub fn plan(&self) -> &ClockPlan {
        &self.plan
    }

    pub fn external_buffer(&self) -> bool {
        self.external_buffer
    }

    pub fn tcl(&self) -> Result<String, Error> {
        ClockingWizard::tcl(self)
    }
}

fn plan_header(plan: &ClockPlan) -> String {
    format!(
        "ClockPlan({}, {}, {})",
        scala_double_string(plan.input_mhz),
        plan.outputs
            .iter()
            .map(ClockOut::label)
            .collect::<Vec<_>>()
            .join(", "),
        plan.primitive().name()
    )
}

fn plan_summary(plan: &ClockPlan) -> String {
    format!(
        "ClockPlan({}, [{}], {})",
        scala_double_string(plan.input_mhz),
        plan.outputs
            .iter()
            .map(ClockOut::label)
            .collect::<Vec<_>>()
            .join(", "),
        plan.primitive().name()
    )
}

pub struct ClockingWizard;

impl ClockingWizard {
    pub fn tcl(parameter: &ClockingWizardParameter) -> Result<String, Error> {
        let plan = parameter.plan();
        let primitive = plan.primitive();
        let phased = plan.outputs.iter().any(|out| out.phase != 0.0);
        let source = if !parameter.external_buffer && !phased {
            String::new()
        } else {
            let mut source = String::new();
            if parameter.external_buffer {
                writeln!(source, "  CONFIG.PRIM_SOURCE {{No_buffer}} \\").unwrap();
            }
            match primitive {
                ClockPrimitive::Pll => {
                    writeln!(source, "  CONFIG.USE_PHASE_ALIGNMENT {{false}} \\").unwrap();
                }
                ClockPrimitive::Mmcm if plan.outputs.len() == 1 && plan.outputs[0].phase == 0.0 => {
                    let (d, mult, divide) =
                        ClockPrimitive::fractional_core(plan).ok_or_else(|| {
                            Error::unsolvable(format!(
                                "no exact core MMCM solution for {}",
                                plan_summary(plan)
                            ))
                        })?;
                    writeln!(source, "  CONFIG.USE_PHASE_ALIGNMENT {{false}} \\").unwrap();
                    writeln!(source, "  CONFIG.OVERRIDE_MMCM {{true}} \\").unwrap();
                    writeln!(source, "  CONFIG.MMCM_DIVCLK_DIVIDE {{{d}}} \\").unwrap();
                    writeln!(
                        source,
                        "  CONFIG.MMCM_CLKFBOUT_MULT_F {{{}}} \\",
                        scala_double_string(mult)
                    )
                    .unwrap();
                    writeln!(
                        source,
                        "  CONFIG.MMCM_CLKOUT0_DIVIDE_F {{{}}} \\",
                        scala_double_string(divide)
                    )
                    .unwrap();
                }
                ClockPrimitive::Mmcm => {
                    let solution = ClockPrimitive::mmcm_solution(plan).ok_or_else(|| {
                        Error::unsolvable(format!(
                            "no exact MMCM solution for {}",
                            plan_summary(plan)
                        ))
                    })?;
                    writeln!(source, "  CONFIG.OVERRIDE_MMCM {{true}} \\").unwrap();
                    writeln!(
                        source,
                        "  CONFIG.MMCM_DIVCLK_DIVIDE {{{}}} \\",
                        solution.input_divide
                    )
                    .unwrap();
                    writeln!(
                        source,
                        "  CONFIG.MMCM_CLKFBOUT_MULT_F {{{}}} \\",
                        solution.mult
                    )
                    .unwrap();
                    for (index, out) in solution.outputs.iter().enumerate() {
                        let key = if index == 0 {
                            "MMCM_CLKOUT0_DIVIDE_F".to_string()
                        } else {
                            format!("MMCM_CLKOUT{index}_DIVIDE")
                        };
                        let divide = out.divide();
                        let value = if divide.fract() == 0.0 {
                            format!("{}", divide as i64)
                        } else {
                            scala_double_string(divide)
                        };
                        writeln!(source, "  CONFIG.{key} {{{value}}} \\").unwrap();
                    }
                }
            }
            source
        };

        let mut outputs = String::new();
        for (index, out) in plan.outputs.iter().enumerate() {
            let n = index + 1;
            writeln!(outputs, "  CONFIG.CLKOUT{n}_USED {{true}} \\").unwrap();
            writeln!(
                outputs,
                "  CONFIG.CLKOUT{n}_REQUESTED_OUT_FREQ {{{:.3}}} \\",
                out.mhz
            )
            .unwrap();
            writeln!(
                outputs,
                "  CONFIG.CLKOUT{n}_REQUESTED_PHASE {{{:.3}}} \\",
                out.phase
            )
            .unwrap();
        }

        let ip_name = &parameter.ip_name;
        let mut tcl = String::new();
        writeln!(
            tcl,
            "# Auto-generated clocking wizard snippet (from {}).",
            plan_header(plan)
        )
        .unwrap();
        writeln!(
            tcl,
            "create_ip -name clk_wiz -vendor xilinx.com -library ip -module_name {ip_name}"
        )
        .unwrap();
        writeln!(tcl, "set_property -dict [list \\").unwrap();
        writeln!(tcl, "  CONFIG.PRIMITIVE {{{}}} \\", primitive.name()).unwrap();
        writeln!(tcl, "  CONFIG.PRIM_IN_FREQ {{{:.3}}} \\", plan.input_mhz).unwrap();
        tcl.push_str(&source);
        tcl.push_str(&outputs);
        writeln!(tcl, "  CONFIG.USE_LOCKED {{true}} \\").unwrap();
        writeln!(tcl, "  CONFIG.USE_RESET {{true}} \\").unwrap();
        writeln!(tcl, "] [get_ips {ip_name}]").unwrap();
        writeln!(tcl, "generate_target all [get_ips {ip_name}]").unwrap();
        Ok(tcl)
    }

    pub fn ip_file_name(ip_name: &str) -> String {
        format!("ip_{ip_name}.tcl")
    }

    pub fn sim_netlist_path(ip_name: &str) -> String {
        format!("{ip_name}/{ip_name}_sim_netlist.v")
    }

    pub fn emit(dir: &Path, parameters: &[ClockingWizardParameter]) -> Result<IpArtifacts, Error> {
        let mut registry = ClockingWizardRegistry::new();
        for parameter in parameters {
            registry.register(parameter.clone());
        }
        registry.emit(dir)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IpArtifacts {
    pub tcl_files: Vec<(String, String)>,
    pub ipfiles: String,
    pub simfiles: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClockingWizardRegistry {
    entries: Vec<ClockingWizardParameter>,
}

impl ClockingWizardRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.entries.clear();
    }

    pub fn register(&mut self, parameter: ClockingWizardParameter) {
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|entry| entry.ip_name == parameter.ip_name)
        {
            *existing = parameter;
        } else {
            self.entries.push(parameter);
        }
    }

    pub fn parameters(&self) -> &[ClockingWizardParameter] {
        &self.entries
    }

    pub fn artifacts(&self) -> Result<IpArtifacts, Error> {
        let mut tcl_files = Vec::new();
        let mut ipfiles = String::new();
        let mut simfiles = String::new();
        for parameter in &self.entries {
            let tcl = ClockingWizard::tcl(parameter)?;
            let name = ClockingWizard::ip_file_name(&parameter.ip_name);
            tcl_files.push((name.clone(), tcl));
            ipfiles.push_str(&name);
            ipfiles.push('\n');
            simfiles.push_str(&ClockingWizard::sim_netlist_path(&parameter.ip_name));
            simfiles.push('\n');
        }
        Ok(IpArtifacts {
            tcl_files,
            ipfiles,
            simfiles,
        })
    }

    pub fn emit(&self, dir: &Path) -> Result<IpArtifacts, Error> {
        let artifacts = self.artifacts()?;
        if self.entries.is_empty() {
            return Ok(artifacts);
        }
        fs::create_dir_all(dir)
            .map_err(|error| Error::io(format!("create {}: {error}", dir.display())))?;
        for (name, tcl) in &artifacts.tcl_files {
            let path = dir.join(name);
            fs::write(&path, tcl)
                .map_err(|error| Error::io(format!("write {}: {error}", path.display())))?;
        }
        let ipfiles = dir.join("ipfiles.f");
        fs::write(&ipfiles, &artifacts.ipfiles)
            .map_err(|error| Error::io(format!("write {}: {error}", ipfiles.display())))?;
        let simfiles = dir.join("simfiles.f");
        fs::write(&simfiles, &artifacts.simfiles)
            .map_err(|error| Error::io(format!("write {}: {error}", simfiles.display())))?;
        Ok(artifacts)
    }
}
