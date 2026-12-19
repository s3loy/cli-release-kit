mod common;

use common::Fixture;
use relship::{execute, plan, verify};
use std::fs;

#[test]
fn only_the_planning_engine_can_start_a_new_attempt() {
    let f = Fixture::new();
    let saved = plan::create(&f.root).unwrap();
    assert_eq!(
        saved.engine_source_id.as_deref(),
        Some(env!("KIT_ENGINE_SOURCE_ID"))
    );
    for producer in [None, Some("a".repeat(64))] {
        let mut other = saved.clone();
        other.engine_source_id = producer;
        other.id = plan::id(&other).unwrap();
        assert_ne!(saved.id, other.id);
        for skip_runtime in [false, true] {
            let output = f.output("rejected");
            let error = execute::run(&f.root, &other, &output, skip_runtime).unwrap_err();
            assert!(error.to_string().contains("relship plan"), "{error}");
            assert!(!output.exists());
        }
    }
}

#[test]
fn historical_attempts_remain_verifiable_without_reexecuting_them() {
    let f = Fixture::new();
    let mut saved = plan::create(&f.root).unwrap();
    let output = f.output("attempt");
    let mut receipt = execute::run(&f.root, &saved, &output, false).unwrap();
    for producer in ["b".repeat(64), "invalid".into()] {
        saved.engine_source_id = Some(producer);
        saved.id = plan::id(&saved).unwrap();
        receipt.plan_id.clone_from(&saved.id);
        let bytes = serde_json::to_vec(&saved).unwrap();
        fs::write(output.join("plan.json"), bytes).unwrap();
        fs::write(
            output.join("receipt.json"),
            serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
        let result = verify::verify(&f.root, &output);
        if saved.engine_source_id.as_deref() == Some("invalid") {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("engine source digest")
            );
        } else {
            result.unwrap();
        }
    }
}
