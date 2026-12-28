//! Embeds the Windows manifest: the segment heap, which gives freed memory
//! back to Windows (see wexplorer.manifest).

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("wexplorer.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", manifest.display());
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
        return;
    }
    // GNU toolchain: a resource object from windres.
    let rc = out.join("manifest.rc");
    let obj = out.join("manifest.o");
    fs::write(&rc, format!("1 24 \"{}\"\n", manifest.display().to_string().replace('\\', "/"))).unwrap();
    for tool in ["x86_64-w64-mingw32-windres", "windres"] {
        if let Ok(s) = Command::new(tool).args(["-O", "coff", "-i"]).arg(&rc).arg("-o").arg(&obj).status() {
            if s.success() {
                println!("cargo:rustc-link-arg-bins={}", obj.display());
                return;
            }
        }
    }
    println!("cargo:warning=windres not found: wexplorer.exe is built without its manifest (the segment heap)");
}
