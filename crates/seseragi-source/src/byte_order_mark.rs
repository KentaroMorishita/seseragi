use std::{fs, io, path::Path};

/// The mark that some editors write at the start of a UTF-8 file.
pub const BYTE_ORDER_MARK: char = '\u{feff}';

/// Reads a Seseragi source file without its byte order mark, so positions in
/// the text match the columns that an editor shows.
pub fn read_source(path: impl AsRef<Path>) -> io::Result<String> {
    fs::read_to_string(path).map(strip_byte_order_mark)
}

/// Removes one byte order mark at the start of `source`.
pub fn strip_byte_order_mark(mut source: String) -> String {
    if source.starts_with(BYTE_ORDER_MARK) {
        source.remove(0);
    }
    source
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_only_one_mark_at_the_start() {
        for (source, expected) in [
            ("\u{feff}let x = 1", "let x = 1"),
            ("\u{feff}\u{feff}x", "\u{feff}x"),
            ("x\u{feff}", "x\u{feff}"),
            ("", ""),
        ] {
            assert_eq!(strip_byte_order_mark(source.to_owned()), expected);
        }
    }
}
