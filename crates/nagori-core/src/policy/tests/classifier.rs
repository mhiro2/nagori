use crate::EntryFactory;

use super::super::*;

#[test]
fn classifies_github_token_as_secret() {
    let entry = EntryFactory::from_text("token = ghp_abcdefghijklmnopqrstuvwxyz123456");
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    let result = classifier.classify(&entry);
    assert_eq!(result.sensitivity, Sensitivity::Secret);
}

#[test]
fn classifier_detects_secret_inside_alternative_representation() {
    // Capturing alternative representations widens what reaches storage:
    // a snapshot's HTML / RTF alternatives land in entry_representations
    // alongside the primary.
    // If the classifier only inspected the primary's plain projection,
    // a secret hiding inside the HTML alternative would slip through
    // as Public and persist unredacted. Cover both the detection (must
    // be flagged Secret) and the downstream guarantee that the daemon
    // can then scrub alternatives by checking entry.sensitivity.
    use crate::{RepresentationDataRef, RepresentationRole, StoredClipboardRepresentation};

    let mut entry = EntryFactory::from_text("safe-looking note");
    entry.pending_representations = vec![
        StoredClipboardRepresentation {
            role: RepresentationRole::Primary,
            mime_type: "text/plain".to_owned(),
            ordinal: 0,
            data: RepresentationDataRef::InlineText("safe-looking note".to_owned()),
        },
        StoredClipboardRepresentation {
            role: RepresentationRole::Alternative,
            mime_type: "text/html".to_owned(),
            ordinal: 1,
            data: RepresentationDataRef::InlineText(
                "<p>token = ghp_abcdefghijklmnopqrstuvwxyz123456</p>".to_owned(),
            ),
        },
    ];

    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    let result = classifier.classify(&entry);
    assert_eq!(result.sensitivity, Sensitivity::Secret);
    assert!(
        result.reasons.contains(&SensitivityReason::ApiKeyPattern),
        "alternative-rep API key must surface in reasons: {:?}",
        result.reasons
    );
}

#[test]
fn classifier_detects_secret_inside_file_path_representation() {
    // A file-URL alternative whose path embeds an API-key-shaped token must
    // be scanned too. The primary FileList is covered via `plain_text`, but an
    // alternative `FilePaths` rep would otherwise reach storage unscanned.
    use crate::{RepresentationDataRef, RepresentationRole, StoredClipboardRepresentation};

    let mut entry = EntryFactory::from_text("safe-looking note");
    entry.pending_representations = vec![StoredClipboardRepresentation {
        role: RepresentationRole::Alternative,
        mime_type: "text/uri-list".to_owned(),
        ordinal: 1,
        data: RepresentationDataRef::FilePaths(vec![
            "/tmp/ghp_abcdefghijklmnopqrstuvwxyz123456".to_owned(),
        ]),
    }];

    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    let result = classifier.classify(&entry);
    assert_eq!(result.sensitivity, Sensitivity::Secret);
    assert!(
        result.reasons.contains(&SensitivityReason::ApiKeyPattern),
        "file-path alternative API key must surface in reasons: {:?}",
        result.reasons
    );
}

#[test]
fn oversized_gate_counts_markup_not_just_plain_text() {
    // A RichText clip with a tiny plain primary but a large HTML markup
    // (persisted in content_json) must trip the size gate — the gate sums the
    // distinct text-shaped payloads, not only `plain_text`.
    use crate::{ClipboardContent, RichTextContent, RichTextMarkup};

    let big_markup = format!("<p>{}</p>", "x".repeat(64));
    let content = ClipboardContent::RichText(RichTextContent {
        plain_text: "hi".to_owned(),
        markup: Some(big_markup),
        markup_kind: Some(RichTextMarkup::Html),
    });
    let entry = EntryFactory::from_content(content, None, None);
    let classifier = SensitivityClassifier::try_new(AppSettings::default())
        .unwrap()
        .with_max_entry_bytes(32);

    let result = classifier.classify(&entry);

    assert!(
        result.reasons.contains(&SensitivityReason::Oversized),
        "markup beyond the ceiling must trip Oversized: {:?}",
        result.reasons
    );
    assert_eq!(result.sensitivity, Sensitivity::Blocked);
}

