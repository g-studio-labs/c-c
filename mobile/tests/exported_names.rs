//! Kotlin keeps the types of the core and those of the facade apart only if
//! nobody gives two the same name, and Swift puts both in one module.

use std::collections::BTreeMap;
use std::path::Path;

fn sources(dir: &Path, into: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            into.push(std::fs::read_to_string(&path).unwrap());
        }
    }
}

/// The types of a source that UniFFI gives to the phones.
fn exported(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut given = false;
    for line in source.lines().map(str::trim) {
        if line.starts_with("#[") || line.starts_with("//") {
            given |= line.starts_with("#[") && line.contains("uniffi::");
            continue;
        }
        let name = ["pub struct ", "pub enum ", "pub trait "].iter().find_map(|kind| line.strip_prefix(kind));
        if let Some(name) = name.filter(|_| given) {
            names.push(name.chars().take_while(|letter| letter.is_alphanumeric() || *letter == '_').collect());
        }
        given = false;
    }
    names
}

/// Breakage it catches: a type of the core with the name of one of the facade.
/// Rust and Kotlin compile, and only a Mac says that the iOS app does not.
#[test]
fn no_two_types_for_the_phones_share_a_name() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&here.join("src"), &mut files);
    sources(&here.join("../core/src"), &mut files);
    let mut times = BTreeMap::new();
    for name in files.iter().flat_map(|source| exported(source)) {
        *times.entry(name).or_insert(0) += 1;
    }
    assert!(times.len() > 400, "the scan found too few types: {}", times.len());
    let repeated: Vec<_> = times.iter().filter(|(_, times)| **times > 1).collect();
    assert!(repeated.is_empty(), "two types with one name: {repeated:?}");
}

/// Without this, a scan that sees nothing would pass forever.
#[test]
fn the_scan_sees_what_is_exported_and_nothing_else() {
    let source = "#[derive(Clone)]\n#[cfg_attr(feature = \"uniffi\", derive(uniffi::Enum))]\n/// Why.\npub enum One {\n    A,\n}\n\n\
                  #[derive(uniffi::Record)]\npub struct Two<T> {}\n#[derive(Clone)]\npub struct Inside;\n";
    assert_eq!(exported(source), ["One", "Two"]);
}
