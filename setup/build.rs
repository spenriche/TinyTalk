fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let default = std::path::Path::new(&manifest)
        .join("..")
        .join("target")
        .join("release")
        .join("tinytalk.exe");
    let exe = std::env::var("TINYTALK_EXE")
        .map(std::path::PathBuf::from)
        .unwrap_or(default);
    println!("cargo:rerun-if-env-changed=TINYTALK_EXE");
    println!("cargo:rerun-if-changed={}", exe.display());
    if !exe.is_file() {
        panic!(
            "tinytalk.exe not found at {}. Build the app first: cargo build --release -p tinytalk",
            exe.display()
        );
    }
    println!("cargo:rustc-env=TINYTALK_EXE={}", exe.display());
}
