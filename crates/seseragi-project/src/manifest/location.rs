use serde::Deserialize;
use std::collections::BTreeMap;
use std::ops::Range;
use toml::Spanned;
use unicode_normalization::UnicodeNormalization;

#[derive(Deserialize)]
struct ExportValues {
    #[serde(default)]
    exports: BTreeMap<Spanned<String>, Spanned<String>>,
}

#[derive(Deserialize)]
struct RunValues {
    run: Option<RunSeedValue>,
}

#[derive(Deserialize)]
struct RunSeedValue {
    hash_seed: Option<Spanned<toml::Value>>,
}

/// Where `[exports]` names the target of `key`.
pub(crate) fn export_target_range(source: &str, key: &str) -> Option<Range<usize>> {
    toml::from_str::<ExportValues>(source)
        .ok()?
        .exports
        .into_iter()
        .find(|(name, _)| name.get_ref().nfc().eq(key.chars()))
        .map(|(_, target)| target.span())
}

/// Where `[run]` gives `hash_seed`.
pub(crate) fn hash_seed_range(source: &str) -> Option<Range<usize>> {
    toml::from_str::<RunValues>(source)
        .ok()?
        .run?
        .hash_seed
        .map(|seed| seed.span())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_values_in_the_source() {
        let source = "[exports]\n\".\" = \"lib\"\n\"x\" = \"other\"\n[run]\nhash_seed = -7\n";
        assert_eq!(
            &source[export_target_range(source, "x").unwrap()],
            "\"other\""
        );
        assert_eq!(export_target_range(source, "y"), None);
        assert_eq!(&source[hash_seed_range(source).unwrap()], "-7");
        assert_eq!(hash_seed_range("[run]\n"), None);
    }
}