#[test]
fn classifies_otp_as_blocked_whatever_the_secret_handling() {
    // A detected one-time code is never kept: it is Blocked like a denylist
    // match rather than handed to `apply_secret_handling`, where "store as
    // is" would keep the raw code on disk.
    for secret_handling in [
        SecretHandling::Block,
        SecretHandling::StoreRedacted,
        SecretHandling::StoreFull,
    ] {
        let entry = EntryFactory::from_text("123456");
        let classifier = SensitivityClassifier::try_new(AppSettings {
            secret_handling,
            ..AppSettings::default()
        })
        .unwrap();
        let result = classifier.classify(&entry);
        assert_eq!(result.sensitivity, Sensitivity::Blocked);
        assert!(result.redacted_preview.is_none());
    }
}

#[test]
fn otp_detection_off_leaves_digit_body_public() {
    // With `otp_detection` disabled, the digit-only heuristic is skipped, so
    // a 6–8 digit body classifies on its other signals only — here none, so
    // it stays Public with no reasons.
    let entry = EntryFactory::from_text("123456");
    let settings = AppSettings {
        otp_detection: false,
        ..AppSettings::default()
    };
    let classifier = SensitivityClassifier::try_new(settings).unwrap();
    let result = classifier.classify(&entry);
    assert_eq!(result.sensitivity, Sensitivity::Public);
    assert!(
        result.reasons.is_empty(),
        "no reasons expected with OTP detection off: {:?}",
        result.reasons,
    );
}

#[test]
fn classifies_password_manager_source_as_blocked() {
    // The default preset (`password_manager_preset_rules`) carries
    // the canonical 1Password bundle ID, so an entry tagged with
    // `com.agilebits.onepassword7` trips `SourceAppDenylist` and
    // ends up `Blocked`. The broad substring heuristic
    // (`PasswordManagerSource`) was removed when the toggle moved
    // onto the user-controllable preset — toggling it off must
    // actually disable the block.
    let mut entry = EntryFactory::from_text("safe-looking value");
    entry.metadata.source = Some(crate::SourceApp {
        bundle_id: Some("com.agilebits.onepassword7".to_owned()),
        name: Some("1Password 7".to_owned()),
        executable_path: None,
    });
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();

    let result = classifier.classify(&entry);

    assert_eq!(result.sensitivity, Sensitivity::Blocked);
    assert!(
        result
            .reasons
            .contains(&SensitivityReason::SourceAppDenylist)
    );
    assert!(result.redacted_preview.is_none());
}

#[test]
fn classifies_password_manager_source_as_public_when_preset_cleared() {
    // Regression: the legacy substring heuristic used to block
    // anything whose source contained "1password" / "bitwarden" /
    // "keepass" / "password" even when `app_denylist` was empty.
    // After the toggle migration, clearing the preset must
    // actually let the capture through — otherwise the UI toggle
    // is cosmetic.
    let mut entry = EntryFactory::from_text("safe-looking value");
    entry.metadata.source = Some(crate::SourceApp {
        bundle_id: Some("com.agilebits.onepassword7".to_owned()),
        name: Some("1Password 7".to_owned()),
        executable_path: None,
    });
    let mut settings = AppSettings::default();
    settings.app_denylist.clear();
    let classifier = SensitivityClassifier::try_new(settings).unwrap();

    let result = classifier.classify(&entry);

    assert_ne!(result.sensitivity, Sensitivity::Blocked);
    assert!(
        !result
            .reasons
            .contains(&SensitivityReason::SourceAppDenylist)
    );
}

#[test]
fn classifies_macos_bundle_id_typed_rule_as_blocked() {
    // Typed `SourceApp { MacosBundleId }` rules must match on
    // exact bundle_id (case-insensitive). The matcher must NOT
    // fall back to substring matching against name or
    // executable_path — that is what `Pattern` rules are for.
    use crate::settings::{AppDenyRule, RuleSource, SourceAppIdKind};

    let mut entry = EntryFactory::from_text("safe-looking value");
    entry.metadata.source = Some(crate::SourceApp {
        bundle_id: Some("com.example.target".to_owned()),
        name: Some("Other Name".to_owned()),
        executable_path: None,
    });
    let settings = AppSettings {
        app_denylist: vec![AppDenyRule::SourceApp {
            kind: SourceAppIdKind::MacosBundleId,
            value: "com.example.target".to_owned(),
            label: Some("Target".to_owned()),
            source: RuleSource::Manual,
        }],
        ..AppSettings::default()
    };
    let classifier = SensitivityClassifier::try_new(settings).unwrap();
    let result = classifier.classify(&entry);
    assert_eq!(result.sensitivity, Sensitivity::Blocked);
    assert!(
        result
            .reasons
            .contains(&SensitivityReason::SourceAppDenylist),
        "typed bundle ID rule must fire: {:?}",
        result.reasons,
    );
}

