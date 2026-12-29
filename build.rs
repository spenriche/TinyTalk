use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/icon-rec.ico");
    println!("cargo:rerun-if-changed=assets/icon-busy.ico");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let assets = manifest.join("assets");
    let rc = out.join("icon.rc");
    let res = out.join("icon.res");
    let icon = |name: &str| assets.join(name).display().to_string().replace('\\', "\\\\");
    std::fs::write(
        &rc,
        format!(
            "1 ICON \"{}\"\n2 ICON \"{}\"\n3 ICON \"{}\"\n{}",
            icon("icon.ico"),
            icon("icon-rec.ico"),
            icon("icon-busy.ico"),
            version_info("TinyTalk", "tinytalk.exe")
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

fn version_info(product: &str, file: &str) -> String {
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.2.0".into());
    let mut parts = version.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);
    format!(
        "1 VERSIONINFO\nFILEVERSION {major},{minor},{patch},0\nPRODUCTVERSION {major},{minor},{patch},0\nFILEOS 0x40004\nFILETYPE 0x1\n{{\nBLOCK \"StringFileInfo\"\n{{\nBLOCK \"040904b0\"\n{{\nVALUE \"FileDescription\", \"{product}\"\nVALUE \"FileVersion\", \"{version}\"\nVALUE \"InternalName\", \"{file}\"\nVALUE \"OriginalFilename\", \"{file}\"\nVALUE \"ProductName\", \"{product}\"\nVALUE \"ProductVersion\", \"{version}\"\n}}\n}}\nBLOCK \"VarFileInfo\"\n{{\nVALUE \"Translation\", 0x409, 1200\n}}\n}}\n"
    )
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
