//! Bind the command-line tool to the app's build channel and version. A file name or a run-time variable cannot opt in.
#[path = "../soundcraft/src/build_channel.rs"]
#[allow(dead_code)] // The app's build script and tests use the rest.
mod build_channel;

fn main() -> Result<(), String> {
    use std::env::{self, VarError};
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../soundcraft/src/build_channel.rs");
    println!("cargo:rerun-if-env-changed=SOUNDCRAFT_BUILD_CHANNEL");
    println!("cargo:rerun-if-env-changed=SOUNDCRAFT_VERSION");
    println!("cargo:rerun-if-env-changed=SOUNDCRAFT_OVERRIDE_VERSION");
    let nightly = match env::var("SOUNDCRAFT_BUILD_CHANNEL").as_deref() {
        Ok("nightly-v1") => true,
        Ok("stable" | "") | Err(VarError::NotPresent) => false,
        _ => return Err("unsupported SOUNDCRAFT_BUILD_CHANNEL (expected stable or nightly-v1)".into()),
    };
    let feed = || {
        build_channel::nightly_feed([
            ("SOUNDCRAFT_VERSION", env::var("SOUNDCRAFT_VERSION")),
            ("SOUNDCRAFT_OVERRIDE_VERSION", env::var("SOUNDCRAFT_OVERRIDE_VERSION")),
        ])
    };
    let (command, display, version) = if nightly {
        ("aha-overtone-nightly-cli", "Aha Overtone Nightly", feed()?)
    } else {
        ("aha-overtone-cli", "Aha Overtone", env::var("CARGO_PKG_VERSION").map_err(|_| "Missing package version")?)
    };
    println!("cargo:rustc-env=AHA_CLI_COMMAND={command}");
    println!("cargo:rustc-env=AHA_CLI_DISPLAY={display}");
    println!("cargo:rustc-env=AHA_CLI_VERSION={version}");
    println!("cargo:rustc-env=AHA_CLI_CHANNEL={}", if nightly { "nightly" } else { "stable" });
    Ok(())
}
