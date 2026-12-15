//! The shared MuJoCo world on host: one engine session per thread (guest apps
//! are single-threaded), created on first use and observed by every arm-family
//! device backend (arm actuators, scan rays) — the hosted counterpart of the
//! remu bus's `WorldHost`.

use std::cell::RefCell;
use std::sync::Arc;

use remu_state_mujoco::{ARM_XML, ArmCore, ModelSource};

thread_local! {
    static WORLD: RefCell<Option<ArmCore>> = const { RefCell::new(None) };
}

/// Initialize this thread's arm and scanner without a monitor, before any device access.
pub fn init_headless_arm() {
    WORLD.with(|slot| {
        let mut world = slot.borrow_mut();
        assert!(world.is_none(), "arm world already initialized");
        let source = ModelSource::from_env(ARM_XML);
        *world = Some(ArmCore::load(&source).expect("arm: load model via libmujoco"));
    });
}

pub(crate) fn with_core<R>(f: impl FnOnce(&mut ArmCore) -> R) -> R {
    WORLD.with(|slot| {
        let mut slot = slot.borrow_mut();
        let core = slot.get_or_insert_with(|| {
            let source = ModelSource::from_env(ARM_XML);
            let core = ArmCore::load(&source).expect("arm: load model via libmujoco");
            crate::arm::request_monitor(
                source,
                core.snapshot(),
                core.obstacle_command(),
                Arc::clone(crate::motion::host()),
            );
            core
        });
        f(core)
    })
}
