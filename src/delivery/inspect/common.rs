use super::apk::apk;
use super::archive::{gzip_tar, zip_payload};
use super::deb::{deb, ipk};
use super::pacman::pacman;
use super::rpm::rpm;
use super::*;

pub const FILE_LIMIT: u64 = 512 * 1024 * 1024;
pub const TOTAL_LIMIT: u64 = 4 * 1024 * 1024 * 1024;
pub const METADATA_LIMIT: u64 = 16 * 1024 * 1024;
pub const MEMBER_LIMIT: usize = 20_000;
pub const BINARY_CONTENTS_LIMIT: u64 = 256 * 1024 * 1024;
pub(super) type NativeFields = BTreeMap<String, Vec<String>>;
pub(super) type ControlData = (NativeFields, Option<Vec<u8>>);
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ArtifactInspection {
    pub files: PayloadManifest,
    pub metadata: Option<PackageMetadata>,
    pub native_fields: BTreeMap<String, Vec<String>>,
}

pub fn expected_files(spec: &PackageSpec, payload: &PayloadManifest) -> Result<PayloadManifest> {
    if !spec.format.is_native() {
        return Ok(payload.clone());
    }
    let mut result = BTreeMap::new();
    let mut sources = BTreeSet::new();
    for mapping in &spec.install {
        crate::config::relative(&mapping.source)?;
        crate::config::relative(&mapping.destination)?;
        ensure!(sources.insert(&mapping.source), "duplicate install source");
        let entry = payload
            .get(&mapping.source)
            .context("unknown install source")?;
        ensure!(
            result
                .insert(mapping.destination.clone(), entry.clone())
                .is_none(),
            "duplicate install destination"
        );
    }
    ensure!(
        sources.len() == payload.len(),
        "install mapping does not cover exact payload"
    );
    check_names(result.keys().map(String::as_str))?;
    Ok(result)
}

pub fn inspect(
    spec: &PackageSpec,
    artifact: &Path,
    payload: &PayloadManifest,
) -> Result<ArtifactInspection> {
    inspect_inner(spec, artifact, payload, None, None).map(|(inspection, _)| inspection)
}
/// Protocol 5 supplies a canonical typed package profile; legacy entry points
/// retain their original architecture constraints.
pub(crate) fn inspect_with_profile(
    spec: &PackageSpec,
    profile: &crate::catalog::PackageProfile,
    artifact: &Path,
    payload: &PayloadManifest,
) -> Result<ArtifactInspection> {
    validate_profile(spec, profile)?;
    inspect_inner(
        spec,
        artifact,
        payload,
        Some(profile.inspection_profile),
        None,
    )
    .map(|(inspection, _)| inspection)
}
/// Collect selected payload bytes only after the complete package passes the
/// same static inspection as `inspect_with_profile`. Paths name final package
/// members, including install destinations for native packages.
pub fn inspect_binary_contents(
    spec: &PackageSpec,
    profile: &crate::catalog::PackageProfile,
    artifact: &Path,
    payload: &PayloadManifest,
    requested: &BTreeSet<String>,
) -> Result<BTreeMap<String, Vec<u8>>> {
    validate_profile(spec, profile)?;
    inspect_inner(
        spec,
        artifact,
        payload,
        Some(profile.inspection_profile),
        Some(requested),
    )
    .map(|(_, contents)| contents)
}
fn validate_profile(spec: &PackageSpec, profile: &crate::catalog::PackageProfile) -> Result<()> {
    let target = crate::catalog::resolve(&profile.target)?;
    ensure!(
        crate::catalog::package_support(&target, spec.format)? == *profile
            && profile.format == spec.format
            && profile.package_arch == spec.metadata.arch,
        "package inspection profile differs from canonical catalog contract"
    );
    Ok(())
}
fn inspect_inner(
    spec: &PackageSpec,
    artifact: &Path,
    payload: &PayloadManifest,
    profile: Option<crate::catalog::InspectionProfile>,
    requested: Option<&BTreeSet<String>>,
) -> Result<(ArtifactInspection, BTreeMap<String, Vec<u8>>)> {
    let meta = fs::symlink_metadata(artifact)?;
    ensure!(
        meta.is_file() && !meta.file_type().is_symlink(),
        "artifact must be a regular file"
    );
    ensure!(
        meta.len() <= TOTAL_LIMIT,
        "artifact exceeds package size limit"
    );
    let expected = expected_files(spec, payload)?;
    let mut state = State::new(&expected, spec.source_epoch);
    state.capture = requested
        .map(|requested| BinaryContents::new(&expected, requested))
        .transpose()?;
    state.apk_data = spec.format == Format::Apk;
    let fields = match spec.format {
        Format::TarGz => {
            let mut input = BufReader::new(File::open(artifact)?);
            gzip_tar(&mut input, &mut state, &[])?;
            ensure!(
                input.fill_buf()?.is_empty(),
                "extra gzip stream or trailing bytes"
            );
            BTreeMap::new()
        }
        Format::Zip => {
            zip_payload(artifact, &mut state)?;
            BTreeMap::new()
        }
        Format::Deb => deb(artifact, &mut state, spec)?,
        Format::Ipk => ipk(artifact, &mut state, spec)?,
        Format::Apk => apk(artifact, &mut state, spec)?,
        Format::Pacman => pacman(artifact, &mut state, spec)?,
        Format::Rpm => rpm(artifact, &mut state, spec, profile)?,
    };
    ensure!(
        state.files == expected,
        "package payload differs in exact paths, bytes, sizes or complete modes"
    );
    let contents = state
        .capture
        .map(|capture| capture.files)
        .unwrap_or_default();
    Ok((
        ArtifactInspection {
            files: state.files,
            metadata: spec.format.is_native().then(|| spec.metadata.clone()),
            native_fields: fields,
        },
        contents,
    ))
}

