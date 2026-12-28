use super::args::McpArgs;
use super::edition_settings;
use super::error::CliError;
use soundcraft_automation::{Headless, mcp::Server};
use soundcraft_engine::Engine;
use soundcraft_engine::file_access::{self, AutomationRoots};
use std::io::Write;
use std::path::PathBuf;

/// Serve headless by default. No setting discovers an open window or authorizes a launcher link.
pub(crate) fn mcp(args: &McpArgs, err: &mut dyn Write) -> Result<(), CliError> {
    let read: Vec<_> = args.automation.automation_read_root.iter().map(PathBuf::as_path).collect();
    let write: Vec<_> = args.automation.automation_write_root.iter().map(PathBuf::as_path).collect();
    // Validate every folder before opening stdio: a bad root must not fall back to unconfined MCP.
    let roots = AutomationRoots::new(&read, &write)?;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let served = if let Some(target) = &args.connect {
        outln!(err, "{}: --connect is deprecated upstream; Aha Overtone does not discover open windows automatically", env!("AHA_CLI_COMMAND"));
        let mut server = Server::new(edition_settings::explicit_client(target, None)?);
        server.serve(stdin.lock(), stdout.lock())
    } else {
        // `--demo` is the operator's own choice, made before the roots come into force.
        let mut engine = if args.demo { soundcraft_engine::demo::demo_engine() } else { Engine::default() };
        if let Some(roots) = &roots {
            // Includes worker threads and profile-backed marks, not only commands on this thread.
            file_access::confine_process(roots.clone());
            outln!(err, "{}: files confined: {}", env!("AHA_CLI_COMMAND"), roots.describe());
        }
        if let Some(dir) = edition_settings::selected_profile()? {
            engine.set_settings_dir(&dir);
        }
        let mut server = Server::new(Headless::new(engine).with_automation_roots(roots));
        server.serve(stdin.lock(), stdout.lock())
    };
    served.map_err(CliError::Serve)
}
