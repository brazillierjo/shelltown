//! The texts the engine itself renders for the native help (confirmation gestures, repository analysis, activity) come
//! from the catalog: every code quoted in the source exists there, and every code of these families
//! is quoted.
use std::collections::BTreeSet;
use std::path::Path;

fn sources() -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = String::new();
    let mut stack = vec![dir];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(d).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                all.push_str(&std::fs::read_to_string(path).unwrap());
            }
        }
    }
    all
}

fn catalog() -> BTreeSet<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../shelltown-core/locales/en.json");
    let table: std::collections::BTreeMap<String, String> =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    table.into_keys().collect()
}

fn cited(src: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for family in ["gx.", "activity."] {
        let needle = format!("\"{family}");
        let mut rest = src;
        while let Some(at) = rest.find(&needle) {
            let tail = &rest[at + 1..];
            let end = tail.find('"').unwrap();
            found.insert(tail[..end].to_string());
            rest = &tail[end..];
        }
    }
    found
}

#[test]
fn every_code_cited_for_the_helper_exists_and_no_such_code_is_orphan() {
    let src = sources();
    let cited = cited(&src);
    let catalog = catalog();
    let missing: Vec<&String> = cited.iter().filter(|c| !catalog.contains(*c)).collect();
    assert!(missing.is_empty(), "codes quoted without text: {missing:?}");
    let orphans: Vec<&String> = catalog
        .iter()
        .filter(|c| (c.starts_with("gx.") || c.starts_with("activity.")) && !cited.contains(*c))
        .collect();
    assert!(orphans.is_empty(), "codes never quoted: {orphans:?}");
}