fn check_names<'a>(names: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut folded = BTreeSet::new();
    for name in names {
        crate::config::relative(name)?;
        ensure!(
            folded.insert(name.to_lowercase()),
            "case-colliding package paths"
        );
    }
    Ok(())
}

struct BinaryContents<'a> {
    requested: &'a BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
}
impl<'a> BinaryContents<'a> {
    fn new(expected: &PayloadManifest, requested: &'a BTreeSet<String>) -> Result<Self> {
        let mut total = 0u64;
        for name in requested {
            let entry = expected
                .get(name)
                .with_context(|| format!("unknown requested package payload: {name}"))?;
            total = total
                .checked_add(entry.size)
                .context("binary contents size overflow")?;
            ensure!(
                total <= BINARY_CONTENTS_LIMIT,
                "requested binary contents exceed capture limit"
            );
        }
        Ok(Self {
            requested,
            files: BTreeMap::new(),
        })
    }
}

pub(super) struct State<'a> {
    pub(super) expected: &'a PayloadManifest,
    pub(super) files: PayloadManifest,
    names: BTreeSet<String>,
    pub(super) parents: BTreeSet<String>,
    pub(super) dirs: BTreeSet<String>,
    total: u64,
    members: usize,
    pub(super) epoch: u64,
    pub(super) apk_data: bool,
    pub(super) md5: BTreeMap<String, String>,
    pub(super) sha1: BTreeMap<String, String>,
    capture: Option<BinaryContents<'a>>,
}
impl<'a> State<'a> {
    pub(super) fn new(expected: &'a PayloadManifest, epoch: u64) -> Self {
        let mut parents = BTreeSet::new();
        for path in expected.keys() {
            let mut p = Path::new(path).parent();
            while let Some(v) = p {
                if v.as_os_str().is_empty() {
                    break;
                }
                parents.insert(v.to_string_lossy().into_owned());
                p = v.parent();
            }
        }
        Self {
            expected,
            files: BTreeMap::new(),
            names: BTreeSet::new(),
            parents,
            dirs: BTreeSet::new(),
            total: 0,
            members: 0,
            epoch,
            apk_data: false,
            md5: BTreeMap::new(),
            sha1: BTreeMap::new(),
            capture: None,
        }
    }
    pub(super) fn budget(&mut self, size: u64) -> Result<()> {
        self.members += 1;
        ensure!(self.members <= MEMBER_LIMIT, "too many package members");
        ensure!(size <= FILE_LIMIT, "package member exceeds file limit");
        self.total = self
            .total
            .checked_add(size)
            .context("package size overflow")?;
        ensure!(
            self.total <= TOTAL_LIMIT,
            "package uncompressed size exceeds limit"
        );
        Ok(())
    }
    pub(super) fn member(&mut self, name: &str, size: u64) -> Result<()> {
        self.budget(size)?;
        ensure!(
            self.names.insert(name.to_lowercase()),
            "duplicate or case-colliding package member: {name}"
        );
        Ok(())
    }
    pub(super) fn file(
        &mut self,
        name: &str,
        size: u64,
        mode: u32,
        reader: impl Read,
    ) -> Result<()> {
        let expected = self
            .expected
            .get(name)
            .with_context(|| format!("unexpected package payload: {name}"))?;
        ensure!(mode & !0o777 == 0, "special file permissions on {name}");
        ensure!(
            mode == expected.mode && size == expected.size,
            "package file mode/size mismatch: {name}"
        );
        let mut contents = self
            .capture
            .as_ref()
            .filter(|capture| capture.requested.contains(name))
            .map(|_| Vec::new());
        let (actual, md5, sha1) = payload_hashes(reader, size, contents.as_mut())?;
        self.md5.insert(name.into(), md5);
        self.sha1.insert(name.into(), sha1);
        ensure!(
            actual == expected.sha256,
            "package payload digest mismatch: {name}"
        );
        self.files.insert(
            name.into(),
            PayloadEntry {
                size,
                mode,
                sha256: actual,
            },
        );
        if let Some(contents) = contents {
            self.capture
                .as_mut()
                .context("binary contents capture is unavailable")?
                .files
                .insert(name.into(), contents);
        }
        Ok(())
    }
}
pub(super) fn payload_hashes(
    mut reader: impl Read,
    size: u64,
    mut contents: Option<&mut Vec<u8>>,
) -> Result<(String, String, String)> {
    let mut sha256 = Sha256::new();
    let mut md5 = md5::Md5::new();
    let mut sha1 = sha1::Sha1::new();
    let mut count = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        ensure!(count <= size, "member exceeds declared size");
        sha256.update(&buffer[..n]);
        md5.update(&buffer[..n]);
        sha1.update(&buffer[..n]);
        if let Some(contents) = contents.as_deref_mut() {
            contents.extend_from_slice(&buffer[..n]);
        }
    }
    ensure!(count == size, "truncated package member");
    Ok((
        format!("{:x}", sha256.finalize()),
        format!("{:x}", md5.finalize()),
        format!("{:x}", sha1.finalize()),
    ))
}
pub(super) fn hash_reader(mut reader: impl Read, expected: u64) -> Result<String> {
    let mut hash = Sha256::new();
    let mut count = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        ensure!(count <= expected, "member exceeds declared size");
        hash.update(&buffer[..n]);
    }
    ensure!(count == expected, "truncated package member");
    Ok(format!("{:x}", hash.finalize()))
}
pub(super) fn bytes(reader: impl Read, size: u64, limit: u64) -> Result<Vec<u8>> {
    ensure!(size <= limit, "package metadata exceeds limit");
    let mut result = Vec::new();
    reader.take(limit + 1).read_to_end(&mut result)?;
    ensure!(
        result.len() as u64 == size && result.len() as u64 <= limit,
        "metadata size mismatch"
    );
    Ok(result)
}
pub(super) fn canonical(raw: &[u8], directory: bool) -> Result<String> {
    ensure!(raw.len() <= 4096, "package path exceeds 4096-byte limit");
    let raw = std::str::from_utf8(raw).context("non-UTF8 package path")?;
    let raw = raw.strip_prefix("./").unwrap_or(raw);
    let raw = if directory {
        raw.strip_suffix('/').unwrap_or(raw)
    } else {
        raw
    };
    if directory && (raw.is_empty() || raw == ".") {
        return Ok(String::new());
    }
    crate::config::relative(raw)?;
    Ok(raw.into())
}
pub(super) fn zero_tail(mut reader: impl Read) -> Result<()> {
    let mut count = 0;
    let mut buf = [0u8; 4096];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        count += n;
        ensure!(
            count <= 1024 * 1024 && buf[..n].iter().all(|b| *b == 0),
            "unexpected data after tar end"
        );
    }
    Ok(())
}
