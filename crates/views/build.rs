use std::{path::Path, process::Command};

fn main() {
    let sdk = Path::new("../../packages/ui");
    for file in [
        "queue.js",
        "index.js",
        "components.jsx",
        "workspace.jsx",
        "conversation.jsx",
        "registry.jsx",
        "react.js",
        "build.mjs",
        "package.json",
        "package-lock.json",
    ] {
        println!("cargo:rerun-if-changed={}", sdk.join(file).display());
    }
    // Keep npm out of the installed app. Only install on first build or lockfile changes.
    let lock = std::fs::read(sdk.join("package-lock.json")).unwrap();
    let stamp = sdk.join("node_modules/.char-lock");
    if std::fs::read(&stamp).ok().as_ref() != Some(&lock) {
        assert!(
            Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" })
                .current_dir(sdk)
                .args(["ci", "--ignore-scripts", "--no-fund", "--no-audit"])
                .status()
                .expect("Install Node and npm to build the shared UI SDK")
                .success()
        );
        std::fs::write(stamp, lock).unwrap();
    }
    assert!(
        Command::new("node")
            .current_dir(sdk)
            .args(["build.mjs", &std::env::var("OUT_DIR").unwrap()])
            .status()
            .expect("Install Node to build the shared UI SDK")
            .success()
    );
}
