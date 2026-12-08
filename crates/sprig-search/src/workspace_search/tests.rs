// The tests compare lists of match ranges, and many lists have one range.
#![allow(clippy::single_range_in_vec_init)]

use std::{
    fs,
    sync::mpsc::{Receiver, channel},
    time::{Duration, SystemTime},
};

use sprig_workspace::FileIndex;
use tempfile::TempDir;

use super::*;

/// How long a test waits for a search event before it fails.
const EVENT_TIMEOUT: Duration = Duration::from_secs(10);

/// Time per event of the slow sink in the stop test: 500 files take 5 s.
const SLOW_SINK_DELAY: Duration = Duration::from_millis(10);

fn workspace(files: &[(&str, &[u8])]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, bytes) in files {
        let full = dir.path().join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, bytes).unwrap();
    }
    dir
}

fn request(dir: &TempDir, query: SearchQuery) -> SearchRequest {
    SearchRequest {
        root: dir.path().to_path_buf(),
        files: FileIndex::build(dir.path()).files().clone(),
        open_texts: HashMap::new(),
        query,
    }
}

fn text_query(text: &str) -> SearchQuery {
    SearchQuery {
        find: FindQuery::new(text),
        ..SearchQuery::default()
    }
}

fn start(request: SearchRequest) -> (SearchHandle, Receiver<SearchEvent>) {
    let (sender, receiver) = channel();
    let handle = search(request, move |event| {
        let _ = sender.send(event);
    })
    .unwrap();
    (handle, receiver)
}

/// Run a search to its end.
fn run(request: SearchRequest) -> (Vec<FileMatches>, SearchSummary) {
    let (handle, receiver) = start(request);
    let mut files = Vec::new();
    loop {
        match receiver.recv_timeout(EVENT_TIMEOUT).unwrap() {
            SearchEvent::File(found) => files.push(found),
            SearchEvent::Skipped { .. } => {}
            SearchEvent::Done(summary) => {
                handle.wait();
                assert!(receiver.try_recv().is_err(), "an event after Done");
                return (files, summary);
            }
        }
    }
}

fn paths(files: &[FileMatches]) -> Vec<String> {
    files
        .iter()
        .map(|found| found.path.to_string_lossy().into_owned())
        .collect()
}

/// The matches as offsets in the document text: line start + range. The
/// same values as `Matcher::find_all` gives (open at a match, M2-03).
fn document_ranges(text: &str, found: &FileMatches) -> Vec<Range<usize>> {
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    found
        .lines
        .iter()
        .flat_map(|line| {
            let start = line_starts[line.number - 1];
            line.ranges
                .iter()
                .map(move |range| start + range.start..start + range.end)
        })
        .collect()
}

/// Cases that the find bar tests use too (`sprig_document::find`): the
/// search must give the same matches.
fn shared_cases() -> Vec<(FindQuery, &'static str)> {
    let q = FindQuery::new;
    vec![
        (q("foo"), "Foo foo FOO\nfoo"),
        (
            FindQuery {
                case_sensitive: true,
                ..q("foo")
            },
            "Foo foo FOO",
        ),
        (q("ärger"), "Ärger ärger ÄRGER Straße"),
        (q("σ"), "Σ σ ς"),
        (q("a.b"), "a.b axb"),
        (q("[x]"), "[x] x"),
        (q("$1"), "cost $1"),
        (
            FindQuery {
                whole_word: true,
                ..q("cat")
            },
            "cat concat cat_x cat. (cat) catty",
        ),
        (
            FindQuery {
                whole_word: true,
                ..q("(cat)")
            },
            "cat (cat) x(cat)",
        ),
        (
            FindQuery {
                whole_word: true,
                ..q("café")
            },
            "café cafés",
        ),
        (
            FindQuery {
                whole_word: true,
                regex: true,
                ..q(r"c\w+")
            },
            "cat concat xcat",
        ),
        (
            FindQuery {
                regex: true,
                ..q(r"^#+ \w+$")
            },
            "# One\ntext\n## Two\n",
        ),
        (
            FindQuery {
                regex: true,
                ..q(r"\d+")
            },
            "a1 b22\nc333",
        ),
        (
            FindQuery {
                regex: true,
                ..q("x*")
            },
            "abxc\nxx",
        ),
        (
            FindQuery {
                regex: true,
                ..q(r"one\ntwo")
            },
            "zero\none\ntwo\none",
        ),
    ]
}

