use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_windows_rc() -> Option<PathBuf> {
    // 1. Check PATH first
    if Command::new("rc.exe")
        .arg("/?")
        .output()
        .map(|_| true)
        .unwrap_or(false)
    {
        return Some(PathBuf::from("rc.exe"));
    }

    // 2. Scan Windows Kits 10 SDK bin directories (prefer newest version, matching target arch)
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = std::fs::read_dir(kits_bin).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    for ver_dir in versions.into_iter().rev() {
        let candidate = ver_dir.join(arch).join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let rc_file = manifest_dir.join("assets").join("app.rc");
    if !rc_file.is_file() {
        return;
    }

    let Some(rc_exe) = find_windows_rc() else {
        println!("cargo:warning=rc.exe not found; skipping Windows PE icon & version resource");
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res_file = out_dir.join("app.res");
    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status();

    match status {
        Ok(s) if s.success() => {
            println!(
                "cargo:rustc-link-arg-bin=modeltrace-studio={}",
                res_file.display()
            );
        }
        Ok(s) => {
            println!(
                "cargo:warning=rc.exe exited with status {s}; Windows resource not embedded"
            );
        }
        Err(e) => {
            println!("cargo:warning=failed to run rc.exe ({e}); Windows resource not embedded");
        }
    }
}
