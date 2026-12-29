//! Panel state: obstacle mirroring, selection, and readout.

use std::time::{Duration, Instant};

use super::ArmUi;
use crate::{
    ArmSnapshot, MOTION_BLOCKED, MOTION_PENDING, MOTION_REACHED, MOTION_RUNNING,
    MOTION_UNREACHABLE,
};

/// First spawn pose of a new obstacle; successive adds spread out along a
/// small grid so the capsules do not overlap.
const SPAWN: [f64; 3] = [0.476, 0.275, 0.0];
const SPAWN_STEP: f64 = 0.12;

/// Obstacle positions mirrored from the scene. The UI is authoritative during
/// a drag or an add/remove; the snapshot reconciles it after the core applied
/// the change.
#[derive(Default)]
pub(super) struct DragState {
    /// Flat `x y z` per mocap body, in mocap-index order.
    pub(super) pos: Vec<f64>,
    pub(super) selected: usize,
    /// Monotonic spawn slot; removing an obstacle does not reuse its slot.
    spawns: usize,
    /// Set while an add/remove is waiting for the core's snapshot; prevents a
    /// stale count from clobbering the optimistic state.
    pending: Option<Instant>,
}

impl DragState {
    /// Append an obstacle at the next spawn slot; returns the new set.
    pub(super) fn add(&mut self) -> Vec<f64> {
        self.pos.extend_from_slice(&spawn_pos(self.spawns));
        self.spawns += 1;
        self.selected = self.pos.len() / 3 - 1;
        self.pending = Some(Instant::now());
        self.pos.clone()
    }

    /// Remove the selected obstacle; returns the new set.
    pub(super) fn remove(&mut self) -> Vec<f64> {
        let count = self.pos.len() / 3;
        if self.selected < count {
            self.pos
                .drain(3 * self.selected..3 * self.selected + 3);
            let left = count - 1;
            self.selected = if left == 0 {
                0
            } else {
                self.selected.min(left - 1)
            };
        }
        self.pending = Some(Instant::now());
        self.pos.clone()
    }
}

impl ArmUi {
    /// Keep the panel's obstacle controls in sync with the snapshot.
    pub(super) fn sync_panel(&self, snap: &ArmSnapshot) {
        let mut drag = self.drag.borrow_mut();
        if let Some(since) = drag.pending {
            if drag.pos.len() == snap.mocap.len() {
                drag.pending = None;
            } else if since.elapsed() > Duration::from_secs(1) {
                drag.pos.clone_from(&snap.mocap);
                drag.pending = None;
            }
        } else if drag.pos.len() != snap.mocap.len() {
            drag.pos.clone_from(&snap.mocap);
        }
        let count = drag.pos.len() / 3;
        if drag.selected >= count {
            drag.selected = count.saturating_sub(1);
        }
        drop(drag);
        self.refresh_panel();
        self.ui
            .set_waypoints(self.motion.command().points.len() as i32);
        self.ui
            .set_status_text(status_text(self.motion.status()).into());
    }

    /// Adopt positions moved by a 3D drag: select the obstacle that changed
    /// and keep the panel's readout on it.
    pub(crate) fn follow_mocap(&self, pos: &[f64]) {
        let mut drag = self.drag.borrow_mut();
        if drag.pos.len() != pos.len() {
            return;
        }
        let old = drag.pos.as_chunks::<3>().0;
        let new = pos.as_chunks::<3>().0;
        if let Some(changed) = old.iter().zip(new).position(|(a, b)| *a != *b) {
            drag.selected = changed;
        }
        drag.pos.clone_from_slice(pos);
        drop(drag);
        self.refresh_panel();
    }

    /// Select the obstacle a 3D click picked.
    pub(crate) fn select_mocap(&self, index: usize) {
        let mut drag = self.drag.borrow_mut();
        if index < drag.pos.len() / 3 {
            drag.selected = index;
        }
        drop(drag);
        self.refresh_panel();
    }

    /// Push the current drag state into the panel properties.
    fn refresh_panel(&self) {
        let drag = self.drag.borrow();
        let count = drag.pos.len() / 3;
        self.ui.set_count(count as i32);
        self.ui.set_selected(drag.selected as i32);
    }
}

fn spawn_pos(index: usize) -> [f64; 3] {
    let col = (index % 3) as f64;
    let row = (index / 3) as f64;
    [
        SPAWN[0] + SPAWN_STEP * col,
        SPAWN[1] + SPAWN_STEP * row,
        SPAWN[2],
    ]
}

fn status_text(status: u32) -> &'static str {
    if status & MOTION_UNREACHABLE != 0 {
        "unreachable"
    } else if status & MOTION_BLOCKED != 0 {
        "blocked"
    } else if status & MOTION_REACHED != 0 {
        "reached"
    } else if status & MOTION_RUNNING != 0 {
        "running"
    } else if status & MOTION_PENDING != 0 {
        "queued"
    } else {
        "idle"
    }
}
