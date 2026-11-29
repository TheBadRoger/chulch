use std::{env, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=bridges/build.py");
    println!("cargo:rerun-if-changed=bridges/src");
    for name in ["CHULCH_BUILD_PYTHON", "JAVA_HOME", "CHULCH_MAVEN_REPO"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let python = env::var_os("CHULCH_BUILD_PYTHON").unwrap_or_else(|| "python".into());
    let status = Command::new(python)
        .arg("bridges/build.py")
        .arg(env::var_os("OUT_DIR").unwrap())
        .status()
        .expect("start Python 3 to build the Java bridges");
    assert!(status.success(), "Java bridge build failed ({status})");
}
