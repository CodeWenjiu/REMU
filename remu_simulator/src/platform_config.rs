//! Type-level platform configuration — bundles Policy, Dut, and Ref into one type parameter.
//!
//! Each concrete `PlatformConfig` impl answers: which ISA, which observer mode,
//! and which DUT/Ref pair to wire into a node. The CLI selects one per node at
//! spawn time from that node's `CpuOption`.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use remu_types::TracerDyn;

use crate::CpuOption;
use crate::SimulatorPolicy;
use crate::{SimulatorDut, SimulatorRef};

pub trait PlatformConfig: 'static {
    type Policy: SimulatorPolicy;
    type Dut: SimulatorDut<Policy = Self::Policy>;
    type Ref: SimulatorRef<Self::Policy>;

    fn create_dut(
        opt: &CpuOption,
        tracer: TracerDyn,
        interrupt: Arc<AtomicBool>,
    ) -> Self::Dut;

    fn create_ref(
        opt: &CpuOption,
        tracer: TracerDyn,
        interrupt: Arc<AtomicBool>,
    ) -> Self::Ref;
}