#[test]
fn matches_are_the_same_as_the_find_bar() {
    for (find, text) in shared_cases() {
        let dir = workspace(&[("a.md", text.as_bytes())]);
        let query = SearchQuery {
            find: find.clone(),
            ..SearchQuery::default()
        };
        let (files, summary) = run(request(&dir, query));
        let expected = Matcher::new(&find).unwrap().unwrap().find_all(text);
        let found = files
            .first()
            .map(|found| document_ranges(text, found))
            .unwrap_or_default();
        assert_eq!(found, expected, "{find:?} in {text:?}");
        assert_eq!(summary.matches, expected.len());
    }
}

#[test]
fn lines_numbers_ranges_and_previews() {
    let dir = workspace(&[("a.md", b"one cat\nno\ncat and cat\n")]);
    let (files, summary) = run(request(&dir, text_query("cat")));
    assert_eq!(paths(&files), ["a.md"]);
    let lines = &files[0].lines;
    assert_eq!(lines.len(), 2);
    assert_eq!(
        (lines[0].number, lines[0].text.as_str(), &lines[0].ranges),
        (1, "one cat", &vec![4..7])
    );
    assert_eq!(
        (lines[1].number, lines[1].text.as_str(), &lines[1].ranges),
        (3, "cat and cat", &vec![0..3, 8..11])
    );
    assert_eq!(
        summary,
        SearchSummary {
            files_searched: 1,
            files_with_matches: 1,
            matches: 3,
            ..SearchSummary::default()
        }
    );
}

#[test]
fn a_match_across_lines_is_in_its_first_line() {
    let dir = workspace(&[("a.md", b"zero\none\ntwo\n")]);
    let query = SearchQuery {
        find: FindQuery {
            regex: true,
            ..FindQuery::new(r"ne\ntw")
        },
        ..SearchQuery::default()
    };
    let (files, _) = run(request(&dir, query));
    let line = &files[0].lines[0];
    assert_eq!((line.number, line.text.as_str()), (2, "one"));
    assert_eq!(line.ranges, [1..6]);
    assert_eq!(line.text_ranges().collect::<Vec<_>>(), [1..3]);
}

#[test]
fn crlf_bom_and_utf16_give_document_lines_and_ranges() {
    let mut utf16_le = vec![0xFF, 0xFE];
    let mut utf16_be = vec![0xFE, 0xFF];
    for unit in "x\r\nmy cat\r\n".encode_utf16() {
        utf16_le.extend_from_slice(&unit.to_le_bytes());
        utf16_be.extend_from_slice(&unit.to_be_bytes());
    }
    let dir = workspace(&[
        ("bom.md", b"\xEF\xBB\xBFcat\n"),
        ("crlf.md", b"a\r\nb cat\r\n"),
        ("legacy.md", b"caf\xE9 cat\n"),
        ("utf16be.md", &utf16_be),
        ("utf16le.md", &utf16_le),
    ]);
    let (files, summary) = run(request(&dir, text_query("cat")));
    let lines: Vec<_> = files
        .iter()
        .map(|found| {
            let line = &found.lines[0];
            (line.number, line.text.as_str(), line.ranges.clone())
        })
        .collect();
    assert_eq!(
        lines,
        [
            (1, "cat", vec![0..3]),
            (2, "b cat", vec![2..5]),
            // windows-1252 (F-10): "é" is 2 bytes in the document text.
            (1, "café cat", vec![6..9]),
            (2, "my cat", vec![3..6]),
            (2, "my cat", vec![3..6]),
        ]
    );
    assert_eq!(summary.skipped_binary, 0);
}

