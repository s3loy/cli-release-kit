#![no_main]

use libfuzzer_sys::fuzz_target;
use relship::cohort::io;
use tempfile::Builder;

fuzz_target!(|data: &[u8]| {
    let Ok(file) = Builder::new().suffix(".json").tempfile() else {
        return;
    };
    if std::fs::write(file.path(), data).is_err() {
        return;
    }

    let _ = io::read_json::<std::collections::BTreeMap<String, u32>>(file.path());
    let _ = io::read_json::<relship::model::Plan>(file.path());
    let _ = io::read_json::<relship::model::Receipt>(file.path());
    let _ = io::read_json::<relship::v2::model::Plan>(file.path());
    let _ = io::read_json::<relship::v2::model::Receipt>(file.path());
    let _ = io::read_json::<relship::delivery::model::Plan>(file.path());
    let _ = io::read_json::<relship::v5::model::Plan>(file.path());
});
