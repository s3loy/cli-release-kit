use super::{Report, versions};
use anyhow::Result;
use std::fmt::Write;

pub(super) fn html(report: &Report) -> Result<String> {
    // The only generated data goes into a non-executable JSON element. Keep the
    // parser in script-data state even when a member name contains an end tag.
    let data = serde_json::to_string(report)?
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e");
    Ok(include_str!("report.html")
        .replace("/* REPORT_CSS */", include_str!("report.css"))
        .replace("/* REPORT_JS */", include_str!("report.js"))
        .replace("<!-- REPORT_DATA -->", &data))
}

// Keep names such as x86_64 and relship_0.1.0-2_amd64.deb copyable even
// from the Markdown source. Other input still needs full table escaping.
fn identifier(value: &str, markdown: bool) -> String {
    if markdown
        && !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
    {
        return format!("`{value}`");
    }
    versions::cell(value, markdown)
}

pub(super) fn summary(report: &Report, markdown: bool) -> Result<String> {
    let mut out = String::new();
    let cell = |s: &str| versions::cell(s, markdown);
    let title = if markdown { "## " } else { "" };
    writeln!(out, "{title}Local packages ({})\n", report.artifacts.len())?;
    if markdown {
        out.push_str("| File | Target | Version | Bytes | Files | Release asset | SHA-256 |\n");
        out.push_str("| --- | --- | --- | ---: | ---: | --- | --- |\n");
    } else {
        out.push_str("File\tTarget\tVersion\tBytes\tFiles\tRelease asset\tSHA-256\n");
    }
    for item in &report.artifacts {
        let status = report
            .github
            .as_ref()
            .and_then(|g| g.assets.iter().find(|a| a.name == item.name))
            .map_or("not checked", |a| a.status);
        let version = match item.revision {
            Some(n) => format!("{}-{n}", item.version),
            None => item.version.clone(),
        };
        let values = [
            identifier(&item.name, markdown),
            identifier(&item.target, markdown),
            cell(&version),
            item.size.to_string(),
            item.files.len().to_string(),
            identifier(status, markdown),
            item.sha256.clone(),
        ];
        if markdown {
            writeln!(out, "| {} |", values.join(" | "))?;
        } else {
            writeln!(out, "{}", values.join("\t"))?;
        }
    }
    if let Some(github) = &report.github {
        writeln!(
            out,
            "\n{title}GitHub / {} / {} ({}, {})\n",
            cell(&github.repository),
            cell(&github.tag),
            github.source.mode,
            cell(github.release_status)
        )?;
        writeln!(
            out,
            "{} matching assets, {} confirmed on a live full release, {} extra.",
            github.matched_count, github.published_count, github.extra_count
        )?;
        for extra in github.assets.iter().filter(|a| a.status == "extra") {
            writeln!(
                out,
                "- Extra release asset {}",
                identifier(&extra.name, markdown)
            )?;
        }
    } else {
        out.push_str("\nGitHub release not checked.\n");
    }
    out.push('\n');
    if let Some(observation) = &report.repology {
        out.push_str(&versions::render(
            observation,
            if markdown {
                versions::Format::Markdown
            } else {
                versions::Format::Table
            },
        )?);
    } else {
        out.push_str("Repology repositories not checked.\n");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn markdown_keeps_platform_names_copyable_without_trusting_arbitrary_text() {
        for name in [
            "relship_0.1.0-2_amd64.deb",
            "x86_64-unknown-linux-gnu",
            "size_mismatch",
        ] {
            assert_eq!(super::identifier(name, true), format!("`{name}`"));
            assert_eq!(super::identifier(name, false), name);
        }
        let untrusted = "a`|[link](https://invalid)<img>";
        let escaped = super::identifier(untrusted, true);
        assert!(!escaped.contains(['`', '|', '[', '<']));
        assert_eq!(super::identifier(untrusted, false), untrusted);
    }
}