#[test]
fn a_long_line_preview_is_cut_around_its_first_match() {
    let before = "a".repeat(1000);
    let after = "b".repeat(1000);
    let line = format!("{before}é cat {after}");
    let dir = workspace(&[("a.md", format!("x\n{line}\n").as_bytes())]);
    let (files, _) = run(request(&dir, text_query("cat")));
    let found = &files[0].lines[0];
    assert_eq!(found.number, 2);
    let match_start = before.len() + "é ".len();
    assert_eq!(found.ranges, [match_start..match_start + 3]);
    assert_eq!(found.text.chars().count(), MAX_PREVIEW_LINE_CHARS);
    assert!(found.text_start > 0 && found.cut_end);
    assert_eq!(&line[found.text_start..][..found.text.len()], found.text);
    let in_text: Vec<_> = found.text_ranges().collect();
    assert_eq!(in_text.len(), 1);
    assert_eq!(&found.text[in_text[0].clone()], "cat");
    assert_eq!(
        found.text[..in_text[0].start].chars().count(),
        PREVIEW_CHARS_BEFORE_MATCH
    );
}

#[test]
fn results_come_in_index_order() {
    let names: Vec<String> = (0..300).map(|i| format!("d{}/f{i:03}.md", i % 7)).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(|name| (name.as_str(), b"cat\n".as_slice()))
        .collect();
    let dir = workspace(&files);
    let request = request(&dir, text_query("cat"));
    let index: Vec<String> = request
        .files
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let (found, summary) = run(request);
    assert_eq!(paths(&found), index);
    assert_eq!(summary.files_with_matches, 300);
}

#[test]
fn include_and_exclude_globs() {
    let dir = workspace(&[
        ("a.md", b"cat"),
        ("a.txt", b"cat"),
        ("docs/b.md", b"cat"),
        ("docs/deep/c.md", b"cat"),
        ("notes/d.md", b"cat"),
        ("x/notes/e.md", b"cat"),
        ("x/docs/f.md", b"cat"),
    ]);
    let found = |include: &str, exclude: &str| {
        let query = SearchQuery {
            include: include.into(),
            exclude: exclude.into(),
            ..text_query("cat")
        };
        paths(&run(request(&dir, query)).0)
    };
    assert_eq!(found("*.txt", ""), ["a.txt"]);
    assert_eq!(found("docs/*.md", ""), ["docs/b.md"]);
    assert_eq!(found("/docs", ""), ["docs/b.md", "docs/deep/c.md"]);
    assert_eq!(found("./docs/**/*.md", ""), ["docs/b.md", "docs/deep/c.md"]);
    assert_eq!(found("notes", ""), ["notes/d.md", "x/notes/e.md"]);
    assert_eq!(
        found(" notes/ , *.txt ", ""),
        ["a.txt", "notes/d.md", "x/notes/e.md"]
    );
    assert_eq!(found("*.md", "docs, notes"), ["a.md"]);
    assert_eq!(
        found("*.md", "/docs"),
        ["a.md", "notes/d.md", "x/docs/f.md", "x/notes/e.md"]
    );
    assert_eq!(found("", "*.md"), ["a.txt"]);
    assert_eq!(
        found(",", " "),
        paths(&run(request(&dir, text_query("cat"))).0)
    );
}

#[test]
fn a_comma_inside_braces_or_a_class_does_not_split() {
    assert_eq!(split_globs("*.{md,txt}, docs"), ["*.{md,txt}", " docs"]);
    assert_eq!(split_globs("a[,]b,c"), ["a[,]b", "c"]);
    assert_eq!(split_globs(r"a\,b,c"), [r"a\,b", "c"]);
    assert_eq!(split_globs("{a,{b,c}},d"), ["{a,{b,c}}", "d"]);
    assert_eq!(split_globs(""), [""]);

    let dir = workspace(&[
        ("a.md", b"cat"),
        ("a.txt", b"cat"),
        ("a.json", b"cat"),
        ("docs/b.md", b"cat"),
        ("notes/c.md", b"cat"),
    ]);
    let found = |include: &str, exclude: &str| {
        let query = SearchQuery {
            include: include.into(),
            exclude: exclude.into(),
            ..text_query("cat")
        };
        paths(&run(request(&dir, query)).0)
    };
    assert_eq!(
        found("*.{md,txt}", ""),
        ["a.md", "a.txt", "docs/b.md", "notes/c.md"]
    );
    assert_eq!(found("*.{md,txt}", "{docs,notes}"), ["a.md", "a.txt"]);
}

#[test]
fn a_read_stops_after_the_limit() {
    let dir = workspace(&[("a.md", b"abcd")]);
    let path = dir.path().join("a.md");
    assert_eq!(read_at_most(&path, 4).unwrap(), Some(b"abcd".to_vec()));
    assert_eq!(read_at_most(&path, 3).unwrap(), None);
    assert!(read_at_most(&dir.path().join("gone.md"), 3).is_err());
}

