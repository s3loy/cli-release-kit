use super::archive::gzip_tar;
use super::common::{ControlData, State, bytes, canonical, zero_tail};
use super::metadata::{allowed_fields, colon_fields, numeric, optional_value, value};
use super::*;

fn deb_preflight(path: &Path) -> Result<()> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut magic = [0u8; 8];
    file.read_exact(&mut magic)?;
    ensure!(&magic == b"!<arch>\n", "invalid Debian ar envelope");
    for expected in ["debian-binary", "control.tar.gz", "data.tar.gz"] {
        let mut header = [0u8; 60];
        file.read_exact(&mut header)?;
        ensure!(&header[58..] == b"`\n", "invalid Debian ar member header");
        let name = std::str::from_utf8(&header[..16])?.trim_end_matches(' ');
        let name = name.strip_suffix('/').unwrap_or(name);
        // Reject GNU/BSD filename and symbol tables before ar-rs can allocate them.
        ensure!(name == expected, "unexpected or reordered Debian ar member");
        let length = std::str::from_utf8(&header[48..58])?
            .trim()
            .parse::<u64>()?;
        ensure!(length <= TOTAL_LIMIT, "Debian ar member exceeds size limit");
        let end = file
            .stream_position()?
            .checked_add(length)
            .context("Debian ar member offset overflow")?;
        ensure!(end <= size, "truncated Debian ar member");
        file.seek(SeekFrom::Start(end))?;
        if length % 2 != 0 {
            let mut padding = [0u8; 1];
            file.read_exact(&mut padding)?;
            ensure!(padding == [b'\n'], "invalid Debian ar padding");
        }
    }
    ensure!(
        file.stream_position()? == size,
        "extra Debian ar records or trailing bytes"
    );
    Ok(())
}
pub(super) fn deb(
    path: &Path,
    state: &mut State<'_>,
    spec: &PackageSpec,
) -> Result<BTreeMap<String, Vec<String>>> {
    deb_preflight(path)?;
    let mut archive = ar::Archive::new(File::open(path)?);
    let mut seen = BTreeSet::new();
    let mut control = None;
    while let Some(item) = archive.next_entry() {
        let mut item = item?;
        let name = std::str::from_utf8(item.header().identifier())?
            .trim_end_matches('/')
            .to_owned();
        ensure!(seen.insert(name.clone()), "duplicate deb ar member");
        ensure!(item.header().size() <= TOTAL_LIMIT, "deb member too large");
        ensure!(
            item.header().uid() == 0
                && item.header().gid() == 0
                && item.header().mode() & 0o7777 == 0o644
                && item.header().mtime() == spec.source_epoch,
            "unsafe deb outer ownership/mode/timestamp"
        );
        match name.as_str() {
            "debian-binary" => ensure!(
                bytes(&mut item, 4, 4)? == b"2.0\n",
                "unsupported deb format"
            ),
            "control.tar.gz" => {
                let mut input = BufReader::new(&mut item);
                control = Some(control_tar(
                    &mut input,
                    spec,
                    state.expected.values().map(|v| v.size).sum(),
                )?);
                ensure!(input.fill_buf()?.is_empty(), "extra control gzip data");
            }
            "data.tar.gz" => {
                let mut input = BufReader::new(&mut item);
                gzip_tar(&mut input, state, &[])?;
                ensure!(input.fill_buf()?.is_empty(), "extra data gzip stream");
            }
            _ => bail!("unsupported deb ar member: {name}"),
        }
    }
    ensure!(
        seen == BTreeSet::from([
            "debian-binary".into(),
            "control.tar.gz".into(),
            "data.tar.gz".into()
        ]),
        "deb member set differs"
    );
    let (fields, sums) = control.context("missing deb control")?;
    validate_md5sums(sums.as_deref().context("missing Debian checksums")?, state)?;
    Ok(fields)
}
pub(super) fn ipk(
    path: &Path,
    state: &mut State<'_>,
    spec: &PackageSpec,
) -> Result<BTreeMap<String, Vec<String>>> {
    let mut input = BufReader::new(File::open(path)?);
    let mut gzip = GzDecoder::new(&mut input);
    let mut archive = tar::Archive::new(&mut gzip);
    let mut seen = BTreeSet::new();
    let mut control = None;
    for item in archive.entries()?.raw(true) {
        let mut item = item?;
        ensure!(
            item.header().entry_type().is_file(),
            "nonregular IPK outer member"
        );
        ensure!(
            item.header().uid()? == 0
                && item.header().gid()? == 0
                && item.header().mode()? == 0o644,
            "unsafe IPK outer ownership or mode"
        );
        ensure!(
            item.header().mtime()? == spec.source_epoch,
            "IPK outer timestamp differs"
        );
        let name = canonical(&item.path_bytes(), false)?;
        ensure!(seen.insert(name.clone()), "duplicate IPK outer member");
        ensure!(item.size() <= TOTAL_LIMIT, "IPK outer member too large");
        match name.as_str() {
            "debian-binary" => ensure!(
                bytes(&mut item, 4, 4)? == b"2.0\n",
                "unsupported IPK format"
            ),
            "control.tar.gz" => {
                let mut inner = BufReader::new(&mut item);
                control = Some(control_tar(
                    &mut inner,
                    spec,
                    state.expected.values().map(|v| v.size).sum(),
                )?);
                ensure!(inner.fill_buf()?.is_empty(), "extra IPK control stream");
            }
            "data.tar.gz" => {
                let mut inner = BufReader::new(&mut item);
                gzip_tar(&mut inner, state, &[])?;
                ensure!(inner.fill_buf()?.is_empty(), "extra IPK data stream");
            }
            _ => bail!("unexpected IPK outer member"),
        }
    }
    zero_tail(archive.into_inner())?;
    ensure!(input.fill_buf()?.is_empty(), "extra IPK gzip stream");
    ensure!(
        seen == BTreeSet::from([
            "debian-binary".into(),
            "control.tar.gz".into(),
            "data.tar.gz".into()
        ]),
        "IPK member set differs"
    );
    Ok(control.context("missing IPK control")?.0)
}
fn control_tar(
    reader: &mut dyn BufRead,
    spec: &PackageSpec,
    installed_bytes: u64,
) -> Result<ControlData> {
    let empty = BTreeMap::new();
    let mut state = State::new(&empty, spec.source_epoch);
    let expected_controls = if spec.format == Format::Deb {
        ["control", "md5sums"]
    } else {
        ["control", "conffiles"]
    };
    let controls = gzip_tar(reader, &mut state, &expected_controls)?;
    ensure!(controls.len() == 2, "native control member set differs");
    if spec.format == Format::Ipk {
        ensure!(
            controls
                .get("conffiles")
                .is_some_and(|v| v.is_empty() || v == b"\n"),
            "IPK config files are outside this profile"
        );
    }
    let fields = colon_fields(controls.get("control").context("missing package control")?)?;
    let allowed = if spec.format == Format::Deb {
        vec![
            "Package",
            "Version",
            "Section",
            "Priority",
            "Architecture",
            "Maintainer",
            "Installed-Size",
            "Description",
            "Homepage",
            "Depends",
            "X-License",
        ]
    } else {
        vec![
            "Package",
            "Version",
            "Section",
            "Priority",
            "Architecture",
            "Maintainer",
            "Installed-Size",
            "Description",
            "Homepage",
            "Depends",
            "License",
        ]
    };
    allowed_fields(&fields, &allowed, &[])?;
    value(&fields, "Package", &spec.metadata.name)?;
    value(
        &fields,
        "Version",
        &crate::delivery::native::native_version(spec)?,
    )?;
    value(&fields, "Architecture", &spec.metadata.arch)?;
    optional_value(&fields, "Description", spec.metadata.description.as_deref())?;
    optional_value(&fields, "Maintainer", spec.metadata.maintainer.as_deref())?;
    optional_value(&fields, "Homepage", spec.metadata.homepage.as_deref())?;
    if spec.format == Format::Ipk {
        optional_value(&fields, "License", spec.metadata.license.as_deref())?;
    } else {
        optional_value(&fields, "X-License", spec.metadata.license.as_deref())?;
    }
    value(&fields, "Priority", "optional")?;
    if spec.format == Format::Deb {
        value(&fields, "Section", "")?;
    } else {
        ensure!(!fields.contains_key("Section"), "unexpected IPK section");
    }
    let installed_kib = installed_bytes / 1024;
    if spec.format == Format::Deb || installed_kib > 0 {
        ensure!(
            numeric(&fields, "Installed-Size")? == installed_kib,
            "native installed size differs"
        );
    } else {
        ensure!(
            !fields.contains_key("Installed-Size"),
            "unexpected zero IPK installed size"
        );
    }
    let actual = fields
        .get("Depends")
        .map(|v| {
            v[0].split(',')
                .map(str::trim)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    ensure!(
        actual == spec.metadata.dependencies,
        "native dependency fields differ"
    );
    Ok((fields, controls.get("md5sums").cloned()))
}
fn validate_md5sums(data: &[u8], state: &State<'_>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for line in std::str::from_utf8(data)?.lines() {
        let (hash, path) = line
            .split_once("  ")
            .context("invalid Debian md5sums record")?;
        crate::config::relative(path)?;
        ensure!(
            seen.insert(path) && state.md5.get(path).is_some_and(|v| v == hash),
            "Debian checksum metadata differs from actual payload"
        );
    }
    ensure!(
        seen.len() == state.files.len(),
        "Debian checksum member set differs"
    );
    Ok(())
}
