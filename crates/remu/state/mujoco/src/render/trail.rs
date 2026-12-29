//! End-effector motion trail: fading connectors appended to the scene.

use std::collections::VecDeque;
use std::ffi::CString;
use std::os::raw::c_int;
use std::time::{Duration, Instant};

use crate::engine::ModelSource;
use crate::engine::ffi::{self, GEOM_LINE, MjvScene, MujocoApi, SAMEFRAME_NONE};

/// End-effector trail: samples within this window of time, thinned by
/// `TRAIL_MIN_STEP` and capped at `TRAIL_CAP` (≈2.5 s at 60 fps).
const TRAIL_TTL: Duration = Duration::from_millis(2500);
const TRAIL_CAP: usize = 160;
const TRAIL_MIN_STEP: f64 = 1.0e-4;

/// Trail look: warm orange lines fading with age, `TRAIL_WIDTH_PX` wide.
const TRAIL_RGB: [f32; 3] = [1.0, 0.45, 0.12];
const TRAIL_ALPHA: f32 = 0.75;
const TRAIL_WIDTH_PX: f64 = 6.0;

/// Recent tip world positions, appended to the scene as fading line
/// connectors (user geoms, `mjv_initGeom`/`mjv_connector` family).
pub(super) struct Trail {
    target: Option<(c_int, [f64; 3])>,
    points: VecDeque<(Instant, [f64; 3])>,
}

impl Trail {
    pub(super) fn new(api: &MujocoApi, model: *const ffi::MjModel, source: &ModelSource) -> Self {
        let find = |name: &str, pos| {
            let name = CString::new(name).ok()?;
            let id = unsafe { api.name2id(model, ffi::OBJ_BODY, name.as_ptr()) };
            (id >= 0).then_some((id, pos))
        };
        let target = source
            .tool0()
            .and_then(|(name, pos)| find(&name, pos))
            .or_else(|| {
                ["hand", "tip"]
                    .into_iter()
                    .find_map(|name| find(name, [0.0; 3]))
            });
        if target.is_none() {
            eprintln!("armview: no `tool0` site or `hand`/`tip` body; trail disabled");
        }
        Self {
            target,
            points: VecDeque::new(),
        }
    }

    pub(super) fn follow(&mut self, api: &MujocoApi, data: *mut ffi::MjData) {
        self.follow_at(api, data, Instant::now());
    }

    fn follow_at(&mut self, api: &MujocoApi, data: *mut ffi::MjData, now: Instant) {
        let Some((body, local)) = self.target else {
            return;
        };
        let mut tip = [0.0f64; 3];
        unsafe {
            api.local2_global(
                data,
                tip.as_mut_ptr(),
                std::ptr::null_mut(),
                local.as_ptr(),
                std::ptr::null(),
                body,
                SAMEFRAME_NONE,
            )
        };
        let moved = match self.points.back() {
            Some((_, last)) => {
                let d = [tip[0] - last[0], tip[1] - last[1], tip[2] - last[2]];
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > TRAIL_MIN_STEP * TRAIL_MIN_STEP
            }
            None => true,
        };
        if moved {
            self.points.push_back((now, tip));
        }
        while let Some((t, _)) = self.points.front() {
            if now.duration_since(*t) > TRAIL_TTL {
                self.points.pop_front();
            } else {
                break;
            }
        }
        while self.points.len() > TRAIL_CAP {
            self.points.pop_front();
        }
    }

