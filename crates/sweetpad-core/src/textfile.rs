//! Reading and writing `.txt` files outside the app (Open, Save, Save As).

use std::fs;
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::fsio::atomic_write;
pub use crate::index::FileStamp;
pub use crate::note::LineEnding;

/// Files larger than this are refused by Open.
pub const MAX_OPEN_BYTES: u64 = 10 * 1024 * 1024;
/// A NUL byte in this many leading bytes means the file is binary.
const BINARY_SNIFF_BYTES: usize = 8192;
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// A text file as SweetPad holds it: content with `\n` line breaks only.
#[derive(Debug, Clone, PartialEq)]
pub struct TextFile {
    pub content: String,
    pub line_ending: LineEnding,
    pub stamp: FileStamp,
}

#[derive(Debug)]
pub enum OpenError {
    TooLarge { len: u64 },
    Binary,
    Io(io::Error),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::TooLarge { .. } => f.write_str("This file is larger than 10 MB."),
            OpenError::Binary => f.write_str("This looks like a binary file, not text."),
            OpenError::Io(e) => write!(f, "Couldn't open the file: {e}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// Reads a text file for editing: size and binary checks, BOM stripped, invalid UTF-8
/// replaced, line endings normalized to `\n` (the original style is returned).
pub fn read_text_file(path: &Path) -> Result<TextFile, OpenError> {
    let len = fs::metadata(path).map_err(OpenError::Io)?.len();
    if len > MAX_OPEN_BYTES {
        return Err(OpenError::TooLarge { len });
    }
    let bytes = fs::read(path).map_err(OpenError::Io)?;
    if bytes[..bytes.len().min(BINARY_SNIFF_BYTES)].contains(&0) {
        return Err(OpenError::Binary);
    }
    let stamp = file_stamp(path).map_err(OpenError::Io)?;
    let body = bytes.strip_prefix(UTF8_BOM).unwrap_or(&bytes);
    let text = String::from_utf8_lossy(body);
    Ok(TextFile {
        line_ending: detect_line_ending(&text),
        content: normalize_newlines(&text),
        stamp,
    })
}

/// Writes `content` (with `\n` breaks) using `line_ending`, atomically; returns the
/// file's new stamp.
pub fn write_text_file(
    path: &Path,
    content: &str,
    line_ending: LineEnding,
) -> io::Result<FileStamp> {
    atomic_write(path, &encode(content, line_ending))?;
    file_stamp(path)
}

/// File bytes for `content` (with `\n` breaks) in the given line ending style.
pub fn encode(content: &str, line_ending: LineEnding) -> Vec<u8> {
    match line_ending {
        LineEnding::Lf => content.as_bytes().to_vec(),
        LineEnding::Crlf => content.replace('\n', "\r\n").into_bytes(),
    }
}

pub fn file_stamp(path: &Path) -> io::Result<FileStamp> {
    let metadata = fs::metadata(path)?;
    let mtime_ms = metadata
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Ok(FileStamp {
        mtime_ms,
        len: metadata.len(),
    })
}

/// True when the file exists and its size or modification time differ from `known`.
/// A missing file returns false: the caller treats "deleted" on its own.
pub fn changed_on_disk(path: &Path, known: &FileStamp) -> bool {
    file_stamp(path).is_ok_and(|now| now != *known)
}

/// `\r\n` and lone `\r` → `\n`.
pub fn normalize_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The style of the first line break; CRLF (the Windows default) when there is none.
fn detect_line_ending(text: &str) -> LineEnding {
    match text.find(['\n', '\r']) {
        Some(i) if text.as_bytes()[i] == b'\n' => LineEnding::Lf,
        _ => LineEnding::Crlf,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn reads_utf8_with_bom() {
        let dir = tmp();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, b"\xEF\xBB\xBFhello").unwrap();
        let f = read_text_file(&p).unwrap();
        assert_eq!(f.content, "hello");
        assert_eq!(f.stamp.len, 8);
    }

    #[test]
    fn invalid_utf8_is_replaced() {
        let dir = tmp();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, b"a\xFFb").unwrap();
        assert_eq!(read_text_file(&p).unwrap().content, "a\u{FFFD}b");
    }

    #[test]
    fn rejects_large_file() {
        let dir = tmp();
        let p = dir.path().join("big.txt");
        let f = std::fs::File::create(&p).unwrap();
        f.set_len(MAX_OPEN_BYTES + 1).unwrap();
        assert!(
            matches!(read_text_file(&p), Err(OpenError::TooLarge { len }) if len == MAX_OPEN_BYTES + 1)
        );
    }

    #[test]
    fn rejects_binary() {
        let dir = tmp();
        let p = dir.path().join("x.bin");
        std::fs::write(&p, b"MZ\x00\x01\x02").unwrap();
        assert!(matches!(read_text_file(&p), Err(OpenError::Binary)));
    }

    #[test]
    fn nul_after_sniff_window_is_text() {
        let dir = tmp();
        let p = dir.path().join("x.txt");
        let mut bytes = vec![b'a'; 9000];
        bytes[8500] = 0;
        std::fs::write(&p, &bytes).unwrap();
        assert!(read_text_file(&p).is_ok());
    }

    #[test]
    fn missing_file_is_io_error() {
        let dir = tmp();
        assert!(matches!(
            read_text_file(&dir.path().join("no.txt")),
            Err(OpenError::Io(_))
        ));
    }

    #[test]
    fn crlf_round_trip() {
        let dir = tmp();
        let p = dir.path().join("w.txt");
        std::fs::write(&p, b"a\r\nb\r\n").unwrap();
        let f = read_text_file(&p).unwrap();
        assert_eq!(f.content, "a\nb\n");
        assert_eq!(f.line_ending, LineEnding::Crlf);
        let stamp = write_text_file(&p, &f.content, f.line_ending).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"a\r\nb\r\n");
        assert_eq!(stamp.len, 6);
    }

    #[test]
    fn lf_file_stays_lf() {
        let dir = tmp();
        let p = dir.path().join("u.txt");
        std::fs::write(&p, b"a\nb").unwrap();
        let f = read_text_file(&p).unwrap();
        assert_eq!(f.line_ending, LineEnding::Lf);
        write_text_file(&p, &f.content, f.line_ending).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"a\nb");
    }

    #[test]
    fn file_without_newline_defaults_to_crlf() {
        let dir = tmp();
        let p = dir.path().join("one.txt");
        std::fs::write(&p, b"single line").unwrap();
        assert_eq!(read_text_file(&p).unwrap().line_ending, LineEnding::Crlf);
    }

    #[test]
    fn lone_cr_normalized() {
        let dir = tmp();
        let p = dir.path().join("mac.txt");
        std::fs::write(&p, b"a\rb").unwrap();
        assert_eq!(read_text_file(&p).unwrap().content, "a\nb");
    }

    #[test]
    fn detects_external_change() {
        let dir = tmp();
        let p = dir.path().join("c.txt");
        let stamp = write_text_file(&p, "one", LineEnding::Lf).unwrap();
        assert!(!changed_on_disk(&p, &stamp));
        std::fs::write(&p, b"changed by another app").unwrap();
        assert!(changed_on_disk(&p, &stamp));
        std::fs::remove_file(&p).unwrap();
        assert!(
            !changed_on_disk(&p, &stamp),
            "a deleted file is handled separately"
        );
    }
}
