#![no_main]

use libfuzzer_sys::fuzz_target;
use tempfile::Builder;

fuzz_target!(|data: &[u8]| {
    let Ok(file) = Builder::new().suffix(".tar.gz").tempfile() else {
        return;
    };
    if std::fs::write(file.path(), data).is_err() {
        return;
    }
    if let Ok(files) = relship::archive::inspect(file.path()) {
        let _ = relship::archive::members(&files);
    }
});
