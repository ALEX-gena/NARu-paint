//! Compares workspace dependencies with the table in docs/ARCHITECTURE.md.

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

type Graph = BTreeMap<String, BTreeSet<String>>;

const DESIGN: &str = include_str!("../../../docs/ARCHITECTURE.md");

fn allowed() -> Graph {
    let section = DESIGN
        .split("\n## 依存関係")
        .nth(1)
        .and_then(|s| s.split("\n## ").next())
        .unwrap_or_default();
    let rows: Vec<(String, &str)> = section
        .lines()
        .filter_map(|line| {
            line.strip_prefix("| `")?
                .strip_suffix(" |")?
                .split_once("` | ")
        })
        .map(|(name, deps)| (name.to_owned(), deps))
        .collect();
    let names: BTreeSet<String> = rows.iter().map(|(name, _)| name.clone()).collect();

    rows.iter()
        .map(|(name, text)| {
            let deps = if text.contains("全クレート") {
                let outer = ["naru-app", "naru-ui", "naru-paint"];
                names
                    .iter()
                    .filter(|n| !outer.contains(&n.as_str()))
                    .cloned()
                    .collect()
            } else {
                text.split(|c: char| !c.is_ascii_alphanumeric())
                    .filter(|word| !word.is_empty())
                    .map(|word| format!("naru-{word}"))
                    .collect()
            };
            (name.clone(), deps)
        })
        .collect()
}

/// Parses `cargo tree --depth 1 --prefix depth`.
fn parse_tree(tree: &str) -> Graph {
    let mut graph = Graph::new();
    let mut root = None;
    for line in tree.lines() {
        let name = |rest: &str| rest.split(' ').next().unwrap_or_default().to_owned();
        if let Some(rest) = line.strip_prefix('0') {
            graph.entry(name(rest)).or_default();
            root = Some(name(rest));
        } else if let (Some(rest), Some(root)) = (line.strip_prefix('1'), &root) {
            let dep = name(rest);
            if dep.starts_with("naru-") {
                graph.entry(root.clone()).or_default().insert(dep);
            }
        }
    }
    graph
}

fn violations(actual: &Graph, allowed: &Graph) -> Vec<String> {
    let mut found = Vec::new();
    for (name, deps) in actual {
        match allowed.get(name) {
            None => found.push(format!("{name} is not in the table")),
            Some(ok) => found.extend(deps.difference(ok).map(|dep| format!("{name} -> {dep}"))),
        }
    }
    found
}

#[test]
fn workspace_matches_the_design() {
    let output = Command::new(env!("CARGO"))
        .args(["tree", "--workspace", "--depth", "1", "--prefix", "depth"])
        .args(["--edges", "normal,build", "--target", "all", "--locked"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run cargo tree");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let actual = parse_tree(&String::from_utf8(output.stdout).expect("utf-8"));
    assert!(actual.contains_key("naru-core") && actual.contains_key("naru-paint"));
    assert_eq!(violations(&actual, &allowed()), Vec::<String>::new());
}

#[test]
fn forbidden_edges_are_reported() {
    let tree = "0naru-brush v0.1.0 (/x)\n1glam v0.34.4\n1naru-gpu v0.1.0 (/x)\n1naru-ruler v0.1.0 (/x)\n\n0naru-extra v0.1.0 (/x)\n";
    assert_eq!(
        violations(&parse_tree(tree), &allowed()),
        ["naru-brush -> naru-ruler", "naru-extra is not in the table"]
    );
}

#[test]
fn the_design_has_no_cycles() {
    let mut rest = allowed();
    assert_eq!(rest["naru-canvas"].len(), 5);
    while !rest.is_empty() {
        let ready: Vec<String> = rest
            .iter()
            .filter(|(_, deps)| deps.iter().all(|dep| !rest.contains_key(dep)))
            .map(|(name, _)| name.clone())
            .collect();
        assert!(!ready.is_empty(), "cycle among {:?}", rest.keys());
        rest.retain(|name, _| !ready.contains(name));
    }
}
