use parcel_core::{CATALOG, channel};
use std::{env, path::PathBuf, process};

fn resource(relative: &str) -> PathBuf {
    env::current_exe()
        .expect("current executable")
        .parent()
        .expect("binary parent")
        .join(relative)
}

fn usage() -> ! {
    eprintln!("usage: parcel --version|--channel|catalog");
    process::exit(2);
}

fn main() {
    match env::args().nth(1).as_deref() {
        Some("--version") => println!("parcel {}", env!("CARGO_PKG_VERSION")),
        Some("--channel") => println!("{}", channel()),
        Some("catalog") => {
            let path = resource("share/parcel/catalog.json");
            let catalog = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
            assert_eq!(catalog.trim(), CATALOG);
            println!("{catalog}");
        }
        Some("--help") => println!("parcel: inspect workspace release resources"),
        _ => usage(),
    }
}