#[test]
fn macos_bundle_id_rule_does_not_match_other_bundle_ids() {
    // A typed rule must not accidentally cover unrelated apps that
    // happen to share a substring. `com.example.target-other`
    // contains the rule's exact value as a prefix, but the typed
    // matcher uses equality (not substring), so the entry stays
    // Public.
    use crate::settings::{AppDenyRule, RuleSource, SourceAppIdKind};

    let mut entry = EntryFactory::from_text("ordinary text");
    entry.metadata.source = Some(crate::SourceApp {
        bundle_id: Some("com.example.target-other".to_owned()),
        name: None,
        executable_path: None,
    });
    let settings = AppSettings {
        // Drop the default preset so the only rule under test is
        // the one defined here.
        app_denylist: vec![AppDenyRule::SourceApp {
            kind: SourceAppIdKind::MacosBundleId,
            value: "com.example.target".to_owned(),
            label: None,
            source: RuleSource::Manual,
        }],
        ..AppSettings::default()
    };
    let classifier = SensitivityClassifier::try_new(settings).unwrap();
    let result = classifier.classify(&entry);
    assert!(
        !result
            .reasons
            .contains(&SensitivityReason::SourceAppDenylist),
        "typed rule must use equality, not substring: {:?}",
        result.reasons,
    );
}

#[test]
fn classifies_windows_exe_name_typed_rule_as_blocked() {
    // Windows captures bring back the executable path; the typed
    // rule compares the basename (without `.exe`,
    // case-insensitively) so a config that names "1password"
    // fires for `C:\Program Files\1Password\1Password.exe`.
    use crate::settings::{AppDenyRule, RuleSource, SourceAppIdKind};

    let mut entry = EntryFactory::from_text("safe-looking value");
    entry.metadata.source = Some(crate::SourceApp {
        bundle_id: None,
        name: Some("Vendor App".to_owned()),
        executable_path: Some(r"C:\Program Files\Vendor\VendorApp.exe".to_owned()),
    });
    let settings = AppSettings {
        app_denylist: vec![AppDenyRule::SourceApp {
            kind: SourceAppIdKind::WindowsExeName,
            value: "vendorapp".to_owned(),
            label: Some("VendorApp".to_owned()),
            source: RuleSource::Manual,
        }],
        ..AppSettings::default()
    };
    let classifier = SensitivityClassifier::try_new(settings).unwrap();
    let result = classifier.classify(&entry);
    assert_eq!(result.sensitivity, Sensitivity::Blocked);
    assert!(
        result
            .reasons
            .contains(&SensitivityReason::SourceAppDenylist),
        "exe-name rule must fire: {:?}",
        result.reasons,
    );
}

#[test]
fn windows_exe_name_rule_with_exe_suffix_still_matches() {
    // A rule value typed as the file name (`VendorApp.exe`) used to compare
    // against the suffix-stripped basename and silently never fire.
    use crate::settings::{AppDenyRule, RuleSource, SourceAppIdKind};

    let mut entry = EntryFactory::from_text("safe-looking value");
    entry.metadata.source = Some(crate::SourceApp {
        bundle_id: None,
        name: Some("Vendor App".to_owned()),
        executable_path: Some(r"C:\Program Files\Vendor\VendorApp.exe".to_owned()),
    });
    for value in ["VendorApp.exe", "vendorapp.EXE", " vendorapp "] {
        let settings = AppSettings {
            app_denylist: vec![AppDenyRule::SourceApp {
                kind: SourceAppIdKind::WindowsExeName,
                value: value.to_owned(),
                label: None,
                source: RuleSource::Manual,
            }],
            ..AppSettings::default()
        };
        let classifier = SensitivityClassifier::try_new(settings).unwrap();
        assert_eq!(
            classifier.classify(&entry).sensitivity,
            Sensitivity::Blocked,
            "rule value {value:?} must match VendorApp.exe"
        );
    }
}

