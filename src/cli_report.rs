use anyhow::Result;
use std::{
    io::{ErrorKind, IsTerminal},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static FORCE_HUMAN: AtomicBool = AtomicBool::new(false);

pub(super) fn entrypoint() -> &'static str {
    env!("CARGO_BIN_NAME")
}

pub(super) fn human_output() -> bool {
    FORCE_HUMAN.load(Ordering::Relaxed) || std::io::stdout().is_terminal()
}

pub(super) fn set_human(enabled: bool) {
    FORCE_HUMAN.store(enabled, Ordering::Relaxed);
}

fn target_label(value: &serde_json::Value) -> Option<String> {
    if let Some(value) = value.as_str() {
        return Some(value.to_owned());
    }
    if !value.is_object() {
        return None;
    }
    if let Some(id) = value.get("id").and_then(serde_json::Value::as_str) {
        return Some(id.to_owned());
    }
    let os = value.get("os")?.as_str()?;
    let arch = value.get("arch")?.as_str()?;
    let abi = value.get("abi").and_then(serde_json::Value::as_str);
    Some(match abi {
        Some(abi) => format!("{os}-{arch}-{abi}"),
        None => format!("{os}-{arch}"),
    })
}

fn report_targets(report: &serde_json::Value) -> String {
    let mut targets = report["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(target_label)
        .collect::<Vec<_>>();
    if targets.is_empty()
        && let Some(targets_map) = report["environments"].as_object()
    {
        targets = targets_map
            .keys()
            .filter_map(|name| name.split_once('@').map(|(_, target)| target.to_owned()))
            .collect();
    }
    targets.sort();
    targets.dedup();
    targets.join(", ")
}

pub(super) fn print_doctor_report(report: &serde_json::Value) -> Result<()> {
    if human_output() {
        let schema = report["schema"].as_u64().unwrap_or_default();
        let modes = report["execution_protocols"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| value.as_u64().map(|v| v.to_string()))
            .collect::<Vec<_>>()
            .join(", ");
        let planning = &report["checks"]["planning"];
        let ready = report["ready_to_plan"].as_bool().unwrap_or(false);
        println!("{} doctor", entrypoint());
        if let Some(host) = report["host"].as_str() {
            println!("host: {host}");
        } else {
            println!("schema: {schema}");
        }
        if !modes.is_empty() {
            println!("execution protocols: {modes}");
        }
        println!("targets: {}", report_targets(report));
        println!(
            "planning: {}",
            planning["status"]
                .as_str()
                .or_else(|| report["ready_to_plan"].as_bool().map(|ready| if ready {
                    "ok"
                } else {
                    "blocked"
                }))
                .unwrap_or("not checked")
        );
        if let Some(detail) = planning["detail"].as_str() {
            println!("reason: {}", detail.trim());
        }
        if let Some(checks) = report["checks"].as_object() {
            let blockers = checks
                .iter()
                .filter(|(key, value)| {
                    *key != "planning"
                        && value["required_for_plan"].as_bool() == Some(true)
                        && value["status"].as_str() != Some("ok")
                })
                .map(|(key, value)| {
                    format!(
                        "{key}: {}",
                        value["detail"]
                            .as_str()
                            .unwrap_or_else(|| value["status"].as_str().unwrap_or("blocked"))
                    )
                })
                .collect::<Vec<_>>();
            for blocker in blockers {
                println!("blocker: {blocker}");
            }
        }
        if schema != 1 {
            println!(
                "publication ready: {}",
                report["publication_ready"].as_bool().unwrap_or(false)
            );
        }
        if !ready {
            println!("result: blocked");
        }
        if let Some(next) = report["next_step"].as_str() {
            println!("next: {next}");
        }
    } else {
        println!("{}", serde_json::to_string_pretty(report)?);
    }
    Ok(())
}

pub(super) fn print_receipt_summary(receipt: &serde_json::Value, output: &Path) {
    let plan = receipt["plan_id"].as_str().unwrap_or("unknown-plan");
    let status = receipt["status"].as_str().map(str::to_owned).or_else(|| {
        receipt["complete"].as_bool().map(|complete| {
            if complete {
                "complete".to_owned()
            } else {
                "incomplete".to_owned()
            }
        })
    });
    let status = status.as_deref().unwrap_or("unknown");
    let (count, noun) = if let Some(artifacts) = receipt["artifacts"].as_array() {
        (artifacts.len(), "archives")
    } else if let Some(packages) = receipt["packages"].as_object() {
        (packages.len(), "packages")
    } else if let Some(payloads) = receipt["payloads"].as_object() {
        (payloads.len(), "payloads")
    } else {
        (0, "artifacts")
    };
    println!("{plan}: {status} ({count} {noun})");
    println!("result: {}", output.display());
    println!(
        "publication ready: {}",
        receipt["publication_ready"].as_bool().unwrap_or(false)
    );
    if let Some(error) = receipt["error"].as_str() {
        println!("error: {error}");
        println!(
            "next: inspect {} and rerun `{} rehearse` with a fresh output directory",
            output.join("logs").display(),
            entrypoint()
        );
    }
    if let Some(failures) = receipt["failures"].as_array() {
        for failure in failures {
            let stage = failure["stage"].as_str().unwrap_or("failure");
            let message = failure["message"].as_str().unwrap_or("unknown error");
            println!("failure: {stage}: {message}");
        }
    }
}

pub(super) fn human_age(timestamp_ms: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(timestamp_ms);
    let seconds = now.saturating_sub(timestamp_ms) / 1000;
    match seconds {
        0..=4 => "just now".into(),
        5..=59 => format!("{seconds}s ago"),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86_399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}

fn path_available(path: &Path) -> bool {
    matches!(
        std::fs::symlink_metadata(path),
        Err(error) if error.kind() == ErrorKind::NotFound
    )
}

pub(super) fn fresh_attempt_path(plan: &Path) -> PathBuf {
    fresh_attempt_where(plan, |_| true)
}

pub(super) fn fresh_attempt_where(plan: &Path, allowed: impl Fn(&Path) -> bool) -> PathBuf {
    let directory = plan.parent().unwrap_or_else(|| Path::new("."));
    for prefix in ["attempt", "attempt-fresh"] {
        for index in 1..=10_000 {
            let candidate = directory.join(format!("{prefix}-{index}"));
            if allowed(&candidate) && path_available(&candidate) {
                return candidate;
            }
        }
    }
    directory.join("attempt-fresh")
}

pub(super) fn ensure_ready(ready: bool) -> Result<()> {
    anyhow::ensure!(
        ready,
        "preflight found planning blockers; inspect the doctor report"
    );
    Ok(())
}

pub(super) fn doctor_next_step(planning: &serde_json::Value) -> String {
    doctor_next_step_for(planning, entrypoint())
}

pub(super) fn doctor_next_step_for(planning: &serde_json::Value, cli: &str) -> String {
    if planning["status"].as_str() == Some("ok") {
        return format!("run `{cli} plan --output target/release-kit/plan.json`");
    }
    let detail = planning["detail"].as_str().unwrap_or_default();
    if let Some(path) = detail.strip_prefix("required tracked input: ") {
        return format!(
            "track and commit `{}`, then rerun `{cli} doctor`",
            path.trim()
        );
    }
    if detail.contains("requires a clean committed source tree") {
        return format!("commit or clean the listed source changes, then rerun `{cli} doctor`");
    }
    if let Some(path) =
        detail.strip_prefix("ignored input outside target/ is not covered by source identity: ")
    {
        return format!(
            "move `{}` below `target/` or remove it, then rerun `{cli} doctor`",
            path.trim()
        );
    }
    format!("resolve the planning blocker shown above, then rerun `{cli} doctor`")
}

pub(super) fn recovery_hint(error: &anyhow::Error) -> Option<String> {
    let message = format!("{error:#}");
    if let Some(input) = message
        .split("required tracked input: ")
        .nth(1)
        .and_then(|value| value.lines().next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some(format!(
            "add and commit required input `{input}`, then rerun the command"
        ));
    }
    if message.contains("release planning requires a clean committed source tree") {
        return Some("commit or clean the listed source changes, then rerun the command".into());
    }
    if message.contains("release.toml already exists") {
        return Some(format!(
            "review the existing release.toml, then run `{} doctor`",
            entrypoint()
        ));
    }
    if message.contains("receipt is not a successful local verified result") {
        return Some(
            "run `status --output <attempt>` to inspect the saved state and read the attempt logs before retrying"
                .into(),
        );
    }
    if message.contains("release.toml not found") {
        return None;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn fresh_attempt_path_skips_broken_symlink() {
        use std::os::unix::fs::symlink;

        let temporary = tempfile::tempdir().unwrap();
        let plan = temporary.path().join("plan.json");
        symlink(
            temporary.path().join("missing"),
            temporary.path().join("attempt-1"),
        )
        .unwrap();
        assert_eq!(
            fresh_attempt_path(&plan),
            temporary.path().join("attempt-2")
        );
    }
}
