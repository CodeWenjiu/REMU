//! Monitor-window glue over [`ArmView`]: event handling and per-frame
//! rendering from the published snapshot. Shared by the simulator's window
//! host (remu_state) and the native host backend (remu_hal_host); the winit
//! window itself stays owned by the caller.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;

use winit::dpi::PhysicalSize;
use winit::event::MouseScrollDelta;
use winit::window::Window;

use crate::{ArmSnapshot, ModelSource, MotionHost, ObstacleCommand, TripleBuffer};

use super::armview::ArmView;
use super::ui::ArmUi;

/// Waypoint drag mode: free camera-plane motion, or constrained to one world
/// axis (one of the gizmo's arrows).
#[derive(Clone, Copy)]
enum DragAxis {
    Screen,
    World(usize),
}

#[derive(Clone, Copy)]
struct WaypointDrag {
    index: usize,
    mode: DragAxis,
    /// Waypoint position when the drag started (the anchor for axis motion).
    origin: [f64; 3],
    /// Axis offset under the cursor when an axis drag started.
    grab: f64,
    /// Last cursor position for camera-plane motion.
    last: (f64, f64),
    ground: bool,
}

pub struct ArmWindow {
    /// Shared with the UI's rendering notifier, which draws the scene into
    /// the window before Slint draws the panel.
    view: Rc<RefCell<ArmView>>,
    snapshot: Arc<TripleBuffer<ArmSnapshot>>,
    /// Obstacle positions the UI publishes; the controller applies them.
    obstacle: Arc<TripleBuffer<ObstacleCommand>>,
    /// Motion task mailbox shared with the motion device.
    motion: Arc<MotionHost>,
    /// Slint UI over the same GL context; `None` when Slint's platform is
    /// unavailable, in which case the scene is rendered directly.
    ui: Option<ArmUi>,
    /// Latest window size; updated on resize events.
    size: PhysicalSize<u32>,
    /// Left-button state, tracked by the caller's event loop (camera drag).
    left: bool,
    /// A 3D obstacle drag is in progress (the camera must stay put).
    mocap_drag: bool,
    /// Waypoint being dragged, with its mode and anchor.
    waypoint_drag: Option<WaypointDrag>,
    /// Waypoint under the cursor (its axis gizmo is drawn).
    hover: Option<usize>,
    /// Latest cursor position in physical pixels (for Slint button events,
    /// which carry no position of their own).
    cursor: (f64, f64),
    /// Ctrl and Shift, read when a drag starts.
    ctrl: bool,
    shift: bool,
}

impl ArmWindow {
    /// Create the GL stack for `window` and load the mirror model.
    /// Must run on the thread that will render (the event-loop thread).
    pub fn new(
        window: &Window,
        source: &ModelSource,
        snapshot: Arc<TripleBuffer<ArmSnapshot>>,
        obstacle: Arc<TripleBuffer<ObstacleCommand>>,
        motion: Arc<MotionHost>,
    ) -> Result<Self, Box<dyn Error>> {
        let size = window.inner_size();
        let view = Rc::new(RefCell::new(ArmView::new(window, source)?));
        let gl = Rc::clone(&view.borrow().gl);
        let ui = match ArmUi::new(
            gl,
            Rc::clone(&view),
            Arc::clone(&obstacle),
            Arc::clone(&motion),
            slint_size(size),
            window.scale_factor() as f32,
        ) {
            Ok(ui) => Some(ui),
            Err(e) => {
                eprintln!("armview: Slint UI unavailable ({e}); rendering the scene directly");
                None
            }
        };
        Ok(Self {
            view,
            snapshot,
            obstacle,
            motion,
            ui,
            size,
            left: false,
            mocap_drag: false,
            waypoint_drag: None,
            hover: None,
            cursor: (0.0, 0.0),
            shift: false,
            ctrl: false,
        })
    }

    /// Window attributes for the monitor: the panel plus a fixed 4:3 3D
    /// viewport. Tiling compositors honour `min == max`; without it they would
    /// stretch the window and the viewport would lose its ratio.
    pub fn attributes() -> winit::window::WindowAttributes {
        let size = super::ui::arm_view_window_size();
        winit::window::WindowAttributes::default()
            .with_title("remu armview")
            .with_inner_size(size)
            .with_min_inner_size(size)
            .with_max_inner_size(size)
    }

    /// Create the monitor window and its view on the loop thread.
    pub fn open(
        event_loop: &winit::event_loop::ActiveEventLoop,
        source: &ModelSource,
        snapshot: Arc<TripleBuffer<ArmSnapshot>>,
        obstacle: Arc<TripleBuffer<ObstacleCommand>>,
        motion: Arc<MotionHost>,
    ) -> Result<(Rc<Window>, Self), Box<dyn Error>> {
        let window = Rc::new(event_loop.create_window(Self::attributes())?);
        let view = Self::new(&window, source, snapshot, obstacle, motion)?;
        Ok((window, view))
    }

