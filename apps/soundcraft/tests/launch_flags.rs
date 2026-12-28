//! The desktop binary refuses inherited control variables instead of opening a window or profile.
//! Refusals use stderr only, even on hosts with a display.
use std::process::Command;

fn assert_refused(port: &str) {
    // Nextest archives relocate binaries; plain Cargo keeps the compile-time path valid.
    let binary = std::env::var_os("NEXTEST_BIN_EXE_soundcraft").unwrap_or_else(|| env!("CARGO_BIN_EXE_soundcraft").into());
    for variable in ["SOUNDCRAFT_CONTROL_PORT", "AHA_OVERTONE_CONTROL_PORT"] {
        let out = Command::new(&binary)
            .args(["--no-audio", "--control", "0"])
            .env("SOUNDCRAFT_NO_PREFS", "1")
            .env(variable, port)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("FLATPAK_ID")
            .output()
            .expect("run Aha Overtone");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{variable}={port:?}: {stderr}");
        assert!(stderr.contains("Unset inherited control"), "{variable}={port:?}: {stderr}");
        assert!(out.stdout.is_empty(), "{variable}={port:?}: {out:?}");
    }
}

#[test]
fn a_bad_control_variable_is_refused() {
    assert_refused("nope");
}

#[test]
fn a_blank_control_variable_is_refused() {
    assert_refused("  ");
}

#[test]
fn a_loopback_control_variable_is_refused() {
    assert_refused("127.0.0.1:0");
}

#[test]
fn a_nonloopback_control_variable_is_refused() {
    assert_refused("10.0.0.5:7979");
}