#[test]
fn the_app_denylist_serde_default_is_the_preset_not_an_empty_list() {
    // `AppSettings::default()` and any in-process construction that omits the
    // field must carry the bundled password-manager preset, not an empty Vec
    // — an empty denylist is the fail-open shape. (A *persisted* blob missing
    // the key never reaches this default: `from_complete_json` refuses it, so
    // a damaged row cannot quietly adopt whichever list serde would have
    // supplied.)
    use crate::settings::password_manager_preset_rules;

    let json = "{}";
    let settings: AppSettings =
        serde_json::from_str(json).expect("empty settings JSON deserialises");
    assert_eq!(settings.app_denylist, password_manager_preset_rules());
    assert!(
        !settings.app_denylist.is_empty(),
        "preset must seed at least one rule, otherwise the regression is masked",
    );
    assert!(
        AppSettings::from_complete_json(json).is_err(),
        "the strict read must refuse a blob with no denylist at all",
    );
}

#[test]
fn pattern_rule_preserves_substring_match_behaviour() {
    // `Pattern` rules match case-insensitively on a substring of
    // name + bundle id + executable path — the hatch for apps the
    // typed identifiers do not cover.
    use crate::settings::AppDenyRule;

    let mut entry = EntryFactory::from_text("safe-looking value");
    entry.metadata.source = Some(crate::SourceApp {
        bundle_id: Some("com.example.somepassword".to_owned()),
        name: Some("SomeApp".to_owned()),
        executable_path: None,
    });
    let settings = AppSettings {
        app_denylist: vec![AppDenyRule::Pattern {
            value: "SomePassword".to_owned(),
        }],
        ..AppSettings::default()
    };
    let classifier = SensitivityClassifier::try_new(settings).unwrap();
    let result = classifier.classify(&entry);
    assert!(
        result
            .reasons
            .contains(&SensitivityReason::SourceAppDenylist),
        "pattern rule must still match by substring: {:?}",
        result.reasons,
    );
}

#[test]
fn classifies_user_regex_match_as_blocked() {
    // The privacy UI advertises `regex_denylist` as "Captures matching
    // any pattern are dropped", so a UserRegex hit must classify as
    // Blocked (the capture pipeline refuses to persist Blocked rows).
    // Anything weaker — Private/Secret — would let the raw text land
    // in SQLite even when the user explicitly opted out of storage.
    let entry = EntryFactory::from_text("ticket INTERNAL-123 must stay local");
    let settings = AppSettings {
        regex_denylist: vec![r"INTERNAL-\d+".to_owned()],
        ..Default::default()
    };
    let classifier = SensitivityClassifier::try_new(settings).unwrap();

    let result = classifier.classify(&entry);

    assert_eq!(result.sensitivity, Sensitivity::Blocked);
    assert!(result.reasons.contains(&SensitivityReason::UserRegex));
    // Blocked rows are never persisted, so a redacted preview would be
    // dead weight — and emitting one would imply the entry is browsable.
    assert!(result.redacted_preview.is_none());
}

#[test]
fn oversized_entries_are_blocked() {
    let entry = EntryFactory::from_text("abcdef");
    let classifier = SensitivityClassifier::try_new(AppSettings::default())
        .unwrap()
        .with_max_entry_bytes(3);

    let result = classifier.classify(&entry);

    assert_eq!(result.sensitivity, Sensitivity::Blocked);
    assert!(result.reasons.contains(&SensitivityReason::Oversized));
}

#[test]
fn assess_semantic_text_reflects_current_policy_not_stored_verdict() {
    // The semantic indexer re-assesses stored text against the *current*
    // policy before embedding: a body captured as Public must come back
    // Blocked once a matching `regex_denylist` rule exists.
    let settings = AppSettings {
        regex_denylist: vec!["ACME-\\d+".to_owned()],
        ..Default::default()
    };
    let classifier = SensitivityClassifier::try_new(settings).unwrap();

    assert_eq!(
        classifier.assess_semantic_text("ticket ACME-1234 details", None),
        Sensitivity::Blocked
    );
    assert_eq!(
        classifier.assess_semantic_text("unrelated note", None),
        Sensitivity::Public
    );
    // Built-in secret detectors apply too.
    assert_eq!(
        classifier.assess_semantic_text("token = ghp_abcdefghijklmnopqrstuvwxyz123456", None),
        Sensitivity::Secret
    );
}

