use serde::{Deserialize, Serialize};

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

#[cfg(test)]
mod tests {
    use super::CombineSeparator;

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
