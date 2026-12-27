//! The browser shell: the eframe web runner around [`SoundApp`].

use soundcraft_engine::{Engine, io};
use crate::browser_write_queue::{self, Destination, DownloadBaseline, Error, Intent, Request, SaveMode};
use soundcraft_ui_egui::browser_save::{Outcome, Request as SaveRequest};
use soundcraft_ui_egui::dialogs::Dialog;
use soundcraft_ui_egui::localization::{self, Language};
use soundcraft_ui_egui::localized_format;
use soundcraft_ui_egui::sampler_window::SampleRead;
use soundcraft_ui_egui::{Services, SoundApp};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::JsCast as _;

const CANVAS_ID: &str = "soundcraft_canvas";
const LOADING_ID: &str = "soundcraft_loading";

/// The language the browser asks for, for text shown before or outside a running app.
fn browser_language() -> Language {
    web_sys::window().and_then(|w| w.navigator().language()).and_then(|tag| Language::parse(&tag)).unwrap_or_default()
}

pub fn start() {
    if !crate::aha_handoff::accepts_page() {
        crate::aha_handoff::started(false);
        return;
    }
    eframe::WebLogger::init(log::LevelFilter::Info).ok();
    io::set_deliver(download);
    wasm_bindgen_futures::spawn_local(async {
        let _language = localization::enter(browser_language());
        if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(LOADING_ID)) {
            el.set_text_content(Some(localization::text("Loading Aha Overtone…")));
        }
        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            log::error!("no document");
            crate::aha_handoff::started(false);
            return;
        };
        let Some(canvas) = document.get_element_by_id(CANVAS_ID).and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok()) else {
            log::error!("missing <canvas id=\"{CANVAS_ID}\">");
            crate::aha_handoff::started(false);
            return;
        };
        let mut options = eframe::WebOptions::default();
        if query().contains("webgl")
            && let eframe::egui_wgpu::WgpuSetup::CreateNew(create) = &mut options.wgpu_options.wgpu_setup
        {
            create.instance_descriptor.backends = eframe::wgpu::Backends::GL;
        }
        let result = eframe::WebRunner::new()
            .start(
                canvas,
                options,
                Box::new(move |cc| {
                    if let Some(rs) = &cc.wgpu_render_state {
                        log::info!("soundcraft-web: wgpu backend {:?}", rs.adapter.get_info().backend);
                    }
                    soundcraft_ui_egui::framework::install_headless(&cc.egui_ctx);
                    let engine = if query().contains("empty") { Engine::default() } else { soundcraft_engine::demo::demo_engine() };
                    let player = soundcraft_playback::Player::new(Arc::new(engine.session().clone()));
                    let saves = Rc::new(RefCell::new(Vec::new()));
                    let done = saves.clone();
                    let ctx = cc.egui_ctx.clone();
                    let services = Services {
                        browser_save: Some(Box::new(move |request| save_file(request, done.clone(), ctx.clone()))),
                        ..Services::default()
                    };
                    let app = SoundApp::new(engine, Some(player), services).with_control(crate::api::install(cc.egui_ctx.clone()));
                    Ok(Box::new(WebShell { app, inbox: Rc::default(), samples: Rc::default(), saves }))
                }),
            )
            .await;
        crate::aha_handoff::started(result.is_ok());
        if let Some(el) = document.get_element_by_id(LOADING_ID) {
            match result {
                Ok(()) => el.remove(),
                Err(e) => el.set_text_content(Some(&format!(
                    "{} {}",
                    localized_format!("Aha Overtone failed to start: {}", format!("{e:?}")),
                    localization::text("A browser with WebGPU or WebGL2 is required.")
                ))),
            }
        }
    });
}

fn query() -> String {
    web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default()
}

/// What a file read from the browser is for.
#[derive(Debug, Clone, Copy)]
enum Purpose {
    Session,
    Audio,
    Midi,
}

const SESSION_EXTS: &[&str] = &[io::BUNDLE_EXTENSION, soundcraft_model::SESSION_EXTENSION];
const MIDI_EXTS: &[&str] = &["mid", "midi", "smf"];

impl Purpose {
    /// A dropped file goes where its extension says: sessions open, MIDI and audio import.
    fn of(name: &str) -> Self {
        let ext = name.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
        if SESSION_EXTS.contains(&ext.as_str()) {
            Self::Session
        } else if MIDI_EXTS.contains(&ext.as_str()) {
            Self::Midi
        } else {
            Self::Audio
        }
    }

    /// The command whose path prompt this replaces in the browser.
    fn for_command(cmd: &str) -> Option<Self> {
        match cmd {
            "session.open" => Some(Self::Session),
            "file.import_audio" => Some(Self::Audio),
            "file.import_midi" => Some(Self::Midi),
            _ => None,
        }
    }

