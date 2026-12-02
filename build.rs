use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=join.manifest");
    println!("cargo:rerun-if-changed=join.rc");
    println!("cargo:rerun-if-env-changed=WINDRES");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    match env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("msvc") => {
            println!("cargo:rustc-link-arg-bin=join=/MANIFEST:EMBED");
            println!("cargo:rustc-link-arg-bin=join=/MANIFESTUAC:NO");
            println!(
                "cargo:rustc-link-arg-bin=join=/MANIFESTINPUT:{}",
                root.join("join.manifest").display()
            );
        }
        Ok("gnu") => {
            let target = env::var("TARGET").unwrap();
            let default_tool = if env::var("HOST").unwrap() == target {
                "windres".to_owned()
            } else if target.starts_with("x86_64-") {
                "x86_64-w64-mingw32-windres".to_owned()
            } else {
                panic!("set WINDRES for unsupported cross-compilation target {target}");
            };
            let tool = env::var_os("WINDRES").unwrap_or_else(|| default_tool.into());
            let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("join-manifest.o");
            let status = Command::new(&tool)
                .current_dir(&root)
                .args(["-i", "join.rc", "-O", "coff", "-o"])
                .arg(&output)
                .status()
                .unwrap_or_else(|err| panic!("failed to run {:?}: {err}", tool));
            assert!(status.success(), "windres failed with {status}");
            println!("cargo:rustc-link-arg-bin=join={}", output.display());
        }
        other => panic!("unsupported Windows target environment: {other:?}"),
    }
}