#[test]
fn bad_glob_and_bad_regex_are_errors() {
    let dir = workspace(&[("a.md", b"cat")]);
    let bad_glob = SearchQuery {
        exclude: "*.md, a[".into(),
        ..text_query("cat")
    };
    match search(request(&dir, bad_glob), |_| {}) {
        Err(SearchError::Glob { glob, .. }) => assert_eq!(glob, "a["),
        other => panic!("{other:?}"),
    }
    let bad_regex = SearchQuery {
        find: FindQuery {
            regex: true,
            ..FindQuery::new("(")
        },
        ..SearchQuery::default()
    };
    assert!(matches!(
        search(request(&dir, bad_regex), |_| {}),
        Err(SearchError::Pattern(_))
    ));
}

#[test]
fn an_empty_query_finds_nothing() {
    let dir = workspace(&[("a.md", b"cat")]);
    let (files, summary) = run(request(&dir, text_query("")));
    assert!(files.is_empty());
    assert_eq!(summary, SearchSummary::default());
}

#[test]
fn ignored_and_never_shown_files_are_not_searched() {
    let dir = workspace(&[
        (".ignore", b"build/\n"),
        ("build/out.md", b"cat"),
        (".DS_Store", b"cat"),
        ("._a.md", b"cat"),
        (".github/x.md", b"cat"),
        ("a.md", b"cat"),
    ]);
    let (files, _) = run(request(&dir, text_query("cat")));
    assert_eq!(paths(&files), [".github/x.md", "a.md"]);
}

#[test]
fn binary_large_and_unreadable_files_are_counted_not_shown() {
    let large = vec![b'c'; usize::try_from(MAX_SEARCH_FILE_BYTES).unwrap() + 1];
    let dir = workspace(&[
        ("a.md", b"cat"),
        ("bin.md", b"cat\0cat"),
        ("large.md", &large),
        ("gone.md", b"cat"),
    ]);
    let request = request(&dir, text_query("cat"));
    fs::remove_file(dir.path().join("gone.md")).unwrap();
    let (files, summary) = run(request);
    assert_eq!(paths(&files), ["a.md"]);
    assert_eq!(
        summary,
        SearchSummary {
            files_searched: 4,
            files_with_matches: 1,
            matches: 1,
            skipped_binary: 1,
            skipped_large: 1,
            unreadable: 1,
            limit_reached: false,
        }
    );
}

#[test]
fn each_skipped_file_is_reported_with_its_reason_in_order() {
    let large = vec![b'c'; usize::try_from(MAX_SEARCH_FILE_BYTES).unwrap() + 1];
    let dir = workspace(&[
        ("a.md", b"cat"),
        ("bin.md", b"cat\0cat"),
        ("gone.md", b"cat"),
        ("large.md", &large),
    ]);
    let request = request(&dir, text_query("cat"));
    fs::remove_file(dir.path().join("gone.md")).unwrap();
    let (handle, receiver) = start(request);
    let mut events = Vec::new();
    loop {
        match receiver.recv_timeout(EVENT_TIMEOUT).unwrap() {
            SearchEvent::File(found) => events.push((found.path, None)),
            SearchEvent::Skipped { path, reason } => events.push((path, Some(reason))),
            SearchEvent::Done(_) => break,
        }
    }
    handle.wait();
    let expected: Vec<(PathBuf, Option<SkipReason>)> = vec![
        ("a.md".into(), None),
        ("bin.md".into(), Some(SkipReason::Binary)),
        ("gone.md".into(), Some(SkipReason::Unreadable)),
        ("large.md".into(), Some(SkipReason::TooLarge)),
    ];
    assert_eq!(events, expected);
}

#[test]
fn unsaved_text_of_open_tabs_replaces_the_disk() {
    let dir = workspace(&[("a.md", b"cat\n"), ("b.md", b"dog\n")]);
    let mut request = request(&dir, text_query("cat"));
    request
        .open_texts
        .insert("a.md".into(), Arc::from("dog\ndog\n"));
    request
        .open_texts
        .insert("b.md".into(), Arc::from("x\ncat\n"));
    // A tab outside the file list is not searched.
    request
        .open_texts
        .insert("other.md".into(), Arc::from("cat"));
    let (files, _) = run(request);
    assert_eq!(paths(&files), ["b.md"]);
    assert_eq!(files[0].lines[0].number, 2);
}

