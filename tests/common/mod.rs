#![allow(dead_code)]
#[cfg(unix)]
pub mod terminal;
use relship::plan;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
use tempfile::TempDir;

pub struct Fixture {
    temp: TempDir,
    pub root: PathBuf,
}

pub fn checked(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "command failed: {command:?}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

impl Fixture {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("consumer");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("Cargo.toml"), "[package]\nname = \"sparrow\"\nversion = \"0.4.2\"\nedition = \"2024\"\n[workspace]\n[features]\nloud = []\n").unwrap();
        fs::write(root.join("src/main.rs"), "fn main() { match std::env::args().nth(1).as_deref() { Some(\"--version\") => println!(\"sparrow 0.4.2\"), Some(\"--json\") => println!(\"chirp\"), _ => std::process::exit(2) } }\n").unwrap();
        fs::write(root.join("README.md"), "Sparrow fixture\n").unwrap();
        fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        checked(Command::new("git").args(["init", "-q"]).current_dir(&root));
        checked(
            Command::new("cargo")
                .args(["generate-lockfile", "--offline"])
                .current_dir(&root),
        );
        let host = plan::host(&root).unwrap();
        fs::write(root.join("release.toml"), format!("schema = 1\ntargets = [\"{host}\"]\n[[products]]\npackage = \"sparrow\"\nbinaries = [\"sparrow\"]\nassets = [{{source = \"README.md\", path = \"README.md\"}}]\n")).unwrap();
        let result = Self { temp, root };
        result.commit();
        result
    }

    pub fn commit(&self) {
        checked(
            Command::new("git")
                .args(["add", "--all"])
                .current_dir(&self.root),
        );
        // Only the disposable fixture repository uses deterministic unsigned commits.
        checked(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                    "commit",
                    "-qm",
                    "fixture",
                ])
                .current_dir(&self.root),
        );
    }

    pub fn output(&self, name: &str) -> PathBuf {
        self.root.parent().unwrap().join(name)
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_relship-lab"));
        command.arg("--project").arg(&self.root).args(args);
        command
    }

    pub fn cli(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    pub fn replace(&self, old: &str, new: &str) {
        let path = self.root.join("release.toml");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(old));
        fs::write(path, text.replace(old, new)).unwrap();
        self.commit();
    }
}

impl Fixture {
    pub fn generated(&self, script: &str) {
        fs::create_dir_all(self.root.join("release")).unwrap();
        fs::write(
            self.root.join("release/prepare.sh"),
            format!("set -eu\n{script}"),
        )
        .unwrap();
        self.replace("schema = 1", "schema = 1\ngenerated = [\"target/assets\"]\nprepare = [{command = [\"sh\", \"release/prepare.sh\"]}]");
        self.replace(
            "assets = [",
            "assets = [{source = \"target/assets/sparrow.1\", path = \"man/sparrow.1\"}, ",
        );
    }
}
