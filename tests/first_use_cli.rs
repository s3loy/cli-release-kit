use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
}

impl Fixture {
    fn rust() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("consumer");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"hello-relship\"\nversion = \"1.2.3\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(
            root.join("src/main.rs"),
            "fn main() { if std::env::args().nth(1).as_deref() == Some(\"--version\") { println!(\"hello-relship 1.2.3\"); } }\n",
        )
        .unwrap();
        fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        let fixture = Self { _temp: temp, root };
        fixture.git(&["init", "-q"]);
        fixture
            .command("cargo", &["generate-lockfile", "--offline"])
            .output()
            .map(|output| assert_success("cargo generate-lockfile", &output))
            .unwrap();
        fixture.commit("initial source");
        fixture
    }

    fn go() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("consumer");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("go.mod"),
            "module example.com/hello-relship\n\ngo 1.24\n",
        )
        .unwrap();
        fs::write(
            root.join("main.go"),
            "package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\nvar version = \"dev\"\n\nfunc main() {\n\tif len(os.Args) > 1 && os.Args[1] == \"--version\" {\n\t\tfmt.Printf(\"hello-relship %s\\n\", version)\n\t}\n}\n",
        )
        .unwrap();
        fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        let fixture = Self { _temp: temp, root };
        fixture.git(&["init", "-q"]);
        fixture.commit("initial source");
        fixture
    }

    fn command(&self, program: &str, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command.args(args).current_dir(&self.root);
        command
    }

    fn git(&self, args: &[&str]) {
        let output = self.command("git", args).output().unwrap();
        assert_success(&format!("git {args:?}"), &output);
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "--all"]);
        let output = self
            .command(
                "git",
                &[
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
                    message,
                ],
            )
            .output()
            .unwrap();
        assert_success("git commit", &output);
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_relship"))
            .arg("--project")
            .arg(&self.root)
            .args(args)
            .current_dir(&self.root)
            .output()
            .unwrap()
    }

    fn lab_cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(&self.root)
            .args(args)
            .current_dir(&self.root)
            .output()
            .unwrap()
    }
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success(),
        "{label} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn doctor_report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn top_level_help_shows_the_shortest_path_and_stable_groups() {
    for args in [&["--help"][..], &[][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_relship"))
            .args(args)
            .output()
            .unwrap();
        assert_success("top-level help", &output);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("relship init --print"), "{stdout}");
        let review = stdout.find("Commit release.toml").expect("reviewed inputs");
        assert!(review < stdout.find("relship doctor").unwrap(), "{stdout}");
        assert!(stdout.contains("DIR/verified/"), "{stdout}");
        assert!(stdout.contains("Nothing is uploaded"), "{stdout}");
        assert!(stdout.contains("relship verify"), "{stdout}");
        assert!(stdout.contains("relship-lab"), "{stdout}");
        assert!(!stdout.contains("Command groups:"), "{stdout}");
        for experimental in ["github", "worker", "ci generate", "settings"] {
            assert!(!stdout.contains(experimental), "{stdout}");
        }
    }
}

#[test]
fn missing_config_points_to_init_without_internal_capture_noise() {
    let fixture = Fixture::rust();
    for args in [&["doctor"][..], &["plan"][..]] {
        let output = fixture.cli(args);
        assert!(
            !output.status.success(),
            "{} unexpectedly succeeded",
            args[0]
        );
        let error = stderr(&output);
        assert!(error.contains("release.toml not found"), "{error}");
        assert!(error.contains("relship init"), "{error}");
        assert!(!error.contains("kit: capture"), "{error}");
    }
}