#[test]
fn assess_semantic_text_honours_app_denylist_and_size_ceiling() {
    use crate::SourceApp;
    use crate::settings::AppDenyRule;

    let mut settings = AppSettings::default();
    settings.app_denylist.push(AppDenyRule::Pattern {
        value: "example-vault".to_owned(),
    });
    let classifier = SensitivityClassifier::try_new(settings)
        .unwrap()
        .with_max_entry_bytes(16);

    let vault = SourceApp {
        bundle_id: Some("com.example-vault.app".to_owned()),
        name: Some("Example Vault".to_owned()),
        executable_path: None,
    };
    assert_eq!(
        classifier.assess_semantic_text("short note", Some(&vault)),
        Sensitivity::Blocked,
        "an app-denylist match must block embedding"
    );

    assert_eq!(
        classifier.assess_semantic_text("this body exceeds the tiny ceiling", None),
        Sensitivity::Blocked,
        "an oversized body must block embedding"
    );
}

#[test]
fn assess_semantic_texts_charges_the_size_ceiling_to_sized_payloads_only() {
    // The normalized search text is derived from the stored body, so counting
    // both against the ceiling would double-charge it: a body just under the
    // limit at capture would come back `Oversized` and be refused forever.
    let body = "Ticket Notes For The Release";
    let normalized = crate::text::normalize_text(body);
    // Wide enough for the body alone, too tight for body + projection.
    let classifier = SensitivityClassifier::try_new(AppSettings::default())
        .unwrap()
        .with_max_entry_bytes(body.len() + 4);

    assert_eq!(
        classifier.assess_semantic_texts(&[normalized.as_str()], &[body], None),
        Sensitivity::Public,
        "a derived projection must not push a within-limit body over the ceiling"
    );

    // The sized payloads themselves are still summed, exactly as capture-time
    // `classify` does, so a genuinely oversized entry is still refused. (An
    // exact duplicate would dedup away, so the second payload must differ.)
    let markup = format!("<p>{body}</p>");
    assert_eq!(
        classifier.assess_semantic_texts(&[normalized.as_str()], &[body, markup.as_str()], None),
        Sensitivity::Blocked,
        "distinct sized payloads must still be charged in aggregate"
    );

    // A `FilePaths` representation is scan-only at capture, so charging its
    // joined paths here would make a file list that classified fine come back
    // `Oversized` — and an `Oversized` verdict tombstones the entry.
    let paths = "/Users/someone/a-fairly-long-path/report.txt";
    assert!(paths.len() + body.len() > body.len() + 4);
    assert_eq!(
        classifier.assess_semantic_texts(&[normalized.as_str(), paths], &[body], None),
        Sensitivity::Public,
        "scan-only file paths must not be charged to the size ceiling"
    );
}

#[test]
fn assess_semantic_texts_scans_derived_projections_for_matches() {
    // Not counting the projection must not mean ignoring it: normalization
    // folds case, so a lowercase rule matches only the normalized form while
    // an uppercase one matches only the raw body. Both must be caught.
    let settings = AppSettings {
        regex_denylist: vec!["acme-\\d+".to_owned()],
        ..Default::default()
    };
    let classifier = SensitivityClassifier::try_new(settings).unwrap();

    assert_eq!(
        classifier.assess_semantic_texts(&["ticket acme-1234"], &["ticket ACME-1234"], None),
        Sensitivity::Blocked,
        "a rule matching only the normalized projection must still refuse"
    );
}

#[test]
fn detects_what_the_privacy_settings_list_and_nothing_they_rule_out() {
    // The settings page names these formats, and says the others are not
    // detected (`settings.privacy.secretDetection`). Keep the two in step.
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    let sensitivity = |text: &str| {
        classifier
            .classify(&EntryFactory::from_text(text))
            .sensitivity
    };
    for listed in [
        "key AKIAIOSFODNN7EXAMPLE",
        "ghp_abcdefghijklmnopqrstuvwxyz123456",
        "password=sample12345",
        "api_key: sample12345",
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.c2lnbmF0dXJlLXNhbXBsZQ",
        "-----BEGIN PRIVATE KEY-----",
        "PuTTY-User-Key-File-3: ssh-ed25519",
        "4111 1111 1111 1111",
    ] {
        assert_eq!(sensitivity(listed), Sensitivity::Secret, "{listed}");
    }
    for ruled_out in [
        "correct-Horse7battery",
        "Hanako Yamada",
        "1-2-3 Marunouchi, Chiyoda-ku, Tokyo",
        "+81 90-0000-0000",
        "hanako@example.com",
    ] {
        assert_eq!(sensitivity(ruled_out), Sensitivity::Public, "{ruled_out}");
    }
}
