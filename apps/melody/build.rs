use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let icon = "../../packaging/windows/Melody.ico";
    println!("cargo::rerun-if-changed={icon}");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let script = out.join("melody.rc");
    let resource = out.join("melody.res");
    fs::write(&script, format!("1 ICON \"{icon}\"\n")).unwrap();
    let sdk = find_msvc_tools::find_windows_sdk(&env::var("CARGO_CFG_TARGET_ARCH").unwrap());
    let compiler = sdk
        .iter()
        .flat_map(|sdk| sdk.path())
        .map(|path| path.join("rc.exe"))
        .find(|path| path.is_file())
        .unwrap_or_else(|| "rc.exe".into());
    let status = Command::new(compiler)
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg(script)
        .status()
        .expect("Install the Windows SDK resource compiler");
    assert!(status.success(), "Windows icon resource compilation failed");
    println!(
        "cargo::rustc-link-arg-bin=melody-app={}",
        resource.display()
    );
}
