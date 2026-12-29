use std::marker::PhantomData;

use remu_isa::isa::IsaDef;

use crate::bus::{BusObserver, DifftestObserver, FastObserver};

pub trait StatePolicy {
    type ISA: IsaDef;
    type Observer: BusObserver;
}

pub struct StateProfile<ISA, O>
where
    ISA: IsaDef,
    O: BusObserver,
{
    _marker: PhantomData<(ISA, O)>,
}

impl<ISA, O> StatePolicy for StateProfile<ISA, O>
where
    ISA: IsaDef,
    O: BusObserver,
{
    type ISA = ISA;
    type Observer = O;
}

pub struct StateFastProfile<ISA>
where
    ISA: IsaDef,
{
    _marker: PhantomData<ISA>,
}

impl<ISA> StatePolicy for StateFastProfile<ISA>
where
    ISA: IsaDef,
{
    type ISA = ISA;
    type Observer = FastObserver;
}

pub struct StateMmioProfile<ISA>
where
    ISA: IsaDef,
{
    _marker: PhantomData<ISA>,
}

impl<ISA> StatePolicy for StateMmioProfile<ISA>
where
    ISA: IsaDef,
{
    type ISA = ISA;
    type Observer = DifftestObserver;
}
