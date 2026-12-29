use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn toolchain(tools: &[&str], vars: &[&str]) -> io::Result<Sha256> {
    let mut hasher = Sha256::new();
    for &tool in tools {
        let output = Command::new(tool)
            .arg("--version")
            .output()
            .map_err(|e| io::Error::new(e.kind(), format!("{tool}: {e}")))?;
        if !output.status.success() {
            return Err(io::Error::other(format!("cannot identify {tool}")));
        }
        hasher.update(Sha256::digest(output.stdout));
    }
    for name in vars {
        hasher.update(Sha256::digest(
            env::var_os(name).unwrap_or_default().as_encoded_bytes(),
        ));
    }
    Ok(hasher)
}

pub(super) struct Artifact {
    pub dir: PathBuf,
    pub id: String,
    pub digest: String,
    pub hit: bool,
    _lock: fs::File,
}

pub(super) fn materialize(
    root: &Path,
    inputs: impl Fn() -> io::Result<String>,
    digest: impl Fn(&Path) -> io::Result<String>,
    build: impl FnOnce(&Path, &str) -> Result<(), String>,
) -> Result<Artifact, String> {
    let fingerprint = || inputs().map_err(|e| format!("fingerprint cosim: {e}"));
    let id = fingerprint()?;
    let dir = root.join(&id);
    let stamp = dir.join("stamp");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let lock = fs::File::create(dir.join("lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let cached = fs::read_to_string(&stamp)
        .ok()
        .filter(|old| digest(&dir).is_ok_and(|actual| actual == *old));
    let hit = cached.is_some();
    let digest = match cached {
        Some(hash) => hash,
        None => {
            if stamp.exists() {
                fs::remove_file(&stamp).map_err(|e| e.to_string())?;
            }
            build(&dir, &id)?;
            let hash = digest(&dir).map_err(|e| e.to_string())?;
            if fingerprint()? != id {
                return Err("cosim inputs changed during build".into());
            }
            fs::write(&stamp, &hash).map_err(|e| e.to_string())?;
            hash
        }
    };
    Ok(Artifact {
        dir,
        id,
        digest,
        hit,
        _lock: lock,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn only_verified_outputs_are_reused() {
        let root = env::temp_dir().join(format!("cosim-stage-{}", std::process::id()));
        let input = Cell::new("first");
        let run = |change: bool| {
            materialize(
                &root,
                || Ok(input.get().to_owned()),
                |dir| fs::read_to_string(dir.join("output")),
                |dir, _| {
                    fs::write(dir.join("output"), "product").unwrap();
                    if change {
                        input.set("changed");
                    }
                    Ok(())
                },
            )
        };
        assert!(!run(false).unwrap().hit);
        assert!(run(false).unwrap().hit);
        fs::write(root.join("first/output"), "tampered").unwrap();
        assert!(!run(false).unwrap().hit);
        input.set("second");
        assert!(run(true).is_err());
        assert!(!root.join("second/stamp").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
