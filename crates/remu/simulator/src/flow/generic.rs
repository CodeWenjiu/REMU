use remu_state::{StateFastProfile, StateMmioProfile, StatePolicy};
use remu_isa::isa::IsaDef;

pub trait SimulatorPolicy: StatePolicy {}

impl<ISA> SimulatorPolicy for StateFastProfile<ISA> where ISA: IsaDef {}

impl<ISA> SimulatorPolicy for StateMmioProfile<ISA> where ISA: IsaDef {}
