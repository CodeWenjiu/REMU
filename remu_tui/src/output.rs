//! Per-node console output for batch runs.
//!
//! The focused node prints live; the others keep a bounded tail in memory and
//! print it when selected. No files: the terminal scrollback covers the visible
//! history, and shell redirection covers persistence when needed.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use remu_debugger::Console;

use crate::NodeId;

/// Upper bound on the unread tail kept in memory per node.
const RING_CAP: usize = 256 * 1024;

struct NodeOutput {
    ring: VecDeque<u8>,
    truncated: bool,
}

struct Inner {
    focus: NodeId,
    nodes: Vec<NodeOutput>,
    out: Box<dyn Write + Send>,
}

pub(crate) struct OutputHub {
    inner: Mutex<Inner>,
}

impl OutputHub {
    pub(crate) fn new(node_count: usize, out: Box<dyn Write + Send>) -> Self {
        let nodes = (0..node_count)
            .map(|_| NodeOutput {
                ring: VecDeque::new(),
                truncated: false,
            })
            .collect();
        Self {
            inner: Mutex::new(Inner {
                focus: NodeId(0),
                nodes,
                out,
            }),
        }
    }

    pub(crate) fn set_focus(&self, node: NodeId) {
        self.inner.lock().expect("output hub poisoned").focus = node;
    }

    pub(crate) fn publish(&self, node: NodeId, bytes: &[u8]) -> io::Result<()> {
        let mut guard = self.inner.lock().expect("output hub poisoned");
        let Inner { focus, nodes, out } = &mut *guard;
        let n = &mut nodes[node.0];

        if *focus == node {
            out.write_all(bytes)?;
            out.flush()?;
        } else {
            n.ring.extend(bytes);
            if n.ring.len() > RING_CAP {
                let drop = n.ring.len() - RING_CAP;
                n.ring.drain(..drop);
                n.truncated = true;
            }
        }
        Ok(())
    }

    /// Print every node's buffered tail (batch runs flush before exiting).
    pub(crate) fn flush_all(&self) -> io::Result<()> {
        let ids: Vec<NodeId> = {
            let inner = self.inner.lock().expect("output hub poisoned");
            (0..inner.nodes.len()).map(NodeId).collect()
        };
        for id in ids {
            self.flush(id)?;
        }
        Ok(())
    }

    /// Print a node's buffered tail (called after switching the focus to it).
    pub(crate) fn flush(&self, node: NodeId) -> io::Result<()> {
        let mut guard = self.inner.lock().expect("output hub poisoned");
        let Inner { nodes, out, .. } = &mut *guard;
        let n = &mut nodes[node.0];

        if !n.ring.is_empty() {
            writeln!(out, "--- node {node} ---")?;
            let ring = n.ring.make_contiguous();
            out.write_all(ring)?;
            if ring.last() != Some(&b'\n') {
                out.write_all(b"\n")?;
            }
            n.ring.clear();
        }
        if n.truncated {
            writeln!(out, "[node {node}: output truncated]")?;
            n.truncated = false;
        }
        out.flush()?;
        Ok(())
    }
}

/// The `Console` sink installed in one node's bus.
pub(crate) struct HubConsole {
    hub: Arc<OutputHub>,
    node: NodeId,
}

impl HubConsole {
    pub(crate) fn new(hub: Arc<OutputHub>, node: NodeId) -> Self {
        Self { hub, node }
    }
}

impl Console for HubConsole {
    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        self.hub.publish(self.node, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn hub(node_count: usize) -> (Arc<OutputHub>, Arc<Mutex<Vec<u8>>>) {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let hub = Arc::new(OutputHub::new(
            node_count,
            Box::new(Sink(Arc::clone(&captured))),
        ));
        (hub, captured)
    }

    #[test]
    fn buffers_other_nodes_and_flushes_on_focus_switch() {
        let (hub, captured) = hub(2);
        hub.publish(NodeId(1), b"one\n").unwrap();
        assert!(captured.lock().unwrap().is_empty());

        hub.set_focus(NodeId(1));
        hub.flush(NodeId(1)).unwrap();

        let text = String::from_utf8(captured.lock().unwrap().clone()).unwrap();
        assert!(text.contains("--- node 1 ---"));
        assert!(text.contains("one\n"));
    }

    #[test]
    fn focused_node_writes_through() {
        let (hub, captured) = hub(1);
        hub.publish(NodeId(0), b"live\n").unwrap();
        assert_eq!(&*captured.lock().unwrap(), b"live\n");
    }

    #[test]
    fn flush_all_prints_buffered_nodes() {
        let (hub, captured) = hub(2);
        hub.publish(NodeId(1), b"one\n").unwrap();

        hub.flush_all().unwrap();

        let text = String::from_utf8(captured.lock().unwrap().clone()).unwrap();
        assert!(text.contains("--- node 1 ---"));
        assert!(text.contains("one\n"));
    }
}
