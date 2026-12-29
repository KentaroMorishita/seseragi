use std::fmt;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ModulePath(String);

// Host Path parsing only recognizes a drive prefix on Windows.
pub(crate) fn has_drive_prefix(value: &str) -> bool {
    matches!(value.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
}

impl ModulePath {
    pub fn parse(value: &str) -> Result<Self, ModulePathError> {
        if value.is_empty() {
            return Err(ModulePathError::Empty);
        }
        let normalized = value.nfc().collect::<String>();
        if normalized.starts_with('/') || has_drive_prefix(&normalized) {
            return Err(ModulePathError::Absolute);
        }
        if normalized.contains('\\') {
            return Err(ModulePathError::Backslash);
        }
        if normalized.ends_with(".ssrg") {
            return Err(ModulePathError::ExtensionSuffix);
        }

        for (index, segment) in normalized.split('/').enumerate() {
            match segment {
                "" => return Err(ModulePathError::EmptySegment { index }),
                "." => return Err(ModulePathError::DotSegment { index }),
                ".." => return Err(ModulePathError::ParentSegment { index }),
                _ => {}
            }
        }
        Ok(Self(normalized))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn segments(&self) -> Vec<&str> {
        self.0.split('/').collect()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModulePathError {
    Empty,
    Absolute,
    Backslash,
    ExtensionSuffix,
    EmptySegment { index: usize },
    DotSegment { index: usize },
    ParentSegment { index: usize },
}

impl fmt::Display for ModulePathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("module path must not be empty"),
            Self::Absolute => formatter.write_str("module path must be relative to its root"),
            Self::Backslash => formatter.write_str("module path must use `/` separators"),
            Self::ExtensionSuffix => formatter.write_str("module path must omit `.ssrg`"),
            Self::EmptySegment { index } => {
                write!(formatter, "module path segment {index} is empty")
            }
            Self::DotSegment { index } => write!(formatter, "module path segment {index} is `.`"),
            Self::ParentSegment { index } => {
                write!(formatter, "module path segment {index} is `..`")
            }
        }
    }
}

impl std::error::Error for ModulePathError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_module_paths_to_unicode_nfc() {
        assert_eq!(
            unicode_normalization::UNICODE_VERSION,
            seseragi_syntax::unicode::UNICODE_VERSION_TUPLE
        );
        let decomposed = ModulePath::parse("model/cafe\u{301}").unwrap();
        let composed = ModulePath::parse("model/café").unwrap();

        assert_eq!(decomposed, composed);
        assert_eq!(decomposed.as_str(), "model/café");
    }

    #[test]
    fn checks_drive_prefixes_after_nfc_normalization() {
        for path in ["K:/lib", "K:lib", "\u{212A}:/lib", "\u{212A}:lib"] {
            assert_eq!(ModulePath::parse(path), Err(ModulePathError::Absolute));
        }
        assert_eq!(ModulePath::parse("\u{212A}/lib").unwrap().as_str(), "K/lib");
    }

    #[test]
    fn rejects_noncanonical_manifest_module_path_shapes() {
        assert_eq!(ModulePath::parse("").unwrap_err(), ModulePathError::Empty);
        assert_eq!(
            ModulePath::parse("/main").unwrap_err(),
            ModulePathError::Absolute
        );
        assert_eq!(
            ModulePath::parse("game\\main").unwrap_err(),
            ModulePathError::Backslash
        );
        assert_eq!(
            ModulePath::parse("game/main.ssrg").unwrap_err(),
            ModulePathError::ExtensionSuffix
        );
        assert_eq!(
            ModulePath::parse("game//main").unwrap_err(),
            ModulePathError::EmptySegment { index: 1 }
        );
        assert_eq!(
            ModulePath::parse("game/../main").unwrap_err(),
            ModulePathError::ParentSegment { index: 1 }
        );
    }
}
