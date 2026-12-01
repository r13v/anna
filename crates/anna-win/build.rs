use std::path::PathBuf;
use std::process::Command;

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let manifest = manifest_dir.join("anna.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", manifest.display());

    let rc_file = manifest_dir.join("anna.rc");
    let ico_file = manifest_dir.join("anna.ico");
    println!("cargo:rerun-if-changed={}", rc_file.display());
    println!("cargo:rerun-if-changed={}", ico_file.display());

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let res_file = out_dir.join("anna.res");
    let status = Command::new("llvm-rc")
        .current_dir(&manifest_dir)
        .arg("-fo")
        .arg(&res_file)
        .arg("--")
        .arg("anna.rc")
        .status()
        .expect("llvm-rc must be available to embed AnnaApp.exe icon");
    assert!(status.success(), "llvm-rc failed compiling anna.rc");
    println!("cargo:rustc-link-arg-bins={}", res_file.display());
}