    fn filter(self) -> (String, Vec<&'static str>) {
        match self {
            Self::Session => (localization::text("Aha Overtone Session").to_owned(), SESSION_EXTS.to_vec()),
            Self::Audio => (localization::text("Audio").to_owned(), craft_audio::DECODE_EXTENSIONS.to_vec()),
            Self::Midi => (localization::text("MIDI").to_owned(), MIDI_EXTS.to_vec()),
        }
    }
}

/// Files picked or dropped, read asynchronously (browsers can only read files that way) and
/// handled on the next frame. The browser has no paths: files travel as bytes.
type Inbox = Rc<RefCell<Vec<(Purpose, String, Vec<u8>)>>>;

/// Audio dropped on an instrument track or a Sampler window, its bytes read, waiting for the
/// next frame to load into that track's sampler.
type SampleInbox = Rc<RefCell<Vec<(SampleRead, Result<Vec<u8>, String>)>>>;

struct WebShell {
    app: SoundApp,
    inbox: Inbox,
    samples: SampleInbox,
    saves: Rc<RefCell<Vec<Outcome>>>,
}

fn has_save_dialog() -> bool {
    web_sys::window().and_then(|window| js_sys::Reflect::get(&window, &"showSaveFilePicker".into()).ok())
        .is_some_and(|value| value.is_function())
}

fn save_file(save: SaveRequest, done: Rc<RefCell<Vec<Outcome>>>, ctx: egui::Context) {
    craft_quit::web::hold_leave(true);
    let request = Request {
        ticket: (),
        intent: Intent::Save {
            document: save.document,
            mode: if save.reuse { SaveMode::Save } else { SaveMode::SaveAs },
            download_baseline: DownloadBaseline::KeepLastFile,
        },
        destination: Destination::Pick,
        name: save.name,
        kind: localization::text("Aha Overtone Session").into(),
        bytes: save.bytes,
    };
    browser_write_queue::submit(request, download, move |(), result| {
        use browser_write_queue::Outcome as Saved;
        // Overtone has one open session; any displaced owner is an already closed session.
        let result = match result {
            Saved::File { name, suggested_name, .. } => Outcome::File { name, suggested_name },
            Saved::Downloaded(name) => Outcome::Downloaded(name),
            Saved::Cancelled => Outcome::Cancelled,
            Saved::Failed(error) => Outcome::Failed(match error {
                Error::IdentityUnknown => localization::text("The browser could not verify which file was chosen.").into(),
                Error::FileChanged => localization::text("The document's file changed. Please save again.").into(),
                Error::Browser(reason) => reason,
            }),
        };
        done.borrow_mut().push(result);
        ctx.request_repaint();
    });
}

impl WebShell {
    /// Where the browser can pick a save destination, use it instead of the app's name prompt.
    fn take_save_prompt(&mut self) {
        if let Some(Dialog::PathPrompt { cmd, path, .. }) = &self.app.dialogs.open
            && cmd == "session.save_as" && has_save_dialog()
        {
            let path = path.clone();
            self.app.dialogs.open = None;
            if self.app.run("session.save_as", serde_json::json!({"path": path})).is_err() {
                soundcraft_ui_egui::dialogs::finish_browser_save(&mut self.app, false);
            }
        }
    }

    /// File > Open Session… / Import > Audio… / MIDI… would show a text box for a path, which the
    /// browser can't read (#63, #64). Show the browser's file picker instead.
    fn take_path_prompt(&mut self, ctx: &egui::Context) {
        let purpose = match &self.app.dialogs.open {
            Some(Dialog::PathPrompt { cmd, .. }) => Purpose::for_command(cmd),
            _ => None,
        };
        let Some(purpose) = purpose else { return };
        self.app.dialogs.open = None;
        let (inbox, ctx) = (self.inbox.clone(), ctx.clone());
        let (label, exts) = {
            let _language = localization::enter(self.app.ui.language);
            purpose.filter()
        };
        wasm_bindgen_futures::spawn_local(async move {
            let Some(file) = rfd::AsyncFileDialog::new().add_filter(&label, &exts).pick_file().await else { return };
            let bytes = file.read().await;
            inbox.borrow_mut().push((purpose, file.file_name(), bytes));
            ctx.request_repaint();
        });
    }

