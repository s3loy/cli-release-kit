use std::{fs, path::Path};

const ROOT_MAX_LINES: usize = 120;
const MODULE_MAX_LINES: usize = 600;

fn line_count(path: &Path) -> usize {
    fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
        .lines()
        .count()
}

#[test]
fn qualified_and_delivery_are_split_into_bounded_domain_modules() {
    let cases = [
        (
            "src/qualified/run.rs",
            &[
                "driver",
                "execution",
                "observation",
                "sdk",
                "stage",
                "support",
                "tests",
                "validation",
                "verification",
            ][..],
        ),
        (
            "src/delivery/inspect.rs",
            &[
                "apk", "archive", "common", "deb", "metadata", "pacman", "rpm", "tests",
            ][..],
        ),
    ];

    for (root, modules) in cases {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(root);
        let root_lines = line_count(&root);
        assert!(
            root_lines <= ROOT_MAX_LINES,
            "{} has {root_lines} lines; module roots must stay <= {ROOT_MAX_LINES}",
            root.display()
        );

        let module_dir = root.with_extension("");
        for module in modules {
            let path = module_dir.join(format!("{module}.rs"));
            assert!(path.is_file(), "missing domain module {}", path.display());
            let lines = line_count(&path);
            assert!(
                lines <= MODULE_MAX_LINES,
                "{} has {lines} lines; domain modules must stay <= {MODULE_MAX_LINES}",
                path.display()
            );
        }
    }
}
