//! Shared bits: destinations, settings, the game list, sizes.
//! The Switch itself is reached through a per-OS backend (mtp_linux / mtp_windows).
use std::path::{Path, PathBuf};

#[cfg(not(windows))]
pub use crate::mtp_linux::{copy_with_progress, space, switch_root};
#[cfg(windows)]
pub use crate::mtp_windows::{copy_with_progress, space, switch_root};

const EXTS: [&str; 4] = ["nsp", "nsz", "xci", "xcz"];
pub const GB: f64 = 1_000_000_000.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dest {
    Sd,
    Nand,
}

impl Dest {
    /// Name of DBI's MTP storage for this destination.
    pub fn folder(self) -> &'static str {
        match self {
            Dest::Sd => "5: SD Card install",
            Dest::Nand => "6: NAND install",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Dest::Sd => "microSD",
            Dest::Nand => "Memoria interna",
        }
    }
}

fn config_file() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.map(|b| b.join("switch-install").join("roms_dir"))
}

fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default()
}

/// Folder with the games: the saved one, else ~ .
pub fn roms_dir() -> PathBuf {
    config_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(home)
}

pub fn set_roms_dir(dir: &Path) -> std::io::Result<()> {
    let f = config_file().ok_or_else(|| std::io::Error::other("sin carpeta de configuración"))?;
    std::fs::create_dir_all(f.parent().unwrap())?;
    std::fs::write(f, dir.to_string_lossy().as_bytes())
}

pub fn ext(p: &Path) -> Option<String> {
    p.extension().map(|e| e.to_string_lossy().to_lowercase())
}

pub fn is_compressed(p: &Path) -> bool {
    matches!(ext(p).as_deref(), Some("nsz" | "xcz"))
}

/// Space a file takes once installed. nsz/xcz are compressed and grow.
pub fn installed_size(path: &Path) -> u64 {
    let size = path.metadata().map(|m| m.len()).unwrap_or(0);
    // ponytail: 1.4x is a rough average for nsz; real ratio varies per game
    if is_compressed(path) { (size as f64 * 1.4) as u64 } else { size }
}

pub fn games(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            games(&p, out);
        } else if ext(&p).is_some_and(|e| EXTS.contains(&e.as_str())) {
            out.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_kinds() {
        assert!(is_compressed(Path::new("a/Juego.NSZ")));
        assert!(!is_compressed(Path::new("a/Juego.xci")));
        assert_eq!(ext(Path::new("x.XCI")).as_deref(), Some("xci"));
    }
}
