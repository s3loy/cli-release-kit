pub const CATALOG: &str = r#"{"formats":["manifest","receipt"],"schema":1}"#;

pub fn channel() -> &'static str {
    if cfg!(feature = "release") {
        "stable"
    } else {
        "debug"
    }
}
