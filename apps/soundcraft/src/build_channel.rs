//! The build-time nightly identity shared by the build script and its pure regression tests.
pub fn is_nightly_version(version: &str) -> bool {
    let Some((base, suffix)) = version.split_once("-nightly.") else { return false };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let base: Vec<_> = base.split('.').collect();
    let parts: Vec<_> = suffix.split('.').collect();
    base.len() == 3
        && base.iter().all(|s| digits(s))
        && parts.len() == 4
        && parts[0].len() == 8
        && digits(parts[0])
        && digits(parts[1])
        && digits(parts[2])
        && parts[3].strip_prefix('g').is_some_and(|sha| sha.len() == 12 && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// The Nightly feed version, from the variables a build may set it in. The app's and the command-line
/// tool's build scripts both call this, so they cannot report different versions. An empty variable
/// counts as unset; when more than one is set, they must match.
pub fn nightly_feed(inputs: [(&str, Result<String, std::env::VarError>); 2]) -> Result<String, String> {
    const FORMAT: &str = "X.Y.Z-nightly.YYYYMMDD.<run>.<attempt>.g<sha12>";
    let names = inputs.each_ref().map(|(name, _)| *name).join(" or ");
    let mut selected: Option<(&str, String)> = None;
    for (name, value) in inputs {
        match value {
            Err(std::env::VarError::NotPresent) => {}
            Ok(v) if v.is_empty() => {}
            Ok(v) if is_nightly_version(&v) => {
                match &selected {
                    Some((first, other)) if *other != v => {
                        return Err(format!("{first} and {name} hold different Nightly versions; when both are set they must match"));
                    }
                    _ => selected = Some((name, v)),
                }
            }
            _ => return Err(format!("{name} is not a Nightly feed version (expected {FORMAT})")),
        }
    }
    selected.map(|(_, v)| v).ok_or_else(|| format!("nightly-v1 requires {names} (expected {FORMAT})"))
}

pub fn windows_icon_path(nightly: bool) -> &'static str {
    if nightly { "../../assets/app-icon/soundcraft-nightly.ico" } else { "../../assets/app-icon/soundcraft.ico" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_and_command_line_tool_require_one_unambiguous_nightly_version() {
        use std::env::VarError;
        let a = "0.24.1-nightly.20261124.17.1.gabcdef012345";
        let b = "0.24.1-nightly.20261124.17.2.gabcdef012345";
        let feed = |x, y| nightly_feed([("FIRST", x), ("SECOND", y)]);
        let value = |v: &str| Ok(v.to_owned());
        let absent = || Err(VarError::NotPresent);
        for (x, y) in [(value(a), absent()), (absent(), value(a)), (value(a), value(a)), (value(""), value(a))] {
            assert_eq!(feed(x, y).as_deref(), Ok(a));
        }
        // Each refusal names the variable to fix, and a wrong value also gets the expected format.
        for (x, y, named) in [
            (value(a), value(b), &["FIRST", "SECOND", "must match"][..]),
            (value(b), value(a), &["FIRST", "SECOND", "must match"][..]),
            (value(a), value("0.24.1"), &["SECOND", "X.Y.Z-nightly."][..]),
            (value("0.24.1"), value(a), &["FIRST", "X.Y.Z-nightly."][..]),
            (value(a), Err(VarError::NotUnicode("bad".into())), &["SECOND", "X.Y.Z-nightly."][..]),
            (absent(), value(""), &["FIRST or SECOND", "X.Y.Z-nightly."][..]),
        ] {
            let error = feed(x, y).unwrap_err();
            for text in named {
                assert!(error.contains(text), "{error}");
            }
        }
    }

    #[test]
    fn windows_resource_uses_the_flavor_specific_icon_without_changing_stable() {
        assert_eq!(windows_icon_path(false), "../../assets/app-icon/soundcraft.ico");
        assert_eq!(windows_icon_path(true), "../../assets/app-icon/soundcraft-nightly.ico");
    }

    #[test]
    fn explicit_feed_identity_is_required_for_a_nightly_build() {
        assert!(is_nightly_version("0.20.1-nightly.20261124.17.1.gabcdef012345"));
        for invalid in [
            "",
            "0.20.1",
            "0.20.1-nightly",
            "0.20.1-nightly.20261124",
            "0.20.1-nightly.20261124.17.1.gABCDEF012345",
            "0.20.1-nightly.20261124.17.1.gabcdef012345\n",
        ] {
            assert!(!is_nightly_version(invalid), "{invalid:?}");
        }
    }
    #[test]
    fn version_cannot_inject_a_path_or_an_extra_build_directive() {
        for invalid in [
            "../0.20.1-nightly.20261124.1.1.gabcdef012345",
            "0.20.1-nightly.20261124.1.1.gabcdef012345/other",
            "0.20.1-nightly.20261124.1.1.gabcdef012345\ncargo:rustc-cfg=other",
        ] {
            assert!(!is_nightly_version(invalid));
        }
    }
}
