//! `MujocoView`: the arm drawn by the engine's own `mjv`/`mjr` renderer.
//!
//! One mirror [`Session`] plus an abstract scene and an `mjrContext`, rendered
//! straight into the current default framebuffer. The caller owns the OpenGL
//! context and must keep it current on this thread for every call — `mjr`
//! uploads textures and draws during `load`, `render`, and `Drop`.

use std::ffi::{CStr, CString};
use std::mem::MaybeUninit;
use std::os::raw::c_int;

use dlopen2::wrapper::Container;

use super::trail::Trail;
use crate::MujocoError;
use crate::engine::ffi::{
    self, CAT_ALL, FB_WINDOW, FONT_SHADOW, FONTSCALE_150, GRID_TOPLEFT, MjrContext, MjrRect,
    MjvCamera, MjvGLCamera, MjvOption, MjvPerturb, MjvScene, MujocoApi, OBJ_BODY,
    PERT_TRANSLATE,
};
use crate::engine::runtime;
use crate::engine::{ModelSource, Session};

/// Geom capacity of the render scene.
const MAX_GEOM: c_int = 1000;

/// Commanded-path look: cyan waypoint spheres and slim connectors.
const PATH_RGBA: [f32; 4] = [0.2, 0.75, 1.0, 0.85];
const PATH_LINE_RGBA: [f32; 4] = [0.2, 0.75, 1.0, 0.45];
const PATH_LINE_WIDTH_PX: f64 = 3.0;
const PATH_POINT_RADIUS: f64 = 0.018;
/// Cursor distance (meters) that still grabs a waypoint marker.
const WAYPOINT_PICK_RADIUS: f64 = 2.5 * PATH_POINT_RADIUS;
/// Axis gizmo: lengths and radii as fractions of the viewport height at the
/// point's depth, so the handles keep a constant on-screen size.
const GIZMO_LEN: f64 = 0.09;
const GIZMO_RADIUS: f64 = 0.0045;
const GIZMO_PICK_RADIUS: f64 = 0.012;
const AXIS_RGBA: [[f32; 4]; 3] = [
    [0.95, 0.30, 0.30, 1.0],
    [0.35, 0.85, 0.40, 1.0],
    [0.35, 0.60, 1.0, 1.0],
];


pub(crate) struct MujocoView {
    api: &'static Container<MujocoApi>,
    source: ModelSource,
    session: Session,
    cam: MjvCamera,
    opt: MjvOption,
    scene: Box<MjvScene>,
    con: Box<MjrContext>,
    /// Scratch buffer for the overlay's qpos readout.
    qpos: Vec<f64>,
    /// End-effector motion trail.
    trail: Trail,
    /// Picked body + drag reference while a mocap obstacle is dragged.
    pert: MjvPerturb,
    /// Last cursor position during a mocap drag (`None` when not dragging).
    drag_last: Option<(f64, f64)>,
    /// Whether `scene` has a camera frustum yet (picking needs it).
    scene_ready: bool,
    /// Obstacle-set generation of `session`; a mismatch triggers a rebuild.
    model_version: u64,
    /// Commanded waypoints drawn as a cyan path.
    path: Vec<[f64; 3]>,
    /// Waypoint whose axis gizmo is drawn.
    gizmo: Option<usize>,
}

impl MujocoView {
    /// Load `source` as a mirror model and initialize the renderer.
    /// Requires a current GL context on this thread.
    pub(crate) fn load(source: &ModelSource) -> Result<Self, MujocoError> {
        let api = runtime::api()?;
        let mut session = source.load()?;
        let model = session.model_ptr();

        let mut cam = unsafe { MaybeUninit::<MjvCamera>::zeroed().assume_init() };
        unsafe { api.default_free_camera(model, &mut cam) };
        if source.is_builtin() {
            // The built-in toy arm has no `<visual><global>` hints: frame its
            // planar reach volume, seen from the front and slightly above.
            cam.lookat = [0.3, 0.0, 0.15];
            cam.distance = 2.2;
            cam.azimuth = -70.0;
            cam.elevation = -15.0;
        }
        let mut opt = unsafe { MaybeUninit::<MjvOption>::zeroed().assume_init() };
        unsafe { api.default_option(&mut opt) };

        let mut scene = Box::new(unsafe { MaybeUninit::<MjvScene>::zeroed().assume_init() });
        unsafe { api.make_scene(model, &mut *scene, MAX_GEOM) };
        scene.flags[ffi::RND_SKYBOX] = 1;
        scene.flags[ffi::RND_SHADOW] = 1;
        scene.flags[ffi::RND_REFLECTION] = 1;

        let mut con = Box::new(unsafe { MaybeUninit::<MjrContext>::zeroed().assume_init() });
        unsafe { api.make_context(model, &mut *con, FONTSCALE_150) };
        unsafe { api.set_buffer(FB_WINDOW, &mut *con) };

        // Derived state for the first frame before any snapshot arrives.
        session.forward();
        let trail = Trail::new(api, model, source);
        let qpos = vec![0.0; session.nq()];
        Ok(Self {
            api,
            source: source.clone(),
            session,
            cam,
            opt,
            scene,
            con,
            qpos,
            trail,
            pert: MjvPerturb::default(),
            drag_last: None,
            scene_ready: false,
            model_version: 0,
            path: Vec::new(),
            gizmo: None,
        })
    }

