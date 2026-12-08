//! Parser snapshot tests on saved `porcelain=v2` output from several git
//! versions (TDD §13.4, R-5, issue #121). The samples are in
//! `fixtures/git/`; `scripts/git-status-fixtures.sh` makes them.

use std::path::{Path, PathBuf};

use sprig_git::{RepoStatus, parse_status};

/// The gits that must have samples: the oldest supported git (2.30.0,
/// `MIN_GIT_VERSION`), Homebrew git, Apple git (Xcode), and the latest git
/// when the samples were made.
const FIXTURE_GITS: &[&str] = &["2.30.0", "2.43.0", "2.54.0-apple", "2.56.1"];

/// The repository states of the script.
const SCENARIOS: &[&str] = &["full", "initial"];

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/git")
}

fn parsed(scenario: &str, git: &str) -> RepoStatus {
    let path = fixture_dir().join(format!("{scenario}.{git}.z"));
    let bytes = std::fs::read(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    parse_status(&bytes).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

/// Each git gives the same status (also the same commit ids: the script
/// makes fixed repositories), and it is the snapshot.
#[test]
fn all_gits_give_the_snapshot() {
    for scenario in SCENARIOS {
        let first = parsed(scenario, FIXTURE_GITS[0]);
        for git in &FIXTURE_GITS[1..] {
            assert_eq!(parsed(scenario, git), first, "{scenario}: git {git}");
        }
        insta::assert_debug_snapshot!(*scenario, first);
    }
}

/// No sample is left over from a git that the list does not have.
#[test]
fn every_sample_is_checked() {
    for entry in std::fs::read_dir(fixture_dir()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let Some(stem) = name.strip_suffix(".z") else {
            continue;
        };
        let (scenario, git) = stem.split_once('.').unwrap();
        assert!(SCENARIOS.contains(&scenario), "{name}");
        assert!(FIXTURE_GITS.contains(&git), "{name}");
    }
}
