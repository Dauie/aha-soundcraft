//! Document saves in the web host. Export commands still use the download hook directly.

use std::{path::Path, sync::Arc};

use serde_json::{Value, json};
use soundcraft_engine::io::{self, BUNDLE_EXTENSION};
use soundcraft_model::Session;

use crate::{SoundApp, localization};

pub struct Request {
    pub document: u64,
    pub name: String,
    pub reuse: bool,
    pub bytes: Vec<u8>,
}

pub enum Outcome {
    File { name: String, suggested_name: Option<String> },
    Downloaded(String),
    Cancelled,
    Failed(String),
}

pub(crate) struct Pending {
    document: u64,
    snapshot: Arc<Session>,
    name: String,
}

impl SoundApp {
    pub(crate) fn begin_browser_save(&mut self, command: &str, args: &Value) -> Result<Value, String> {
        if self.browser_save_pending() {
            self.browser_save_busy();
            return Err(self.ui.status.clone());
        }
        let Some(submit) = self.services.browser_save.as_ref() else {
            return Err(localization::text("saving files is not available in this build").into());
        };
        let document = self.engine.session_serial();
        let snapshot = self.engine.session_arc();
        let reuse = command == "session.save";
        let last = self.browser_save_suggestion.as_ref().filter(|(id, _)| *id == document).map(|(_, name)| name.as_str());
        let own = self.engine.path.as_deref().map(Path::new).filter(|p| {
            p.extension().and_then(|s| s.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case(BUNDLE_EXTENSION))
        }).and_then(|p| p.file_name()?.to_str());
        // A kept handle is keyed by the exact name the picker returned, punctuation included.
        // A non-bundle name returned by the picker never owns a reusable handle.
        let name = if reuse && let Some(name) = last.or(own) {
            name.to_owned()
        } else {
            let path = args.get("path").and_then(Value::as_str).or(last).or(self.engine.path.as_deref());
            let stem = path.and_then(|p| Path::new(p).file_stem()).and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or(&snapshot.name);
            format!("{}.{BUNDLE_EXTENSION}", io::sanitize_name(stem))
        };
        let bytes = match io::session_bundle(&snapshot) {
            Ok((bytes, _)) => bytes,
            Err(error) => {
                let message = localization::error_text(&error.to_string());
                self.ui.say(message.clone());
                return Err(message);
            }
        };
        self.browser_save = Some(Pending { document, snapshot, name: name.clone() });
        submit(Request { document, name, reuse, bytes });
        Ok(json!({"pending": true}))
    }

    pub(crate) fn browser_save_busy(&mut self) {
        self.ui.say(localization::text("Finish the save in progress before closing.").into());
    }

    pub fn finish_browser_save(&mut self, outcome: Outcome) {
        let Some(pending) = self.browser_save.take() else { return };
        if self.engine.session_serial() != pending.document {
            return;
        }
        let _language = localization::enter(self.ui.language);
        self.ui.say(match outcome {
            Outcome::File { name, suggested_name } => {
                self.browser_save_suggestion = suggested_name.map(|name| (pending.document, name));
                self.engine.browser_file_written(pending.snapshot, name.clone());
                crate::localized_format!("Saved {name}", name = name)
            }
            Outcome::Downloaded(name) => crate::localized_format!(
                "Download of {name} started. Your browser doesn't say if it finished, so closing still asks.", name = name
            ),
            Outcome::Cancelled => crate::localized_format!("{name} was not saved.", name = pending.name),
            Outcome::Failed(error) => crate::localized_format!("Could not save {name}: {error}", name = pending.name, error = error),
        });
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use super::*;
    use crate::Services;
    use soundcraft_engine::Engine;

    #[test]
    fn browser_save_cancellation_keeps_edits_and_save_reuses_the_exact_picked_name() {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let submitted = sent.clone();
        let host = Services {
            browser_save: Some(Box::new(move |request| submitted.borrow_mut().push(request))),
            ..Services::default()
        };
        let mut app = SoundApp::new(Engine::default(), None, host);
        app.engine.session_mut().name = "Cancellation proof".into();
        app.run("session.save", json!({})).unwrap();
        assert!(app.browser_save_pending());
        assert!(app.has_unsaved_changes());
        assert_eq!(sent.borrow().len(), 1);
        app.finish_browser_save(Outcome::Cancelled);
        assert!(!app.browser_save_pending());
        assert!(app.engine.is_dirty() && app.has_unsaved_changes(), "a cancelled browser save must still warn");
        assert!(app.engine.path.is_none(), "the picker chose no file");

        let chosen = "Mix (1).scraftz";
        app.run("session.save_as", json!({"path": "Suggested.scraftz"})).unwrap();
        assert!(!sent.borrow()[1].reuse, "Save As must ask for a file");
        app.finish_browser_save(Outcome::File { name: chosen.into(), suggested_name: None });
        assert!(!app.has_unsaved_changes());
        app.engine.session_mut().name = "Later edit".into();
        app.run("session.save", json!({})).unwrap();
        let submitted = sent.borrow();
        assert!(submitted[2].reuse && !submitted[2].bytes.is_empty());
        assert_eq!(submitted[2].name, chosen, "Save must submit the exact name from the picker");
    }
}
