//! The arm model source: the built-in toy arm, or an MJCF scene selected by
//! the `REMU_ARM_MODEL` environment variable.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use roxmltree::Document;

use super::session::Session;
use crate::MujocoError;

/// Run-model wrapper for file scenes: the included scene plus the compiler
/// settings its own `<compiler>` cannot contribute through an include.
const RUN_MODEL_TEMPLATE: &str = include_str!("../../assets/model_template.xml");

/// MJCF of the 3-DOF planar arm on a floor stand: the default model when
/// `REMU_ARM_MODEL` is unset. No gravity, position servos (steady state ==
/// target); `armature` (motor reflected inertia) keeps the light links stable
/// under the explicit-Euler integrator at kp=100.
///
/// The scene is non-colliding visual dressing for the monitor. The arm sweeps
/// a full disk (radius 0.77 around its base in the y=0 plane, down to z ~
/// -0.67), so nothing may sit under the sweep: the floor lies below every
/// reachable pose and the mount column stands clear of the y=0 slab at y=-0.3,
/// with a bracket reaching to the base. The massless `tip` body at the end of
/// `link2` is the end-effector point the armview trail follows. Obstacles are
/// not part of the model: the arm view injects them at runtime.
pub const ARM_XML: &str = r#"
<mujoco model="arm3dof">
  <option timestep="0.001" gravity="0 0 0"/>
  <visual>
    <headlight ambient="0.4 0.4 0.4" diffuse="0.7 0.7 0.7"/>
  </visual>
  <asset>
    <texture name="tex-floor" type="2d" builtin="checker" rgb1="0.2 0.21 0.23" rgb2="0.27 0.28 0.31" width="512" height="512"/>
    <material name="mat-floor" texture="tex-floor" texrepeat="6 6" texuniform="true" reflectance="0.08"/>
    <material name="mat-stand" rgba="0.35 0.35 0.38 1"/>
  </asset>
  <default>
    <joint type="hinge" axis="0 1 0" damping="0.1" armature="0.01"/>
    <geom type="capsule" size="0.02" density="700"/>
    <position kp="100" kv="3"/>
  </default>
  <worldbody>
    <light directional="true" pos="0.6 1 2.5" diffuse="0.45 0.45 0.45" specular="0.5 0.5 0.5"/>
    <light directional="true" pos="-0.8 -1.5 1.5" diffuse="0.2 0.2 0.2"/>
    <geom name="floor" type="plane" pos="0 0 -1.0" size="0 0 0.25" material="mat-floor" contype="0" conaffinity="0"/>
    <geom name="stand" type="cylinder" pos="0 -0.3 -0.45" size="0.06 0.55" material="mat-stand" contype="0" conaffinity="0"/>
    <geom name="bracket" type="capsule" fromto="0 -0.3 0.1 0 -0.03 0.1" size="0.03" material="mat-stand" contype="0" conaffinity="0"/>
    <body name="link0" pos="0 0 0.1">
      <joint name="j0"/>
      <geom fromto="0 0 0 0.3 0 0"/>
      <body name="link1" pos="0.3 0 0">
        <joint name="j1"/>
        <geom fromto="0 0 0 0.25 0 0"/>
        <body name="link2" pos="0.25 0 0">
          <joint name="j2"/>
          <geom fromto="0 0 0 0.2 0 0"/>
          <body name="tip" pos="0.2 0 0"/>
        </body>
      </body>
    </body>
  </worldbody>
  <actuator>
    <position name="a0" joint="j0" ctrlrange="-1.5 1.5"/>
    <position name="a1" joint="j1" ctrlrange="-1.5 1.5"/>
    <position name="a2" joint="j2" ctrlrange="-1.5 1.5"/>
  </actuator>
</mujoco>
"#;

/// Where the arm's MJCF model comes from.
#[derive(Clone)]
pub enum ModelSource {
    /// Inline MJCF (the built-in toy arm, or tests).
    Xml(String),
    /// An MJCF scene on disk, wrapped only when injecting obstacles.
    File(PathBuf),
}

impl ModelSource {
    /// `REMU_ARM_MODEL` (an MJCF path) when set, else the built-in model.
    pub fn from_env(builtin: &str) -> Self {
        match std::env::var("REMU_ARM_MODEL") {
            Ok(path) if !path.is_empty() => Self::File(PathBuf::from(path)),
            _ => Self::Xml(builtin.to_string()),
        }
    }

    pub fn load(&self) -> Result<Session, MujocoError> {
        match self {
            Self::Xml(xml) => Session::from_xml_str(xml),
            Self::File(path) => Session::from_xml_file(path),
        }
    }

    /// Load the model with `obstacles` (world-frame `x y z`) injected as
    /// non-colliding mocap capsules. File scenes are wrapped first; the source
    /// itself must not declare mocap bodies (the obstacle set is owned by the
    /// caller).
    pub fn load_with(&self, obstacles: &[[f64; 3]]) -> Result<Session, MujocoError> {
        if obstacles.is_empty() {
            return self.load();
        }

        let mut xml = self.mjcf()?;
        if let Self::File(path) = self {
            let scene = path
                .canonicalize()
                .map_err(|e| MujocoError::Xml(e.to_string()))?;
            let compiler = scene_compiler(&xml, scene.parent().unwrap_or(Path::new(".")))?;
            xml = RUN_MODEL_TEMPLATE
                .replace("@SCENE@", &xml_path(&scene)?)
                .replace("@COMPILER@", &compiler)
                .into();
        }
        Session::from_xml_str(&inject_obstacles(&xml, obstacles))
    }

