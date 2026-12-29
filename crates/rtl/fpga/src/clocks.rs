use std::path::Path;

use crate::error::Error;
use crate::ip::clocking_wizard::{
    ClockOut, ClockPlan, ClockPrimitive, ClockingWizard, ClockingWizardParameter,
    ClockingWizardRegistry, IpArtifacts, scala_double_string,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clocks {
    plan: Vec<ClockOut>,
    core_pll_grid: Option<ClockOut>,
    core_wizard: Option<ClockingWizardParameter>,
    materialized: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Materialized {
    pub plan: ClockPlan,
    pub wizard: ClockingWizardParameter,
    pub core: Option<ClockingWizardParameter>,
}

impl Materialized {
    pub fn ip_parameters(&self) -> Vec<ClockingWizardParameter> {
        let mut parameters = Vec::new();
        if let Some(core) = &self.core {
            parameters.push(core.clone());
        }
        parameters.push(self.wizard.clone());
        parameters
    }

    pub fn registry(&self) -> ClockingWizardRegistry {
        let mut registry = ClockingWizardRegistry::new();
        for parameter in self.ip_parameters() {
            registry.register(parameter);
        }
        registry
    }

    pub fn write_ips(&self, dir: &Path) -> Result<IpArtifacts, Error> {
        self.registry().emit(dir)
    }
}

impl Clocks {
    pub const IP_NAME: &'static str = "clk_wiz_0";
    pub const CORE_IP_NAME: &'static str = "clk_wiz_core";

    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn request(&mut self, grid: ClockOut) {
        if !self.plan.iter().any(|existing| existing == &grid) {
            self.plan.push(grid);
        }
    }

    pub fn clock(&mut self, grid: ClockOut) {
        self.request(grid);
    }

    pub fn planned(&self) -> Vec<ClockOut> {
        self.plan
            .iter()
            .filter(|grid| self.core_pll_grid.as_ref() != Some(*grid))
            .cloned()
            .collect()
    }

    pub fn independent_core(&self) -> Option<ClockOut> {
        self.core_pll_grid.clone()
    }

    pub fn port_name(grid: &ClockOut) -> String {
        format!("clk{}_{}", spelled(grid.mhz()), spelled(grid.phase()))
    }

    pub fn output_name(&self, grid: &ClockOut) -> Result<String, Error> {
        if self.core_pll_grid.as_ref() == Some(grid) {
            return Ok(format!("clk_out1_{}", Self::CORE_IP_NAME));
        }
        let planned = self.planned();
        match planned.iter().position(|planned| planned == grid) {
            Some(index) => Ok(format!("clk_out{}_{}", index + 1, Self::IP_NAME)),
            None => Err(Error::constraint(format!(
                "a constraint names a clock this design did not ask for: {} (asked for: {})",
                grid.label(),
                planned
                    .iter()
                    .map(ClockOut::label)
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
        }
    }

    pub fn core_pll_if_needed(
        &mut self,
        core: ClockOut,
        input_mhz: f64,
    ) -> Result<Option<ClockingWizardParameter>, Error> {
        if self.materialized
            || self.core_pll_grid.is_some()
            || !self.plan.iter().any(|grid| grid == &core)
        {
            return Err(Error::state(
                "core_pll_if_needed requires an unmaterialized wizard, no core PLL yet, and the core grid among the requests",
            ));
        }
        let planned = ClockPlan::new(input_mhz, self.planned())?;
        if ClockPrimitive::mmcm_solution(&planned).is_some() {
            return Ok(None);
        }
        let core_plan = ClockPlan::new(input_mhz, vec![core.clone()])?;
        if core_plan.primitive() != ClockPrimitive::Pll
            && ClockPrimitive::fractional_core(&core_plan).is_none()
        {
            return Err(Error::unsolvable(format!(
                "no exact core clock for {} MHz from {} MHz",
                scala_double_string(core.mhz()),
                scala_double_string(input_mhz)
            )));
        }
        let parameter = ClockingWizardParameter::new(Self::CORE_IP_NAME, core_plan, true)?;
        self.core_pll_grid = Some(core);
        self.core_wizard = Some(parameter.clone());
        Ok(Some(parameter))
    }

    pub fn materialize(&mut self, input_mhz: f64) -> Result<Materialized, Error> {
        if self.materialized {
            return Err(Error::state(
                "the design's wizard is built once: a second one would drive the same grids twice",
            ));
        }
        let outputs = self.planned();
        if outputs.is_empty() {
            return Err(Error::validation(
                "a wizard with no clocks asked for: the design asked for nothing",
            ));
        }
        if outputs.iter().any(|out| out.mhz() == input_mhz) {
            return Err(Error::validation(format!(
                "a clock at the oscillator's own {} MHz: the buffered pin is that clock (nzea_fpga.Top), and a wizard output at the input's rate would be a second net at it",
                scala_double_string(input_mhz)
            )));
        }
        let plan = ClockPlan::new(input_mhz, outputs)?;
        let primitive = plan.primitive();
        if plan.outputs().len() > primitive.outputs() {
            return Err(Error::validation(format!(
                "{} clocks asked for; one {} serves {} (a second wizard is not built yet)",
                plan.outputs().len(),
                primitive.name(),
                primitive.outputs()
            )));
        }
        let phased = plan.outputs().iter().any(|out| out.phase() != 0.0);
        if phased && ClockPrimitive::mmcm_solution(&plan).is_none() {
            return Err(Error::validation(format!(
                "the phases asked for are not on the MMCM's fine phase grid (1/{} of a VCO period): {}",
                ClockPrimitive::PHASE_STEPS,
                plan.outputs()
                    .iter()
                    .map(ClockOut::label)
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        let wizard = ClockingWizardParameter::new(Self::IP_NAME, plan.clone(), true)?;
        ClockingWizard::tcl(&wizard)?;
        self.materialized = true;
        Ok(Materialized {
            plan,
            wizard,
            core: self.core_wizard.clone(),
        })
    }
}

fn spelled(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}
