#![no_main]

use libfuzzer_sys::fuzz_target;
use std::path::{Component, Path};

fuzz_target!(|data: &[u8]| {
    let Ok(value) = std::str::from_utf8(data) else {
        return;
    };
    let root = Path::new("relship-fuzz-root");
    let relative = relship::config::relative(value);
    let joined = relship::config::safe_join(root, value);
    assert_eq!(relative.is_ok(), joined.is_ok());
    if let Ok(path) = joined {
        assert!(path.starts_with(root));
        assert!(
            path.components()
                .all(|component| matches!(component, Component::Normal(_)))
        );
    }
});
