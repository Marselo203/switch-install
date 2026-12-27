//! Instala juegos al Switch por el MTP responder de DBI.
//!
//!   switch-install                     ventana gráfica
//!   switch-install --cli               menú en la terminal
//!   switch-install sd|nand <archivos>  instala directo (sin menú)
// No console window behind the GUI on Windows; the CLI attaches to the parent's.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod core;
mod gui;
#[cfg(not(windows))]
mod mtp_linux;
#[cfg(windows)]
mod mtp_windows;

use core::{Dest, GB};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

/// "1 3 5-7" -> [1,3,5,6,7], ignoring anything outside 1..=max.
fn parse_selection(s: &str, max: usize) -> Vec<usize> {
    let mut v = Vec::new();
    for part in s.split(|c: char| c == ' ' || c == ',').filter(|p| !p.is_empty()) {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        if let (Ok(a), Ok(b)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
            for n in a..=b {
                if (1..=max).contains(&n) && !v.contains(&n) {
                    v.push(n);
                }
            }
        }
    }
    v
}

fn ask(q: &str) -> String {
    print!("{q}");
    io::stdout().flush().ok();
    let mut s = String::new();
    io::stdin().read_line(&mut s).ok();
    s.trim().to_string()
}

/// Desktop notification (Linux). Windows shows progress in the window instead.
pub fn notify(msg: &str) {
    #[cfg(not(windows))]
    std::process::Command::new("notify-send")
        .args(["Switch", msg])
        .stderr(std::process::Stdio::null())
        .status()
        .ok();
    #[cfg(windows)]
    let _ = msg;
}

fn install(root: &str, dest: Dest, files: &[PathBuf]) -> bool {
    let need: u64 = files.iter().map(|f| core::installed_size(f)).sum();
    let (have, _) = core::space(root, dest);
    println!("\n{}: necesitas {:.1} GB, hay {:.1} GB libres.", dest.name(), need as f64 / GB, have as f64 / GB);
    if need > have {
        println!("No cabe. Libera espacio o elige el otro destino.");
        return false;
    }
    let mut ok = true;
    for (i, f) in files.iter().enumerate() {
        let name = f.file_name().unwrap_or_default().to_string_lossy();
        let size = f.metadata().map(|m| m.len()).unwrap_or(0).max(1);
        println!("\n[{}/{}] {name} -> {}", i + 1, files.len(), dest.name());
        let result = core::copy_with_progress(f, root, dest, &AtomicBool::new(false), |c| {
            print!("\r  {:>5.1}%  {:.2} de {:.2} GB", c as f64 * 100.0 / size as f64, c as f64 / GB, size as f64 / GB);
            io::stdout().flush().ok();
        });
        match result {
            Ok(()) => {
                println!("\nListo: {name}");
                notify(&format!("Listo: {name}"));
            }
            Err(e) => {
                println!("\nFALLÓ: {name}: {e}");
                notify(&format!("Falló: {name}"));
                ok = false;
            }
        }
    }
    ok
}

fn cli_menu(root: &str) {
    let roms = core::roms_dir();
    let mut list = Vec::new();
    core::games(&roms, &mut list);
    list.sort();
    if list.is_empty() {
        eprintln!("No hay juegos en {}. Elige la carpeta desde la ventana gráfica.", roms.display());
        std::process::exit(1);
    }
    for (i, g) in list.iter().enumerate() {
        let rel = g.strip_prefix(&roms).unwrap_or(g).display();
        println!("{:>3}. {:>6.1} GB  {rel}", i + 1, core::installed_size(g) as f64 / GB);
    }
    println!(
        "\nLibre -> microSD: {:.1} GB | memoria interna: {:.1} GB",
        core::space(root, Dest::Sd).0 as f64 / GB,
        core::space(root, Dest::Nand).0 as f64 / GB
    );
    let picked = parse_selection(&ask("\nNúmeros a instalar (ej: 1 4 7-9): "), list.len());
    if picked.is_empty() {
        return;
    }
    let dest = match ask("¿Dónde? [s] microSD / [n] memoria interna: ").to_lowercase().as_str() {
        "n" => Dest::Nand,
        _ => Dest::Sd,
    };
    let files: Vec<PathBuf> = picked.iter().map(|&n| list[n - 1].clone()).collect();
    install(root, dest, &files);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        if let Err(e) = gui::run() {
            eprintln!("No pude abrir la ventana: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(windows)]
    unsafe {
        // Built as a GUI app: borrow the terminal we were started from.
        let _ = windows::Win32::System::Console::AttachConsole(windows::Win32::System::Console::ATTACH_PARENT_PROCESS);
    }
    let Some(root) = core::switch_root() else {
        eprintln!("No encuentro el Switch. Conéctalo y abre DBI -> Run MTP responder.");
        std::process::exit(1);
    };
    let (dest, files) = match args[0].as_str() {
        "--cli" => return cli_menu(&root),
        "nand" => (Dest::Nand, &args[1..]),
        "sd" => (Dest::Sd, &args[1..]),
        _ => (Dest::Sd, &args[..]),
    };
    let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    std::process::exit(if install(&root, dest, &files) { 0 } else { 1 });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection() {
        assert_eq!(parse_selection("1 3,5-7", 10), vec![1, 3, 5, 6, 7]);
        assert_eq!(parse_selection("0 11 2 2", 10), vec![2]);
        assert!(parse_selection("abc", 10).is_empty());
    }
}
