use super::common::{State, bytes, canonical, hash_reader, zero_tail};
use super::*;

#[derive(Default)]
struct TarExtension {
    path: Option<String>,
    apk_sha1: Option<String>,
    apk_target_hint: Option<String>,
}
fn pax_extension(data: &[u8], apk: bool, header_name: &[u8]) -> Result<TarExtension> {
    let mut result = TarExtension::default();
    let mut remaining = data;
    let mut count = 0;
    while !remaining.is_empty() {
        count += 1;
        ensure!(count <= 2, "too many PAX attributes");
        let space = remaining
            .iter()
            .position(|b| *b == b' ')
            .context("invalid PAX length")?;
        ensure!(
            remaining[..space].iter().all(u8::is_ascii_digit),
            "invalid PAX length"
        );
        let length = std::str::from_utf8(&remaining[..space])?.parse::<usize>()?;
        ensure!(
            length > space + 2 && length <= remaining.len(),
            "PAX record length differs"
        );
        let record = std::str::from_utf8(&remaining[space + 1..length])?
            .strip_suffix('\n')
            .context("PAX record lacks newline")?;
        let (key, value) = record.split_once('=').context("invalid PAX attribute")?;
        match key {
            "path" => {
                ensure!(
                    result.path.is_none() && !value.is_empty() && value.len() <= 4096,
                    "invalid or duplicate PAX path"
                );
                canonical(value.as_bytes(), value.ends_with('/'))?;
                result.path = Some(value.into());
            }
            "APK-TOOLS.checksum.SHA1" if apk => {
                ensure!(
                    result.apk_sha1.is_none()
                        && value.len() == 40
                        && value.chars().all(|c| c.is_ascii_hexdigit()),
                    "invalid or duplicate APK PAX SHA1"
                );
                result.apk_sha1 = Some(value.into());
            }
            _ => bail!("unexpected PAX attribute: {key}"),
        }
        remaining = &remaining[length..];
    }
    ensure!(
        result.path.is_some() || result.apk_sha1.is_some(),
        "empty PAX metadata"
    );
    if result.apk_sha1.is_some() && result.path.is_none() {
        let name = canonical(header_name, false)?;
        let path = Path::new(&name);
        let parent = path.parent().context("invalid APK PAX path")?;
        ensure!(
            parent.file_name().is_some_and(|p| p == "PaxHeaders.0"),
            "unexpected APK PAX path"
        );
        result.apk_target_hint = Some(
            parent
                .parent()
                .unwrap_or(Path::new(""))
                .join(path.file_name().context("APK PAX filename missing")?)
                .to_string_lossy()
                .into_owned(),
        );
    }
    Ok(result)
}
pub(super) fn tar_scan(
    reader: &mut dyn Read,
    state: &mut State<'_>,
    controls: &[&str],
) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut archive = tar::Archive::new(reader);
    let mut found = BTreeMap::new();
    let mut extension: Option<TarExtension> = None;
    for item in archive.entries()?.raw(true) {
        let item = item?;
        let header = item.header();
        let kind = header.entry_type().as_byte();
        if kind == b'L' || kind == b'x' {
            ensure!(
                extension.is_none(),
                "consecutive or conflicting tar extension headers"
            );
            ensure!(
                header.uid()? == 0 && header.gid()? == 0 && header.mode()? & !0o777 == 0,
                "unsafe tar extension envelope"
            );
            let size = item.size();
            state.budget(size)?;
            if kind == b'L' {
                ensure!(
                    item.path_bytes().as_ref() == b"././@LongLink"
                        || item.path_bytes().as_ref() == b"@LongLink",
                    "unexpected GNU long-name control path"
                );
                let data = bytes(item, size, 4097)?;
                let path = data
                    .strip_suffix(&[0])
                    .context("GNU long name lacks NUL terminator")?;
                let path = std::str::from_utf8(path)?;
                canonical(path.as_bytes(), path.ends_with('/'))?;
                extension = Some(TarExtension {
                    path: Some(path.into()),
                    ..Default::default()
                });
            } else {
                let header_name = item.path_bytes().into_owned();
                extension = Some(pax_extension(
                    &bytes(item, size, 8192)?,
                    state.apk_data,
                    &header_name,
                )?);
            }
            continue;
        }
        let is_dir = header.entry_type().is_dir();
        ensure!(
            is_dir || header.entry_type().is_file(),
            "links, devices, scripts and unsupported tar headers are forbidden"
        );
        let pending = extension.take();
        let name = if let Some(path) = pending.as_ref().and_then(|v| v.path.as_ref()) {
            canonical(path.as_bytes(), is_dir)?
        } else {
            canonical(&item.path_bytes(), is_dir)?
        };
        let mode = header.mode()?;
        ensure!(mode & !0o777 == 0, "special permission bits");
        ensure!(
            header.uid()? == 0
                && header.gid()? == 0
                && header
                    .username()?
                    .is_none_or(|v| v.is_empty() || v == "root")
                && header
                    .groupname()?
                    .is_none_or(|v| v.is_empty() || v == "root"),
            "package member owner must be root"
        );
        let size = item.size();
        state.member(&name, size)?;
        if is_dir {
            ensure!(
                pending.as_ref().is_none_or(|v| v.apk_sha1.is_none()),
                "APK checksum must precede a regular file"
            );
            ensure!(
                size == 0 && mode == 0o755 && (name.is_empty() || state.parents.contains(&name)),
                "unexpected directory or mode: {name}"
            );
            ensure!(
                header.mtime()? == state.epoch,
                "package directory timestamp mismatch"
            );
            state.dirs.insert(name);
        } else if controls.contains(&name.as_str()) {
            ensure!(
                pending.is_none(),
                "unexpected tar extensions on native control files"
            );
            let apk_control = controls == [".PKGINFO"];
            ensure!(
                mode == if apk_control { 0o600 } else { 0o644 },
                "unexpected control mode"
            );
            ensure!(
                header.mtime()? == if apk_control { 0 } else { state.epoch },
                "control timestamp differs"
            );
            found.insert(name, bytes(item, size, METADATA_LIMIT)?);
        } else {
            ensure!(
                header.mtime()? == state.epoch,
                "package file timestamp mismatch"
            );
            state.file(&name, size, mode, item)?;
            if state.apk_data {
                let pending = pending.context("APK payload missing checksum PAX record")?;
                let expected_sha1 = pending
                    .apk_sha1
                    .context("APK payload missing checksum PAX attribute")?;
                ensure!(
                    pending.apk_target_hint.as_ref().is_none_or(|v| v == &name)
                        && state.sha1.get(&name) == Some(&expected_sha1),
                    "APK PAX target/SHA1 differs from actual file"
                );
            }
        }
    }
    ensure!(extension.is_none(), "orphan tar extension header");
    zero_tail(archive.into_inner())?;
    Ok(found)
}

