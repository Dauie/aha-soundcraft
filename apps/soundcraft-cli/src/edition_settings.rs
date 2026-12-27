//! Headless settings and explicit app connections use Aha Overtone's edition profile only.
use crate::error::CliError;
use soundcraft_automation::{ControlTarget, Remote, control_token};
use std::path::PathBuf;

#[path = "../../soundcraft/src/studio_profile/publication.rs"]
mod publication;

fn default_profile(id: &str) -> Result<Option<PathBuf>, CliError> {
    let Some(path) = publication::platform(id)
        .filter(|path| soundcraft_engine::file_access::check_read(path).is_ok() && path.exists())
    else {
        return Ok(None);
    };
    publication::select(&path, id, false).map_err(|cause| CliError::File {
        path: path.clone(),
        source: std::io::Error::other(cause.reason()),
    })?;
    Ok(Some(path))
}

/// A headless run can select its own folder but does not create a desktop profile.
pub(crate) fn selected_profile() -> Result<Option<PathBuf>, CliError> {
    if std::env::var_os("SOUNDCRAFT_NO_PREFS")
        .is_some_and(|v| matches!(v.to_string_lossy().trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
    {
        return Ok(None);
    }
    if let Some(dir) = std::env::var_os("AHA_OVERTONE_CONFIG_DIR") {
        return Ok((!dir.is_empty()).then(|| PathBuf::from(dir)));
    }
    let id = if env!("AHA_CLI_CHANNEL") == "nightly" { publication::NIGHTLY } else { publication::STABLE };
    default_profile(id)
}

/// Explicit clients connect to the Stable control server, never discover a launcher or agent link.
pub(crate) fn explicit_client(target: &ControlTarget, named: Option<PathBuf>) -> Result<Remote, CliError> {
    let named = named.or_else(|| std::env::var_os(control_token::TOKEN_FILE_VAR).filter(|v| !v.is_empty()).map(PathBuf::from));
    let profile = if named.is_none() { default_profile(publication::STABLE)? } else { None };
    Ok(Remote::control(target, named).with_control_profile(profile))
}
