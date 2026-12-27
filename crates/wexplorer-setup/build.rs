//! Embeds the Windows manifest (Common Controls 6, run without elevation) and,
//! when `WEX_EMBED_EXE` names a built wexplorer.exe, that exe (and
//! `WEX_EMBED_TASKMGR` wex-taskmgr.exe, `WEX_EMBED_MEDIA` wex-media.exe,
//! `WEX_EMBED_SEARCH` wex-search.exe, `WEX_EMBED_DOWNLOADS` wex-downloads.exe,
//! `WEX_EMBED_LOCK` wex-lock.exe, `WEX_EMBED_CREDPROV` wex_credprov.dll and
//! `WEX_EMBED_FFMPEG` the FFmpeg folder's files), so the setup is one file.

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
    println!("cargo:rerun-if-env-changed=WEX_EMBED_MEDIA");
    let media = match env::var("WEX_EMBED_MEDIA") {
        Ok(p) if !p.is_empty() => {
            let p = fs::canonicalize(&p).unwrap_or_else(|e| panic!("WEX_EMBED_MEDIA={p}: {e}"));
            println!("cargo:rerun-if-changed={}", p.display());
            format!("pub const MEDIA: Option<&[u8]> = Some(include_bytes!({:?}));\n", p.display().to_string())
        }
        _ => "pub const MEDIA: Option<&[u8]> = None;\n".to_owned(),
    };
    println!("cargo:rerun-if-env-changed=WEX_EMBED_SEARCH");
    let search = match env::var("WEX_EMBED_SEARCH") {
        Ok(p) if !p.is_empty() => {
            let p = fs::canonicalize(&p).unwrap_or_else(|e| panic!("WEX_EMBED_SEARCH={p}: {e}"));
            println!("cargo:rerun-if-changed={}", p.display());
            format!("pub const SEARCH: Option<&[u8]> = Some(include_bytes!({:?}));\n", p.display().to_string())
        }
        _ => "pub const SEARCH: Option<&[u8]> = None;\n".to_owned(),
    };
    println!("cargo:rerun-if-env-changed=WEX_EMBED_DOWNLOADS");
    let downloads = match env::var("WEX_EMBED_DOWNLOADS") {
        Ok(p) if !p.is_empty() => {
            let p = fs::canonicalize(&p).unwrap_or_else(|e| panic!("WEX_EMBED_DOWNLOADS={p}: {e}"));
            println!("cargo:rerun-if-changed={}", p.display());
            format!("pub const DOWNLOADS: Option<&[u8]> = Some(include_bytes!({:?}));\n", p.display().to_string())
        }
        _ => "pub const DOWNLOADS: Option<&[u8]> = None;\n".to_owned(),
    };
    let embed = |var: &str, name: &str| {
        println!("cargo:rerun-if-env-changed={var}");
        match env::var(var) {
            Ok(p) if !p.is_empty() => {
                let p = fs::canonicalize(&p).unwrap_or_else(|e| panic!("{var}={p}: {e}"));
                println!("cargo:rerun-if-changed={}", p.display());
                format!("pub const {name}: Option<&[u8]> = Some(include_bytes!({:?}));\n", p.display().to_string())
            }
            _ => format!("pub const {name}: Option<&[u8]> = None;\n"),
        }
    };
    let lock = embed("WEX_EMBED_LOCK", "LOCK") + &embed("WEX_EMBED_CREDPROV", "CREDPROV");
    // The FFmpeg folder wex-media loads its DLLs from: every file in it.
    println!("cargo:rerun-if-env-changed=WEX_EMBED_FFMPEG");
    let mut ffmpeg = String::from("pub const FFMPEG: &[(&str, &[u8])] = &[\n");
    if let Ok(d) = env::var("WEX_EMBED_FFMPEG") {
        if !d.is_empty() {
            let d = fs::canonicalize(&d).unwrap_or_else(|e| panic!("WEX_EMBED_FFMPEG={d}: {e}"));
            let mut names: Vec<PathBuf> = fs::read_dir(&d).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
            names.sort();
            for p in names {
                println!("cargo:rerun-if-changed={}", p.display());
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                ffmpeg.push_str(&format!("    ({name:?}, include_bytes!({:?})),\n", p.display().to_string()));
            }
        }
    }
    ffmpeg.push_str("];\n");
    fs::write(out.join("embedded.rs"), code + &taskmgr + &media + &search + &downloads + &lock + &ffmpeg).unwrap();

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