    /// Set the commanded path drawn in the scene.
    pub(crate) fn set_path(&mut self, points: &[[f64; 3]]) {
        if self.path.as_slice() != points {
            self.path.clear();
            self.path.extend_from_slice(points);
        }
    }

    /// Draw the axis gizmo for `index` (`None` hides it).
    pub(crate) fn set_gizmo(&mut self, index: Option<usize>) {
        self.gizmo = index;
    }

    /// Rebuild the mirror model when the controller's obstacle set changed.
    pub(crate) fn sync_model(&mut self, version: u64, mocap: &[f64]) {
        if version == self.model_version {
            return;
        }
        self.model_version = version;
        if let Err(e) = self.rebuild(mocap) {
            eprintln!("armview: rebuilding the obstacle set failed: {e}");
        }
    }

    /// Swap in a model built from `mocap` as the obstacle set, recreating the
    /// engine's GL resources for it. The caller applies qpos/qvel right after.
    fn rebuild(&mut self, mocap: &[f64]) -> Result<(), MujocoError> {
        let obstacles = mocap.as_chunks::<3>().0.to_vec();
        let mut session = self.source.load_with(&obstacles)?;
        session.forward();
        let model = session.model_ptr();

        unsafe {
            self.api.free_context(&mut *self.con);
            self.api.free_scene(&mut *self.scene);
        }
        let mut scene = Box::new(unsafe { MaybeUninit::<MjvScene>::zeroed().assume_init() });
        unsafe { self.api.make_scene(model, &mut *scene, MAX_GEOM) };
        scene.flags[ffi::RND_SKYBOX] = 1;
        scene.flags[ffi::RND_SHADOW] = 1;
        scene.flags[ffi::RND_REFLECTION] = 1;
        let mut con = Box::new(unsafe { MaybeUninit::<MjrContext>::zeroed().assume_init() });
        unsafe { self.api.make_context(model, &mut *con, FONTSCALE_150) };
        unsafe { self.api.set_buffer(FB_WINDOW, &mut *con) };

        self.session = session;
        self.scene = scene;
        self.con = con;
        self.trail = Trail::new(self.api, model, &self.source);
        self.qpos = vec![0.0; self.session.nq()];
        self.end_mocap_drag();
        self.scene_ready = false;
        Ok(())
    }

    /// Copy a controller snapshot into the mirror model (shown on next render).
    /// `mocap` is skipped while the UI is dragging an obstacle: the monitor
    /// owns the live position then, and the snapshot would pull it back.
    pub(crate) fn set_state(
        &mut self,
        qpos: &[f64],
        qvel: &[f64],
        mocap: Option<&[f64]>,
    ) -> Result<(), MujocoError> {
        self.session.set_qpos(qpos)?;
        self.session.set_qvel(qvel)?;
        if let Some(mocap) = mocap {
            self.session.set_mocap(mocap)?;
        }
        Ok(())
    }

    /// Move the free camera: `action` is an `mjMOUSE_*` code, deltas
    /// normalized by the viewport size (as `mjv_moveCamera` expects).
    pub(crate) fn mouse(&mut self, action: c_int, dx: f64, dy: f64) {
        unsafe {
            self.api
                .move_camera(self.session.model_ptr(), action, dx, dy, &mut self.cam)
        };
    }

