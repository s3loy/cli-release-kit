use super::archive::gzip_tar;
use super::common::{State, hash_reader};
use super::metadata::{allowed_fields, equals_fields, numeric, optional_value, value};
use super::*;

pub(super) fn apk(
    path: &Path,
    state: &mut State<'_>,
    spec: &PackageSpec,
) -> Result<BTreeMap<String, Vec<String>>> {
    let mut input = BufReader::new(File::open(path)?);
    let empty = BTreeMap::new();
    let mut control_state = State::new(&empty, spec.source_epoch);
    let controls = gzip_tar(&mut input, &mut control_state, &[".PKGINFO"])?;
    ensure!(
        controls.len() == 1,
        "APK control segment must contain only .PKGINFO"
    );
    let fields = equals_fields(controls.get(".PKGINFO").context("missing APK metadata")?)?;
    allowed_fields(
        &fields,
        &[
            "pkgname",
            "pkgver",
            "arch",
            "size",
            "pkgdesc",
            "url",
            "maintainer",
            "license",
            "depend",
            "datahash",
        ],
        &["depend"],
    )?;
    value(&fields, "pkgname", &spec.metadata.name)?;
    value(
        &fields,
        "pkgver",
        &crate::delivery::native::native_version(spec)?,
    )?;
    value(&fields, "arch", &spec.metadata.arch)?;
    optional_value(&fields, "pkgdesc", spec.metadata.description.as_deref())?;
    optional_value(&fields, "url", spec.metadata.homepage.as_deref())?;
    optional_value(&fields, "maintainer", spec.metadata.maintainer.as_deref())?;
    optional_value(&fields, "license", spec.metadata.license.as_deref())?;
    ensure!(
        fields.get("depend").cloned().unwrap_or_default() == spec.metadata.dependencies,
        "APK dependency fields differ"
    );
    ensure!(
        numeric(&fields, "size")? == state.expected.values().map(|v| v.size).sum::<u64>(),
        "APK installed size differs"
    );
    let position = input.stream_position()?;
    let mut raw = File::open(path)?;
    raw.seek(SeekFrom::Start(position))?;
    let hash = hash_reader(raw, fs::metadata(path)?.len() - position)?;
    value(&fields, "datahash", &hash)?;
    gzip_tar(&mut input, state, &[])?;
    ensure!(
        input.fill_buf()?.is_empty(),
        "APK must contain exactly two unsigned gzip segments"
    );
    Ok(fields)
}
