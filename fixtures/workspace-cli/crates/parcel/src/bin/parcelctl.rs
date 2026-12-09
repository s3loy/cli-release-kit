use std::{env, process};

fn main() {
    match env::args().nth(1).as_deref() {
        Some("--version") => println!("parcelctl {}", env!("CARGO_PKG_VERSION")),
        Some("inspect") => {
            let manifest = env::current_exe()
                .expect("current executable")
                .parent()
                .expect("binary parent")
                .join("share/parcel/catalog.json");
            let catalog = std::fs::read_to_string(&manifest)
                .unwrap_or_else(|error| panic!("read {}: {error}", manifest.display()));
            assert!(catalog.contains("\"schema\":1"));
            println!("catalog ok");
        }
        _ => {
            eprintln!("usage: parcelctl --version|inspect");
            process::exit(64);
        }
    }
}
