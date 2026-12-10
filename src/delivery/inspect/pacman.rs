use super::archive::tar_scan;
use super::common::{State, canonical};
use super::metadata::{allowed_fields, equals_fields, numeric, optional_value, value};
use super::*;

pub(super) fn pacman(
    path: &Path,
    state: &mut State<'_>,
    spec: &PackageSpec,
) -> Result<BTreeMap<String, Vec<String>>> {
    let mut decoder = zstd::stream::read::Decoder::new(File::open(path)?)?.single_frame();
    decoder.window_log_max(27)?;
    let controls = tar_scan(&mut decoder, state, &[".PKGINFO", ".MTREE"])?;
    ensure!(
        decoder.finish().fill_buf()?.is_empty(),
        "extra pacman zstd frame/trailing bytes"
    );
    ensure!(controls.len() == 2, "pacman control set differs");
    let fields = equals_fields(
        controls
            .get(".PKGINFO")
            .context("missing pacman metadata")?,
    )?;
    allowed_fields(
        &fields,
        &[
            "pkgname",
            "pkgbase",
            "pkgver",
            "pkgdesc",
            "url",
            "builddate",
            "packager",
            "arch",
            "license",
            "size",
            "depend",
        ],
        &["depend"],
    )?;
    value(&fields, "pkgname", &spec.metadata.name)?;
    value(&fields, "pkgbase", &spec.metadata.name)?;
    value(
        &fields,
        "pkgver",
        &crate::delivery::native::native_version(spec)?,
    )?;
    value(&fields, "arch", &spec.metadata.arch)?;
    optional_value(&fields, "pkgdesc", spec.metadata.description.as_deref())?;
    optional_value(&fields, "url", spec.metadata.homepage.as_deref())?;
    optional_value(&fields, "license", spec.metadata.license.as_deref())?;
    value(
        &fields,
        "packager",
        spec.metadata.maintainer.as_deref().unwrap_or_default(),
    )?;
    ensure!(
        numeric(&fields, "size")? == state.expected.values().map(|v| v.size).sum::<u64>(),
        "pacman installed size differs"
    );
    ensure!(
        numeric(&fields, "builddate")? == spec.source_epoch,
        "pacman build date differs"
    );
    ensure!(
        fields.get("depend").cloned().unwrap_or_default() == spec.metadata.dependencies,
        "pacman dependencies differ"
    );
    mtree(
        controls.get(".MTREE").context("missing pacman mtree")?,
        controls.get(".PKGINFO").unwrap(),
        state,
    )?;
    Ok(fields)
}
fn mtree(compressed: &[u8], pkginfo: &[u8], state: &State<'_>) -> Result<()> {
    let mut gzip = GzDecoder::new(compressed);
    let mut decoded = Vec::new();
    gzip.by_ref()
        .take(METADATA_LIMIT + 1)
        .read_to_end(&mut decoded)?;
    ensure!(
        decoded.len() as u64 <= METADATA_LIMIT,
        "mtree exceeds metadata limit"
    );
    ensure!(gzip.get_ref().is_empty(), "extra mtree gzip bytes");
    let mut seen = BTreeSet::new();
    for line in std::str::from_utf8(&decoded)?.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let raw_name = parts.next().context("empty mtree record")?;
        let mut fields = BTreeMap::new();
        for part in parts {
            let (key, value) = part.split_once('=').context("invalid mtree record")?;
            ensure!(
                fields.insert(key, value).is_none(),
                "duplicate mtree attribute"
            );
        }
        let is_dir = fields.get("type") == Some(&"dir");
        let name = canonical(raw_name.as_bytes(), is_dir)?;
        ensure!(seen.insert(name.clone()), "duplicate mtree path");
        if is_dir {
            ensure!(
                fields.len() == 3
                    && fields.get("mode") == Some(&"755")
                    && fields.get("time") == Some(&format!("{}.0", state.epoch).as_str())
                    && state.dirs.contains(&name),
                "mtree directory differs from actual tar header"
            );
            continue;
        }
        ensure!(
            fields.len() == 6 && fields.get("type") == Some(&"file"),
            "unexpected mtree attributes"
        );
        let (size, mode, hash) = if name == ".PKGINFO" {
            (pkginfo.len() as u64, 0o644, crate::source::digest(pkginfo))
        } else {
            let entry = state.expected.get(&name).context("unknown mtree member")?;
            (entry.size, entry.mode, entry.sha256.clone())
        };
        ensure!(
            fields.get("sha256digest") == Some(&hash.as_str())
                && fields
                    .get("size")
                    .context("mtree size missing")?
                    .parse::<u64>()?
                    == size
                && u32::from_str_radix(fields.get("mode").context("mtree mode missing")?, 8)?
                    == mode
                && fields.get("time") == Some(&format!("{}.0", state.epoch).as_str()),
            "mtree content differs from actual payload"
        );
        let md5 = if name == ".PKGINFO" {
            format!("{:x}", md5::Md5::digest(pkginfo))
        } else {
            state
                .md5
                .get(&name)
                .context("mtree MD5 path missing")?
                .clone()
        };
        ensure!(
            fields.get("md5digest") == Some(&md5.as_str()),
            "mtree MD5 differs from actual payload"
        );
    }
    ensure!(
        seen.len() == state.expected.len() + state.dirs.len() + 1
            && state.dirs.iter().all(|v| seen.contains(v))
            && seen.contains(".PKGINFO"),
        "mtree member set differs"
    );
    Ok(())
}
