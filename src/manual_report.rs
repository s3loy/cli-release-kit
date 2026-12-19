// Terminal views for the local Rust workflow.
use relship::{
    cohort::plan::is_digest,
    config::{effective_version_binaries, relative},
    execute::binary_name,
    model::{Hook, Plan, Receipt},
};
use std::path::Path;

pub(super) fn label(value: &str) -> String {
    let mut text = String::new();
    for c in value.chars() {
        if c.is_control()
            || matches!(
                c,
                '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}' | '\u{feff}'
            )
        {
            text.extend(c.escape_default());
        } else {
            text.push(c);
        }
    }
    text
}

fn hooks(indent: &str, hooks: &[Hook]) {
    for hook in hooks {
        // Preserve argument boundaries without presenting a shell command.
        println!("{indent}  argv  {}", label(&format!("{:?}", hook.command)));
        if !hook.env.is_empty() {
            let keys = hook.env.keys().cloned().collect::<Vec<_>>().join(", ");
            println!("{indent}  env   {}", label(&keys));
        }
    }
}

pub(super) fn plan(plan: &Plan) {
    println!("Source commit  {}", label(&plan.source.commit));
    if let Some(engine) = &plan.engine_source_id {
        println!("Engine source  {}", label(engine));
    }
    for directory in &plan.config.generated {
        println!("Clean before each target  {}", label(directory));
    }
    println!("Prepare hooks per target  {}", plan.config.prepare.len());
    hooks("", &plan.config.prepare);
    for product in &plan.products {
        println!(
            "\n{} {}  ({})",
            label(&product.package),
            label(&product.version),
            label(&product.manifest)
        );
        let defaults = if product.default_features {
            "on"
        } else {
            "off"
        };
        let features = if product.features.is_empty() {
            "none".into()
        } else {
            label(&product.features.join(", "))
        };
        println!("  Default features  {defaults}    Extra features  {features}");
        for asset in &product.assets {
            println!(
                "  Asset  {} -> {}",
                label(&asset.source),
                label(&asset.path)
            );
        }
        let versions =
            effective_version_binaries(&product.binaries, product.version_binaries.as_deref());
        println!("  Version checks  {}", label(&versions.join(", ")));
        println!(
            "    argv  {}",
            label(&format!("{:?}", product.version_args))
        );
        println!("  Product checks per target  {}", product.checks.len());
        hooks("  ", &product.checks);
        for output in plan.outputs.iter().filter(|o| o.product == product.package) {
            let binaries = product
                .binaries
                .iter()
                .map(|name| binary_name(name, &output.target))
                .collect::<Vec<_>>();
            println!("  Archive  {}", label(&output.filename));
            println!("    Target    {}", label(&output.target));
            println!("    Binaries  {}", label(&binaries.join(", ")));
        }
    }
}

pub(super) fn artifacts(receipt: &Receipt, output: &Path, recorded: bool) {
    if recorded {
        println!("Saved receipt only. Files have not been rechecked.");
    }
    // A status receipt can come from anywhere. Never use its text as a path
    // or imply that staging files from an incomplete run were selected.
    let selection = match receipt.status.as_str() {
        "verified" => "verified",
        "build-only" => "build-only",
        _ => return,
    };
    if receipt.error.is_some() || receipt.artifacts.is_empty() {
        return;
    }
    let directory = output.join(selection);
    println!("Archives   {}", label(&directory.to_string_lossy()));
    for file in &receipt.artifacts {
        let name = if file.filename.contains('/') || relative(&file.filename).is_err() {
            "[invalid archive name]".into()
        } else {
            label(&file.filename)
        };
        let digest = if is_digest(&file.sha256) {
            file.sha256.as_str()
        } else {
            "[invalid digest]"
        };
        let count = file.members.len();
        let unit = if count == 1 { "member" } else { "members" };
        println!("  {name}  ({count} {unit})");
        println!("    SHA-256  {digest}");
    }
    println!(
        "Checksums  {}",
        label(&directory.join("SHA256SUMS").to_string_lossy())
    );
}