    /// Read files dropped on the browser window asynchronously: audio for an instrument track or a Sampler goes to
    /// that sampler, while other drops are classified by extension and handled on a later frame.
    fn take_drops(&mut self, ctx: &egui::Context) {
        // In the browser a dropped file's `path()` is only its name: read its bytes instead.
        // Audio dropped on an instrument track or a Sampler window goes to its sampler instead.
        let dropped = self.app.take_dropped_files();
        for read in self.app.take_sample_reads() {
            let (samples, ctx) = (self.samples.clone(), ctx.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let bytes = read.file.bytes_async().await;
                samples.borrow_mut().push((read, bytes));
                ctx.request_repaint();
            });
        }
        for f in dropped {
            let name = f.path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Audio.wav".into());
            let (inbox, ctx) = (self.inbox.clone(), ctx.clone());
            wasm_bindgen_futures::spawn_local(async move {
                match f.bytes_async().await {
                    Ok(bytes) => {
                        inbox.borrow_mut().push((Purpose::of(&name), name, bytes));
                        ctx.request_repaint();
                    }
                    Err(e) => log::error!("couldn't read dropped file {name}: {e}"),
                }
            });
        }
    }

    fn handle(&mut self, purpose: Purpose, name: String, bytes: Vec<u8>) {
        let _language = localization::enter(self.app.ui.language);
        let e = &mut self.app.engine;
        let at = e.session().edit.selection.start.max(0);
        let result = match purpose {
            // Asks first when the open session has changes: the bytes wait for the answer.
            Purpose::Session => return soundcraft_ui_egui::dialogs::open_session_bytes(&mut self.app, name, bytes),
            // Imports are edits: one undo step each, like the import commands.
            Purpose::Audio => {
                let before = e.session_arc();
                io::import_audio_bytes(e, &name, &bytes, None, None, at).map(|_| {
                    e.push_undo(localization::text("Import Audio"), before);
                    localized_format!("Imported {name}", name = name)
                })
            }
            Purpose::Midi => {
                let before = e.session_arc();
                io::import_midi_bytes(e, &bytes, at, true).map(|_| {
                    e.push_undo(localization::text("Import MIDI"), before);
                    localized_format!("Imported {name}", name = name)
                })
            }
        };
        self.app.ui.status = result.unwrap_or_else(|err| err.to_string());
    }
}

impl WebShell {
    fn update_leave_warning(&self) {
        craft_quit::web::hold_leave(self.app.has_unsaved_changes());
    }
}

impl eframe::App for WebShell {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.take_drops(ctx);
        let finished = std::mem::take(&mut *self.saves.borrow_mut());
        for outcome in finished {
            self.app.finish_browser_save(outcome);
        }
        self.take_path_prompt(ctx);
        let pending = std::mem::take(&mut *self.inbox.borrow_mut());
        for (purpose, name, bytes) in pending {
            self.handle(purpose, name, bytes);
        }
        let samples = std::mem::take(&mut *self.samples.borrow_mut());
        for (read, bytes) in samples {
            self.app.load_sample_bytes(&read, bytes);
        }
        self.app.logic(ctx);
        self.take_save_prompt();
        // A prompt opened during this frame becomes a picker on the next one.
        self.take_path_prompt(ctx);
        self.app.close_path(ctx);
        self.update_leave_warning();
    }

    /// Forward raw input to the shared app hook so scripted gestures and host-key protection behave like the desktop
    /// shell.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.app.raw_input_hook(ctx, raw);
        self.app.before_input(ctx, raw);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.ui(ui);
        self.take_save_prompt();
        crate::aha_handoff::after_editor(ui);
        // Visible edits can change the leave decision after logic.
        self.update_leave_warning();
    }
}

/// Hand a saved or exported file to the person as a download named `name` (the engine's delivery
/// hook on the web).
fn download(name: &str, bytes: &[u8]) -> Result<(), String> {
    let _language = localization::enter(browser_language());
    let js = |e: wasm_bindgen::JsValue| localized_format!("Download failed: {}", format!("{e:?}"));
    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let opts = web_sys::BlobPropertyBag::new();
    let ext = name.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase());
    opts.set_type(match ext.as_deref() {
        Some("scraftz") => "application/zip",
        Some("mid" | "midi") => "audio/midi",
        Some("svg") => "image/svg+xml",
        Some("txt") => "text/plain",
        Some("json" | "scraft") => "application/json",
        Some("musicxml") => "application/vnd.recordare.musicxml+xml",
        ext => ext.and_then(craft_audio::encode_format_for).map_or("application/octet-stream", craft_audio::EncodeFormat::mime_type),
    });
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).map_err(js)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js)?;
    let a: web_sys::HtmlAnchorElement = document.create_element("a").map_err(js)?.dyn_into().map_err(|_| "not an anchor")?;
    a.set_href(&url);
    a.set_download(name);
    a.style().set_property("display", "none").map_err(js)?;
    document.body().ok_or("no body")?.append_child(&a).map_err(js)?;
    a.click();
    a.remove();
    // Revoke after the click was dispatched; the download keeps its own reference.
    let revoke = wasm_bindgen::closure::Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    window.set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 10_000).map_err(js)?;
    Ok(())
}
