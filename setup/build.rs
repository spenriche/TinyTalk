use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let default = manifest.join("..").join("target").join("release").join("tinytalk.exe");
    let exe = env::var("TINYTALK_EXE").map(PathBuf::from).unwrap_or(default);
    println!("cargo:rerun-if-env-changed=TINYTALK_EXE");
    println!("cargo:rerun-if-changed={}", exe.display());
    if !exe.is_file() {
        panic!(
            "tinytalk.exe not found at {}. Build the app first: cargo build --release -p tinytalk",
            exe.display()
        );
    }
    println!("cargo:rustc-env=TINYTALK_EXE={}", exe.display());

    let ico = manifest.join("..").join("assets").join("icon.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc = out.join("icon.rc");
    let res = out.join("icon.res");
    std::fs::write(&rc, format!("1 ICON \"{}\"\n", ico.display().to_string().replace('\\', "\\\\"))).unwrap();
    let rc_exe = find_rc();
    let status = Command::new(&rc_exe)
        .args(["/nologo", "/fo", res.to_str().unwrap(), rc.to_str().unwrap()])
        .status()
        .unwrap_or_else(|e| panic!("failed to run {}: {e}", rc_exe.display()));
    if !status.success() {
        panic!("rc.exe failed");
    }
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

fn find_rc() -> PathBuf {
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(&kits) {
        let mut versions: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        versions.sort();
        for version in versions.into_iter().rev() {
            let candidate = version.join("x64").join("rc.exe");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    PathBuf::from("rc.exe")
}
