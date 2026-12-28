use super::args::{CmdSpec, EngineArgs, RunArgs, ScriptArgs, TimeArg};
use super::error::{CliError, unicode};
use super::output::print_json;
use serde_json::{Value, json};
use soundcraft_engine::{Engine, EngineError};
use std::io::Write;
use std::path::Path;

/// Runs one command. A command of the desktop window (`window.plugin`, say) says it needs the
/// open window, which runs it, rather than that it is unknown.
fn execute(e: &mut Engine, id: &str, params: &Value) -> Result<Value, EngineError> {
    if soundcraft_engine::cmd::needs_window(id) {
        return Err(EngineError::Disabled(
            id.to_owned(),
            "it needs an open Aha Overtone window: start it with --control and use `aha-overtone-cli app`".into(),
        ));
    }
    e.execute(id, params)
}

/// One stderr line per media file a session refers to but could not load (the exit code is unchanged).
pub(crate) fn warn_missing(err: &mut dyn Write, missing: &[String]) {
    for m in missing {
        outln!(err, "warning: missing media: {m}");
    }
}

/// One stderr line per message the engine queued since it held `before` (a plugin favorites file
/// moved aside, say), which the window would show in its status line.
fn warn_messages(e: &Engine, before: u64, err: &mut dyn Write) {
    let kept = e.messages_since(before);
    // The engine keeps only its latest messages: say how many earlier ones it no longer has.
    let all = usize::try_from(e.messages_total().saturating_sub(before)).unwrap_or(usize::MAX);
    if all > kept.len() {
        outln!(err, "warning: {} earlier warnings not shown", all - kept.len());
    }
    for m in kept {
        outln!(err, "warning: {m}");
    }
}

/// The outputs go to the engine as JSON text, so a non-Unicode one is refused before any command runs.
fn load_engine(args: &EngineArgs, settings: Option<&Path>, err: &mut dyn Write) -> Result<Engine, CliError> {
    let mut e = load_session(args, err)?;
    if let Some(dir) = settings {
        e.set_settings_dir(dir);
    }
    Ok(e)
}

fn load_session(args: &EngineArgs, err: &mut dyn Write) -> Result<Engine, CliError> {
    if let Some(bounce) = &args.bounce {
        unicode(bounce)?;
    }
    if let Some(save) = args.save_path() {
        unicode(&save)?;
    }
    if let Some(p) = &args.input {
        let mut e = Engine::default();
        let missing = soundcraft_engine::io::open_session(&mut e, p)?;
        warn_missing(err, &missing);
        Ok(e)
    } else if args.demo {
        Ok(soundcraft_engine::demo::demo_engine())
    } else {
        Ok(Engine::default())
    }
}

fn finish(e: &mut Engine, args: &EngineArgs, out: &mut dyn Write) -> Result<(), CliError> {
    if let Some(path) = &args.bounce {
        // Without --start, from the session's start and not from the edit selection the commands left; without --end,
        // to the session's end.
        let mut p = json!({"path": unicode(path)?, "replace": args.replace, "start": args.start.as_ref().map_or(json!(0), TimeArg::to_json)});
        if let Some(s) = &args.end {
            p["end"] = s.to_json();
        }
        let v = e.execute("file.bounce_mix", &p)?;
        outln!(out, "{v}");
    }
    if let Some(path) = args.save_path() {
        let v = e.execute("session.save", &json!({"path": unicode(&path)?, "replace": true}))?;
        outln!(out, "{v}");
    }
    if args.inspect {
        print_json(out, &soundcraft_engine::inspect::session(e, false), args.compact);
    }
    Ok(())
}

pub(crate) fn run_cmds(args: &RunArgs, settings: Option<&Path>, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), CliError> {
    let mut e = load_engine(&args.engine, settings, err)?;
    for CmdSpec { id, params } in &args.cmd {
        let before = e.messages_total();
        let result = execute(&mut e, id, params);
        warn_messages(&e, before, err);
        match result {
            Ok(v) => outln!(out, "{id}: {v}"),
            Err(source) => return Err(CliError::Command { id: id.clone(), source }),
        }
    }
    finish(&mut e, &args.engine, out)
}

pub(crate) fn script(args: &ScriptArgs, settings: Option<&Path>, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), CliError> {
    let path = &args.file;
    let text = std::fs::read_to_string(path).map_err(|source| CliError::File { path: path.clone(), source })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut e = load_engine(&args.engine, settings, err)?;
    let keep = args.keep_going;
    let mut failed = false;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (id, p) = line.split_once(char::is_whitespace).unwrap_or((line, "{}"));
        let params = serde_json::from_str::<Value>(p.trim()).map_err(|source| CliError::ScriptJson { path: path.clone(), line: n + 1, source })?;
        let before = e.messages_total();
        let result = execute(&mut e, id, &params);
        warn_messages(&e, before, err);
        match result {
            Ok(v) => outln!(out, "{id}: {v}"),
            Err(source) => {
                let failure = CliError::ScriptLine { path: path.clone(), line: n + 1, id: id.to_owned(), source };
                if !keep {
                    return Err(failure);
                }
                outln!(err, "{failure}");
                failed = true;
            }
        }
    }
    finish(&mut e, &args.engine, out)?;
    if failed { Err(CliError::ScriptFailed) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warnings_past_the_kept_ones_are_counted() {
        let mut e = Engine::default();
        let before = e.messages_total();
        for i in 0..150 {
            e.message(format!("w{i}"));
        }
        let mut err = Vec::new();
        warn_messages(&e, before, &mut err);
        let text = String::from_utf8(err).unwrap();
        let kept = e.messages_since(before).len();
        assert!(kept < 150, "the engine keeps fewer than it was given");
        assert!(text.starts_with(&format!("warning: {} earlier warnings not shown\n", 150 - kept)), "{text}");
        assert!(text.ends_with("warning: w149\n"));
    }

    #[test]
    fn missing_media_gets_one_warning_each() {
        let mut err = Vec::new();
        warn_missing(&mut err, &[]);
        assert!(err.is_empty());
        warn_missing(&mut err, &["a.wav".to_string(), "b.wav: decode failed".to_string()]);
        assert_eq!(String::from_utf8(err).unwrap(), "warning: missing media: a.wav\nwarning: missing media: b.wav: decode failed\n");
    }
}