    /// Match the GL surface to a resized window.
    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        self.size = size;
        self.view.borrow_mut().resize(size);
        if let Some(ui) = self.ui.as_mut() {
            ui.resize(slint_size(size));
        }
    }

    /// The output scale changed (moved to another monitor, compositor zoom).
    pub fn scale_factor_changed(&mut self, scale: f64) {
        if let Some(ui) = self.ui.as_mut() {
            ui.set_scale(scale as f32);
        }
    }

    /// Render one frame from the latest snapshot.
    pub fn redraw(&mut self) {
        let snap = self.snapshot.read();
        self.view
            .borrow_mut()
            .sync_model(snap.model_version, &snap.mocap);
        let points = self.motion.command().points;
        if self.hover.is_some_and(|i| i >= points.len()) {
            self.hover = None;
        }
        self.view.borrow_mut().set_path(&points);
        self.view.borrow_mut().set_gizmo(self.hover);
        // A live obstacle drag owns the mocap positions; the snapshot lags it
        // by a commit and would pull the body back.
        let mocap = (!self.mocap_drag).then_some(snap.mocap.as_slice());
        self.view
            .borrow_mut()
            .set_state(&snap.qpos, &snap.qvel, mocap);

        let Some(ui) = self.ui.as_mut() else {
            self.view.borrow_mut().render(self.size);
            return;
        };
        if let Err(e) = ui.render(snap) {
            eprintln!("armview: Slint UI render failed: {e}; rendering the scene directly");
            self.ui = None;
            self.view.borrow_mut().render(self.size);
        }
    }

    /// Track the cursor. A Ctrl+drag on a waypoint or one of its gizmo axes
    /// moves it; a 3D obstacle drag moves the picked mocap body; otherwise,
    /// while the left button is down, horizontal motion orbits and vertical
    /// motion tilts the camera.
    pub fn cursor_moved(&mut self, x: f64, y: f64) {
        self.cursor = (x, y);
        if let Some(ui) = self.ui.as_ref() {
            ui.pointer_moved(x, y);
        }
        let (scene_w, scene_h) = self.scene_size();
        if self.mocap_drag {
            if let Some(pos) = self.view.borrow_mut().drag_mocap(x, y, scene_h) {
                self.obstacle.publish(|c| c.pos.clone_from(&pos));
                if let Some(ui) = self.ui.as_ref() {
                    ui.follow_mocap(&pos);
                }
            }
            return;
        }
        if let Some(mut drag) = self.waypoint_drag {
            let h = scene_h.max(1) as f64;
            let mut points = self.motion.command().points;
            let moved = match drag.mode {
                DragAxis::Screen => {
                    let last = drag.last;
                    drag.last = (x, y);
                    let (dx, dy) = ((x - last.0) / h, (y - last.1) / h);
                    if dx == 0.0 && dy == 0.0 {
                        None
                    } else {
                        match points.get(drag.index).copied() {
                            Some(current) => self
                                .view
                                .borrow_mut()
                                .move_point(current, dx, dy, drag.ground),
                            None => None,
                        }
                    }
                }
                DragAxis::World(axis) => {
                    let offset = self
                        .view
                        .borrow()
                        .axis_offset(drag.origin, axis, x, y, scene_w, scene_h);
                    offset.map(|offset| {
                        let mut moved = drag.origin;
                        moved[axis] += offset - drag.grab;
                        moved
                    })
                }
            };
            if let Some(moved) = moved
                && let Some(slot) = points.get_mut(drag.index)
            {
                *slot = moved;
                self.motion.publish(points);
            }
            self.waypoint_drag = Some(drag);
            self.hover = Some(drag.index);
            return;
        }
        self.hover = self.hover_waypoint(x, y, scene_w, scene_h);
        // Keep tracking the cursor over the panel so the camera does not jump
        // when a drag starts there, but do not rotate the camera.
        let over_panel = self
            .ui
            .as_ref()
            .is_some_and(|ui| x >= ui.scene_width() as f64);
        self.view.borrow_mut().cursor_moved(x, y, self.left && !over_panel);
    }

    /// Set the left-button state: a panel control wins, then Ctrl+drag on a
    /// waypoint moves it, then a mocap obstacle, otherwise the camera arms.
    pub fn set_left(&mut self, down: bool) {
        let taken = self
            .ui
            .as_ref()
            .is_some_and(|ui| ui.pointer_button(down, self.cursor.0, self.cursor.1));
        if !down {
            if self.mocap_drag {
                self.view.borrow_mut().end_mocap_drag();
                self.mocap_drag = false;
            }
            self.waypoint_drag = None;
            self.left = false;
            return;
        }
        if taken {
            self.left = false;
            return;
        }
        let (scene_w, scene_h) = self.scene_size();
        let points = self.motion.command().points;
        if self.ctrl {
            if let Some(index) = self.hover
                && let Some(point) = points.get(index).copied()
                && let Some(axis) = self.view.borrow().pick_gizmo_axis(
                    point,
                    self.cursor.0,
                    self.cursor.1,
                    scene_w,
                    scene_h,
                )
                && let Some(grab) = self.view.borrow().axis_offset(
                    point,
                    axis,
                    self.cursor.0,
                    self.cursor.1,
                    scene_w,
                    scene_h,
                )
            {
                self.waypoint_drag = Some(WaypointDrag {
                    index,
                    mode: DragAxis::World(axis),
                    origin: point,
                    grab,
                    last: self.cursor,
                    ground: false,
                });
                self.left = false;
                return;
            }
            if let Some(index) =
                self.view
                    .borrow()
                    .pick_waypoint(&points, self.cursor.0, self.cursor.1, scene_w, scene_h)
            {
                self.waypoint_drag = Some(WaypointDrag {
                    index,
                    mode: DragAxis::Screen,
                    origin: points[index],
                    grab: 0.0,
                    last: self.cursor,
                    ground: self.shift,
                });
                self.left = false;
                return;
            }
        }
        match self
            .view
            .borrow_mut()
            .begin_mocap_drag(self.cursor.0, self.cursor.1, scene_w, scene_h)
        {
            Some(index) => {
                self.mocap_drag = true;
                self.left = false;
                self.hover = None;
                if let Some(ui) = self.ui.as_ref() {
                    ui.select_mocap(index);
                }
            }
            None => self.left = true,
        }
    }

    /// Right button in the scene: remove the waypoint under the cursor, or add
    /// one at the picked point.
    pub fn set_right(&mut self, down: bool) {
        if !down {
            return;
        }
        let Some(ui) = self.ui.as_ref() else {
            return;
        };
        if self.cursor.0 >= ui.scene_width() as f64 {
            return;
        }
        let (scene_w, scene_h) = self.scene_size();
        let picked = self.view.borrow().pick_waypoint(
            &self.motion.command().points,
            self.cursor.0,
            self.cursor.1,
            scene_w,
            scene_h,
        );
        if let Some(index) = picked {
            let mut points = self.motion.command().points;
            points.remove(index);
            self.waypoint_drag = None;
            self.hover = None;
            self.motion.publish(points);
            return;
        }
        let point = self
            .view
            .borrow_mut()
            .pick_point(self.cursor.0, self.cursor.1, scene_w, scene_h);
        if let Some(point) = point {
            self.hover = ui.add_waypoint(point);
        }
    }

    /// Modifier state for the next drag.
    pub fn set_modifiers(&mut self, shift: bool, ctrl: bool, _alt: bool) {
        self.shift = shift;
        self.ctrl = ctrl;
    }

    /// Waypoint whose marker or gizmo axis is under the cursor.
    fn hover_waypoint(&self, x: f64, y: f64, scene_w: u32, scene_h: u32) -> Option<usize> {
        let points = self.motion.command().points;
        let view = self.view.borrow();
        if let Some(index) = view.pick_waypoint(&points, x, y, scene_w, scene_h) {
            return Some(index);
        }
        points.iter().enumerate().find_map(|(index, point)| {
            view.pick_gizmo_axis(*point, x, y, scene_w, scene_h)
                .map(|_| index)
        })
    }

    /// The cursor left the window: drop Slint's hover/grab state and ignore
    /// the next drag delta (it would be a jump back into the window).
    pub fn cursor_left(&mut self) {
        if let Some(ui) = self.ui.as_ref() {
            ui.pointer_exited();
        }
        if self.mocap_drag {
            self.view.borrow_mut().suspend_mocap_drag();
        }
        self.waypoint_drag = None;
        self.hover = None;
    }

    /// Zoom the free camera by one scroll event's delta.
    pub fn wheel(&mut self, delta: MouseScrollDelta) {
        if self
            .ui
            .as_ref()
            .is_some_and(|ui| self.cursor.0 >= ui.scene_width() as f64)
        {
            return;
        }
        self.view.borrow_mut().zoom(delta);
    }

    /// The 3D viewport in physical pixels: the window minus the panel.
    fn scene_size(&self) -> (u32, u32) {
        let width = self
            .ui
            .as_ref()
            .map_or(self.size.width, |ui| ui.scene_width());
        (width.max(1), self.size.height.max(1))
    }
}

/// winit's physical size as Slint's.
fn slint_size(size: PhysicalSize<u32>) -> slint::PhysicalSize {
    slint::PhysicalSize::new(size.width, size.height)
}
