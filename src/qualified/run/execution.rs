use super::stage::stage;
use super::support::{private, save};
use super::validation::validate_package;
use super::verification::verify;
use super::*;

pub fn execute(
    root: &Path,
    p: &Plan,
    out: &Path,
    selected: &[usize],
    resume: bool,
    nfpm: Option<&Path>,
) -> Result<Receipt> {
    execute_with_retry(root, p, out, selected, resume, nfpm, &[])
}
pub fn execute_with_retry(
    root: &Path,
    p: &Plan,
    out: &Path,
    selected: &[usize],
    resume: bool,
    nfpm: Option<&Path>,
    allow_retry: &[usize],
) -> Result<Receipt> {
    ensure!(
        allow_retry.iter().all(|i| selected.contains(i)),
        "retry permission is outside the saved selection"
    );
    plan::validate_saved(root, p)?;
    ensure!(
        !selected.is_empty()
            && selected.iter().copied().collect::<BTreeSet<_>>().len() == selected.len()
            && selected.iter().all(|i| *i < p.builds.len()),
        "invalid selected build set"
    );
    let out = cohort::run::attempt_directory(root, out, resume)?;
    let _lock = cohort::run::lock_attempt(&out)?;
    let mut receipt = if resume {
        ensure!(
            plan::load(&out.join("plan.json"))? == *p,
            "immutable resume plan differs"
        );
        let r = status(&out)?;
        ensure!(r.selected == selected, "resume selection changed");
        verify(&out, false)?;
        r
    } else {
        for dir in [
            "payloads",
            "packages",
            "invocations",
            "validations",
            "evidence",
        ] {
            private(&out.join(dir))?;
        }
        io::write_json_atomic(&out.join("plan.json"), p)?;
        Receipt {
            schema: SCHEMA,
            plan_id: p.id.clone(),
            source_commit: p.source.commit.clone(),
            selected: selected.to_vec(),
            payloads: BTreeMap::new(),
            packages: BTreeMap::new(),
            validations: BTreeMap::new(),
            failures: vec![],
            complete: false,
            publication_ready: false,
        }
    };
    save(&out, &receipt)?;
    let invocation = out.join("invocations").join(io::random_id()?);
    private(&invocation)?;
    let mut stage_name = "preflight".to_owned();
    let result = (|| -> Result<()> {
        for &bi in selected {
            if !receipt.payloads.contains_key(&bi) {
                let product = &p.config.products[p.builds[bi].product];
                if resume
                    && !product.prepare.is_empty()
                    && receipt
                        .failures
                        .iter()
                        .any(|f| f.stage == format!("build-{bi}"))
                {
                    ensure!(
                        allow_retry.contains(&bi),
                        "build {bi} previously failed and has preparation hooks; grant explicit --allow-retry before rerunning it"
                    );
                }
                let orphan = out.join(format!("payloads/{bi}"));
                if orphan.exists() {
                    fs::rename(
                        &orphan,
                        invocation.join(format!("uncheckpointed-payload-{bi}")),
                    )?;
                }
                stage_name = format!("build-{bi}");
                let inv = invocation.join(format!("build-{bi}"));
                private(&inv)?;
                let record = stage(root, p, bi, &out, &inv)?;
                receipt.payloads.insert(bi, record);
                save(&out, &receipt)?;
            } else {
                delivery::run::validate_payload_files(
                    &out.join(format!("payloads/{bi}")),
                    &receipt.payloads[&bi].files,
                )?;
            }
            for (pi, pkg) in p.packages.iter().enumerate().filter(|(_, s)| s.build == bi) {
                if !receipt.packages.contains_key(&pi) {
                    stage_name = format!("package-{pi}");
                    let dir = out.join(format!("packages/{pi}"));
                    if dir.exists() {
                        fs::rename(
                            &dir,
                            invocation.join(format!("uncheckpointed-package-{pi}")),
                        )?;
                    }
                    private(&dir)?;
                    let dest = dir.join(&pkg.filename);
                    let files = &receipt.payloads[&bi].files;
                    let target = catalog_target(p, bi)?;
                    let profile = crate::catalog::package_support(&target, pkg.format)?;
                    if pkg.format.is_native() {
                        let tool = delivery::native::resolve_nfpm(nfpm)?;
                        delivery::native::package_with_profile(
                            pkg,
                            &profile,
                            &out.join(format!("payloads/{bi}")),
                            files,
                            &tool,
                            &dest,
                        )?;
                    } else {
                        delivery::native::package_archive(
                            pkg,
                            &out.join(format!("payloads/{bi}")),
                            files,
                            &dest,
                        )?;
                    }
                    receipt.packages.insert(
                        pi,
                        PackageRecord {
                            package_id: pkg.id.clone(),
                            filename: pkg.filename.clone(),
                            sha256: source::file_digest(&dest)?,
                            size: fs::metadata(&dest)?.len(),
                            payload_id: p.builds[bi].id.clone(),
                        },
                    );
                    save(&out, &receipt)?;
                }
                for v in p.validations.iter().filter(|v| v.package == pi) {
                    if !receipt.validations.contains_key(&v.id) {
                        stage_name = format!("validation-{}", v.id);
                        let record = validate_package(root, p, v, &out, &receipt, &invocation)?;
                        receipt.validations.insert(v.id.clone(), record);
                        save(&out, &receipt)?;
                    }
                }
            }
        }
        receipt.complete = true;
        save(&out, &receipt)?;
        verify(&out, true)?;
        Ok(())
    })();
    if let Err(e) = result {
        receipt.complete = false;
        receipt.failures.push(Failure {
            stage: stage_name,
            message: format!("{e:#}"),
            invocation: invocation
                .strip_prefix(&out)?
                .to_string_lossy()
                .into_owned(),
        });
        save(&out, &receipt)?;
        return Err(e);
    }
    Ok(receipt)
}
pub(super) fn catalog_target(p: &Plan, bi: usize) -> Result<crate::catalog::TargetDescriptor> {
    crate::catalog::resolve(&p.builds[bi].target)
}
