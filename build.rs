use std::{env, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=bridges/build.ps1");
    println!("cargo:rerun-if-changed=bridges/src");
    for name in ["JAVA_HOME", "CHULCH_MAVEN_REPO"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let shell = if cfg!(windows) {
        "powershell.exe"
    } else {
        "pwsh"
    };
    let status = Command::new(shell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            "bridges/build.ps1",
        ])
        .arg(env::var_os("OUT_DIR").unwrap())
        .status()
        .expect("start PowerShell to build the Java bridges");
    assert!(status.success(), "Java bridge build failed ({status})");
}
