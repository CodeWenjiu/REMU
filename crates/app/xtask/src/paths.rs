use std::path::{Path, PathBuf};

pub(crate) const APP_ROOT: &str = "crates/app";

pub(crate) fn app_package(name: &str) -> String {
    format!("app_{name}")
}

pub(crate) fn app_bins(workspace: &Path) -> PathBuf {
    workspace.join(APP_ROOT).join("bins")
}

pub(crate) fn cargo_target_dir(workspace: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .or_else(|| std::env::var_os("CARGO_BUILD_TARGET_DIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace.join("target"))
}

#[derive(Debug, Clone)]
pub(crate) struct Paths {
    pub workspace_root: PathBuf,
}

impl Paths {
    pub(crate) fn from_env() -> Self {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .find(|dir| dir.join("Cargo.lock").is_file())
            .expect("remu workspace Cargo.lock")
            .to_path_buf();
        Self { workspace_root }
    }

    pub(crate) fn hal_canonical(&self) -> PathBuf {
        self.workspace_root
            .join(APP_ROOT)
            .join("hal")
            .canonicalize()
            .expect("app_hal path")
    }

    pub(crate) fn workspace_canonical(&self) -> PathBuf {
        self.workspace_root.canonicalize().expect("workspace root")
    }
}