pub(super) fn gzip_tar(
    reader: &mut dyn BufRead,
    state: &mut State<'_>,
    controls: &[&str],
) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut decoder = GzDecoder::new(reader);
    tar_scan(&mut decoder, state, controls)
}
fn zip_preflight(path: &Path) -> Result<()> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    ensure!(size >= 22, "truncated ZIP envelope");
    file.seek(SeekFrom::End(-22))?;
    let mut eocd = [0u8; 22];
    file.read_exact(&mut eocd)?;
    ensure!(
        &eocd[..4] == b"PK\x05\x06" && eocd[4..8] == [0; 4] && eocd[20..22] == [0; 2],
        "unsupported ZIP end record"
    );
    let count = u16::from_le_bytes(eocd[10..12].try_into()?) as usize;
    ensure!(
        count <= MEMBER_LIMIT && eocd[8..10] == eocd[10..12],
        "ZIP central record count exceeds limit"
    );
    let central_size = u32::from_le_bytes(eocd[12..16].try_into()?) as u64;
    let offset = u32::from_le_bytes(eocd[16..20].try_into()?) as u64;
    ensure!(
        central_size <= METADATA_LIMIT && offset + central_size + 22 == size,
        "ZIP central metadata exceeds limit or has unaccounted bytes"
    );
    Ok(())
}
pub(super) fn zip_payload(path: &Path, state: &mut State<'_>) -> Result<()> {
    zip_preflight(path)?;
    let mut zip = zip::ZipArchive::new(File::open(path)?)?;
    ensure!(
        zip.offset() == 0 && zip.comment().is_empty() && zip.len() <= MEMBER_LIMIT,
        "unsupported ZIP envelope"
    );
    let directory = zip.central_directory_start();
    let mut central = directory;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        ensure!(
            entry.is_file()
                && entry.extra_data().unwrap_or_default().is_empty()
                && entry.comment().is_empty(),
            "unsupported ZIP member metadata"
        );
        ensure!(
            entry.central_header_start() == central,
            "duplicate or unaccounted ZIP central records"
        );
        central += 46 + entry.name_raw().len() as u64;
        let name = canonical(entry.name_raw(), false)?;
        state.member(&name, entry.size())?;
        ensure!(
            entry.last_modified() == Some(crate::delivery::native::zip_time(state.epoch)?),
            "ZIP timestamp differs from plan"
        );
        let mode = entry.unix_mode().context("ZIP has no Unix permissions")?;
        ensure!(
            mode & 0o170000 == 0o100000 && mode & 0o7000 == 0,
            "nonregular ZIP file mode"
        );
        state.file(&name, entry.size(), mode & 0o777, entry)?;
    }
    ensure!(
        central + 22 == fs::metadata(path)?.len(),
        "ZIP contains unaccounted directory or trailing bytes"
    );
    let mut physical = File::open(path)?;
    let mut seen = BTreeSet::new();
    while let Some(entry) = zip::read::read_zipfile_from_stream(&mut physical)? {
        let name = canonical(entry.name_raw(), false)?;
        ensure!(
            seen.insert(name.clone()) && seen.len() <= MEMBER_LIMIT,
            "duplicate ZIP local member"
        );
        let expected = state
            .files
            .get(&name)
            .context("ZIP local member absent from central directory")?;
        ensure!(
            entry.last_modified() == Some(crate::delivery::native::zip_time(state.epoch)?),
            "ZIP local/central timestamp differs"
        );
        ensure!(
            entry.size() == expected.size,
            "ZIP local/central sizes differ"
        );
        ensure!(
            hash_reader(entry, expected.size)? == expected.sha256,
            "ZIP local/central bytes differ"
        );
    }
    ensure!(
        seen.len() == state.files.len() && physical.stream_position()? == directory + 4,
        "ZIP local/central file sets differ"
    );
    Ok(())
}
