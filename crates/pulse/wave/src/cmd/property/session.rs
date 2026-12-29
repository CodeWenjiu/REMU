use super::{event::Bindings, expr::eval::Window, query::Plan};
use crate::{WaveError, cycle::TimeBase};
use std::{collections::BTreeMap, ops::Range, sync::Arc};

type Signals = BTreeMap<String, wellen::SignalRef>;

#[derive(Default)]
pub(crate) struct Session {
    program: Option<(Bindings, Arc<Plan>)>,
    window: Option<(TimeBase, Range<usize>, Signals, Window)>,
}
impl Session {
    pub(super) fn compile(
        &mut self,
        names: &[String],
        bindings: Bindings,
        profile: &mut super::profile::Profile,
    ) -> Result<(&Bindings, Arc<Plan>), WaveError> {
        if !self.program.as_ref().is_some_and(|(defs, plan)| {
            *defs == bindings && plan.queries.iter().map(|q| &q.name).eq(names)
        }) {
            let plan = Plan::compile(names, &bindings, profile)?;
            self.program = Some((bindings, Arc::new(plan)));
        }
        let (defs, plan) = self.program.as_ref().unwrap();
        Ok((defs, plan.clone()))
    }
    pub(super) fn take(
        &mut self,
        clock: &TimeBase,
        range: Range<usize>,
        signals: &Signals,
    ) -> Window {
        self.window
            .take()
            .filter(|(prev, bounds, refs, _)| {
                Arc::ptr_eq(prev, clock) && *bounds == range && refs == signals
            })
            .map(|(_, _, _, w)| w)
            .unwrap_or_default()
    }
    pub(super) fn save(
        &mut self,
        clock: &TimeBase,
        range: Range<usize>,
        signals: Signals,
        window: Window,
    ) {
        if window.fits() {
            self.window = Some((clock.clone(), range, signals, window));
        }
    }
}
