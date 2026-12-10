mod common;

use relship::{delivery, v5};
use std::fs;

#[test]
fn doctor_reports_schema_four_planning_readiness_and_returns_blocked_error() {
    let fixture = common::Fixture::new();
    let schema_three = delivery::migrate::propose(&fixture.root).unwrap();
    fs::write(fixture.root.join("release.toml"), schema_three.proposed).unwrap();
    fixture.commit();
    let schema_four = v5::migrate::propose(&fixture.root).unwrap();
    fs::write(fixture.root.join("release.toml"), schema_four.proposed).unwrap();

    let blocked = fixture.cli(&["doctor"]);
    assert!(
        !blocked.status.success(),
        "blocked doctor should return an error"
    );
    let report: serde_json::Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(report["schema"], 4);
    assert_eq!(report["ready_to_plan"], false);
    assert_eq!(report["checks"]["planning"]["status"], "blocked");
    assert!(
        report["checks"]["planning"]["detail"]
            .as_str()
            .unwrap()
            .contains("clean committed source tree")
    );
    assert!(
        report["next_step"]
            .as_str()
            .unwrap()
            .contains("rerun `relship-lab doctor`")
    );
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("preflight found planning blockers"),
        "{}",
        String::from_utf8_lossy(&blocked.stderr)
    );

    let human = fixture.cli(&["--human", "doctor"]);
    assert!(!human.status.success(), "blocked human doctor should fail");
    let stdout = String::from_utf8_lossy(&human.stdout);
    assert!(stdout.contains("relship-lab doctor"), "{stdout}");
    assert!(stdout.contains("planning: blocked"), "{stdout}");
    assert!(stdout.contains("result: blocked"), "{stdout}");
    assert!(stdout.contains("next:"), "{stdout}");
    assert!(!stdout.trim_start().starts_with('{'), "{stdout}");

    fixture.commit();
    let ready = fixture.cli(&["doctor"]);
    assert!(
        ready.status.success(),
        "{}",
        String::from_utf8_lossy(&ready.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&ready.stdout).unwrap();
    assert_eq!(report["ready_to_plan"], true);
    assert_eq!(report["checks"]["planning"]["status"], "ok");
    assert!(
        report["next_step"]
            .as_str()
            .unwrap()
            .contains("relship-lab plan")
    );
}
