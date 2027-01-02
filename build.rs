use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    let pkg_ver = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let ver_parts: Vec<&str> = pkg_ver.split('.').collect();
    assert!(
        ver_parts.len() == 3 && ver_parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())),
        "Strict SemVer violation: CARGO_PKG_VERSION '{pkg_ver}' must be exact MAJOR.MINOR.PATCH"
    );

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let app_manifest_path = manifest_dir.join("assets").join("app.manifest");
    if app_manifest_path.is_file() {
        let manifest_xml = std::fs::read_to_string(&app_manifest_path)
            .expect("Failed to read assets/app.manifest");
        let expected_win_ver = format!("version=\"{pkg_ver}.0\"");
        assert!(
            manifest_xml.contains(&expected_win_ver),
            "Version drift detected: assets/app.manifest must contain {expected_win_ver} to match Cargo.toml ({pkg_ver})"
        );
    }

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let assets_dir = manifest_dir.join("assets");
    let rc_path = assets_dir.join("app.rc");
    if !rc_path.is_file() {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    let mut compiled = false;
    if target_env == "msvc" {
        let out_res = out_dir.join("app_res.res");
        if let Ok(status) = Command::new("rc.exe")
            .arg("/nologo")
            .arg("/I")
            .arg(&assets_dir)
            .arg("/fo")
            .arg(&out_res)
            .arg(&rc_path)
            .status()
        {
            if status.success() && out_res.is_file() {
                println!("cargo:rustc-link-arg={}", out_res.display());
                compiled = true;
            }
        }
    }

    if !compiled {
        let out_obj = out_dir.join("app_res.o");
        let candidates = [
            "x86_64-w64-mingw32-windres",
            "llvm-windres",
            "windres",
        ];

        for tool in candidates {
            let res = Command::new(tool)
                .arg("-I")
                .arg(&assets_dir)
                .arg("-i")
                .arg(&rc_path)
                .arg("-O")
                .arg("coff")
                .arg("-o")
                .arg(&out_obj)
                .status();

            if let Ok(status) = res {
                if status.success() && out_obj.is_file() {
                    println!("cargo:rustc-link-arg={}", out_obj.display());
                    compiled = true;
                    break;
                }
            }
        }
    }

    if !compiled {
        println!("cargo:warning=Could not compile assets/app.rc with rc.exe/windres/llvm-windres");
    }
}
