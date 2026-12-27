//! Linux backend: GVfs (`gio`) talks MTP to DBI.
use crate::core::Dest;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

fn gio(args: &[&str]) -> String {
    // timeout: MTP queries can hang while another copy holds the device
    Command::new("timeout")
        .arg("8")
        .arg("gio")
        .args(args)
        .env("LC_ALL", "C")
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Root of the DBI MTP mount ("mtp://-_DBI_xxx/"), mounting it if needed.
pub fn switch_root() -> Option<String> {
    let find = |listing: &str, key: &str| {
        listing.lines().find_map(|l| {
            l.split(key).nth(1).filter(|u| u.contains("DBI")).map(|u| u.trim().trim_matches('\'').to_string())
        })
    };
    if let Some(u) = find(&gio(&["mount", "-l"]), "-> ") {
        return Some(u);
    }
    let uri = find(&gio(&["mount", "-li"]), "activation_root=")?;
    gio(&["mount", &uri]);
    Some(uri)
}

fn parse_attr(info: &str, key: &str) -> Option<u64> {
    info.lines().find_map(|l| l.trim().strip_prefix(key)).and_then(|v| v.trim().parse().ok())
}

/// (free, total) bytes of a destination.
pub fn space(root: &str, dest: Dest) -> (u64, u64) {
    let info = gio(&["info", "-f", &format!("{root}{}/", dest.folder())]);
    (parse_attr(&info, "filesystem::free:").unwrap_or(0), parse_attr(&info, "filesystem::size:").unwrap_or(0))
}

/// Bytes copied so far from a `gio copy -p` line: "Copied 12.3 MB out of 175.8 MB (...)".
fn parse_copied(line: &str) -> Option<u64> {
    let mut it = line.split("Copied ").nth(1)?.split_whitespace();
    let n: f64 = it.next()?.parse().ok()?;
    let mult = match it.next()? {
        "bytes" | "byte" => 1.0,
        "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    Some((n * mult) as u64)
}

/// Copies one file into a destination, reporting bytes copied.
/// Stops (and returns Err) when `cancel` is set.
pub fn copy_with_progress(
    file: &Path,
    root: &str,
    dest: Dest,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    let mut child = Command::new("gio")
        .args(["copy", "-p"])
        .arg(file)
        .arg(format!("{root}{}/", dest.folder()))
        .env("LC_ALL", "C")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("no pude ejecutar gio: {e}"))?;
    let mut out = child.stdout.take().unwrap();
    let mut line = Vec::new();
    let mut buf = [0u8; 256];
    loop {
        if cancel.load(Ordering::Relaxed) {
            child.kill().ok();
            child.wait().ok();
            return Err("cancelado".into());
        }
        let n = out.read(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if b == b'\r' || b == b'\n' {
                if let Some(c) = parse_copied(&String::from_utf8_lossy(&line)) {
                    progress(c);
                }
                line.clear();
            } else {
                line.push(b);
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        return Ok(());
    }
    let mut err = String::new();
    if let Some(mut e) = child.stderr.take() {
        e.read_to_string(&mut err).ok();
    }
    Err(if err.trim().is_empty() { "la copia falló (¿DBI sigue en modo MTP?)".into() } else { err.trim().into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied() {
        assert_eq!(parse_copied("\x1b[KCopied 12.3 MB out of 175.8 MB (32.9 MB/s)"), Some(12_300_000));
        assert_eq!(parse_copied("Copied 12 bytes out of 175.8 MB"), Some(12));
        assert_eq!(parse_copied("Copied 175.8 MB (average: 15.7 MB/s)"), Some(175_800_000));
        assert_eq!(parse_copied("hola"), None);
    }

    #[test]
    fn attrs() {
        let info = "attributes:\n  filesystem::size: 10\n  filesystem::free: 7004323840\n";
        assert_eq!(parse_attr(info, "filesystem::free:"), Some(7004323840));
        assert_eq!(parse_attr(info, "filesystem::size:"), Some(10));
        assert_eq!(parse_attr("nothing", "filesystem::free:"), None);
    }
}
