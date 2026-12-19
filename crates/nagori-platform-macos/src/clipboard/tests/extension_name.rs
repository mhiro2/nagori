use std::fs;
use std::path::{Path, PathBuf};

use super::super::extension_name::{
    CHROMIUM_BROWSERS, ExtensionOrigin, chromium_browser, extension_display_name, is_extension_id,
    name_from_browser_data, parse_version,
};

const ID: &str = "cjpalhdlnbpafiamejdnhcphjbkeiagm";

/// Install a fake extension `id` at `<root>/<profile>/Extensions/<id>/<version>`
/// with `manifest` and, when given, `_locales/<locale>/messages.json`.
fn install(
    root: &Path,
    profile: &str,
    version: &str,
    manifest: &str,
    messages: Option<(&str, &str)>,
) -> PathBuf {
    let dir = root.join(profile).join("Extensions").join(ID).join(version);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("manifest.json"), manifest).unwrap();
    if let Some((locale, body)) = messages {
        let locale_dir = dir.join("_locales").join(locale);
        fs::create_dir_all(&locale_dir).unwrap();
        fs::write(locale_dir.join("messages.json"), body).unwrap();
    }
    dir
}

#[test]
fn only_extension_shaped_ids_are_looked_up() {
    assert!(is_extension_id(ID));
    assert!(!is_extension_id(&ID[..31]));
    assert!(!is_extension_id(&format!("{}z", &ID[..31])));
    assert!(!is_extension_id("../../../../etc/passwd/aaaaaaaaaaa"));
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(name_from_browser_data(tmp.path(), "../x"), None);
}

#[tokio::test]
async fn a_known_password_manager_is_named_without_a_lookup() {
    let origin = |id: &str| ExtensionOrigin {
        browser: &CHROMIUM_BROWSERS[0],
        extension_id: id.to_owned(),
    };
    assert_eq!(
        extension_display_name(origin("nngceckbapebfimnlniiiahkandclblb"))
            .await
            .as_deref(),
        Some("Bitwarden")
    );
    assert_eq!(extension_display_name(origin("not-an-id")).await, None);
}

#[test]
fn only_known_chromium_browsers_name_extensions() {
    assert_eq!(
        chromium_browser("com.google.Chrome").map(|b| b.data_dir),
        Some("Google/Chrome")
    );
    assert_eq!(
        chromium_browser("COM.BRAVE.BROWSER").map(|b| b.data_dir),
        Some("BraveSoftware/Brave-Browser")
    );
    assert_eq!(chromium_browser("com.apple.Safari"), None);
}

#[test]
fn the_manifest_name_of_the_newest_installed_version_is_used() {
    let tmp = tempfile::tempdir().unwrap();
    install(
        tmp.path(),
        "Default",
        "1.9.0_0",
        r#"{"name": "Old Name"}"#,
        None,
    );
    install(
        tmp.path(),
        "Default",
        "1.10.2_0",
        "\u{feff}{\"name\": \"  New\\u0007 Name \"}",
        None,
    );
    // Not a version directory.
    fs::create_dir_all(tmp.path().join("Default/Extensions").join(ID).join("Temp")).unwrap();
    assert_eq!(
        name_from_browser_data(tmp.path(), ID).as_deref(),
        Some("New Name")
    );
}

#[test]
fn a_localized_name_comes_from_the_default_locale_messages() {
    let tmp = tempfile::tempdir().unwrap();
    install(
        tmp.path(),
        "Profile 2",
        "3.0_0",
        r#"{"name": "__MSG_extName__", "default_locale": "en_US"}"#,
        Some(("en_US", r#"{"EXTNAME": {"message": "Localized Clipper"}}"#)),
    );
    assert_eq!(
        name_from_browser_data(tmp.path(), ID).as_deref(),
        Some("Localized Clipper")
    );
}

#[test]
fn unusable_manifests_name_nothing() {
    let cases = [
        // No default locale, or one that would leave `_locales`.
        r#"{"name": "__MSG_extName__"}"#,
        r#"{"name": "__MSG_extName__", "default_locale": "../.."}"#,
        // Blank, wrong type, malformed.
        r#"{"name": "   "}"#,
        r#"{"name": 7}"#,
        "{",
    ];
    for manifest in cases {
        let tmp = tempfile::tempdir().unwrap();
        install(tmp.path(), "Default", "1.0_0", manifest, None);
        assert_eq!(name_from_browser_data(tmp.path(), ID), None, "{manifest}");
    }
}

#[test]
fn a_long_name_is_capped() {
    let tmp = tempfile::tempdir().unwrap();
    install(
        tmp.path(),
        "Default",
        "1.0_0",
        &format!(r#"{{"name": "{}"}}"#, "x".repeat(500)),
        None,
    );
    let name = name_from_browser_data(tmp.path(), ID).unwrap();
    assert_eq!(name.chars().count(), 64);
}

#[test]
fn links_and_oversized_files_are_not_followed_or_read() {
    use std::os::unix::fs::symlink;

    // A profile that is a link to somewhere else.
    let elsewhere = tempfile::tempdir().unwrap();
    install(
        elsewhere.path(),
        "Default",
        "1.0_0",
        r#"{"name": "Elsewhere"}"#,
        None,
    );
    let root = tempfile::tempdir().unwrap();
    symlink(
        elsewhere.path().join("Default"),
        root.path().join("Default"),
    )
    .unwrap();
    assert_eq!(name_from_browser_data(root.path(), ID), None);

    // A manifest that is a link.
    let root = tempfile::tempdir().unwrap();
    let dir = install(root.path(), "Default", "1.0_0", "{}", None);
    fs::remove_file(dir.join("manifest.json")).unwrap();
    let target = elsewhere
        .path()
        .join("Default/Extensions")
        .join(ID)
        .join("1.0_0/manifest.json");
    symlink(target, dir.join("manifest.json")).unwrap();
    assert_eq!(name_from_browser_data(root.path(), ID), None);

    // A manifest over the size cap.
    let root = tempfile::tempdir().unwrap();
    let padding = " ".repeat(1024 * 1024);
    install(
        root.path(),
        "Default",
        "1.0_0",
        &format!(r#"{{"name": "Big"}}{padding}"#),
        None,
    );
    assert_eq!(name_from_browser_data(root.path(), ID), None);
}

#[test]
fn versions_compare_by_number_then_install_counter() {
    assert_eq!(parse_version("1.2.3_0"), Some((vec![1, 2, 3], 0)));
    assert_eq!(parse_version("1.0.0_1"), Some((vec![1], 1)));
    assert!(parse_version("1.2.1_0") > parse_version("1.2_2"));
    assert!(parse_version("1.10_0") > parse_version("1.9_5"));
    // `1.2` and `1.2.0` are the same version: the install counter decides.
    assert!(parse_version("1.2_3") > parse_version("1.2.0_0"));
    assert_eq!(parse_version("1.2.3"), None);
    assert_eq!(parse_version("Temp"), None);
}

#[test]
fn the_newest_install_across_profiles_names_the_extension() {
    let tmp = tempfile::tempdir().unwrap();
    install(tmp.path(), "Default", "1.0_0", r#"{"name": "Old"}"#, None);
    install(tmp.path(), "Profile 1", "2.0_0", r#"{"name": "New"}"#, None);
    install(
        tmp.path(),
        "Profile 2",
        "1.5_0",
        r#"{"name": "Middle"}"#,
        None,
    );
    assert_eq!(
        name_from_browser_data(tmp.path(), ID).as_deref(),
        Some("New")
    );
}
