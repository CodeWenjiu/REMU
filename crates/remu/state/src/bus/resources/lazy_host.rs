//! A lazily created host: the cell and its factory belong to the scope owner,
//! so every consumer of a shared host resolves to the same instance.

use std::fmt;
use std::sync::{Arc, OnceLock};

pub(crate) struct LazyHost<H> {
    cell: OnceLock<Arc<H>>,
    create: Box<dyn Fn() -> Arc<H> + Send + Sync>,
}

impl<H> LazyHost<H> {
    pub(crate) fn new(create: impl Fn() -> Arc<H> + Send + Sync + 'static) -> Self {
        Self {
            cell: OnceLock::new(),
            create: Box::new(create),
        }
    }

    /// A host that is already initialized (test injection).
    #[cfg(test)]
    pub(crate) fn ready(host: Arc<H>) -> Self {
        Self {
            cell: OnceLock::from(host),
            create: Box::new(|| unreachable!("a ready host is already initialized")),
        }
    }

    /// The host, created on first use.
    pub(crate) fn get(&self) -> &Arc<H> {
        self.cell.get_or_init(|| (self.create)())
    }

    /// The host only if it was already created (used for teardown).
    pub(crate) fn get_if_init(&self) -> Option<&Arc<H>> {
        self.cell.get()
    }
}

impl<H> fmt::Debug for LazyHost<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LazyHost")
            .field("initialized", &self.cell.get().is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_the_host_once() {
        let host = LazyHost::new(|| Arc::new(41));
        assert!(host.get_if_init().is_none());
        assert_eq!(**host.get(), 41);
        assert!(Arc::ptr_eq(host.get(), host.get()));
        assert!(host.get_if_init().is_some());
    }
}
