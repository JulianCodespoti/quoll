//! What is written down has to be true: agents believe it.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Every text file of the repository, without what is built.
fn files(kinds: &[&str]) -> Vec<PathBuf> {
    let (mut out, mut open) = (Vec::new(), vec![root()]);
    while let Some(dir) = open.pop() {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            if path.is_dir() {
                if !["target", ".git", ".runtime", "shots", "dist", "results"].contains(&name.as_str()) {
                    open.push(path);
                }
            } else if kinds.iter().any(|k| name.ends_with(k)) {
                out.push(path);
            }
        }
    }
    out
}

/// The words in quotes that follow each `mark`.
fn quoted<'a>(text: &'a str, mark: &str) -> Vec<&'a str> {
    text.split(mark).skip(1).filter_map(|t| t.trim_start().strip_prefix('"')?.split('"').next()).collect()
}

#[test]
fn every_source_and_action_is_described() {
    let docs = read("docs/widgets.md");
    let act = read("core/src/act.rs");
    let actions = quoted(&act, " t.set(");
    assert!(actions.len() > 30, "the way actions are written has changed: {actions:?}");
    let sources = read("core/src/sources.rs");
    let make = sources.split("pub fn make").nth(1).unwrap().split("\n}\n").next().unwrap();
    // The arms of the one match in there: `"clock" => {`, `"workspaces" | "tray" => (`.
    let names: Vec<&str> = make
        .lines()
        .filter(|l| l.starts_with("        \"") && l.contains("=>"))
        .flat_map(|l| l.split("=>").next().unwrap().split('|').map(|n| n.trim().trim_matches('"')))
        .collect();
    assert!(names.len() > 25, "the way sources are written has changed: {names:?}");
    let missing: Vec<String> = (actions.iter().map(|a| format!("action.{a}")))
        .chain(names.iter().map(|n| format!("source.{n}")))
        .filter(|n| !docs.contains(n.as_str()))
        .collect();
    assert!(missing.is_empty(), "not in docs/widgets.md: {}", missing.join(", "));
}

#[test]
fn links_lead_somewhere() {
    let mut dead = Vec::new();
    for file in files(&[".md"]) {
        let text = std::fs::read_to_string(&file).unwrap();
        for link in text.split("](").skip(1).filter_map(|t| t.split(')').next()) {
            let path = link.split('#').next().unwrap();
            if !path.is_empty() && !path.contains("://") && !file.parent().unwrap().join(path).exists() {
                dead.push(format!("{} -> {link}", file.strip_prefix(root()).unwrap().display()));
            }
        }
    }
    assert!(dead.is_empty(), "links to nothing:\n{}", dead.join("\n"));
}

#[test]
fn nobodys_own_paths_are_in_here() {
    let mut found = Vec::new();
    for file in files(&[".rs", ".lua", ".md", ".ps1", ".py", ".tsv", ".toml", ".yml", ".json"]) {
        let text = std::fs::read_to_string(&file).unwrap_or_default().to_lowercase().replace('\\', "/");
        for user in text.split("c:/users/").skip(1) {
            let name: String = user.chars().take_while(|c| c.is_alphanumeric()).collect();
            // Names made up for examples.
            if !["me", "ada", ""].contains(&name.as_str()) {
                found.push(format!("{}: C:/Users/{name}", file.strip_prefix(root()).unwrap().display()));
            }
        }
    }
    assert!(found.is_empty(), "somebody's own folders:\n{}", found.join("\n"));
}
