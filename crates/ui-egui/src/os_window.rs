//! The app id every SoundCraft OS window carries: the main window (`main.rs`), the runtime's
//! windows (`InstallSpec::app_id`) and the extra windows built with [`builder`], so docks show
//! the SoundCraft icon on them and Wayland compositors' window rules can match them (Hyprland's
//! `class:`, #6697). Without one the app id is empty.

/// Matches the `.desktop` file and hicolor icon name, so Wayland docks pick up the icon.
pub const APP_ID: &str = "com.ahaos.studio.overtone";

/// Immutable startup identity. The desktop selects it before any UI/runtime service is created.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchIdentity {
    Stable,
    NightlyV1,
}

static IDENTITY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn select_identity(identity: LaunchIdentity) -> Result<(), String> {
    let value = match identity {
        LaunchIdentity::Stable => 1,
        LaunchIdentity::NightlyV1 => 2,
    };
    IDENTITY
        .compare_exchange(0, value, std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire)
        .map(|_| ())
        .map_err(|_| "the window launch identity was already selected".into())
}

pub fn identity() -> LaunchIdentity {
    if IDENTITY.load(std::sync::atomic::Ordering::Acquire) == 2 { LaunchIdentity::NightlyV1 } else { LaunchIdentity::Stable }
}

pub const fn id_for(identity: LaunchIdentity) -> &'static str {
    match identity {
        LaunchIdentity::Stable => APP_ID,
        LaunchIdentity::NightlyV1 => "com.ahaos.studio.overtone.nightly",
    }
}

pub fn app_id() -> &'static str {
    id_for(identity())
}

pub const fn name_for(identity: LaunchIdentity) -> &'static str {
    match identity {
        LaunchIdentity::Stable => "Aha Overtone",
        LaunchIdentity::NightlyV1 => "Aha Overtone Nightly",
    }
}

pub const fn stable_services_for(_identity: LaunchIdentity) -> bool {
    // Upstream update/control/agent services are unavailable in both Aha channels.
    false
}

pub fn stable_services_allowed() -> bool {
    stable_services_for(identity())
}

/// A builder for an extra OS window, carrying [`APP_ID`].
pub fn builder() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default().with_app_id(app_id())
}

#[cfg(test)]
mod tests {
    #[test]
    fn extra_windows_carry_the_app_id() {
        assert_eq!(super::builder().app_id.as_deref(), Some("com.ahaos.studio.overtone"));
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    #[test]
    fn nightly_identity_is_distinct_and_never_enables_stable_services() {
        assert_eq!(id_for(LaunchIdentity::Stable), APP_ID);
        assert_ne!(id_for(LaunchIdentity::NightlyV1), APP_ID);
        assert!(!stable_services_for(LaunchIdentity::Stable));
        assert!(!stable_services_for(LaunchIdentity::NightlyV1));
    }
}

#[cfg(test)]
#[test]
fn studio_channel_names_are_exact() {
    assert_eq!(name_for(LaunchIdentity::Stable), "Aha Overtone");
    assert_eq!(name_for(LaunchIdentity::NightlyV1), "Aha Overtone Nightly");
}

#[test]
fn studio_window_and_bundle_ids_match_the_edition() {
    assert_eq!(id_for(LaunchIdentity::Stable), "com.ahaos.studio.overtone");
    assert_eq!(id_for(LaunchIdentity::NightlyV1), "com.ahaos.studio.overtone.nightly");
    assert_eq!(name_for(LaunchIdentity::Stable), "Aha Overtone");
    assert_eq!(name_for(LaunchIdentity::NightlyV1), "Aha Overtone Nightly");
}
