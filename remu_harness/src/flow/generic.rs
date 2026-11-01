use remu_isa::isa::IsaDef;
use remu_state::{StateFastProfile, StateMmioProfile};

use remu_simulator::SimulatorPolicy;

pub trait HarnessPolicy: SimulatorPolicy {}

impl<ISA> HarnessPolicy for StateFastProfile<ISA> where ISA: IsaDef {}

impl<ISA> HarnessPolicy for StateMmioProfile<ISA> where ISA: IsaDef {}
