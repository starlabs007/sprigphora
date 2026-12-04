//! Checks the dependency direction of TDD §3: only `sprig-ui` and
//! `sprigphora` may use gpui. Core crates must not depend on gpui, not even
//! through another crate. Core crates must also forbid `unsafe` code.
//!
//! The test reads `cargo metadata`, so it sees every crate in the workspace,
//! also crates that later issues add.

use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
    process::Command,
};

use serde_json::Value;

/// Workspace crates that may use gpui.
const UI_CRATES: &[&str] = &["sprigphora", "sprig-ui"];

/// Crates that core crates must not use (by package name).
const GPUI_CRATES: &[&str] = &[
    "gpui-pre",
    "gpui",
    "gpui-base",
    "gpui-component",
    "gpui-kit",
];

fn metadata() -> Value {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--manifest-path"])
        .arg(&manifest)
        .output()
        .expect("run cargo metadata");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("parse cargo metadata")
}

struct Graph {
    /// Package id → package name.
    names: HashMap<String, String>,
    /// Package id → ids of all its dependencies (normal, build and dev).
    deps: HashMap<String, Vec<String>>,
    /// Workspace members: (package id, name, path of the lib or bin source).
    members: Vec<(String, String, Option<String>)>,
}

fn graph() -> Graph {
    let meta = metadata();
    let mut names = HashMap::new();
    let mut src = HashMap::new();
    for pkg in meta["packages"].as_array().unwrap() {
        let id = pkg["id"].as_str().unwrap().to_string();
        names.insert(id.clone(), pkg["name"].as_str().unwrap().to_string());
        let lib = pkg["targets"].as_array().unwrap().iter().find(|t| {
            t["kind"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k == "lib" || k == "bin")
        });
        if let Some(lib) = lib {
            src.insert(id, lib["src_path"].as_str().unwrap().to_string());
        }
    }
    let mut deps = HashMap::new();
    for node in meta["resolve"]["nodes"].as_array().unwrap() {
        let ids = node["deps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["pkg"].as_str().unwrap().to_string())
            .collect();
        deps.insert(node["id"].as_str().unwrap().to_string(), ids);
    }
    let members = meta["workspace_members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| {
            let id = id.as_str().unwrap().to_string();
            (id.clone(), names[&id].clone(), src.get(&id).cloned())
        })
        .collect();
    Graph {
        names,
        deps,
        members,
    }
}

fn core_members(g: &Graph) -> Vec<&(String, String, Option<String>)> {
    let core: Vec<_> = g
        .members
        .iter()
        .filter(|(_, name, _)| !UI_CRATES.contains(&name.as_str()))
        .collect();
    assert!(!core.is_empty(), "found no core crates");
    core
}

/// For each core crate, the gpui crates that it reaches, with one path to each.
#[test]
fn core_crates_do_not_depend_on_gpui() {
    let g = graph();
    let mut errors = BTreeSet::new();
    for (id, name, _) in core_members(&g) {
        // Depth-first walk that keeps the path, for a useful error message.
        let mut stack = vec![(id.clone(), vec![name.clone()])];
        let mut seen = BTreeSet::new();
        while let Some((id, path)) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            for dep in g.deps.get(&id).into_iter().flatten() {
                let dep_name = &g.names[dep];
                let mut path = path.clone();
                path.push(dep_name.clone());
                if GPUI_CRATES.contains(&dep_name.as_str())
                    || UI_CRATES.contains(&dep_name.as_str())
                {
                    errors.insert(path.join(" → "));
                } else {
                    stack.push((dep.clone(), path));
                }
            }
        }
    }
    assert!(
        errors.is_empty(),
        "core crates must not use gpui or the UI crates (TDD §3):\n{}",
        errors.into_iter().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn core_crates_forbid_unsafe_code() {
    let g = graph();
    let mut errors = Vec::new();
    for (_, name, src) in core_members(&g) {
        let src = src
            .as_ref()
            .unwrap_or_else(|| panic!("{name}: no lib target"));
        let text = std::fs::read_to_string(src).unwrap();
        if !text.contains("#![forbid(unsafe_code)]") {
            errors.push(format!("{name}: add `#![forbid(unsafe_code)]` to {src}"));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
