use serde::{Deserialize, Serialize};

use super::{ContentKind, EntryId, Sensitivity, is_text_safe_for_default_output};

/// What goes between the bodies of a combined copy or paste.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineSeparator {
    /// One entry per line.
    #[default]
    Newline,
    /// An empty line between entries, so multi-line bodies stay apart.
    BlankLine,
    /// A single space, joining short fragments into one line.
    Space,
}

impl CombineSeparator {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Newline => "\n",
            Self::BlankLine => "\n\n",
            Self::Space => " ",
        }
    }
}

/// One entry of a combined copy or paste, as it was when the user picked it.
///
/// A join takes exactly the entries it is given: one that is gone, has turned
/// sensitive or holds another body by now stops the whole join, so what lands
/// on the clipboard is what the user chose. Rows the join never takes (see
/// [`joins_as_text`]) are left out by the caller, which can tell the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinePart {
    pub id: EntryId,
    /// The entry's `content_hash` value when it was picked; see
    /// [`super::SearchResult::content_hash`].
    pub content_hash: String,
}

/// Whether a combined copy takes such a row at all: text-like content that is
/// safe to output by default.
#[must_use]
pub const fn joins_as_text(kind: ContentKind, sensitivity: Sensitivity) -> bool {
    matches!(
        kind,
        ContentKind::Text | ContentKind::Url | ContentKind::Code | ContentKind::RichText
    ) && is_text_safe_for_default_output(sensitivity)
}

#[cfg(test)]
mod tests {
    use super::{CombinePart, CombineSeparator, ContentKind, EntryId, Sensitivity, joins_as_text};

    #[test]
    fn parts_read_the_palettes_camel_case_keys() {
        let id = EntryId::new();
        let part: CombinePart =
            serde_json::from_str(&format!(r#"{{"id":"{id}","contentHash":"abc"}}"#)).unwrap();
        assert_eq!(part.id, id);
        assert_eq!(part.content_hash, "abc");
    }

    #[test]
    fn only_safe_text_like_rows_join() {
        assert!(joins_as_text(ContentKind::Text, Sensitivity::Unknown));
        assert!(joins_as_text(ContentKind::RichText, Sensitivity::Public));
        assert!(!joins_as_text(ContentKind::Image, Sensitivity::Public));
        assert!(!joins_as_text(ContentKind::FileList, Sensitivity::Public));
        assert!(!joins_as_text(ContentKind::Text, Sensitivity::Private));
        assert!(!joins_as_text(ContentKind::Text, Sensitivity::Secret));
        assert!(!joins_as_text(ContentKind::Text, Sensitivity::Blocked));
    }

    #[test]
    fn separators_render_as_their_text() {
        assert_eq!(CombineSeparator::default().as_str(), "\n");
        assert_eq!(CombineSeparator::BlankLine.as_str(), "\n\n");
        assert_eq!(CombineSeparator::Space.as_str(), " ");
    }

    #[test]
    fn separators_use_snake_case_on_the_wire() {
        let json = serde_json::to_string(&CombineSeparator::BlankLine).unwrap();
        assert_eq!(json, "\"blank_line\"");
    }
}
