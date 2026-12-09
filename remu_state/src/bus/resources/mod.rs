//! Resources backing devices: shared hosts (window, MuJoCo world, motion and
//! cross-node mailboxes), their shared input/display state, and the lazy
//! resource table. Device interfaces live next to this module; each table entry
//! declares a resource's scope and factory, and the resource is created lazily.

remu_macro::mod_prv!(lazy_host, input, window, world, mailbox, i2c);

use std::sync::Arc;

use remu_state_mujoco::MotionHost;

use crate::console::ConsoleSlot;

pub(crate) use lazy_host::LazyHost;
pub(crate) use input::{KeyboardState, MouseState};
pub use i2c::I2cHost;
pub use mailbox::MailboxHost;
pub(crate) use window::{AuxRequest, AuxWindow, DisplayState, WindowHost};
pub(crate) use world::WorldHost;

/// Declares every resource a device may pull from [`DeviceContext`]. `bus`
/// resources are wired by each bus; `system` resources are injected once per
/// harness through [`SystemResources`]. Both are lazy: the factory runs on the
/// first accessor call.
macro_rules! resources {
    (
        bus {
            $($bfield:ident: $btype:ty = $bcreate:expr;)*
        }
        system {
            $($sfield:ident: $stype:ty = $screate:expr;)*
        }
    ) => {
        /// Device dependencies container, built by `Bus::new` and injected into
        /// every device after construction. Devices pull the resources they
        /// need; unrelated devices ignore it.
        #[derive(Clone, Default)]
        pub(crate) struct DeviceContext {
            $($bfield: Option<Arc<LazyHost<$btype>>>,)*
            $($sfield: Option<Arc<LazyHost<$stype>>>,)*
            console: Option<Arc<ConsoleSlot>>,
        }

        impl DeviceContext {
            /// Wire the bus resources and take the system ones from `system`.
            pub(crate) fn new(system: &SystemResources, console: Arc<ConsoleSlot>) -> Self {
                Self {
                    $($bfield: Some(Arc::new(LazyHost::new($bcreate))),)*
                    $($sfield: Some(Arc::clone(&system.$sfield)),)*
                    console: Some(console),
                }
            }

            $(
                pub(crate) fn $bfield(&self) -> &Arc<$btype> {
                    self.$bfield
                        .as_ref()
                        .expect(concat!(stringify!($bfield), " host not initialized"))
                        .get()
                }
            )*

            $(
                pub(crate) fn $sfield(&self) -> &Arc<$stype> {
                    self.$sfield
                        .as_ref()
                        .expect(concat!(stringify!($sfield), " host not initialized"))
                        .get()
                }
            )*
        }

        /// Resources shared by every node of one system. The harness creates one
        /// set and injects the same lazy cells into all nodes' bus options.
        #[derive(Clone, Debug)]
        pub struct SystemResources {
            $($sfield: Arc<LazyHost<$stype>>,)*
        }

        impl Default for SystemResources {
            fn default() -> Self {
                Self {
                    $($sfield: Arc::new(LazyHost::new($screate)),)*
                }
            }
        }
    };
}

resources! {
    bus {
        window: WindowHost = WindowHost::new;
        world: WorldHost = || Arc::new(WorldHost::new());
        motion: MotionHost = || Arc::new(MotionHost::new());
    }
    system {
        mailbox: MailboxHost = || Arc::new(MailboxHost::new());
        i2c: I2cHost = || Arc::new(I2cHost::new());
    }
}

impl DeviceContext {
    /// The window host if this bus has one enabled; created on first use.
    pub(crate) fn maybe_window(&self) -> Option<&Arc<WindowHost>> {
        self.window.as_ref().map(|cell| cell.get())
    }

    /// The window cell, so the bus can shut the render thread down on drop.
    pub(crate) fn window_cell(&self) -> Option<&Arc<LazyHost<WindowHost>>> {
        self.window.as_ref()
    }

    pub(crate) fn console(&self) -> &Arc<ConsoleSlot> {
        self.console
            .as_ref()
            .expect("console not initialized but device needs it")
    }
}

#[cfg(test)]
impl DeviceContext {
    pub(crate) fn with_world(world: Arc<WorldHost>) -> Self {
        Self {
            world: Some(Arc::new(LazyHost::ready(world))),
            ..Self::default()
        }
    }

    pub(crate) fn with_motion(motion: Arc<MotionHost>) -> Self {
        Self {
            motion: Some(Arc::new(LazyHost::ready(motion))),
            ..Self::default()
        }
    }
}