    /// Pick a waypoint marker under the cursor.
    pub(crate) fn pick_waypoint(
        &self,
        points: &[[f64; 3]],
        x: f64,
        y: f64,
        scene_w: u32,
        scene_h: u32,
    ) -> Option<usize> {
        let (origin, ray) = self.cursor_ray(x, y, scene_w, scene_h)?;
        points
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let t = dot(ray, sub(*p, origin));
                if t <= 0.0 {
                    return None;
                }
                let hit = add(origin, mul(ray, t));
                (dist2(hit, *p) <= WAYPOINT_PICK_RADIUS * WAYPOINT_PICK_RADIUS).then_some((i, t))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// New waypoint at the surface under the cursor, or on the camera's focal
    /// plane when the ray hits nothing.
    pub(crate) fn pick_point(
        &mut self,
        x: f64,
        y: f64,
        scene_w: u32,
        scene_h: u32,
    ) -> Option<[f64; 3]> {
        if let Some((_, point)) = self.select_at(x, y, scene_w, scene_h) {
            return Some(point);
        }
        let (origin, ray) = self.cursor_ray(x, y, scene_w, scene_h)?;
        let t = dot(ray, sub(self.cam.lookat, origin));
        (t > 0.0).then(|| add(origin, mul(ray, t)))
    }

    /// Which world axis of the gizmo at `point` the cursor grabs.
    pub(crate) fn pick_gizmo_axis(
        &self,
        point: [f64; 3],
        x: f64,
        y: f64,
        scene_w: u32,
        scene_h: u32,
    ) -> Option<usize> {
        let (origin, ray) = self.cursor_ray(x, y, scene_w, scene_h)?;
        let height = self.screen_height_at(point)?;
        let len = GIZMO_LEN * height;
        let pick = GIZMO_PICK_RADIUS * height;
        let mut best: Option<(usize, f64)> = None;
        for axis in 0..3 {
            let mut unit = [0.0; 3];
            unit[axis] = 1.0;
            let Some((_, dist)) = ray_segment(origin, ray, point, unit, len) else {
                continue;
            };
            if dist <= pick && best.is_none_or(|(_, d)| dist < d) {
                best = Some((axis, dist));
            }
        }
        best.map(|(axis, _)| axis)
    }

    /// Cursor projection onto the world axis through `point`, as an offset
    /// along that axis.
    pub(crate) fn axis_offset(
        &self,
        point: [f64; 3],
        axis: usize,
        x: f64,
        y: f64,
        scene_w: u32,
        scene_h: u32,
    ) -> Option<f64> {
        let (origin, ray) = self.cursor_ray(x, y, scene_w, scene_h)?;
        let mut unit = [0.0; 3];
        unit[axis] = 1.0;
        let (offset, t) = ray_line(origin, ray, point, unit)?;
        (t > 0.0).then_some(offset)
    }

    /// World size of the viewport at `point`'s depth; the gizmo scales by it.
    fn screen_height_at(&self, point: [f64; 3]) -> Option<f64> {
        let height = frustum_height(&self.scene.camera)?;
        let (origin, forward) = camera_axes(&self.scene.camera);
        let depth = dot(forward, sub(point, origin));
        (depth > 0.0).then_some(height * depth)
    }

    /// Move a point like `mjv_movePerturb`'s translation: in the screen-vertical
    /// plane (z plus the camera's horizontal axis), or in the world-horizontal
    /// plane when `ground` is set.
    pub(crate) fn move_point(
        &mut self,
        point: [f64; 3],
        dx: f64,
        dy: f64,
        ground: bool,
    ) -> Option<[f64; 3]> {
        let mut pert = MjvPerturb {
            refpos: point,
            scale: self.perturb_scale(point)?,
            ..Default::default()
        };
        let action = if ground {
            ffi::MOUSE_MOVE_H
        } else {
            ffi::MOUSE_MOVE_V
        };
        unsafe {
            self.api.move_perturb(
                self.session.model_ptr(),
                self.session.data_ptr(),
                action,
                dx,
                dy,
                &*self.scene,
                &mut pert,
            )
        };
        Some(pert.refpos)
    }

    /// Cursor ray in model space.
    fn cursor_ray(
        &self,
        x: f64,
        y: f64,
        scene_w: u32,
        scene_h: u32,
    ) -> Option<([f64; 3], [f64; 3])> {
        if !self.scene_ready {
            return None;
        }
        let w = scene_w.max(1) as f64;
        let h = scene_h.max(1) as f64;
        if !(0.0..w).contains(&x) || !(0.0..h).contains(&y) {
            return None;
        }
        ray_from_cursor(&self.scene.camera, w / h, x / w, 1.0 - y / h)
    }

    /// `mjv_initPerturb`'s translation scale for a point.
    fn perturb_scale(&self, point: [f64; 3]) -> Option<f64> {
        let height = frustum_height(&self.scene.camera)?;
        let (origin, forward) = camera_axes(&self.scene.camera);
        Some(height * dot(forward, sub(point, origin)))
    }

    /// Select the body and surface point under the cursor.
    fn select_at(
        &mut self,
        x: f64,
        y: f64,
        scene_w: u32,
        scene_h: u32,
    ) -> Option<(c_int, [f64; 3])> {
        let w = scene_w.max(1) as f64;
        let h = scene_h.max(1) as f64;
        if !self.scene_ready || !(0.0..w).contains(&x) || !(0.0..h).contains(&y) {
            return None;
        }
        let relx = x / w;
        let rely = 1.0 - y / h;
        let mut selpnt = [0.0; 3];
        let (mut geomid, mut flexid, mut skinid) = (-1, -1, -1);
        let body = unsafe {
            self.api.select(
                self.session.model_ptr(),
                self.session.data_ptr(),
                &self.opt,
                w / h,
                relx,
                rely,
                &*self.scene,
                selpnt.as_mut_ptr(),
                &mut geomid,
                &mut flexid,
                &mut skinid,
            )
        };
        (body >= 0).then_some((body, selpnt))
    }

    /// Pick a mocap obstacle under the cursor (`x`, `y` in window pixels,
    /// top-left origin). Returns the mocap index whose drag started.
    pub(crate) fn begin_mocap_drag(
        &mut self,
        x: f64,
        y: f64,
        scene_w: u32,
        scene_h: u32,
    ) -> Option<usize> {
        let (body, _) = self.select_at(x, y, scene_w, scene_h)?;
        if body <= 0 || !self.is_mocap_obstacle(body) {
            return None;
        }
        self.pert = MjvPerturb {
            select: body,
            ..Default::default()
        };
        unsafe {
            self.api.init_perturb(
                self.session.model_ptr(),
                self.session.data_ptr(),
                &*self.scene,
                &mut self.pert,
            );
        }
        self.pert.active = PERT_TRANSLATE;

        // `mjv_initPerturb` copies the body's inertial-frame pose into
        // `refpos`; its x/y are the mocap body's x/y, so they identify the
        // picked obstacle (the z may be offset by the geom's inertial pose).
        let n = self.session.mocap_count();
        let mut pos = vec![0.0; 3 * n];
        if self.session.read_mocap(&mut pos).is_err() {
            self.end_mocap_drag();
            return None;
        }
        let index = pos.as_chunks::<3>().0.iter().position(|p| {
            (p[0] - self.pert.refpos[0]).abs() < 1.0e-6
                && (p[1] - self.pert.refpos[1]).abs() < 1.0e-6
        });
        if index.is_none() {
            self.end_mocap_drag();
            return None;
        }
        self.drag_last = Some((x, y));
        index
    }

    /// Move the picked obstacle with the cursor; returns the new mocap
    /// positions (flat `x y z`) to publish to the controller.
    pub(crate) fn drag_mocap(&mut self, x: f64, y: f64, scene_h: u32) -> Option<Vec<f64>> {
        let last = self.drag_last.replace((x, y));
        let (last_x, last_y) = last?;
        let h = scene_h.max(1) as f64;
        let (dx, dy) = ((x - last_x) / h, (y - last_y) / h);
        if dx == 0.0 && dy == 0.0 {
            return None;
        }
        let n = self.session.mocap_count();
        if n == 0 {
            return None;
        }
        let mut before = vec![0.0; 3 * n];
        self.session.read_mocap(&mut before).ok()?;

        unsafe {
            self.api.move_perturb(
                self.session.model_ptr(),
                self.session.data_ptr(),
                ffi::MOUSE_MOVE_H,
                dx,
                dy,
                &*self.scene,
                &mut self.pert,
            );
            self.api.apply_perturb_pose(
                self.session.model_ptr(),
                self.session.data_ptr(),
                &self.pert,
                0,
            );
        }

        let mut after = vec![0.0; 3 * n];
        self.session.read_mocap(&mut after).ok()?;
        // Camera-horizontal motion also has a vertical component; keep each
        // moved obstacle on the plane it started on.
        for i in 0..n {
            let c = 3 * i;
            if before[c..c + 3] != after[c..c + 3] {
                // `refpos` is the inertial frame; shift it by the same z we
                // remove from the body's X-frame position.
                self.pert.refpos[2] += before[c + 2] - after[c + 2];
                after[c + 2] = before[c + 2];
            }
        }
        self.session.set_mocap(&after).ok()?;
        Some(after)
    }

    /// End a mocap drag (the button was released).
    pub(crate) fn end_mocap_drag(&mut self) {
        self.pert.active = 0;
        self.pert.select = 0;
        self.drag_last = None;
    }

    /// Drop the next move delta (the pointer left the window mid-drag).
    pub(crate) fn suspend_mocap_drag(&mut self) {
        self.drag_last = None;
    }

    /// Whether `body` is one of the model's named mocap obstacles.
    fn is_mocap_obstacle(&self, body: c_int) -> bool {
        let name = unsafe {
            self.api
                .id2name(self.session.model_ptr(), OBJ_BODY, body)
        };
        if name.is_null() {
            return false;
        }
        // Safety: the model owns the name for its lifetime.
        unsafe { CStr::from_ptr(name) }
            .to_str()
            .is_ok_and(|name| name.starts_with("obstacle:"))
    }

    /// Render one frame into the current default framebuffer.
    pub(crate) fn render(&mut self, width: c_int, height: c_int) {
        // qpos/qvel may have changed: refresh derived state, rebuild the
        // abstract scene from it, draw, then stamp the overlay.
        self.session.forward();
        let rect = MjrRect {
            left: 0,
            bottom: 0,
            width,
            height,
        };
        unsafe {
            self.api.update_scene(
                self.session.model_ptr(),
                self.session.data_ptr(),
                &self.opt,
                std::ptr::null(),
                &mut self.cam,
                CAT_ALL,
                &mut *self.scene,
            );
        }
        self.scene_ready = true;
        self.draw_path();
        self.draw_gizmo();
        self.trail.follow(self.api, self.session.data_ptr());
        self.trail.draw(self.api, &mut self.scene);
        unsafe {
            self.api.render(rect, &mut *self.scene, &*self.con);
        }
        self.overlay(rect);
    }

    fn draw_path(&mut self) {
        if self.path.is_empty() {
            return;
        }
        let mut budget = (self.scene.maxgeom - self.scene.ngeom).max(0) as usize;
        for pair in self.path.windows(2) {
            if budget == 0 {
                return;
            }
            unsafe {
                let slot = self.scene.ngeom as usize;
                *self.scene.geomorder.add(slot) = self.scene.ngeom;
                let geom = &mut *self.scene.geoms.add(slot);
                self.api.init_geom(
                    geom,
                    ffi::GEOM_LINE,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    PATH_LINE_RGBA.as_ptr(),
                );
                self.api.connector(
                    geom,
                    ffi::GEOM_LINE,
                    PATH_LINE_WIDTH_PX,
                    pair[0].as_ptr(),
                    pair[1].as_ptr(),
                );
                geom.transparent = 1;
            }
            self.scene.ngeom += 1;
            budget -= 1;
        }
        for point in &self.path {
            if budget == 0 {
                return;
            }
            let size = [PATH_POINT_RADIUS; 3];
            unsafe {
                let slot = self.scene.ngeom as usize;
                *self.scene.geomorder.add(slot) = self.scene.ngeom;
                let geom = &mut *self.scene.geoms.add(slot);
                self.api.init_geom(
                    geom,
                    ffi::GEOM_SPHERE,
                    size.as_ptr(),
                    point.as_ptr(),
                    std::ptr::null(),
                    PATH_RGBA.as_ptr(),
                );
                geom.transparent = 1;
            }
            self.scene.ngeom += 1;
            budget -= 1;
        }
    }

    fn draw_gizmo(&mut self) {
        let Some(point) = self.gizmo.and_then(|i| self.path.get(i)).copied() else {
            return;
        };
        let Some(height) = self.screen_height_at(point) else {
            return;
        };
        let len = GIZMO_LEN * height;
        let radius = GIZMO_RADIUS * height;
        for (axis, rgba) in AXIS_RGBA.iter().enumerate() {
            if self.scene.ngeom + 2 > self.scene.maxgeom {
                return;
            }
            let mut to = point;
            to[axis] += len;
            unsafe {
                let slot = self.scene.ngeom as usize;
                *self.scene.geomorder.add(slot) = self.scene.ngeom;
                let geom = &mut *self.scene.geoms.add(slot);
                self.api.init_geom(
                    geom,
                    ffi::GEOM_CAPSULE,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    rgba.as_ptr(),
                );
                self.api.connector(
                    geom,
                    ffi::GEOM_CAPSULE,
                    radius,
                    point.as_ptr(),
                    to.as_ptr(),
                );
                self.scene.ngeom += 1;

                let slot = self.scene.ngeom as usize;
                *self.scene.geomorder.add(slot) = self.scene.ngeom;
                let tip = &mut *self.scene.geoms.add(slot);
                let size = [2.2 * radius; 3];
                self.api.init_geom(
                    tip,
                    ffi::GEOM_SPHERE,
                    size.as_ptr(),
                    to.as_ptr(),
                    std::ptr::null(),
                    rgba.as_ptr(),
                );
                self.scene.ngeom += 1;
            }
        }
    }

    fn overlay(&mut self, rect: MjrRect) {
        let _ = self.session.read_qpos(&mut self.qpos);
        let q = self
            .qpos
            .iter()
            .map(|v| format!("{v:5.2}"))
            .collect::<Vec<_>>()
            .join(" ");
        let line1 = CString::new("remu armview - drag: orbit  ctrl+drag: move  wheel: zoom").unwrap();
        let line2 = CString::new(format!("q=[{q}]")).unwrap();
        unsafe {
            self.api.overlay(
                FONT_SHADOW,
                GRID_TOPLEFT,
                rect,
                line1.as_ptr(),
                line2.as_ptr(),
                &*self.con,
            )
        };
    }

    /// Render the current scene into the offscreen buffer and save it as a
    /// BMP — used by the windowed demo to inspect trail pixels.
    #[cfg(test)]
    pub(crate) fn save_offscreen_bmp(
        &mut self,
        path: &std::path::Path,
        width: c_int,
        height: c_int,
    ) {
        let Some(shot) = super::shot::load() else {
            eprintln!("armview: cannot dlopen the engine for the offscreen shot");
            return;
        };
        let rect = MjrRect {
            left: 0,
            bottom: 0,
            width,
            height,
        };
        let mut rgb = vec![0u8; width as usize * height as usize * 3];
        unsafe {
            shot.resize_offscreen(width, height, &mut *self.con);
            self.api.set_buffer(ffi::FB_OFFSCREEN, &mut *self.con);
            self.api.render(rect, &mut *self.scene, &*self.con);
            shot.read_pixels(rgb.as_mut_ptr(), std::ptr::null_mut(), rect, &*self.con);
            self.api.set_buffer(FB_WINDOW, &mut *self.con);
        }
        match super::shot::write_bmp(path, width as usize, height as usize, &rgb) {
            Ok(()) => eprintln!("armview: offscreen shot saved to {}", path.display()),
            Err(e) => eprintln!("armview: offscreen shot failed: {e}"),
        }
    }
}

/// Cursor ray in model space, matching `mjv_select`'s perspective camera
/// convention (`engine_vis_interact.c`): the ray starts at the average of the
/// two eye cameras and follows their averaged frustum.
fn ray_from_cursor(
    cams: &[MjvGLCamera; 2],
    aspect: f64,
    relx: f64,
    rely: f64,
) -> Option<([f64; 3], [f64; 3])> {
    let c0 = &cams[0];
    let c1 = &cams[1];
    let near = 0.5 * (c0.frustum_near as f64 + c1.frustum_near as f64);
    if near <= 0.0 {
        return None;
    }
    let forward = unit(avg(c0.forward, c1.forward));
    let up = unit(avg(c0.up, c1.up));
    let left = normalize(cross(up, forward));
    let top = 0.5 * (c0.frustum_top as f64 + c1.frustum_top as f64);
    let bottom = 0.5 * (c0.frustum_bottom as f64 + c1.frustum_bottom as f64);
    let center = 0.5 * (c0.frustum_center as f64 + c1.frustum_center as f64);
    let halfwidth = 0.5 * aspect * (top - bottom);
    let d_up = bottom + rely * (top - bottom);
    let d_left = -(center + (2.0 * relx - 1.0) * halfwidth);
    let ray = normalize([
        forward[0] * near + up[0] * d_up + left[0] * d_left,
        forward[1] * near + up[1] * d_up + left[1] * d_left,
        forward[2] * near + up[2] * d_up + left[2] * d_left,
    ]);
    let pos = avg(c0.pos, c1.pos);
    Some(([pos[0] as f64, pos[1] as f64, pos[2] as f64], ray))
}

/// Average eye position and forward axis.
fn camera_axes(cams: &[MjvGLCamera; 2]) -> ([f64; 3], [f64; 3]) {
    let (c0, c1) = (&cams[0], &cams[1]);
    let pos = avg(c0.pos, c1.pos);
    (
        [pos[0] as f64, pos[1] as f64, pos[2] as f64],
        unit(avg(c0.forward, c1.forward)),
    )
}

/// `mjv_frustumHeight`: frustum height at unit distance.
fn frustum_height(cams: &[MjvGLCamera; 2]) -> Option<f64> {
    let (c0, c1) = (&cams[0], &cams[1]);
    let n0 = c0.frustum_near as f64;
    let n1 = c1.frustum_near as f64;
    if n0 < 1.0e-9 || n1 < 1.0e-9 {
        return None;
    }
    Some(
        0.5 * ((c0.frustum_top as f64 - c0.frustum_bottom as f64) / n0
            + (c1.frustum_top as f64 - c1.frustum_bottom as f64) / n1),
    )
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn mul(v: [f64; 3], s: f64) -> [f64; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = sub(a, b);
    dot(d, d)
}

/// Closest points between the ray `o + t d` and the line `p + s u`: `(s, t)`.
/// `d` and `u` are unit vectors.
fn ray_line(o: [f64; 3], d: [f64; 3], p: [f64; 3], u: [f64; 3]) -> Option<(f64, f64)> {
    let w = sub(o, p);
    let b = dot(d, u);
    let den = 1.0 - b * b;
    if den.abs() < 1.0e-9 {
        return None;
    }
    let dd = dot(d, w);
    let e = dot(u, w);
    let s = (e - b * dd) / den;
    Some((s, b * s - dd))
}

/// Distance from the ray to the segment `p + s u`, `s` in `[0, len]`.
fn ray_segment(
    o: [f64; 3],
    d: [f64; 3],
    p: [f64; 3],
    u: [f64; 3],
    len: f64,
) -> Option<(f64, f64)> {
    let (s, _) = ray_line(o, d, p, u)?;
    let s = s.clamp(0.0, len);
    let foot = add(p, mul(u, s));
    let t = dot(sub(foot, o), d);
    if t <= 0.0 {
        return None;
    }
    let hit = add(o, mul(d, t));
    Some((s, dist2(hit, foot).sqrt()))
}

fn avg(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        0.5 * (a[0] + b[0]),
        0.5 * (a[1] + b[1]),
        0.5 * (a[2] + b[2]),
    ]
}

fn unit(v: [f32; 3]) -> [f64; 3] {
    normalize([v[0] as f64, v[1] as f64, v[2] as f64])
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1.0e-12 {
        [0.0; 3]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

impl Drop for MujocoView {
    fn drop(&mut self) {
        // Both calls release GL objects; the contract is a current context.
        unsafe { self.api.free_context(&mut *self.con) };
        unsafe { self.api.free_scene(&mut *self.scene) };
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;

    fn make_scene(api: &MujocoApi, session: &Session, maxgeom: c_int) -> Box<MjvScene> {
        let mut scene = Box::new(unsafe { MaybeUninit::<MjvScene>::zeroed().assume_init() });
        unsafe { api.make_scene(session.model_ptr(), &mut *scene, maxgeom) };
        scene
    }

    #[test]
    fn geom_struct_matches_pinned_layout() {
        assert_eq!(std::mem::size_of::<ffi::MjvGeom>(), 252);
    }


    #[test]
    fn select_hits_the_floor_for_waypoint_picking() {
        const XML: &str = "<mujoco model=\"floor\"><worldbody>\
            <geom name=\"floor\" type=\"plane\" size=\"0 0 0.05\"/>\
            </worldbody></mujoco>";
        check_floor_pick(Session::from_xml_str(XML).unwrap());
    }

    #[test]
    #[ignore = "needs Lois arm.xml and meshes (REMU_ARM_MODEL)"]
    fn lois_floor_is_pickable() {
        let path = std::env::var_os("REMU_ARM_MODEL").expect("REMU_ARM_MODEL");
        check_floor_pick(ModelSource::File(path.into()).load().unwrap());
    }

    fn check_floor_pick(mut session: Session) {
        let api = runtime::api().unwrap();
        session.forward();

        let mut cam = unsafe { MaybeUninit::<MjvCamera>::zeroed().assume_init() };
        unsafe { api.default_free_camera(session.model_ptr(), &mut cam) };
        cam.lookat = [0.4, 0.0, 0.0];
        cam.distance = 2.0;
        cam.azimuth = 90.0;
        cam.elevation = -45.0;
        let mut opt = unsafe { MaybeUninit::<MjvOption>::zeroed().assume_init() };
        unsafe { api.default_option(&mut opt) };
        let mut scene = make_scene(api, &session, MAX_GEOM);
        unsafe {
            api.update_scene(
                session.model_ptr(),
                session.data_ptr(),
                &opt,
                std::ptr::null(),
                &mut cam,
                CAT_ALL,
                &mut *scene,
            )
        };

        let mut selpnt = [0.0; 3];
        let (mut geomid, mut flexid, mut skinid) = (-1, -1, -1);
        let body = unsafe {
            api.select(
                session.model_ptr(),
                session.data_ptr(),
                &opt,
                1.0,
                0.5,
                0.5,
                &*scene,
                selpnt.as_mut_ptr(),
                &mut geomid,
                &mut flexid,
                &mut skinid,
            )
        };
        assert_eq!(body, 0, "worldbody floor geom");
        assert!(selpnt[2].abs() < 1.0e-6, "floor point {selpnt:?}");
        let (origin, ray) = ray_from_cursor(&scene.camera, 1.0, 0.5, 0.5).unwrap();
        let t = dot(ray, sub(selpnt, origin));
        assert!(t > 0.0);
        let picked = add(origin, mul(ray, t));
        for k in 0..3 {
            assert!(
                (picked[k] - selpnt[k]).abs() < 1.0e-6,
                "ray {picked:?} vs select {selpnt:?}"
            );
        }
    }

    #[test]
    fn axis_projection_maps_the_cursor_onto_a_world_axis() {
        let inv = 1.0 / 3.0f64.sqrt();
        let (s, t) = ray_line(
            [2.0, 0.0, 0.0],
            [-inv, inv, inv],
            [1.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        )
        .unwrap();
        assert!((s - 1.0).abs() < 1.0e-9, "s={s}");
        assert!((t - 3.0f64.sqrt()).abs() < 1.0e-9, "t={t}");

        let (s, dist) = ray_segment(
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 2.0, 3.0],
            [1.0, 0.0, 0.0],
            1.0,
        )
        .unwrap();
        assert!(s.abs() < 1.0e-9, "behind the arrow start clamps to 0");
        assert!((dist - 5.0f64.sqrt()).abs() < 1.0e-9, "dist={dist}");
    }

    #[test]
    fn select_and_perturb_move_a_mocap_obstacle() {
        const XML: &str = "<mujoco model=\"pick\"><worldbody>\
            <body name=\"obstacle:pole\" mocap=\"true\" pos=\"1 0 0\">\
            <geom name=\"obstacle:pole\" type=\"capsule\" fromto=\"0 0 0 0 0 0.8\" size=\"0.05\"/>\
            </body></worldbody></mujoco>";
        let api = runtime::api().unwrap();
        let mut session = Session::from_xml_str(XML).unwrap();
        session.forward();

        let mut cam = unsafe { MaybeUninit::<MjvCamera>::zeroed().assume_init() };
        unsafe { api.default_free_camera(session.model_ptr(), &mut cam) };
        cam.lookat = [1.0, 0.0, 0.4];
        cam.distance = 2.0;
        cam.azimuth = 90.0;
        cam.elevation = -10.0;
        let mut opt = unsafe { MaybeUninit::<MjvOption>::zeroed().assume_init() };
        unsafe { api.default_option(&mut opt) };
        let mut scene = make_scene(api, &session, MAX_GEOM);
        unsafe {
            api.update_scene(
                session.model_ptr(),
                session.data_ptr(),
                &opt,
                std::ptr::null(),
                &mut cam,
                CAT_ALL,
                &mut *scene,
            )
        };

        let mut selpnt = [0.0; 3];
        let (mut geomid, mut flexid, mut skinid) = (-1, -1, -1);
        let body = unsafe {
            api.select(
                session.model_ptr(),
                session.data_ptr(),
                &opt,
                1.0,
                0.5,
                0.5,
                &*scene,
                selpnt.as_mut_ptr(),
                &mut geomid,
                &mut flexid,
                &mut skinid,
            )
        };
        assert!(body > 0, "body = {body}");
        let name = unsafe { CStr::from_ptr(api.id2name(session.model_ptr(), OBJ_BODY, body)) };
        assert_eq!(name.to_str().unwrap(), "obstacle:pole");

        let mut pert = MjvPerturb {
            select: body,
            ..Default::default()
        };
        unsafe {
            api.init_perturb(
                session.model_ptr(),
                session.data_ptr(),
                &*scene,
                &mut pert,
            )
        };
        pert.active = PERT_TRANSLATE;
        let mut before = [0.0; 3];
        session.read_mocap(&mut before).unwrap();
        assert!(
            (pert.refpos[0] - before[0]).abs() < 1.0e-9
                && (pert.refpos[1] - before[1]).abs() < 1.0e-9,
            "refpos {:?} does not identify mocap {before:?}",
            pert.refpos
        );
        unsafe {
            api.move_perturb(
                session.model_ptr(),
                session.data_ptr(),
                ffi::MOUSE_MOVE_H,
                0.2,
                0.0,
                &*scene,
                &mut pert,
            );
            api.apply_perturb_pose(session.model_ptr(), session.data_ptr(), &pert, 0);
        }
        let mut after = [0.0; 3];
        session.read_mocap(&mut after).unwrap();
        let moved: f64 = before
            .iter()
            .zip(after)
            .map(|(a, b)| (a - b) * (a - b))
            .sum();
        assert!(moved > 1.0e-4, "{before:?} -> {after:?}");

        unsafe { api.free_scene(&mut *scene) };
    }
}