#[test]
fn rust_init_doctor_plan_is_guided_and_readiness_tracks_commit() {
    let fixture = Fixture::rust();
    let init = fixture.cli(&["init"]);
    assert_success("init", &init);
    let stdout = String::from_utf8_lossy(&init.stdout);
    assert!(stdout.contains("relship doctor"), "{stdout}");
    assert!(
        stdout.contains("relship plan --output target/release-kit/plan.json"),
        "{stdout}"
    );
    assert!(!stderr(&init).contains("kit: capture"));

    let human = fixture.cli(&["--human", "doctor"]);
    assert!(
        !human.status.success(),
        "blocked doctor should exit non-zero"
    );
    let human_stdout = String::from_utf8_lossy(&human.stdout);
    assert!(human_stdout.contains("relship doctor"), "{human_stdout}");
    assert!(human_stdout.contains("planning: blocked"), "{human_stdout}");
    assert!(human_stdout.contains("reason:"), "{human_stdout}");
    assert!(human_stdout.contains("next:"), "{human_stdout}");
    assert!(
        !human_stdout.trim_start().starts_with('{'),
        "{human_stdout}"
    );

    let blocked = doctor_report(&fixture.cli(&["doctor"]));
    assert_eq!(blocked["ready_to_plan"], false);
    assert_eq!(blocked["checks"]["planning"]["status"], "blocked");
    assert!(
        blocked["checks"]["planning"]["detail"]
            .as_str()
            .unwrap()
            .contains("clean committed source tree")
    );
    assert!(
        blocked["next_step"]
            .as_str()
            .unwrap()
            .contains("rerun `relship doctor`")
    );

    fixture.commit("add release contract");
    let ready_output = fixture.cli(&["doctor", "--json"]);
    assert_success("ready doctor", &ready_output);
    let ready = doctor_report(&ready_output);
    assert_eq!(ready["ready_to_plan"], true);
    assert_eq!(ready["engine_source_id"], env!("KIT_ENGINE_SOURCE_ID"));
    assert_eq!(ready["engine_target"], env!("KIT_ENGINE_TARGET"));
    assert_eq!(ready["checks"]["planning"]["status"], "ok");
    assert!(
        ready["next_step"]
            .as_str()
            .unwrap()
            .contains("relship plan")
    );

    fs::create_dir_all(fixture.root.join("target/release-kit/attempt-1")).unwrap();
    let plan = fixture.cli(&[
        "--human",
        "plan",
        "--output",
        "target/release-kit/plan.json",
    ]);
    assert_success("plan", &plan);
    assert!(
        String::from_utf8_lossy(&plan.stdout).contains("saved plan"),
        "{}",
        String::from_utf8_lossy(&plan.stdout)
    );
    assert!(!stderr(&plan).contains("kit: capture"));
    assert!(
        stderr(&plan).contains("next: relship rehearse --plan"),
        "{}",
        stderr(&plan)
    );
    assert!(
        stderr(&plan).contains("attempt-2"),
        "existing attempt should advance the hint: {}",
        stderr(&plan)
    );
    let saved: Value = serde_json::from_slice(
        &fs::read(fixture.root.join("target/release-kit/plan.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["engine_source_id"], ready["engine_source_id"]);

    let cross_run = fixture.lab_cli(&[
        "rehearse",
        "--plan",
        "target/release-kit/plan.json",
        "--output",
        "target/release-kit/attempt-2",
    ]);
    assert_success("lab execution of the stable plan", &cross_run);
    let verified = fixture.cli(&[
        "verify",
        "--output",
        "target/release-kit/attempt-2",
        "--json",
    ]);
    assert_success("stable verification of the lab attempt", &verified);
    let receipt: Value = serde_json::from_slice(&verified.stdout).unwrap();
    assert_eq!(receipt["plan_id"], saved["id"]);
}

#[test]
fn package_without_explicit_version_can_rehearse_and_verify_its_saved_plan() {
    let fixture = Fixture::rust();
    let manifest = fixture.root.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(manifest, text.replace("version = \"1.2.3\"\n", "")).unwrap();
    fs::write(
        fixture.root.join("src/main.rs"),
        "fn main() { println!(\"hello-relship {}\", env!(\"CARGO_PKG_VERSION\")); }\n",
    )
    .unwrap();
    let lock = fixture
        .command("cargo", &["generate-lockfile", "--offline"])
        .output()
        .unwrap();
    assert_success("cargo generate-lockfile", &lock);
    assert_success("init", &fixture.cli(&["init"]));
    fixture.commit("package using Cargo's default version");
    assert_success("doctor", &fixture.cli(&["doctor"]));
    let path = "target/release-kit/plan.json";
    let output = "target/release-kit/attempt-1";
    assert_success("plan", &fixture.cli(&["plan", "--output", path]));
    let plan: Value = serde_json::from_slice(&fs::read(fixture.root.join(path)).unwrap()).unwrap();
    assert_eq!(plan["products"][0]["version"], "0.0.0");
    assert_success(
        "rehearse",
        &fixture.cli(&["rehearse", "--plan", path, "--output", output]),
    );
    assert_success("verify", &fixture.cli(&["verify", "--output", output]));
}

#[test]
fn unignored_outputs_are_rejected_before_they_dirty_the_checkout() {
    let fixture = Fixture::rust();
    fs::write(fixture.root.join(".gitignore"), "!/target/\n!/target/**\n").unwrap();
    fs::create_dir_all(fixture.root.join("target")).unwrap();
    assert_success("init", &fixture.cli(&["init"]));
    fixture.commit("leave target visible to Git");
    let next = doctor_report(&fixture.cli(&["doctor", "--json"]));
    assert_eq!(next["ready_to_plan"], true);
    assert!(
        next["next_step"]
            .as_str()
            .unwrap()
            .contains("consumer-releases")
    );
    assert!(!fixture.root.join("target/.rustc_info.json").exists());

    let blocked = fixture.cli(&["plan", "--output", "target/release-kit/plan.json"]);
    assert!(!blocked.status.success());
    assert!(stderr(&blocked).contains("outside the checkout"));
    assert!(!fixture.root.join("target/release-kit").exists());

    let external = fixture.root.parent().unwrap().join("plan.json");
    let path = external.to_str().unwrap();
    assert_success("save outside", &fixture.cli(&["plan", "--output", path]));
    let run =
        |path: &str| fixture.cli(&["rehearse", "--plan", path, "--output", "target/attempt-1"]);
    let blocked = run(path);
    assert!(!blocked.status.success());
    assert!(stderr(&blocked).contains("outside the checkout"));
    assert!(!fixture.root.join("target/attempt-1").exists());

    // Directory-only rules must work even before the attempt directory exists.
    fs::write(
        fixture.root.join(".gitignore"),
        "/target/plan.json\n/target/attempt-1/\n",
    )
    .unwrap();
    fixture.commit("ignore specific release outputs");
    assert_success(
        "save ignored file",
        &fixture.cli(&["plan", "--output", "target/plan.json"]),
    );
    assert_success("run in ignored directory", &run("target/plan.json"));
}

#[test]
fn moving_a_saved_plan_into_a_generated_directory_cannot_delete_it() {
    let fixture = Fixture::rust();
    assert_success("init", &fixture.cli(&["init"]));
    let config = fixture.root.join("release.toml");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(
        config,
        text.replace("generated = []", "generated = [\"target/assets\"]"),
    )
    .unwrap();
    fixture.commit("reserve generated directory");
    let plan = fixture.cli(&["plan", "--json"]);
    assert_success("plan", &plan);
    let moved = "target/assets/plan.json";
    fs::create_dir_all(fixture.root.join("target/assets")).unwrap();
    fs::write(fixture.root.join(moved), &plan.stdout).unwrap();
    let blocked = fixture.cli(&["rehearse", "--plan", moved, "--output", "target/attempt"]);
    assert!(!blocked.status.success());
    assert!(stderr(&blocked).contains("generated directory"));
    assert_eq!(fs::read(fixture.root.join(moved)).unwrap(), plan.stdout);
    assert!(!fixture.root.join("target/attempt").exists());
}

#[test]
fn missing_required_input_reports_a_recovery_action() {
    let fixture = Fixture::rust();
    let init = fixture.cli(&["init"]);
    assert_success("init", &init);
    fs::remove_file(fixture.root.join("Cargo.lock")).unwrap();
    fixture.commit("add contract without lock");

    let doctor = fixture.cli(&["--human", "doctor"]);
    assert!(
        !doctor.status.success(),
        "blocked doctor should exit non-zero"
    );
    let stdout = String::from_utf8_lossy(&doctor.stdout);
    assert!(
        stdout.contains("required tracked input: Cargo.lock"),
        "{stdout}"
    );
    assert!(
        stdout.contains("next: track and commit `Cargo.lock`"),
        "{stdout}"
    );

    let plan = fixture.cli(&["plan"]);
    assert!(!plan.status.success());
    let error = stderr(&plan);
    assert!(
        error.contains("required tracked input: Cargo.lock"),
        "{error}"
    );
    assert!(
        error.contains("next: add and commit required input `Cargo.lock`"),
        "{error}"
    );
}

#[test]
fn go_first_run_requires_version_and_reaches_plan() {
    let fixture = Fixture::go();
    let doctor = fixture.lab_cli(&["doctor"]);
    assert!(!doctor.status.success());
    assert!(stderr(&doctor).contains("relship-lab init"));

    let init = fixture.lab_cli(&["init"]);
    assert!(!init.status.success());
    assert!(stderr(&init).contains("explicit application version"));

    let init = fixture.lab_cli(&["init", "--builder", "go", "--app-version", "1.2.3"]);
    assert_success("go init", &init);
    assert!(!stderr(&init).contains("kit: capture"));
    fixture.commit("add release contract");

    let doctor = fixture.lab_cli(&["doctor"]);
    assert_success("go doctor", &doctor);
    let report = doctor_report(&doctor);
    assert_eq!(report["schema"], 2);
    assert_eq!(report["ready_to_plan"], true);
    let plan = fixture.lab_cli(&["plan", "--output", "target/release-kit/plan.json"]);
    assert_success("go plan", &plan);
    assert!(!stderr(&plan).contains("kit: capture"));
    assert!(fixture.root.join("target/release-kit/plan.json").is_file());
}

#[test]
fn go_human_doctor_reports_targets_and_blocked_exit() {
    let fixture = Fixture::go();
    let init = fixture.lab_cli(&["init", "--builder", "go", "--app-version", "1.2.3"]);
    assert_success("go init", &init);
    fixture.commit("add release contract");
    fs::write(fixture.root.join("go.work"), "go 1.24\n\nuse .\n").unwrap();
    fixture.commit("add unsupported workspace");

    let output = fixture.lab_cli(&["--human", "doctor"]);
    assert!(!output.status.success(), "blocked lab doctor should fail");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("relship-lab doctor"), "{stdout}");
    assert!(stdout.contains("targets: "), "{stdout}");
    assert!(!stdout.contains("targets: \n"), "{stdout}");
    assert!(stdout.contains("planning: blocked"), "{stdout}");
    assert!(stdout.contains("result: blocked"), "{stdout}");
}
