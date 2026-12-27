use crate::EntryFactory;

use super::super::*;
use super::{SAMPLE_PRIVATE_KEY, TEST_CREDIT_CARDS};

#[test]
fn masks_the_example_the_privacy_settings_show() {
    // `SecretHandlingExamples.svelte` shows this pair to the user.
    assert_eq!(
        redact_text("Wi-Fi password: sample12345"),
        "Wi-Fi [REDACTED]"
    );
}

#[test]
fn redacts_common_secret_patterns() {
    let redacted = redact_text("api_key = abcdefghijk and token ghp_abcdefghijklmnopqrstuvwxyz");

    assert_eq!(redacted, "[REDACTED] and token [REDACTED]");
}

#[test]
fn redacts_quoted_key_assignments() {
    // JSON and quoted-key config formats put a closing quote between the key
    // name and the separator. Each must be both classified as Secret and
    // stripped of its value, not just one or the other.
    let cases = [
        (r#"{"password":"hunter2secret"}"#, "hunter2secret"),
        (r#"{"api_key":"abcdefghijklmnop"}"#, "abcdefghijklmnop"),
        (r#"{ "apiKey" : "abcdefghijklmnop" }"#, "abcdefghijklmnop"),
        (r#"{"client_secret": "s3cr3tvalue99"}"#, "s3cr3tvalue99"),
        ("'password': 'hunter2secret'", "hunter2secret"),
        ("api_key = \"abcdefghijklmnop\"", "abcdefghijklmnop"),
        ("PASSWORD=hunter2secret", "hunter2secret"),
        ("token: abcdefghijklmnop", "abcdefghijklmnop"),
        // A quoted value runs to its closing quote: an embedded other-quote,
        // a space, or an escaped quote must not cut the match short.
        (r#"{"password":"abcdefgh'ijklmnop"}"#, "ijklmnop"),
        (r#"{"password":"correct horse battery"}"#, "battery"),
        (r#"{"password":"abcdefgh\"ijklmnop"}"#, "ijklmnop"),
        ("secret: 'abcdefgh\"ijklmnop'", "ijklmnop"),
        ("password: 'abcdefgh''ijklmnop'", "ijklmnop"),
        ("password: 'abcdefgh\\''tailsecret'", "tailsecret"),
        ("password: 'C:\\keys\\vault'", "vault"),
    ];
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    for (body, secret) in cases {
        let redacted = redact_text(body);
        assert!(
            !redacted.contains(secret),
            "secret leaked from {body:?}: {redacted:?}",
        );
        assert!(redacted.contains("[REDACTED]"), "no marker for {body:?}");
        let entry = EntryFactory::from_text(body);
        assert_eq!(
            classifier.classify(&entry).sensitivity,
            Sensitivity::Secret,
            "{body:?} must classify as Secret",
        );
    }
}

#[test]
fn quoted_value_redaction_stops_at_its_closing_quote() {
    // Only the value is consumed: the surrounding structure — the closing
    // quote, sibling keys on the same line, and later lines — survives.
    assert_eq!(
        redact_text(r#"{"password":"hunter2secret","user":"alice"}"#),
        r#"{"[REDACTED]","user":"alice"}"#,
    );
    assert_eq!(
        redact_text("password: \"unterminated value\nnext line"),
        "[REDACTED]\nnext line",
    );
}

#[test]
fn quoted_key_redaction_keeps_short_or_unrelated_values() {
    // The value length floor and the key list still bound the pattern: a
    // short value or an unrelated key stays readable.
    for body in [
        r#"{"password":"short"}"#,
        r#"{"username":"alice-the-admin"}"#,
    ] {
        assert_eq!(redact_text(body), body);
    }
}

#[test]
fn redacts_private_key_block() {
    // A PEM block detected by `contains_private_key` must not survive in
    // the redacted body. Regression for the gap where Secret entries
    // classified by PrivateKeyPattern still kept the raw key on disk
    // under the default `StoreRedacted` policy.
    let body = "intro\n-----BEGIN OPENSSH PRIVATE KEY-----\nABCDEFG\nHIJKLMN\n-----END OPENSSH PRIVATE KEY-----\noutro";
    let redacted = redact_text(body);
    assert!(
        !redacted.contains("ABCDEFG"),
        "raw key body leaked: {redacted:?}"
    );
    assert!(redacted.contains("[REDACTED]"));
    assert!(redacted.starts_with("intro\n"));
    assert!(redacted.ends_with("\noutro"));
}

#[test]
fn redacts_truncated_private_key_block() {
    // `contains_private_key` flags the opening `-----BEGIN … PRIVATE
    // KEY-----` marker on its own, so a truncated PEM (no END marker)
    // is still classified as Secret. Redaction must zap the whole tail
    // — leaving the body exposed would betray the user-visible "secret"
    // tag.
    let body = "before\n-----BEGIN RSA PRIVATE KEY-----\nrawbase64body";
    let redacted = redact_text(body);
    assert!(
        !redacted.contains("rawbase64body"),
        "truncated key leaked: {redacted:?}"
    );
    assert!(redacted.contains("[REDACTED]"));
}

#[test]
fn redacts_pgp_private_key_block() {
    // OpenPGP armour ends its markers in `PRIVATE KEY BLOCK-----`, which the
    // PEM-only pattern used to miss, leaving the whole secret key in history.
    let body = "intro\n-----BEGIN PGP PRIVATE KEY BLOCK-----\n\nlQOYBGrawpgpbody\n=AbCd\n-----END PGP PRIVATE KEY BLOCK-----\noutro";
    let redacted = redact_text(body);
    assert_eq!(redacted, "intro\n[REDACTED]\noutro");
}

#[test]
fn redacts_truncated_pgp_private_key_block() {
    let body = "before\n-----BEGIN PGP PRIVATE KEY BLOCK-----\nlQOYBGrawpgpbody";
    let redacted = redact_text(body);
    assert_eq!(redacted, "before\n[REDACTED]");
}

#[test]
fn redacts_putty_private_key_file() {
    // A `.ppk` is plain `Key: value` text rather than PEM armour; the span
    // runs from the header line through the `Private-MAC:` trailer.
    let body = "intro\nPuTTY-User-Key-File-3: ssh-ed25519\nEncryption: none\nComment: eddsa-key-20260101\nPublic-Lines: 2\nAAAAC3NzaC1lZDI1NTE5\nAAAAIpublicpart\nPrivate-Lines: 1\nAAAAIrawppkbody\nPrivate-MAC: 0123456789abcdef\noutro";
    let redacted = redact_text(body);
    assert_eq!(redacted, "intro\n[REDACTED]\noutro");
}

#[test]
fn redacts_putty_v1_and_truncated_private_key_files() {
    // PPK v1 closes with `Private-Hash:`; a copy cut off before the trailer
    // must still lose everything after the header.
    let v1 = "PuTTY-User-Key-File-1: ssh-rsa\nEncryption: none\nPrivate-Lines: 1\nAAAArawv1body\nPrivate-Hash: 0123abcd\nafter";
    assert_eq!(redact_text(v1), "[REDACTED]\nafter");
    let truncated = "key:\nPuTTY-User-Key-File-2: ssh-rsa\nPrivate-Lines: 1\nAAAArawv2body";
    assert_eq!(redact_text(truncated), "key:\n[REDACTED]");
}

#[test]
fn private_key_span_ignores_closing_marker_inside_a_comment_header() {
    // OpenPGP armour and PPK both allow a free-form `Comment:` header; a
    // closing marker written there must not end the span before the key body.
    let pgp = "-----BEGIN PGP PRIVATE KEY BLOCK-----\nComment: -----END PGP PRIVATE KEY BLOCK-----\n\nlQOYBGrawpgpbody\n-----END PGP PRIVATE KEY BLOCK-----\noutro";
    assert_eq!(redact_text(pgp), "[REDACTED]\noutro");
    let ppk = "PuTTY-User-Key-File-3: ssh-ed25519\nEncryption: none\nComment: Private-MAC: example\nPrivate-Lines: 1\nAAAAIrawppkbody\nPrivate-MAC: 0123abcd\noutro";
    assert_eq!(redact_text(ppk), "[REDACTED]\noutro");
}

#[test]
fn redacts_indented_private_key_block_up_to_its_closing_line() {
    // A key pasted into YAML or code keeps its indentation; the indented
    // END line still closes the span so the surrounding text survives.
    let body = "ssh_key: |\n  -----BEGIN OPENSSH PRIVATE KEY-----\n  rawindentedbody\n  -----END OPENSSH PRIVATE KEY-----\nnext: value";
    assert_eq!(redact_text(body), "ssh_key: |\n  [REDACTED]\nnext: value");
}

#[test]
fn private_key_span_closes_on_crlf_and_bare_cr_line_breaks() {
    // Windows copies use CRLF and PuTTY also reads bare-CR files; either way
    // the closing line must end the span so the text after the key survives.
    let ppk = "PuTTY-User-Key-File-3: ssh-ed25519\rPrivate-Lines: 1\rAAAAIrawppkbody\rPrivate-MAC: abcd\rafter";
    assert_eq!(redact_text(ppk), "[REDACTED]\rafter");
    let pem = "intro\r\n-----BEGIN RSA PRIVATE KEY-----\r\nrawcrlfbody\r\n-----END RSA PRIVATE KEY-----\r\noutro";
    assert_eq!(redact_text(pem), "intro\r\n[REDACTED]\r\noutro");
}

#[test]
fn redacts_single_line_private_key_through_end_of_body() {
    // With its newlines stripped the END marker is not on a line of its own,
    // so the span conservatively runs to the end of the body.
    let body =
        "key: -----BEGIN RSA PRIVATE KEY-----rawflatbody-----END RSA PRIVATE KEY----- trailing";
    assert_eq!(redact_text(body), "key: [REDACTED]");
}

#[test]
fn redacts_luhn_valid_credit_card() {
    // 4111 1111 1111 1111 is the canonical Visa test number — Luhn-valid,
    // 16 digits — and must not survive the redaction pass.
    let cases = [
        "card 4111 1111 1111 1111 expires soon",
        "card 4111-1111-1111-1111 expires soon",
        "card 4111111111111111 expires soon",
    ];
    for case in cases {
        let redacted = redact_text(case);
        assert!(
            !redacted.contains("4111"),
            "credit card leaked from {case:?}: {redacted:?}",
        );
        assert_eq!(redacted, "card [REDACTED ••••1111] expires soon");
    }
}

#[test]
fn redact_text_preserves_phone_numbers() {
    // Phone numbers are 10–11 digits and Luhn-invalid runs of 13–19
    // digits must not be redacted — that would mangle ordinary text
    // (order numbers, ISBNs, …) classified as Public.
    let phone = "Call me at +1 (555) 123-4567 tomorrow";
    let redacted = redact_text(phone);
    assert_eq!(redacted, phone);
}

#[test]
fn redacts_otp_when_body_is_only_digits() {
    // OTP detection looks at the entire trimmed body, so redaction must
    // mirror that: only when the clip *is* the OTP. Bare-prose digits
    // mid-sentence stay untouched (covered by the phone-number test).
    for code in ["123456", "1234567", "12345678", "  654321\n"] {
        let redacted = redact_text(code);
        assert!(
            !redacted.contains("123456")
                && !redacted.contains("1234567")
                && !redacted.contains("12345678")
                && !redacted.contains("654321"),
            "OTP {code:?} leaked into preview: {redacted:?}",
        );
        assert!(redacted.contains("[REDACTED]"));
    }
}

#[test]
fn store_redacted_strips_private_key_from_persisted_body() {
    // Default `StoreRedacted` must rewrite the durable body for a PEM
    // private key — the classifier flags it as Secret, but before this
    // change `redact_text` had no rule for `-----BEGIN … PRIVATE KEY-----`
    // and the raw key landed in SQLite verbatim.
    let raw = "intro\n-----BEGIN OPENSSH PRIVATE KEY-----\nABCDEFG\nHIJKLMN\n-----END OPENSSH PRIVATE KEY-----\noutro";
    let mut entry = EntryFactory::from_text(raw);
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    assert_eq!(entry.sensitivity, Sensitivity::Secret);

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);

    assert_eq!(action, SecretAction::Persist);
    let body = entry.plain_text().expect("redacted body").to_owned();
    assert!(
        !body.contains("ABCDEFG"),
        "private key body leaked into stored entry: {body:?}",
    );
    assert!(body.contains("[REDACTED]"));
}

#[test]
fn classifier_redact_applies_user_regexes() {
    // The redacted preview must run through user regex patterns too —
    // otherwise users who configure a private prefix (e.g. INTERNAL-…)
    // see the raw value in previews even though it triggered a Private
    // classification.
    let settings = AppSettings {
        regex_denylist: vec![r"INTERNAL-\d+".to_owned()],
        ..Default::default()
    };
    let classifier = SensitivityClassifier::try_new(settings).unwrap();
    let redacted = classifier.redact("see ticket INTERNAL-42 for context");
    assert_eq!(redacted, "see ticket [REDACTED] for context");
}

#[test]
fn apply_secret_handling_block_returns_drop() {
    let mut entry = EntryFactory::from_text("token = ghp_abcdefghijklmnopqrstuvwxyz123456");
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    assert_eq!(entry.sensitivity, Sensitivity::Secret);

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::Block);
    assert_eq!(
        action,
        SecretAction::Drop(SecretDropReason::BlockedBySetting)
    );
    // Block must not mutate the entry — caller is responsible for
    // throwing it away. Asserting the body stayed put guards against a
    // future refactor that accidentally redacts before the drop.
    assert_eq!(
        entry.plain_text(),
        Some("token = ghp_abcdefghijklmnopqrstuvwxyz123456"),
    );
}

#[test]
fn apply_secret_handling_store_redacted_rewrites_body() {
    // Wrap the secret in residual prose so redaction leaves surrounding text:
    // the entry is still information-bearing after scrubbing, so it persists
    // (rather than dropping as a fully-redacted body).
    let raw = "here is my token = ghp_abcdefghijklmnopqrstuvwxyz123456 for the repo";
    let mut entry = EntryFactory::from_text(raw);
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    let original_hash = entry.metadata.content_hash.value.clone();

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);

    assert_eq!(action, SecretAction::Persist);
    let redacted_text = entry.plain_text().expect("redacted body").to_owned();
    assert!(
        !redacted_text.contains("ghp_abcdefghijklmnopqrstuvwxyz123456"),
        "raw token must not survive in stored body, got: {redacted_text:?}",
    );
    assert!(redacted_text.contains("[REDACTED]"));
    // The content hash must reflect the redacted body so dedup keys off
    // what's actually persisted, not the raw secret.
    assert_ne!(
        entry.metadata.content_hash.value, original_hash,
        "content hash must be recomputed for the redacted body",
    );
    // Search must agree with the durable copy: normalized_text and the
    // tokens index both have to drop the raw secret too.
    assert!(
        !entry.search.normalized_text.contains("ghp_"),
        "normalized_text leaked the raw secret: {:?}",
        entry.search.normalized_text,
    );
    assert!(
        !entry
            .search
            .tokens
            .iter()
            .any(|tok| tok.contains("ghp_abcdefghijklmnopqrstuvwxyz123456")),
        "tokens index leaked the raw secret: {:?}",
        entry.search.tokens,
    );
    // The search preview must be redacted too. The daemon path overwrites
    // it before calling this, but the core API must be self-contained so a
    // direct caller can't persist a raw-secret preview.
    assert!(
        !entry
            .search
            .preview
            .contains("ghp_abcdefghijklmnopqrstuvwxyz123456"),
        "search preview leaked the raw secret: {:?}",
        entry.search.preview,
    );
    assert!(entry.search.preview.contains("[REDACTED]"));
}

#[test]
fn apply_secret_handling_store_full_keeps_body() {
    let raw = "token = ghp_abcdefghijklmnopqrstuvwxyz123456";
    let mut entry = EntryFactory::from_text(raw);
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreFull);

    assert_eq!(action, SecretAction::Persist);
    // The raw body is retained (the explicit opt-in)...
    assert_eq!(entry.plain_text(), Some(raw));
    // ...but the preview is still scrubbed so the default DTO path can't
    // leak the raw secret.
    assert!(
        !entry
            .search
            .preview
            .contains("ghp_abcdefghijklmnopqrstuvwxyz123456"),
        "search preview leaked the raw secret under StoreFull: {:?}",
        entry.search.preview,
    );
    assert!(entry.search.preview.contains("[REDACTED]"));
}

#[test]
fn apply_secret_handling_store_redacted_scrubs_alternative_representations() {
    // The capture pipeline persists a snapshot's HTML / RTF / plain
    // alternatives in `pending_representations` verbatim. A redaction that
    // only rewrote the primary body would leave the raw secret in those
    // side reps, and `insert_pending_representations` would persist it —
    // re-creating the leak the primary redaction just closed. The fix
    // makes `apply_secret_handling` self-contained: it drops the
    // alternatives and realigns `representation_set_hash` so a caller that
    // doesn't go through the daemon capture loop still can't leak.
    use crate::{RepresentationDataRef, RepresentationRole, StoredClipboardRepresentation};

    // Residual prose around the secret keeps the redacted primary
    // information-bearing, so the entry persists and the alternative-drop
    // path is actually exercised (a fully-redacted primary would short-circuit
    // to Drop before touching the alternatives).
    let secret = "here is my token = ghp_abcdefghijklmnopqrstuvwxyz123456 thanks";
    let mut entry = EntryFactory::from_text(secret);
    entry.pending_representations = vec![
        StoredClipboardRepresentation {
            role: RepresentationRole::Primary,
            mime_type: "text/plain".to_owned(),
            ordinal: 0,
            data: RepresentationDataRef::InlineText(secret.to_owned()),
        },
        StoredClipboardRepresentation {
            role: RepresentationRole::Alternative,
            mime_type: "text/html".to_owned(),
            ordinal: 1,
            data: RepresentationDataRef::InlineText(format!("<p>{secret}</p>")),
        },
        StoredClipboardRepresentation {
            role: RepresentationRole::Alternative,
            mime_type: "text/rtf".to_owned(),
            ordinal: 2,
            data: RepresentationDataRef::InlineText(format!("{{\\rtf1\\ansi {secret}}}")),
        },
    ];

    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    assert_eq!(entry.sensitivity, Sensitivity::Secret);

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
    assert_eq!(action, SecretAction::Persist);

    // No alternative may survive to reach `entry_representations`.
    assert!(
        entry.pending_representations.is_empty(),
        "raw-secret alternatives must be dropped, got: {:?}",
        entry.pending_representations,
    );
    // The set hash must track the redacted primary (so storage falls back
    // to its primary-only insert path), not the stale raw-rep hash.
    assert_eq!(
        entry.metadata.representation_set_hash.as_ref(),
        Some(&crate::factory::plain_text_set_hash(
            entry.plain_text().unwrap()
        )),
        "representation_set_hash must realign to the redacted primary body",
    );
}

#[test]
fn a_secret_only_in_markup_stays_apart_from_its_harmless_text() {
    use crate::{RepresentationDataRef, RepresentationRole, StoredClipboardRepresentation};

    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    let mut entry = EntryFactory::from_text("setup steps");
    entry.sensitivity = Sensitivity::Secret;
    entry.pending_representations = vec![StoredClipboardRepresentation {
        role: RepresentationRole::Primary,
        mime_type: "text/html".to_owned(),
        ordinal: 0,
        data: RepresentationDataRef::InlineText(
            "<p data-t='ghp_abcdefghijklmnopqrstuvwxyz123456'>setup steps</p>".to_owned(),
        ),
    }];
    classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
    assert_ne!(
        entry.metadata.representation_set_hash,
        EntryFactory::from_text("setup steps")
            .metadata
            .representation_set_hash,
    );
}

#[test]
fn apply_secret_handling_store_redacted_preserves_image_body() {
    // An image classified Secret because of a markup alternative (the
    // factory's image+html shape) must keep its bytes: the secret lives in
    // the HTML rep — dropped by the fall-through — not in the image itself.
    // A prior version redacted `plain_text()` (None → "") and overwrote the
    // body with an empty Text entry, silently destroying the image.
    use crate::{ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot};
    use time::OffsetDateTime;

    let png_bytes = vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13];
    let secret = "token = ghp_abcdefghijklmnopqrstuvwxyz123456";
    let snapshot = ClipboardSnapshot {
        sequence: ClipboardSequence::content_hash("img-secret-html"),
        captured_at: OffsetDateTime::now_utc(),
        source: None,
        representations: vec![
            ClipboardRepresentation {
                mime_type: "image/png".to_owned(),
                data: ClipboardData::Bytes(png_bytes.clone()),
            },
            ClipboardRepresentation {
                mime_type: "text/html".to_owned(),
                data: ClipboardData::Text(format!("<p>{secret}</p>")),
            },
        ],
    };
    let mut entry = EntryFactory::from_snapshot(snapshot).expect("entry should build");
    assert!(matches!(entry.content, ClipboardContent::Image(_)));
    let image_hash = entry.metadata.content_hash.clone();

    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    assert_eq!(
        entry.sensitivity,
        Sensitivity::Secret,
        "the HTML alternative's secret must drive the verdict",
    );

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
    assert_eq!(action, SecretAction::Persist);

    // The image body survives untouched...
    match &entry.content {
        ClipboardContent::Image(img) => {
            assert_eq!(
                img.pending_bytes.as_deref(),
                Some(png_bytes.as_slice()),
                "image bytes must be preserved, not replaced with redacted text",
            );
        }
        other => panic!("image body must be preserved, got {other:?}"),
    }
    // ...keyed off the binary payload, not the empty-string hash a redacted
    // text body would have produced.
    assert_eq!(entry.metadata.content_hash, image_hash);
    // The secret-bearing HTML alternative is still dropped and the set hash
    // realigns to the image primary so storage takes the primary-only path.
    assert!(
        entry.pending_representations.is_empty(),
        "raw-secret alternatives must be dropped, got: {:?}",
        entry.pending_representations,
    );
    assert_eq!(
        entry.metadata.representation_set_hash.as_ref(),
        Some(&entry.metadata.content_hash),
    );
}

#[test]
fn apply_secret_handling_store_redacted_redacts_file_list_paths() {
    // A file path can itself be the secret (e.g. one embedding an
    // API-key-shaped token). StoreRedacted must scrub it from the stored
    // paths / display text — neither preserving the raw path (which would
    // leak it into `content_json`) nor collapsing the entry to empty Text.
    use crate::{ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot};
    use time::OffsetDateTime;

    let token = "ghp_abcdefghijklmnopqrstuvwxyz123456";
    let snapshot = ClipboardSnapshot {
        sequence: ClipboardSequence::content_hash("fl-secret"),
        captured_at: OffsetDateTime::now_utc(),
        source: None,
        representations: vec![ClipboardRepresentation {
            mime_type: "text/uri-list".to_owned(),
            data: ClipboardData::FilePaths(vec![
                format!("/tmp/{token}.txt"),
                "/tmp/safe.txt".to_owned(),
            ]),
        }],
    };
    let mut entry = EntryFactory::from_snapshot(snapshot).expect("entry should build");
    assert!(matches!(entry.content, ClipboardContent::FileList(_)));

    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    assert_eq!(
        entry.sensitivity,
        Sensitivity::Secret,
        "a token embedded in a path must drive the verdict",
    );

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
    assert_eq!(action, SecretAction::Persist);

    // Still a FileList (structure preserved), with the secret scrubbed from
    // both the paths and the display text.
    match &entry.content {
        ClipboardContent::FileList(list) => {
            assert!(
                !list.paths.iter().any(|p| p.contains(token)),
                "raw token must not survive in stored paths: {:?}",
                list.paths,
            );
            assert!(
                list.paths.iter().any(|p| p.contains("[REDACTED]")),
                "the secret path must be redacted: {:?}",
                list.paths,
            );
            assert!(
                !list.display_text.contains(token),
                "raw token leaked into display_text: {:?}",
                list.display_text,
            );
            // The hash re-keys off the redacted display text.
            assert_eq!(
                entry.metadata.content_hash,
                ContentHash::sha256(list.display_text.as_bytes()),
            );
        }
        other => panic!("file list structure must be preserved, got {other:?}"),
    }
    // The alternatives are dropped and the set hash realigns to the primary.
    assert!(entry.pending_representations.is_empty());
    assert_eq!(
        entry.metadata.representation_set_hash.as_ref(),
        Some(&entry.metadata.content_hash),
    );
}

#[test]
fn apply_secret_handling_store_full_also_drops_alternatives() {
    // StoreFull keeps the raw *primary* body (the explicit opt-in) but
    // must still drop the duplicate HTML / RTF / plain alternatives: they
    // are extra raw copies the user didn't separately consent to persist,
    // and keeping them widens the at-rest footprint of the secret.
    use crate::{RepresentationDataRef, RepresentationRole, StoredClipboardRepresentation};

    let secret = "token = ghp_abcdefghijklmnopqrstuvwxyz123456";
    let mut entry = EntryFactory::from_text(secret);
    entry.pending_representations = vec![
        StoredClipboardRepresentation {
            role: RepresentationRole::Primary,
            mime_type: "text/plain".to_owned(),
            ordinal: 0,
            data: RepresentationDataRef::InlineText(secret.to_owned()),
        },
        StoredClipboardRepresentation {
            role: RepresentationRole::Alternative,
            mime_type: "text/html".to_owned(),
            ordinal: 1,
            data: RepresentationDataRef::InlineText(format!("<p>{secret}</p>")),
        },
    ];

    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    assert_eq!(entry.sensitivity, Sensitivity::Secret);

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreFull);
    assert_eq!(action, SecretAction::Persist);
    // Raw primary body is retained...
    assert_eq!(entry.plain_text(), Some(secret));
    // ...but the alternatives are dropped and the set hash realigned.
    assert!(entry.pending_representations.is_empty());
    assert_eq!(
        entry.metadata.representation_set_hash.as_ref(),
        Some(&crate::factory::plain_text_set_hash(secret)),
    );
}

#[test]
fn apply_secret_handling_noop_for_non_secret() {
    // Private/Public entries must not be touched even if the user
    // selected `Block` — the setting only governs Secret-tagged rows.
    let mut entry = EntryFactory::from_text("ordinary clipboard text");
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = Sensitivity::Public;

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::Block);
    assert_eq!(action, SecretAction::Persist);
    assert_eq!(entry.plain_text(), Some("ordinary clipboard text"));
}

/// Returns true if `text` contains any contiguous run of ASCII digits
/// whose length is at least `min`. Used by the credit-card redaction
/// tests to guard against a partial scrub that strips formatting but
/// leaves the digits behind — `!contains("4111")` catches obvious leaks
/// but not `41 11 11 11 11 11 11 11`.
fn contains_digit_run_at_least(text: &str, min: usize) -> bool {
    let mut run = 0usize;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            run += 1;
            if run >= min {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

#[test]
fn redact_text_scrubs_credit_cards() {
    // Regression for the gap where `sensitive_regexes()` had no CC rule
    // and PANs survived even under the default `StoreRedacted` policy.
    // Assert both that the masked marker (keeping only the last four
    // digits) appears and that no digit run of 13+ digits (the shortest
    // valid PAN length) remains anywhere in the output — guarding against
    // a partial scrub that strips the spaces but leaves the digits in place.
    for pan in TEST_CREDIT_CARDS {
        let redacted = redact_text(pan);
        let last_four = &pan[pan.len() - 4..];
        assert_eq!(
            redacted,
            format!("[REDACTED ••••{last_four}]"),
            "expected a masked marker for {pan:?}",
        );
        assert!(
            !redacted.contains(pan),
            "spaced PAN survived in {redacted:?}",
        );
        let stripped = pan.replace([' ', '-'], "");
        assert!(
            !redacted.contains(stripped.as_str()),
            "contiguous PAN digits leaked from {pan:?}: {redacted:?}",
        );
        assert!(
            !contains_digit_run_at_least(&redacted, 13),
            "digit run ≥13 (PAN-shaped) survived in {redacted:?}",
        );
    }
}

#[test]
fn redact_text_scrubs_private_keys() {
    // PEM blocks land as `[REDACTED]` — the regex matches from BEGIN to
    // either END or end-of-input, so a Secret-classified key never
    // survives the redaction pass.
    let redacted = redact_text(SAMPLE_PRIVATE_KEY);
    assert!(
        !redacted.contains("BEGIN RSA PRIVATE KEY"),
        "private-key body leaked: {redacted:?}",
    );
    assert!(
        redacted.contains("[REDACTED]"),
        "expected redaction marker, got {redacted:?}",
    );
}

#[test]
fn otp_codes_are_blocked_with_no_preview() {
    // A blocked code is dropped whole, so nothing of it — not even a
    // redacted preview — is produced.
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    for code in ["482931", "4829157", "48291573"] {
        let entry = EntryFactory::from_text(code);
        let result = classifier.classify(&entry);
        assert_eq!(result.sensitivity, Sensitivity::Blocked, "code {code}");
        assert!(result.redacted_preview.is_none(), "code {code}");
    }
}

#[test]
fn store_redacted_strips_pan_from_body_and_search_text() {
    // `SecretHandling::StoreRedacted` rewrites the body through
    // `classifier.redact`, which now removes Luhn-valid PANs. We assert
    // both forms of the PAN are gone *and* that no PAN-length digit run
    // survives in either the durable body or the normalized search
    // text — a `!body.contains("4111")` style check would miss a
    // partial leak that only kept some digits.
    // The bare-PAN body is covered by
    // `store_redacted_keeps_bare_credit_card_body_masked`; this one checks a
    // PAN embedded in prose.
    let pan = "4111 1111 1111 1111";
    let stripped = pan.replace([' ', '-'], "");
    let mut entry = EntryFactory::from_text(format!("card {pan} on file"));
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    assert_eq!(entry.sensitivity, Sensitivity::Secret);

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
    assert_eq!(action, SecretAction::Persist);

    let body = entry.plain_text().expect("persisted body").to_owned();
    // The surrounding prose is kept verbatim; only the PAN is replaced.
    assert_eq!(body, "card [REDACTED ••••1111] on file");
    assert!(!body.contains(pan), "spaced PAN survived: {body:?}");
    assert!(
        !body.contains(stripped.as_str()),
        "contiguous PAN digits survived: {body:?}",
    );
    assert!(
        !contains_digit_run_at_least(&body, 13),
        "PAN-shaped digit run survived in body: {body:?}",
    );
    let norm = &entry.search.normalized_text;
    assert!(
        !norm.contains(stripped.as_str()),
        "contiguous PAN leaked into normalized_text: {norm:?}",
    );
    assert!(
        !contains_digit_run_at_least(norm, 13),
        "PAN-shaped digit run leaked into normalized_text: {norm:?}",
    );
}

#[test]
fn store_redacted_round_trip_private_key_strips_pem() {
    // Mirror of the credit-card case: `StoreRedacted` rewrites the
    // body and the PEM block is gone after the round trip. Surround the PEM
    // with prose so the redacted body persists (a bare PEM redacts to nothing
    // and is dropped instead).
    let mut entry = EntryFactory::from_text(format!("here it is\n{SAMPLE_PRIVATE_KEY}\ndone"));
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    assert_eq!(entry.sensitivity, Sensitivity::Secret);

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
    assert_eq!(action, SecretAction::Persist);
    let body = entry.plain_text().expect("persisted body").to_owned();
    assert!(
        !body.contains("BEGIN RSA PRIVATE KEY"),
        "private-key body leaked into stored entry: {body:?}",
    );
    assert!(body.contains("[REDACTED]"));
}

#[test]
fn store_redacted_redacts_api_key_with_user_regex_rules() {
    // Positive coverage: `StoreRedacted` composes the built-in
    // patterns with the user `regex_denylist`, so a clip that pairs a
    // GitHub-style token with a user-configured INTERNAL- prefix gets
    // both scrubbed in the durable body, the content hash, and the
    // search index.
    let raw = "ticket INTERNAL-77 token ghp_abcdefghijklmnopqrstuvwxyz123456";
    let settings = AppSettings {
        regex_denylist: vec![r"INTERNAL-\d+".to_owned()],
        ..AppSettings::default()
    };
    let mut entry = EntryFactory::from_text(raw);
    let classifier = SensitivityClassifier::try_new(settings).unwrap();
    // UserRegex would normally Block this entry; force Secret here so
    // we exercise the StoreRedacted path the way the runtime hits it
    // when only the API-key regex fires.
    entry.sensitivity = Sensitivity::Secret;
    let original_hash = entry.metadata.content_hash.value.clone();

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
    assert_eq!(action, SecretAction::Persist);

    let body = entry.plain_text().expect("persisted body").to_owned();
    assert!(
        !body.contains("ghp_abcdefghijklmnopqrstuvwxyz123456"),
        "GitHub token must not survive in body: {body:?}",
    );
    assert!(
        !body.contains("INTERNAL-77"),
        "user-regex match must not survive in body: {body:?}",
    );
    assert_eq!(
        body.matches("[REDACTED]").count(),
        2,
        "two redactions expected, got {body:?}",
    );
    assert_ne!(
        entry.metadata.content_hash.value, original_hash,
        "content hash must be recomputed for the redacted body",
    );
    assert!(
        !entry.search.normalized_text.contains("ghp_"),
        "search normalized_text leaked GH token: {:?}",
        entry.search.normalized_text,
    );
    assert!(
        !entry.search.normalized_text.contains("internal-77"),
        "search normalized_text leaked user-regex match: {:?}",
        entry.search.normalized_text,
    );
    assert!(
        !entry.search.tokens.iter().any(|tok| tok.contains("ghp_")),
        "tokens index leaked GH token: {:?}",
        entry.search.tokens,
    );
}

#[test]
fn store_redacted_does_not_mutate_private_or_public_entries() {
    // `apply_secret_handling` is a no-op for non-Secret entries, even when the
    // body holds something the redactor would rewrite. A Private clip (e.g.
    // flagged by the source-app denylist) or a Public one must keep its body,
    // search document, and representations untouched.
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    for sensitivity in [Sensitivity::Private, Sensitivity::Public] {
        let mut entry = EntryFactory::from_text("api_key = abcdefghijk");
        entry.sensitivity = sensitivity;
        let before = entry.clone();
        let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
        assert_eq!(action, SecretAction::Persist, "{sensitivity:?}");
        assert_eq!(entry, before, "{sensitivity:?} entry must not be rewritten");
    }
}

#[test]
fn store_redacted_drops_otp_only_body_without_mutation() {
    // An OTP-only body redacts to nothing but `[REDACTED]`, so under the
    // default `StoreRedacted` it is refused persistence entirely — storing it
    // would keep a zero-information row, and every such row would dedup into
    // one since the hash re-keys off the redacted bytes. The drop must leave
    // the entry completely unmutated (mirroring the Block arm) so the caller
    // discards it as-is.
    let raw = "482915";
    let mut entry = EntryFactory::from_text(raw);
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    // Classification blocks a detected code outright; this exercises the
    // fully-redacted drop for a Secret body that redacts to nothing.
    entry.sensitivity = Sensitivity::Secret;
    let hash_before = entry.metadata.content_hash.value.clone();
    let preview_before = entry.search.preview.clone();
    let pending_before = entry.pending_representations.clone();

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
    assert_eq!(action, SecretAction::Drop(SecretDropReason::FullyRedacted));
    // Nothing about the entry may change on the drop path.
    assert_eq!(entry.plain_text(), Some(raw), "body must stay raw on drop");
    assert_eq!(entry.metadata.content_hash.value, hash_before);
    assert_eq!(entry.search.preview, preview_before);
    assert_eq!(entry.pending_representations, pending_before);
}

#[test]
fn store_redacted_keeps_bare_credit_card_body_masked() {
    // A clip that is nothing but a PAN used to redact to a bare `[REDACTED]`
    // and be dropped, which silently lost any number mistaken for a card.
    // The masked marker keeps the last four digits, so the row persists —
    // visible and deletable — and cards whose last four differ stay
    // distinct rows.
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    let mut hashes = Vec::new();
    for (raw, expected) in [
        ("4111 1111 1111 1111", "[REDACTED ••••1111]"),
        ("5555555555554444", "[REDACTED ••••4444]"),
    ] {
        let mut entry = EntryFactory::from_text(raw);
        entry.sensitivity = classifier.classify(&entry).sensitivity;
        assert_eq!(entry.sensitivity, Sensitivity::Secret);

        let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
        assert_eq!(action, SecretAction::Persist, "{raw:?} must persist");
        assert_eq!(entry.plain_text(), Some(expected));
        assert_eq!(entry.search.preview, expected);
        assert!(
            !contains_digit_run_at_least(&entry.search.normalized_text, 5),
            "PAN digits leaked into normalized_text: {:?}",
            entry.search.normalized_text,
        );
        hashes.push(entry.metadata.content_hash.value.clone());
    }
    assert_ne!(
        hashes[0], hashes[1],
        "cards with different last four digits must not dedup",
    );
}

#[test]
fn store_redacted_drops_bare_password_pattern_body() {
    // A body the built-in `password:`-style pattern consumes in full leaves
    // only `[REDACTED]`, so it is dropped too. If the pattern ever leaves a
    // residue this assertion pins that the drop only fires when the whole
    // body is consumed.
    let raw = "password: hunter2secret";
    let redacted = redact_text(raw);
    assert!(
        is_fully_redacted(&redacted),
        "expected the password pattern to consume the whole body, got: {redacted:?}",
    );
    let mut entry = EntryFactory::from_text(raw);
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    assert_eq!(entry.sensitivity, Sensitivity::Secret);

    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreRedacted);
    assert_eq!(action, SecretAction::Drop(SecretDropReason::FullyRedacted));
    assert_eq!(entry.plain_text(), Some(raw), "body must stay raw on drop");
}

#[test]
fn is_fully_redacted_edge_cases() {
    // Empty / no-marker bodies never count as fully redacted (an image's
    // empty plain projection must not trip the drop).
    assert!(!is_fully_redacted(""));
    assert!(!is_fully_redacted("no markers here"));
    // Marker plus only-whitespace surroundings is fully redacted.
    assert!(is_fully_redacted("[REDACTED]"));
    assert!(is_fully_redacted(" [REDACTED]\n"));
    assert!(is_fully_redacted("[REDACTED]\n[REDACTED]"));
    // Residual non-whitespace structure (text or punctuation) keeps it.
    assert!(!is_fully_redacted("token = [REDACTED]"));
    assert!(!is_fully_redacted("[REDACTED], [REDACTED]"));
}

#[test]
fn store_full_keeps_credit_card_in_body() {
    // `StoreFull` is the explicit "keep raw" opt-in; the body should
    // survive the call intact. The preview half is exercised by the
    // capture-loop tests so it's not duplicated here.
    let pan = "4111 1111 1111 1111";
    let mut entry = EntryFactory::from_text(pan);
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    assert_eq!(entry.sensitivity, Sensitivity::Secret);
    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::StoreFull);
    assert_eq!(action, SecretAction::Persist);
    assert_eq!(entry.plain_text(), Some(pan));
}

#[test]
fn block_drops_credit_card_secret_without_mutating_body() {
    let pan = "4111 1111 1111 1111";
    let mut entry = EntryFactory::from_text(pan);
    let classifier = SensitivityClassifier::try_new(AppSettings::default()).unwrap();
    entry.sensitivity = classifier.classify(&entry).sensitivity;
    let action = classifier.apply_secret_handling(&mut entry, SecretHandling::Block);
    assert_eq!(
        action,
        SecretAction::Drop(SecretDropReason::BlockedBySetting)
    );
    // Block returns Drop so the caller throws the entry away; body
    // must not be touched on the way out.
    assert_eq!(entry.plain_text(), Some(pan));
}

#[test]
fn redacts_card_numbers_touching_letters_or_cjk_text() {
    // Candidates are delimited by digits, not word boundaries, so a PAN
    // written straight after a label or inside Japanese prose is scrubbed.
    for (raw, expected) in [
        ("PAN4111111111111111", "PAN[REDACTED ••••1111]"),
        (
            "カード4111111111111111です",
            "カード[REDACTED ••••1111]です",
        ),
        ("card:4111-1111-1111-1111.", "card:[REDACTED ••••1111]."),
        ("番号は4111 1111 1111 1111", "番号は[REDACTED ••••1111]"),
    ] {
        assert_eq!(redact_text(raw), expected, "{raw:?}");
        let entry = EntryFactory::from_text(raw);
        let result = SensitivityClassifier::try_new(AppSettings::default())
            .unwrap()
            .classify(&entry);
        assert_eq!(result.sensitivity, Sensitivity::Secret, "{raw:?}");
    }
}

#[test]
fn redacts_card_numbers_next_to_other_digit_groups() {
    // Digits trailing or leading a PAN across a separator must not hide it,
    // and two cards separated by a space are each scrubbed.
    for (raw, expected) in [
        ("4111 1111 1111 1111 123", "[REDACTED ••••1111] 123"),
        ("1234 4111111111111111", "1234 [REDACTED ••••1111]"),
        (
            "4111 1111 1111 1111 5555 5555 5555 4444",
            "[REDACTED ••••1111] [REDACTED ••••4444]",
        ),
    ] {
        assert_eq!(redact_text(raw), expected, "{raw:?}");
    }
    // A PAN glued to further digits is part of a longer number, not a card.
    let glued = "41111111111111119";
    assert_eq!(redact_text(glued), glued);
}
