#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };

    if let Ok(config) = toml::from_str::<relship::model::Config>(text) {
        let _ = relship::config::validate(&config);
    }
    if let Ok(config) = toml::from_str::<relship::v2::model::Config>(text) {
        let _ = relship::v2::contract::validate(&config);
    }
    if let Ok(config) = toml::from_str::<relship::delivery::model::Config>(text) {
        let _ = relship::delivery::config::validate(&config);
    }
    if let Ok(config) = toml::from_str::<relship::v5::model::Config>(text) {
        let _ = relship::v5::config::validate(&config);
    }
});