    /// Append one fading line per consecutive pair, newest first, within
    /// the scene's remaining geom capacity.
    pub(super) fn draw(&mut self, api: &MujocoApi, scene: &mut MjvScene) {
        let points = self.points.make_contiguous();
        let n = points.len();
        if n < 2 {
            return;
        }
        let budget = (scene.maxgeom - scene.ngeom).max(0) as usize;
        for k in 0..(n - 1).min(budget) {
            let idx = n - 1 - k;
            let fresh = idx as f32 / (n - 1) as f32;
            let rgba = [
                TRAIL_RGB[0],
                TRAIL_RGB[1],
                TRAIL_RGB[2],
                0.1 + TRAIL_ALPHA * fresh * fresh,
            ];
            let from = points[idx - 1].1;
            let to = points[idx].1;
            unsafe {
                let slot = scene.ngeom as usize;
                // Keep the distance-order buffer consistent with the appended
                // entries, whatever the renderer does with it.
                *scene.geomorder.add(slot) = scene.ngeom;
                let geom = &mut *scene.geoms.add(slot);
                api.init_geom(
                    geom,
                    GEOM_LINE,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    rgba.as_ptr(),
                );
                api.connector(geom, GEOM_LINE, TRAIL_WIDTH_PX, from.as_ptr(), to.as_ptr());
                geom.transparent = 1;
            }
            scene.ngeom += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::mem::MaybeUninit;

    use super::*;
    use crate::engine::runtime;
    use crate::{ARM_XML, Session};

    fn make_scene(api: &MujocoApi, session: &Session, maxgeom: c_int) -> Box<MjvScene> {
        let mut scene = Box::new(unsafe { MaybeUninit::<MjvScene>::zeroed().assume_init() });
        unsafe { api.make_scene(session.model_ptr(), &mut *scene, maxgeom) };
        scene
    }

    #[test]
    fn tip_body_resolved_and_tracked() {
        let api = runtime::api().unwrap();
        let source = ModelSource::Xml(ARM_XML.to_owned());
        let mut session = source.load().unwrap();
        let mut trail = Trail::new(api, session.model_ptr(), &source);
        assert!(trail.target.is_some(), "built-in arm declares a `tip` body");

        session.forward();
        let t0 = Instant::now();
        trail.follow_at(api, session.data_ptr(), t0);
        assert_eq!(trail.points.len(), 1);
        let tip = trail.points.back().unwrap().1;
        // Zero pose: straight out along +x from link0 at (0, 0, 0.1).
        assert!(
            (tip[0] - 0.75).abs() < 1e-9 && tip[1].abs() < 1e-9 && (tip[2] - 0.1).abs() < 1e-9,
            "{tip:?}"
        );

        // Rested samples are thinned out at the same position.
        trail.follow_at(api, session.data_ptr(), t0 + Duration::from_millis(16));
        assert_eq!(trail.points.len(), 1);

        // Joint 0 (about +y) swings the tip toward -z.
        session.set_qpos(&[0.3, 0.0, 0.0]).unwrap();
        session.forward();
        trail.follow_at(api, session.data_ptr(), t0 + Duration::from_millis(32));
        assert_eq!(trail.points.len(), 2);
        let tip = trail.points.back().unwrap().1;
        let (s, c) = (0.3f64.sin(), 0.3f64.cos());
        assert!(
            (tip[0] - 0.75 * c).abs() < 1e-9 && (tip[2] - (0.1 - 0.75 * s)).abs() < 1e-9,
            "{tip:?}"
        );

        // Samples older than the window leave even while the arm rests.
        trail.follow_at(
            api,
            session.data_ptr(),
            t0 + TRAIL_TTL + Duration::from_millis(1),
        );
        assert_eq!(trail.points.len(), 1);
    }

    #[test]
    fn trail_connectors_fade_and_shape() {
        let api = runtime::api().unwrap();
        let session = Session::from_xml_str(ARM_XML).unwrap();
        let mut scene = make_scene(api, &session, 64);
        let mut trail = Trail {
            target: None,
            points: VecDeque::new(),
        };
        let t0 = Instant::now();
        for (i, x) in [0.0f64, 0.1, 0.2].into_iter().enumerate() {
            trail
                .points
                .push_back((t0 + Duration::from_millis(i as u64 * 16), [x, 0.0, 0.0]));
        }
        trail.draw(api, &mut scene);
        assert_eq!(scene.ngeom, 2);

        // Newest pair is appended first.
        let g0 = unsafe { &*scene.geoms };
        let g1 = unsafe { &*scene.geoms.add(1) };
        assert_eq!(g0.type_, GEOM_LINE);
        assert_eq!((g0.transparent, g1.transparent), (1, 1));
        assert!(g1.rgba[3] < g0.rgba[3], "{} < {}", g1.rgba[3], g0.rgba[3]);
        // Newest connector: starts at `from`, local z along +x, pixel width.
        assert!(
            (g0.pos[0] - 0.1).abs() < 1e-6 && g0.pos[1].abs() < 1e-6 && g0.pos[2].abs() < 1e-6,
            "{:?}",
            g0.pos
        );
        assert!(
            (g0.size[0] as f64 - TRAIL_WIDTH_PX).abs() < 1e-6,
            "{:?}",
            g0.size
        );
        assert!(
            (g0.size[1] as f64 - TRAIL_WIDTH_PX).abs() < 1e-6,
            "{:?}",
            g0.size
        );
        // Connector convention: width in size[0]/size[1], length in size[2].
        assert!((g0.size[2] - 0.1).abs() < 1e-6, "{:?}", g0.size);
        assert!(
            (g0.mat[2] - 1.0).abs() < 1e-6 && g0.mat[5].abs() < 1e-6 && g0.mat[8].abs() < 1e-6,
            "{:?}",
            g0.mat
        );
        // Lines are not centered around the pair: the older one starts at 0.
        assert!(g1.pos[0].abs() < 1e-6, "{:?}", g1.pos);

        // A full scene takes no more geoms.
        scene.ngeom = scene.maxgeom;
        trail.draw(api, &mut scene);
        assert_eq!(scene.ngeom, scene.maxgeom);
    }

    #[test]
    fn tool0_offset_rotates_with_its_parent_and_takes_priority_over_hand() {
        let xml = r#"<mujoco><worldbody>
            <body name="wrist" pos="0 0 0.3">
                <joint axis="0 0 1"/>
                <geom type="sphere" size="0.02"/>
                <body name="hand" pos="0 0 0.1"/>
                <site name="tool0" pos="0.1 -0.2 0.05"/>
            </body>
        </worldbody></mujoco>"#;
        check_trail(ModelSource::Xml(xml.to_owned()), (0, 1), [0.1, -0.2, 0.35]);
    }

    #[test]
    #[ignore = "needs the menagerie checkout (MUJOCO_MENAGERIE_DIR)"]
    fn panda_trail_body_is_the_hand() {
        let dir = std::env::var("MUJOCO_MENAGERIE_DIR").expect("MUJOCO_MENAGERIE_DIR");
        let path = std::path::Path::new(&dir).join("franka_emika_panda/scene.xml");
        check_trail(ModelSource::File(path), (8, 9), [0.088, 0.0, 0.926]);
    }

    #[test]
    #[ignore = "needs Lois arm.xml and meshes (REMU_ARM_MODEL)"]
    fn lois_trail_tracks_tool0() {
        let path = std::env::var_os("REMU_ARM_MODEL").expect("REMU_ARM_MODEL");
        check_trail(
            ModelSource::File(path.into()),
            (7, 11),
            [-0.25082259, -0.000265, 0.14848623],
        );
    }

    fn check_trail(source: ModelSource, dims: (usize, usize), zero: [f64; 3]) {
        let api = runtime::api().unwrap();
        let obstacle = [[0.1, 0.4, 0.0]];
        for obstacles in [&[][..], &obstacle[..]] {
            let mut session = source.load_with(obstacles).unwrap();
            assert_eq!((session.nu(), session.nq()), dims);
            assert_eq!(session.mocap_count(), obstacles.len());
            if !obstacles.is_empty() {
                let mut pos = [0.0; 3];
                session.read_mocap(&mut pos).unwrap();
                assert_eq!(pos, obstacle[0]);
            }
            let mut trail = Trail::new(api, session.model_ptr(), &source);
            let mut qpos = vec![0.0; session.nq()];
            for angle in [0.0_f64, 0.5] {
                qpos[0] = angle;
                session.set_qpos(&qpos).unwrap();
                session.forward();
                trail.follow(api, session.data_ptr());
                let actual = trail.points.back().unwrap().1;
                let [x, y, z] = zero;
                let (s, c) = angle.sin_cos();
                let expected = [x * c - y * s, x * s + y * c, z];
                for (a, b) in actual.into_iter().zip(expected) {
                    assert!((a - b).abs() < 1e-8, "{actual:?} vs {expected:?}");
                }
            }
        }
    }
}
