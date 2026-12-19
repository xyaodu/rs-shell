//! Embed the rs-shell icon in the Windows executable.
//!
//! `ViewportBuilder::with_icon` sets the running window's icon; this resource
//! also makes Explorer / shortcuts / the file properties dialog show it.
//! The build deliberately skips the resource when `windres` is unavailable so
//! source builds remain portable.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/rs-shell-icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = manifest_dir.join("assets").join("rs-shell-icon.ico");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("rs-shell-icon.rc");
    let res_path = out_dir.join("rs-shell-icon.res");
    let escaped_icon = icon.to_string_lossy().replace('\\', "\\\\");
    if std::fs::write(&rc_path, format!("1 ICON \"{escaped_icon}\"\n")).is_err() {
        println!("cargo:warning=Could not write the rs-shell icon resource script");
        return;
    }

    let windres = std::env::var("WINDRES").ok().or_else(|| {
        for candidate in ["windres", "x86_64-w64-mingw32-windres"] {
            if Command::new(candidate).arg("--version").output().is_ok() {
                return Some(candidate.to_string());
            }
        }
        None
    });
    let Some(windres) = windres else {
        println!("cargo:warning=windres not found; rs-shell icon resource was skipped");
        return;
    };
    let result = Command::new(&windres)
        .arg("--input")
        .arg(&rc_path)
        .arg("--output")
        .arg(&res_path)
        .arg("--output-format=coff")
        .status();
    match result {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bin=rs-shell={}", res_path.display());
        }
        Ok(status) => println!("cargo:warning=windres failed for rs-shell icon ({status})"),
        Err(error) => println!("cargo:warning=could not run windres for rs-shell icon: {error}"),
    }
    let _ = Path::new(&res_path);
}