#[test]
fn the_match_limit_stops_the_search() {
    let per_file = MAX_SEARCH_MATCHES / 4;
    let text = "cat\n".repeat(per_file);
    let names: Vec<String> = (0..6).map(|i| format!("f{i}.md")).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(|name| (name.as_str(), text.as_bytes()))
        .collect();
    let dir = workspace(&files);
    let (found, summary) = run(request(&dir, text_query("cat")));
    assert!(summary.limit_reached);
    assert_eq!(summary.matches, MAX_SEARCH_MATCHES);
    assert_eq!(found.len(), 4);
    assert_eq!(
        found.iter().map(FileMatches::match_count).sum::<usize>(),
        MAX_SEARCH_MATCHES
    );

    // Exactly at the limit is a complete list.
    let dir = workspace(&files[..4]);
    let (_, summary) = run(request(&dir, text_query("cat")));
    assert!(!summary.limit_reached);
    assert_eq!(summary.matches, MAX_SEARCH_MATCHES);

    // The limit cuts inside a file.
    let dir = workspace(&[
        ("a.md", b"cat\n"),
        ("b.md", "cat\n".repeat(MAX_SEARCH_MATCHES).as_bytes()),
    ]);
    let (found, summary) = run(request(&dir, text_query("cat")));
    assert!(summary.limit_reached);
    assert_eq!(found[1].match_count(), MAX_SEARCH_MATCHES - 1);
}

#[test]
fn stop_ends_the_search_and_no_result_comes_after() {
    let names: Vec<String> = (0..500).map(|i| format!("d{}/f{i}.md", i % 10)).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(|name| (name.as_str(), b"cat\n".as_slice()))
        .collect();
    let dir = workspace(&files);
    // A slow sink, so that the search cannot end before the stop.
    let (sender, receiver) = channel();
    let handle = search(request(&dir, text_query("cat")), move |event| {
        let _ = sender.send(event);
        thread::sleep(SLOW_SINK_DELAY);
    })
    .unwrap();
    assert!(matches!(
        receiver.recv_timeout(EVENT_TIMEOUT).unwrap(),
        SearchEvent::File(_)
    ));
    handle.stop();
    let before_stop: Vec<SearchEvent> = receiver.try_iter().collect();
    handle.wait();
    assert!(receiver.try_recv().is_err(), "an event after stop");
    assert!(
        !before_stop
            .iter()
            .any(|event| matches!(event, SearchEvent::Done(_))),
        "the search ended before stop; make the fixture larger"
    );
}

#[test]
fn dropping_the_handle_stops_the_search() {
    let names: Vec<String> = (0..2000).map(|i| format!("f{i}.md")).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(|name| (name.as_str(), b"cat\n".as_slice()))
        .collect();
    let dir = workspace(&files);
    let (handle, receiver) = start(request(&dir, text_query("cat")));
    receiver.recv_timeout(EVENT_TIMEOUT).unwrap();
    drop(handle);
    let _ = receiver.try_iter().count();
    assert!(receiver.try_recv().is_err());
}

#[test]
fn a_search_does_not_change_any_file() {
    let dir = workspace(&[
        ("a.md", b"cat\r\n"),
        ("b.md", b"\xEF\xBB\xBFcat\n"),
        ("c.md", b"caf\xE9 cat"),
        ("d/e.md", b"cat\0"),
    ]);
    let state = || {
        let mut state: Vec<(PathBuf, Vec<u8>, SystemTime)> = FileIndex::build(dir.path())
            .files()
            .iter()
            .map(|path| {
                let full = dir.path().join(path);
                let modified = fs::metadata(&full).unwrap().modified().unwrap();
                (path.clone(), fs::read(&full).unwrap(), modified)
            })
            .collect();
        state.sort();
        state
    };
    let before = state();
    run(request(&dir, text_query("cat")));
    let regex = SearchQuery {
        find: FindQuery {
            regex: true,
            ..FindQuery::new("c.t")
        },
        ..SearchQuery::default()
    };
    run(request(&dir, regex));
    assert_eq!(state(), before);
}
