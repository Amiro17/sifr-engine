//! Reading the files a scene draws (SVG files, images, fonts) and handing them to
//! the core, which does no I/O. A `src` is relative to the scene file and
//! must stay in the scene's folder (or below): absolute paths, `..` and
//! links leading out are refused.

use std::path::{Component, Path, PathBuf};

use sifr_core::Session;
use sifr_core::assets::AssetKind;

/// Whether a path begins with a Windows drive (`C:/...`). That is absolute on
/// Windows and a plain name elsewhere: refused by name, a scene gets the same
/// answer on every system.
pub fn names_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
}

/// Where `src` is, if it is a plain relative path that resolves inside
/// `dir` (links followed). `Err` says why not.
pub fn locate(dir: &Path, src: &str) -> Result<PathBuf, String> {
    let given = Path::new(src);
    if names_drive(src)
        || given.is_absolute()
        || given
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(format!(
            "`{src}` must be a path inside the scene's folder (no absolute paths or `..`)"
        ));
    }
    let base =
        std::fs::canonicalize(dir).map_err(|e| format!("cannot read the scene's folder: {e}"))?;
    let path = base.join(given);
    let found =
        std::fs::canonicalize(&path).map_err(|_| format!("not found at {}", path.display()))?;
    if !found.starts_with(&base) {
        return Err(format!("`{src}` leads outside the scene's folder"));
    }
    Ok(found)
}

/// Hand every file the scene draws to the session (read from `dir`, the
/// scene's folder). Files that cannot be used are recorded as failed;
/// `session.assets()` lists them.
pub fn load(session: &mut Session, dir: &Path) {
    for asset in session.assets() {
        let path = match locate(dir, &asset.src) {
            Ok(path) => path,
            Err(message) => {
                session.set_asset_problem(&asset.src, &message);
                continue;
            }
        };
        match asset.kind {
            AssetKind::Vector => match std::fs::read_to_string(&path) {
                // A refused file is recorded by the session.
                Ok(text) => {
                    let _ = session.set_svg(&asset.src, &text);
                }
                Err(e) => session.set_asset_problem(&asset.src, &format!("cannot read: {e}")),
            },
            AssetKind::Image => match std::fs::read(&path) {
                // A file that is not PNG or JPEG is recorded by the session.
                Ok(bytes) => {
                    let _ = session.set_image(&asset.src, bytes);
                }
                Err(e) => session.set_asset_problem(&asset.src, &format!("cannot read: {e}")),
            },
            AssetKind::Font => match std::fs::read(&path) {
                // A file that is not a font is recorded by the session.
                Ok(bytes) => {
                    let _ = session.set_font(&asset.src, &bytes);
                }
                Err(e) => session.set_asset_problem(&asset.src, &format!("cannot read: {e}")),
            },
        }
    }
}

pub use sifr_raster::video::{asset_problem as problem, bitmaps};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_stay_in_the_scene_folder() {
        let dir = std::env::temp_dir().join(format!("sifr-assets-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("icons")).unwrap();
        std::fs::write(dir.join("icons").join("a.svg"), "<svg/>").unwrap();
        assert!(locate(&dir, "icons/a.svg").is_ok());
        assert!(locate(&dir, "./icons/a.svg").is_ok());
        for bad in [
            "../a.svg",
            "icons/../../a.svg",
            "/etc/passwd",
            "C:/Windows/win.ini",
        ] {
            let err = locate(&dir, bad).unwrap_err();
            assert!(err.contains("inside the scene's folder"), "{bad}: {err}");
        }
        assert!(
            locate(&dir, "icons/b.svg")
                .unwrap_err()
                .contains("not found")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
