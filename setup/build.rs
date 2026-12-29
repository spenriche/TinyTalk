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
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.2.0".into());
    let mut parts = version.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);
    std::fs::write(
        &rc,
        format!(
            "1 ICON \"{}\"\n1 VERSIONINFO\nFILEVERSION {major},{minor},{patch},0\nPRODUCTVERSION {major},{minor},{patch},0\nFILEOS 0x40004\nFILETYPE 0x1\n{{\nBLOCK \"StringFileInfo\"\n{{\nBLOCK \"040904b0\"\n{{\nVALUE \"FileDescription\", \"TinyTalk Setup\"\nVALUE \"FileVersion\", \"{version}\"\nVALUE \"InternalName\", \"TinyTalk-Setup.exe\"\nVALUE \"OriginalFilename\", \"TinyTalk-Setup.exe\"\nVALUE \"ProductName\", \"TinyTalk\"\nVALUE \"ProductVersion\", \"{version}\"\n}}\n}}\nBLOCK \"VarFileInfo\"\n{{\nVALUE \"Translation\", 0x409, 1200\n}}\n}}\n",
            ico.display().to_string().replace('\\', "\\\\")
        ),
    )
    .unwrap();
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
