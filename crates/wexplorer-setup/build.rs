//! Embeds the Windows manifest (Common Controls 6, run without elevation) and,
//! when `WEX_EMBED_EXE` names a built wexplorer.exe, that exe (and
//! `WEX_EMBED_TASKMGR` wex-taskmgr.exe), so the setup is one file.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());

    println!("cargo:rerun-if-env-changed=WEX_EMBED_EXE");
    let code = match env::var("WEX_EMBED_EXE") {
        Ok(p) if !p.is_empty() => {
            let p = fs::canonicalize(&p).unwrap_or_else(|e| panic!("WEX_EMBED_EXE={p}: {e}"));
            println!("cargo:rerun-if-changed={}", p.display());
            format!("pub const EXE: Option<&[u8]> = Some(include_bytes!({:?}));\n", p.display().to_string())
        }
        _ => "pub const EXE: Option<&[u8]> = None;\n".to_owned(),
    };
    println!("cargo:rerun-if-env-changed=WEX_EMBED_TASKMGR");
    let taskmgr = match env::var("WEX_EMBED_TASKMGR") {
        Ok(p) if !p.is_empty() => {
            let p = fs::canonicalize(&p).unwrap_or_else(|e| panic!("WEX_EMBED_TASKMGR={p}: {e}"));
            println!("cargo:rerun-if-changed={}", p.display());
            format!("pub const TASKMGR: Option<&[u8]> = Some(include_bytes!({:?}));\n", p.display().to_string())
        }
        _ => "pub const TASKMGR: Option<&[u8]> = None;\n".to_owned(),
    };
    fs::write(out.join("embedded.rs"), code + &taskmgr).unwrap();

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = dir.join("setup.manifest");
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
    let tools = ["x86_64-w64-mingw32-windres", "windres"];
    for tool in tools {
        if let Ok(s) = Command::new(tool).args(["-O", "coff", "-i"]).arg(&rc).arg("-o").arg(&obj).status() {
            if s.success() {
                println!("cargo:rustc-link-arg-bins={}", obj.display());
                return;
            }
        }
    }
    println!("cargo:warning=windres not found: wexplorer-setup.exe is built without its manifest (task dialogs need it)");
}
