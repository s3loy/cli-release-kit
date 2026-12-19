mod common;

use common::Fixture;
use relship::{execute, plan};
use std::fs;

#[test]
fn a_regular_file_stops_cleanup_before_any_directory_is_removed() {
    let f = Fixture::new();
    f.replace(
        "schema = 1",
        "schema = 1\ngenerated = [\"target/resources\", \"target/keep\"]",
    );
    let saved = plan::create(&f.root).unwrap();
    let dir = f.root.join("target/resources");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("original"), "resource").unwrap();
    let keep = f.root.join("target/keep");
    fs::write(&keep, "file").unwrap();
    let output = f.output("attempt");
    let error = execute::run(&f.root, &saved, &output, false).unwrap_err();
    assert!(error.to_string().contains("not a directory"), "{error}");
    assert_eq!(fs::read_to_string(&keep).unwrap(), "file");
    assert_eq!(
        fs::read_to_string(dir.join("original")).unwrap(),
        "resource"
    );
    assert!(!output.join("verified").exists());
}
