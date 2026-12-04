//! The migration files themselves. Two PRs written in parallel can each add
//! the next number; sqlx then refuses to open any store, so catch that here
//! with a message that names the files.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[test]
fn every_migration_has_its_own_version() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut by_version: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    for entry in fs::read_dir(&dir).expect("the migrations folder is readable") {
        let name = entry
            .expect("a migrations entry is readable")
            .file_name()
            .into_string()
            .expect("migration names are UTF-8");
        let (version, _) = name
            .split_once('_')
            .unwrap_or_else(|| panic!("{name} has no `<version>_` prefix"));
        let version = version
            .parse()
            .unwrap_or_else(|_| panic!("{name} does not start with a number"));
        by_version.entry(version).or_default().push(name);
    }

    let clashes: Vec<_> = by_version
        .values()
        .filter(|names| names.len() > 1)
        .collect();
    assert!(
        clashes.is_empty(),
        "migrations share a version; renumber the later one: {clashes:?}"
    );
}
