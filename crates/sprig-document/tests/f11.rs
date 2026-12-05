//! F-11 tests (TDD §13.3): a save writes exactly the text of the buffer, in
//! the byte form of the file. These tests block a merge when they fail
//! (fast CI job).

use std::{
    fs,
    path::{Path, PathBuf},
};

use proptest::prelude::*;
use sprig_document::{
    BOM, ByteFormat, Document, LineEnding, Rope, SaveOutcome, decode, encode, load,
};

/// The corpus of files that open editable.
fn corpus_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/roundtrip")
}

/// The files of the corpus, sorted. Files in `read-only/` are not in it.
fn corpus() -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(corpus_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    files
}

/// Copy `file` into a new temp folder and load it from there.
fn load_copy(file: &Path) -> (tempfile::TempDir, PathBuf, Document) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(file.file_name().unwrap());
    fs::copy(file, &path).unwrap();
    let doc = load(&path).unwrap();
    (dir, path, doc)
}

/// Save the document, which must not have changed on disk.
fn save(doc: &mut Document) {
    match doc
        .save_job(None)
        .expect("the document saves")
        .run()
        .unwrap()
    {
        SaveOutcome::Saved(saved) => doc.mark_saved(saved),
        SaveOutcome::ChangedOnDisk(_) => panic!("the file changed on disk"),
    }
}

#[test]
fn corpus_has_every_case() {
    let names: Vec<_> = corpus()
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    // TDD §13.3: LF, CRLF, BOM, no final newline, trailing spaces, tabs,
    // unaligned tables, mixed list markers, NFD Unicode, very long lines.
    for name in [
        "lf.md",
        "crlf.md",
        "bom-lf.md",
        "bom-crlf.md",
        "no-final-newline.md",
        "crlf-no-final-newline.md",
        "trailing-spaces.md",
        "tabs.md",
        "unaligned-table.md",
        "mixed-list-markers.md",
        "nfd-unicode.md",
        "long-lines.md",
        "empty.md",
    ] {
        assert!(names.iter().any(|n| n == name), "{name} is missing");
    }
}

#[test]
fn corpus_round_trips_byte_for_byte() {
    for file in corpus() {
        let original = fs::read(&file).unwrap();
        let (_dir, path, mut doc) = load_copy(&file);
        assert_eq!(doc.read_only(), None, "{file:?} opens read-only");
        assert!(!doc.is_dirty());
        // A forced save of the clean document.
        save(&mut doc);
        assert_eq!(fs::read(&path).unwrap(), original, "{file:?}");
    }
}

#[test]
fn read_only_files_are_never_saved() {
    for entry in fs::read_dir(corpus_dir().join("read-only")).unwrap() {
        let file = entry.unwrap().path();
        let (dir, _, doc) = load_copy(&file);
        assert!(doc.read_only().is_some(), "{file:?} opens editable");
        assert!(doc.save_job(None).is_none());
        assert!(doc.save_job(Some(dir.path().join("as.md"))).is_none());
    }
}

/// The index of the one byte that `saved` has more than `original`, if
/// that is the only difference.
fn single_insert(original: &[u8], saved: &[u8]) -> Option<usize> {
    if saved.len() != original.len() + 1 {
        return None;
    }
    let at = original
        .iter()
        .zip(saved)
        .position(|(a, b)| a != b)
        .unwrap_or(original.len());
    (saved[..at] == original[..at] && saved[at + 1..] == original[at..]).then_some(at)
}

#[test]
fn one_typed_character_changes_one_place() {
    for file in corpus() {
        let original = fs::read(&file).unwrap();
        let (_dir, path, mut doc) = load_copy(&file);
        // Type "X" in the middle of the text.
        let mut text = doc.text().to_string();
        let mut at = text.len() / 2;
        while !text.is_char_boundary(at) {
            at += 1;
        }
        text.insert(at, 'X');
        doc.set_text(Rope::from(text));
        assert!(doc.is_dirty());
        save(&mut doc);
        let saved = fs::read(&path).unwrap();
        let index = single_insert(&original, &saved);
        assert!(index.is_some(), "{file:?}: more than one change");
        assert_eq!(saved[index.unwrap()], b'X');
        assert!(!doc.is_dirty());
    }
}

/// Random file bytes that open editable: UTF-8 text with one line ending
/// style, an optional BOM and an optional final newline.
fn file_bytes() -> impl Strategy<Value = Vec<u8>> {
    let line = "[^\r\n]{0,40}";
    (
        prop::collection::vec(line, 1..12),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(lines, crlf, bom, final_newline)| {
            let ending = if crlf { "\r\n" } else { "\n" };
            let mut text = lines.join(ending);
            if final_newline {
                text.push_str(ending);
            }
            let mut bytes = if bom { BOM.to_vec() } else { Vec::new() };
            bytes.extend_from_slice(text.as_bytes());
            bytes
        })
}

proptest! {
    #[test]
    fn encode_inverts_decode(bytes in file_bytes()) {
        let decoded = decode(&bytes);
        prop_assert_eq!(decoded.read_only(), None);
        prop_assert!(!decoded.text.contains('\r'));
        prop_assert_eq!(encode(&decoded.text, decoded.format), bytes);
    }

    #[test]
    fn decode_inverts_encode(
        lines in prop::collection::vec("[^\r\n]{0,40}", 1..12),
        crlf in any::<bool>(),
        bom in any::<bool>(),
    ) {
        let text = lines.join("\n");
        // A leading U+FEFF reads back as a BOM: the bytes are the same,
        // so F-11 holds, but the text has one char less.
        prop_assume!(!text.starts_with('\u{feff}'));
        let format = ByteFormat {
            bom,
            line_ending: if crlf { LineEnding::CrLf } else { LineEnding::Lf },
            final_newline: text.ends_with('\n'),
        };
        let decoded = decode(&encode(&text, format));
        prop_assert_eq!(decoded.text, text);
    }
}