    fn mjcf(&self) -> Result<Cow<'_, str>, MujocoError> {
        match self {
            Self::Xml(xml) => Ok(Cow::Borrowed(xml)),
            Self::File(path) => std::fs::read_to_string(path)
                .map(Cow::Owned)
                .map_err(|e| MujocoError::Xml(format!("{}: {e}", path.display()))),
        }
    }

    pub(crate) fn tool0(&self) -> Option<(String, [f64; 3])> {
        let xml = self.mjcf().ok()?;
        let doc = Document::parse(&xml).ok()?;
        let site = doc
            .descendants()
            .find(|node| node.has_tag_name("site") && node.attribute("name") == Some("tool0"))?;
        let body = site.parent_element().filter(|n| n.has_tag_name("body"))?;
        let mut pos = [0.0; 3];
        if let Some(value) = site.attribute("pos") {
            let mut coords = value.split_whitespace();
            for x in &mut pos {
                *x = coords.next()?.parse().ok()?;
            }
            if coords.next().is_some() {
                return None;
            }
        }
        Some((body.attribute("name")?.to_owned(), pos))
    }

    /// The built-in toy arm lacks `<visual><global>` camera hints, so the
    /// viewer frames it manually; file models bring their own.
    pub fn is_builtin(&self) -> bool {
        matches!(self, Self::Xml(_))
    }
}

fn xml_path(path: &Path) -> Result<String, MujocoError> {
    Ok(path
        .to_str()
        .ok_or_else(|| MujocoError::Xml("model path is not UTF-8".to_string()))?
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;"))
}

fn scene_compiler(xml: &str, dir: &Path) -> Result<String, MujocoError> {
    let doc = Document::parse(xml).map_err(|e| MujocoError::Xml(e.to_string()))?;
    let Some(node) = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("compiler"))
    else {
        let mesh = xml_path(&dir.join("assets"))?;
        return Ok(format!(
            r#"<compiler angle="radian" autolimits="true" meshdir="{mesh}"/>"#
        ));
    };

    let range = node.range();
    let mut compiler = xml[range.clone()].to_owned();
    // Edit back to front so the original byte offsets stay valid.
    for attr in node.attributes().rev() {
        if matches!(attr.name(), "meshdir" | "texturedir" | "assetdir") {
            let value = attr.range_value();
            compiler.replace_range(
                value.start - range.start..value.end - range.start,
                &xml_path(&dir.join(attr.value()))?,
            );
        }
    }
    if !node.has_attribute("meshdir") && !node.has_attribute("assetdir") {
        compiler.insert_str(
            "<compiler".len(),
            &format!(r#" meshdir="{}""#, xml_path(dir)?),
        );
    }
    Ok(compiler)
}

/// Insert one mocap capsule per obstacle before the document's closing
/// `</worldbody>` (or wrap them in a fresh one).
fn inject_obstacles(xml: &str, obstacles: &[[f64; 3]]) -> String {
    use std::fmt::Write;

    let mut bodies = String::new();
    for (i, p) in obstacles.iter().enumerate() {
        let _ = write!(
            bodies,
            concat!(
                "<body name=\"obstacle:{i}\" mocap=\"true\" pos=\"{x:.6} {y:.6} {z:.6}\">",
                "<geom name=\"obstacle:{i}\" type=\"capsule\" fromto=\"0 0 0 0 0 0.9\" ",
                "size=\"0.035\" rgba=\"0.75 0.25 0.2 1\" contype=\"0\" conaffinity=\"0\"/>",
                "</body>"
            ),
            i = i,
            x = p[0],
            y = p[1],
            z = p[2],
        );
    }

    if let Some(at) = xml.rfind("</worldbody>") {
        let mut out = String::with_capacity(xml.len() + bodies.len());
        out.push_str(&xml[..at]);
        out.push_str(&bodies);
        out.push_str(&xml[at..]);
        out
    } else if let Some(at) = xml.rfind("</mujoco>") {
        let mut out = String::with_capacity(xml.len() + bodies.len() + 24);
        out.push_str(&xml[..at]);
        out.push_str("<worldbody>");
        out.push_str(&bodies);
        out.push_str("</worldbody>");
        out.push_str(&xml[at..]);
        out
    } else {
        xml.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_preserves_compiler_and_rebases_relative_paths() {
        let xml = r#"<mujoco>
            <compiler angle="radian" meshdir='meshes' texturedir="/textures"
                autolimits="true" inertiafromgeom="false" fusestatic="false"/>
        </mujoco>"#;
        let compiler = scene_compiler(xml, Path::new("/models/A&B")).unwrap();
        let doc = Document::parse(&compiler).unwrap();
        let node = doc.root_element();
        assert_eq!(node.attribute("meshdir"), Some("/models/A&B/meshes"));
        assert_eq!(node.attribute("texturedir"), Some("/textures"));
        assert_eq!(node.attribute("angle"), Some("radian"));
        assert_eq!(node.attribute("autolimits"), Some("true"));
        assert_eq!(node.attribute("inertiafromgeom"), Some("false"));
        assert_eq!(node.attribute("fusestatic"), Some("false"));
    }

    /// A file scene is wrapped (include + compiler) and accepts runtime
    /// obstacles while keeping the scene's dimensions.
    #[test]
    #[ignore = "needs the menagerie checkout (MUJOCO_MENAGERIE_DIR)"]
    fn panda_scene_accepts_runtime_obstacles() {
        let dir = std::env::var("MUJOCO_MENAGERIE_DIR").expect("MUJOCO_MENAGERIE_DIR");
        let scene = Path::new(&dir).join("franka_emika_panda/scene.xml");
        let session = ModelSource::File(scene)
            .load_with(&[[0.476, 0.275, 0.0], [0.1, 0.4, 0.0]])
            .expect("load wrapped scene");
        assert_eq!((session.nu(), session.nq()), (8, 9));
        assert_eq!(session.mocap_count(), 2);
    }
}
