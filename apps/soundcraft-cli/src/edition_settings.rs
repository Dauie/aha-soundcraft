//! Local and headless settings, and explicit app connections, use Aha Overtone's profile only.
use crate::error::CliError;
use soundcraft_automation::{ControlTarget, Remote, control_token};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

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

/// A headless or local run can explicitly name its own Aha settings folder. Only the desktop
/// publishes the default channel profile; the CLI checks an existing one without creating it.
pub(crate) fn selected_profile() -> Result<Option<PathBuf>, CliError> {
    choose_profile(|name| std::env::var_os(name), env!("AHA_CLI_CHANNEL"), default_profile)
}

fn choose_profile(
    get: impl Fn(&str) -> Option<OsString>,
    channel: &str,
    lookup: impl FnOnce(&str) -> Result<Option<PathBuf>, CliError>,
) -> Result<Option<PathBuf>, CliError> {
    if get("SOUNDCRAFT_NO_PREFS")
        .is_some_and(|v| matches!(v.to_string_lossy().trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
    {
        return Ok(None);
    }
    if let Some(dir) = get("AHA_OVERTONE_CONFIG_DIR") {
        return Ok((!dir.is_empty()).then(|| PathBuf::from(dir)));
    }
    lookup(if channel == "nightly" { publication::NIGHTLY } else { publication::STABLE })
}

/// Use the isolated CLI cache only inside this profile. An existing link or unexpected file at
/// one of the cache paths leaves the scanners in memory; do not adopt or repair it.
pub(crate) fn scan_cache(profile: &Path) -> Option<PathBuf> {
    let dir = profile.join("cli-plugin-scan");
    let allowed = |path: &Path, directory: bool| match std::fs::symlink_metadata(path) {
        Ok(m) => if directory { m.is_dir() } else { m.is_file() },
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    };
    (std::fs::symlink_metadata(profile).is_ok_and(|m| m.is_dir()) && allowed(&dir, true)
        && ["vst3.json", "clap.json"].iter().all(|file| allowed(&dir.join(file), false))).then_some(dir)
}

/// Explicit clients connect to the Stable control server, never discover a launcher or agent link.
pub(crate) fn explicit_client(target: &ControlTarget, named: Option<PathBuf>) -> Result<Remote, CliError> {
    let named = named.or_else(|| std::env::var_os(control_token::TOKEN_FILE_VAR).filter(|v| !v.is_empty()).map(PathBuf::from));
    let profile = if named.is_none() { default_profile(publication::STABLE)? } else { None };
    Ok(Remote::control(target, named).with_control_profile(profile))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_selection_respects_no_prefs_and_keeps_nightly_separate() -> Result<(), CliError> {
        let get = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| {
            pairs.iter().find_map(|(key, val)| (*key == name).then(|| OsString::from(*val)))
        };
        let stable = PathBuf::from("stable-profile");
        let valid = |id: &str| Ok((id == publication::STABLE).then(|| stable.clone()));
        assert_eq!(choose_profile(get(&[]), "stable", valid)?, Some(stable.clone()));
        assert_eq!(choose_profile(get(&[("SOUNDCRAFT_NO_PREFS", "0")]), "stable", valid)?, Some(stable.clone()));
        let no_lookup = |_: &str| -> Result<Option<PathBuf>, CliError> {
            panic!("must not look up a default when preferences are off or a folder was selected")
        };
        assert_eq!(choose_profile(get(&[("SOUNDCRAFT_NO_PREFS", "1"), ("AHA_OVERTONE_CONFIG_DIR", "named")]), "stable", no_lookup)?, None);
        assert_eq!(choose_profile(get(&[("AHA_OVERTONE_CONFIG_DIR", "")]), "stable", no_lookup)?, None);
        assert_eq!(choose_profile(get(&[("AHA_OVERTONE_CONFIG_DIR", "named")]), "nightly", no_lookup)?, Some(PathBuf::from("named")));
        assert_eq!(choose_profile(get(&[("SOUNDCRAFT_CONFIG_DIR", "original")]), "stable", valid)?, Some(stable.clone()));
        assert_eq!(choose_profile(get(&[]), "nightly", valid)?, None, "a missing Nightly profile must not fall back to Stable");
        assert_eq!(choose_profile(get(&[]), "nightly", |id| {
            assert_eq!(id, publication::NIGHTLY);
            Ok(Some(PathBuf::from("nightly-profile")))
        })?, Some(PathBuf::from("nightly-profile")));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn plugin_scan_caches_do_not_follow_outside_links() -> std::io::Result<()> {
        use std::fs;
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("aha-overtone-cli-scan-path-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let (profile, outside) = (dir.join("profile"), dir.join("outside"));
        fs::create_dir(&profile)?;
        fs::create_dir(&outside)?;
        let cache = profile.join("cli-plugin-scan");
        assert_eq!(scan_cache(&profile), Some(cache.clone()));
        assert!(!cache.exists(), "profile resolution does not create a cache");
        symlink(&outside, &cache)?;
        assert_eq!(scan_cache(&profile), None);
        fs::remove_file(&cache)?;
        fs::create_dir(&cache)?;
        symlink(outside.join("catalog.json"), cache.join("clap.json"))?;
        assert_eq!(scan_cache(&profile), None);
        assert_eq!(fs::read_dir(&outside)?.count(), 0);
        fs::remove_dir_all(dir)
    }
}
