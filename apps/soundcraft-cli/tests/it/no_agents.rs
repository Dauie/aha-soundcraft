//! This edition has no agent server, no control of a running app and no settings folder for the command line.
//! Run as the real binary: each way to ask for one fails before it answers, reads or writes anything.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NO_AGENTS: &str = "Remote and agent commands are unavailable in this Aha edition.\n";
const NO_OPTIONS: &str = "Launcher, control and profile options are not supported in this edition.\n";

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sc-cli-no-agents-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `args` in the empty folder `dir`, with the variables `env` and an agent's first two messages waiting on
/// stdin, the second of which saves a session to `dir`. The process says `why` and nothing else, and writes nothing.
#[track_caller]
fn refused(dir: &Path, env: &[(&str, &str)], args: &[&str], why: &str) {
    let mut child = Command::new(crate::common::soundcraft_cli_binary())
        .current_dir(dir)
        .env("SOUNDCRAFT_NO_PREFS", "1")
        .env_remove("SOUNDCRAFT_CONFIG_DIR")
        .env_remove("SOUNDCRAFT_CONTROL_PORT")
        .envs(env.iter().copied())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(mut stdin) = child.stdin.take() {
        let save = serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": "save_session", "arguments": {"path": dir.join("saved.scraft")}}});
        // The process may be gone already: it does not wait for a message.
        let _ = writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-06-18"}}}}"#);
        let _ = writeln!(stdin, "{save}");
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{env:?} {args:?}");
    assert_eq!(String::from_utf8_lossy(&out.stderr), why, "{env:?} {args:?}");
    assert!(out.stdout.is_empty(), "{env:?} {args:?} answered: {}", String::from_utf8_lossy(&out.stdout));
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0, "{env:?} {args:?} wrote a file");
}

#[test]
fn mcp_and_app_are_refused() {
    let dir = tmpdir("commands");
    for args in [
        &["mcp"][..],
        &["mcp", "--demo"],
        &["mcp", "--headless"],
        &["mcp", "--help"],
        &["mcp", "--version"],
        &["help", "mcp"],
        &["app"],
        &["app", "session.inspect"],
        &["app", "--port", "1", "session.inspect"],
        &["app", "--help"],
        &["help", "app"],
    ] {
        refused(&dir, &[], args, NO_AGENTS);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The folders for agents would confine a server that is not there, so they are refused in both spellings and are
/// not looked at. The same goes for the control of a running app.
#[test]
fn the_options_for_agents_and_control_are_refused() {
    let dir = tmpdir("options");
    for args in [
        &["mcp", "--automation-read-root", "."][..],
        &["mcp", "--automation-read-root=missing"],
        &["mcp", "--automation-write-root", "."],
        &["mcp", "--automation-write-root=missing"],
        &["mcp", "--automation-bogus=x"],
        &["mcp", "--connect", "7979"],
        &["mcp", "--connect=127.0.0.1:1"],
        &["mcp", "--when-closed", "launch"],
        &["mcp", "--when-closed=headless"],
        &["app", "--control-token", "x", "session.inspect"],
        &["run", "--cmd", "track.new", "--save", "s.scraft", "--control=9111"],
    ] {
        refused(&dir, &[], args, NO_OPTIONS);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// A variable left by the original program or its launcher stops every command, also when it is empty: nothing is
/// taken over from it.
#[test]
fn inherited_control_and_settings_variables_are_refused() {
    let dir = tmpdir("variables");
    for name in ["SOUNDCRAFT_CONTROL_PORT", "SOUNDCRAFT_CONTROL_TOKEN", "SOUNDCRAFT_CONFIG_DIR", "SOUNDCRAFT_PROFILE_ROOT"] {
        for value in ["", "7979"] {
            refused(&dir, &[(name, value)], &["run", "--cmd", "track.new", "--save", "s.scraft"], NO_OPTIONS);
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The settings folder of the original is neither read nor repaired.
#[test]
fn a_settings_folder_is_left_alone() {
    let (dir, settings) = (tmpdir("cwd"), tmpdir("settings"));
    std::fs::write(settings.join("plugins.json"), "{broken").unwrap();
    let env = [("SOUNDCRAFT_NO_PREFS", "0"), ("SOUNDCRAFT_CONFIG_DIR", settings.to_str().unwrap())];
    refused(&dir, &env, &["run", "--cmd", "plugins.list"], NO_OPTIONS);
    let left: Vec<_> = std::fs::read_dir(&settings).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["plugins.json"]);
    assert_eq!(std::fs::read_to_string(settings.join("plugins.json")).unwrap(), "{broken");
    for d in [dir, settings] {
        std::fs::remove_dir_all(d).unwrap();
    }
}
