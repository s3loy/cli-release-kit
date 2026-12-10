use super::common::{State, canonical, hash_reader, payload_hashes, zero_tail};
use super::*;

// Validate all allocation-driving lengths before handing bytes to rpm-rs.
fn rpm_header_guard(file: &mut File, offset: u64, signature: bool) -> Result<u64> {
    file.seek(SeekFrom::Start(offset))?;
    let mut header = [0u8; 16];
    file.read_exact(&mut header)?;
    ensure!(
        header[..8] == [0x8e, 0xad, 0xe8, 1, 0, 0, 0, 0],
        "invalid RPM header envelope"
    );
    let count = u32::from_be_bytes(header[8..12].try_into()?) as u64;
    let size = u32::from_be_bytes(header[12..16].try_into()?) as u64;
    ensure!(
        count <= MEMBER_LIMIT as u64 && size <= METADATA_LIMIT,
        "RPM header allocation limit exceeded"
    );
    let end = offset
        .checked_add(16 + count * 16 + size)
        .context("RPM offset overflow")?;
    ensure!(end <= file.metadata()?.len(), "truncated RPM header");
    let mut tags = BTreeSet::new();
    let mut indices = Vec::new();
    for _ in 0..count {
        let mut index = [0u8; 16];
        file.read_exact(&mut index)?;
        let tag = u32::from_be_bytes(index[..4].try_into()?);
        let kind = u32::from_be_bytes(index[4..8].try_into()?);
        let start = u32::from_be_bytes(index[8..12].try_into()?) as u64;
        let items = u32::from_be_bytes(index[12..16].try_into()?) as u64;
        ensure!(tags.insert(tag), "duplicate RPM header tag");
        ensure!(
            start <= size && kind <= 9,
            "RPM header index outside data store"
        );
        let width = match kind {
            0 => 0,
            1 | 2 | 7 => 1,
            3 => 2,
            4 => 4,
            5 => 8,
            6 | 8 | 9 => 0,
            _ => unreachable!(),
        };
        if kind == 7 {
            ensure!(items <= METADATA_LIMIT, "RPM binary tag too large");
        } else {
            ensure!(
                items <= MEMBER_LIMIT as u64,
                "RPM tag item count exceeds limit"
            );
        }
        ensure!(
            items * width <= size - start,
            "RPM tag length exceeds store"
        );
        if kind == 6 {
            ensure!(items == 1, "RPM string item count differs");
        }
        indices.push((kind, start as usize, items as usize, width as usize));
    }
    let mut store = vec![0u8; size as usize];
    file.read_exact(&mut store)?;
    let mut allocation = count as usize * 128 + store.len();
    for (kind, mut start, items, width) in indices {
        if [6, 8, 9].contains(&kind) {
            allocation = allocation
                .checked_add(items * 32)
                .context("RPM allocation overflow")?;
            for _ in 0..items {
                let length = store[start..]
                    .iter()
                    .position(|b| *b == 0)
                    .context("unterminated RPM header string")?;
                allocation = allocation
                    .checked_add(length)
                    .context("RPM allocation overflow")?;
                start += length + 1;
                ensure!(
                    allocation <= 64 * 1024 * 1024,
                    "RPM expanded header allocation limit exceeded"
                );
            }
        } else {
            allocation = allocation
                .checked_add(items * width)
                .context("RPM allocation overflow")?;
        }
        ensure!(
            allocation <= 64 * 1024 * 1024,
            "RPM expanded header allocation limit exceeded"
        );
    }
    Ok(if signature {
        end + (8 - end % 8) % 8
    } else {
        end
    })
}
pub(super) fn rpm_preflight(path: &Path) -> Result<u64> {
    let mut file = File::open(path)?;
    let mut lead = [0u8; 96];
    file.read_exact(&mut lead)?;
    ensure!(
        lead[..4] == [0xed, 0xab, 0xee, 0xdb] && lead[4] == 3,
        "invalid RPM lead"
    );
    let main = rpm_header_guard(&mut file, 96, true)?;
    rpm_header_guard(&mut file, main, false)
}
pub(super) fn rpm_internal_integrity(
    path: &Path,
    metadata: &::rpm::PackageMetadata,
    payload_offset: u64,
) -> Result<u64> {
    let expected_tags = BTreeSet::from([62u32, 269, 273, 1000, 1004, 1007]);
    let actual_tags = metadata
        .signature
        .get_all_entries()?
        .iter()
        .map(|v| v.0)
        .collect::<BTreeSet<_>>();
    ensure!(
        actual_tags == expected_tags,
        "RPM signature control tag set differs from the fixed unsigned profile"
    );
    for (tag, length) in [(269u32, 40usize), (273, 64)] {
        ensure!(
            matches!(metadata.signature.entry(tag)?, ::rpm::IndexData::StringTag(value) if value.len() == length),
            "invalid RPM signature digest encoding"
        );
    }
    // rpm-rs hashes the serialized complete main header for these signature tags.
    let header_digests = metadata.check_digests()?;
    ensure!(
        header_digests.header_sha1.is_verified() && header_digests.header_sha256.is_verified(),
        "RPM internal header digest mismatch"
    );
    ensure!(
        metadata
            .header
            .entry(::rpm::IndexTag::RPMTAG_PAYLOADSHA256ALGO)?
            == ::rpm::IndexData::Int32(vec![8]),
        "unsupported RPM payload digest algorithm"
    );
    let length = fs::metadata(path)?.len();
    let mut payload = File::open(path)?;
    payload.seek(SeekFrom::Start(payload_offset))?;
    let sha256 = hash_reader(payload, length - payload_offset)?;
    // rpm-rs Package::check_digests uses the compressed payload for PAYLOADSHA256.
    ensure!(
        metadata
            .header
            .entry(::rpm::IndexTag::RPMTAG_PAYLOADSHA256)?
            == ::rpm::IndexData::StringArray(vec![sha256]),
        "RPM internal payload SHA-256 mismatch"
    );
    let header_offset = metadata.get_package_segment_offsets().header;
    let combined_size = length - header_offset;
    ensure!(
        combined_size <= u64::from(u32::MAX)
            && metadata
                .signature
                .entry(::rpm::IndexSignatureTag::RPMSIGTAG_SIZE)?
                == ::rpm::IndexData::Int32(vec![combined_size as u32]),
        "RPM signed content size differs"
    );
    let mut combined = File::open(path)?;
    combined.seek(SeekFrom::Start(header_offset))?;
    let (_, combined_md5, _) = payload_hashes(combined, combined_size, None)?;
    // RPMSIGTAG_MD5 covers the complete main header plus the compressed archive.
    let expected_md5 = metadata
        .signature
        .get_entry_data_as_binary(::rpm::IndexSignatureTag::RPMSIGTAG_MD5)?;
    ensure!(
        expected_md5.len() == 16
            && expected_md5
                .iter()
                .map(|v| format!("{v:02x}"))
                .collect::<String>()
                == combined_md5,
        "RPM internal header/payload MD5 mismatch"
    );
    match metadata
        .signature
        .entry(::rpm::IndexSignatureTag::RPMSIGTAG_PAYLOADSIZE)?
    {
        ::rpm::IndexData::Int32(value) if value.len() == 1 => Ok(u64::from(value[0])),
        _ => bail!("invalid RPM uncompressed payload size encoding"),
    }
}
struct CountedPayload<R> {
    inner: R,
    count: u64,
}
impl<R: Read> Read for CountedPayload<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buffer)?;
        self.count = self
            .count
            .checked_add(n as u64)
            .ok_or_else(|| std::io::Error::other("RPM CPIO byte count overflow"))?;
        if self.count > TOTAL_LIMIT + MEMBER_LIMIT as u64 * 8192 + 1024 * 1024 {
            return Err(std::io::Error::other("RPM CPIO envelope exceeds limit"));
        }
        Ok(n)
    }
}

pub(super) fn rpm(
    path: &Path,
    state: &mut State<'_>,
    spec: &PackageSpec,
    profile: Option<crate::catalog::InspectionProfile>,
) -> Result<BTreeMap<String, Vec<String>>> {
    let payload_offset = rpm_preflight(path)?;
    let mut input = BufReader::new(File::open(path)?);
    let metadata = ::rpm::PackageMetadata::parse(&mut input)?;
    ensure!(
        input.stream_position()? == payload_offset,
        "RPM metadata offsets differ"
    );
    let expected_cpio_size = rpm_internal_integrity(path, &metadata, payload_offset)?;
    ensure!(
        metadata.get_name()? == spec.metadata.name
            && metadata.get_version()? == crate::delivery::native::native_version(spec)?
            && metadata.get_release()? == spec.metadata.release.to_string()
            && metadata.get_arch()? == spec.metadata.arch,
        "RPM identity fields differ"
    );
    ensure!(!metadata.is_source_package(), "source RPM is unsupported");
    ensure!(
        metadata.get_payload_compressor()? == ::rpm::CompressionType::Gzip,
        "RPM payload compression must be gzip"
    );
    ensure!(
        metadata.get_description()? == spec.metadata.description.as_deref().unwrap_or_default(),
        "RPM description differs"
    );
    ensure!(
        metadata.get_license()? == spec.metadata.license.as_deref().unwrap_or_default(),
        "RPM license differs"
    );
    ensure!(
        metadata.get_packager()? == spec.metadata.maintainer.as_deref().unwrap_or_default(),
        "RPM packager differs"
    );
    match &spec.metadata.homepage {
        Some(homepage) => ensure!(metadata.get_url()? == homepage, "RPM homepage differs"),
        None => ensure!(
            metadata.get_url().map_or(true, |s| s.is_empty()),
            "unexpected RPM homepage"
        ),
    }
    ensure!(
        metadata.get_build_time()? == spec.source_epoch,
        "RPM build timestamp differs"
    );
    ensure!(
        metadata.get_build_host()? == "relship",
        "RPM build host differs from fixed backend policy"
    );
    ensure!(
        metadata.get_installed_size()? == state.expected.values().map(|v| v.size).sum::<u64>(),
        "RPM installed size differs"
    );
    ensure!(
        metadata.get_summary()? == spec.metadata.description.as_deref().unwrap_or_default(),
        "RPM summary differs"
    );
    // All interpreter, trigger, scriptlet and capability tags are outside this profile.
    let forbidden = [
        1023u32, 1024, 1025, 1026, 1065, 1066, 1067, 1068, 1069, 1079, 1085, 1086, 1087, 1088,
        1091, 1092, 1100, 1101, 1102, 1151, 1152, 1153, 1154, 1171, 1174, 1175, 5005, 5006, 5010,
        5020, 5021, 5022, 5023, 5024, 5025, 5026, 5027, 5063, 5064, 5065, 5066, 5067, 5068, 5069,
        5070, 5071, 5072, 5073, 5074, 5075, 5076, 5077, 5078, 5079, 5080, 5081, 5082, 5084, 5085,
        5103, 5104, 5105, 5106, 5107, 5108,
    ];
    ensure!(
        forbidden
            .iter()
            .all(|tag| !metadata.header.entry_is_present(*tag)),
        "RPM scripts/triggers/capabilities are unsupported"
    );
    let allowed_tags = [
        63u32, 100, 1000, 1001, 1002, 1004, 1005, 1006, 1007, 1009, 1014, 1015, 1020, 1021, 1022,
        1028, 1030, 1033, 1034, 1035, 1036, 1037, 1039, 1040, 1044, 1045, 1047, 1048, 1049, 1050,
        1064, 1095, 1096, 1097, 1112, 1113, 1116, 1117, 1118, 1124, 1125, 1126, 1140, 5011, 5092,
        5093,
    ];
    ensure!(
        metadata
            .header
            .get_all_entries()?
            .iter()
            .all(|(tag, _)| allowed_tags.contains(tag)),
        "RPM header contains an unexpected control tag"
    );
    ensure!(
        metadata
            .header
            .entry(::rpm::IndexTag::RPMTAG_PAYLOADFORMAT)?
            == ::rpm::IndexData::StringTag("cpio".into()),
        "RPM payload format differs"
    );
    ensure!(
        metadata.get_conflicts()?.is_empty()
            && metadata.get_obsoletes()?.is_empty()
            && metadata.get_recommends()?.is_empty()
            && metadata.get_suggests()?.is_empty()
            && metadata.get_enhances()?.is_empty()
            && metadata.get_supplements()?.is_empty(),
        "RPM has unplanned dependency relations"
    );
    let provides = metadata.get_provides()?;
    let abi = match (spec.metadata.arch.as_str(), profile) {
        ("x86_64", None | Some(crate::catalog::InspectionProfile::RpmX86_64)) => "x86-64",
        ("aarch64", None | Some(crate::catalog::InspectionProfile::RpmAarch64)) => "aarch-64",
        ("i686", Some(crate::catalog::InspectionProfile::RpmI686)) => "x86-32",
        ("armv6l", Some(crate::catalog::InspectionProfile::RpmArmSoft)) => "armv6l-32",
        ("armv7l", Some(crate::catalog::InspectionProfile::RpmArmSoft)) => "armv7l-32",
        ("armv6hl", Some(crate::catalog::InspectionProfile::RpmArmHard)) => "armv6hl-32",
        ("armv7hl", Some(crate::catalog::InspectionProfile::RpmArmHard)) => "armv7hl-32",
        _ => bail!("unsupported RPM architecture or typed profile"),
    };
    let mut expected_provides = BTreeSet::from([
        spec.metadata.name.clone(),
        format!("{}({abi})", spec.metadata.name),
    ]);
    let evr = format!(
        "{}-{}",
        crate::delivery::native::native_version(spec)?,
        spec.metadata.release
    );
    let mut raw_provides = Vec::new();
    for provide in provides {
        ensure!(
            expected_provides.remove(&provide.name)
                && provide.flags == ::rpm::DependencyFlags::EQUAL
                && provide.version == evr,
            "RPM provides differ from the fixed backend profile"
        );
        raw_provides.push(format!("{} = {}", provide.name, provide.version));
    }
    ensure!(expected_provides.is_empty(), "missing RPM package provides");
    let mut header_paths = BTreeSet::new();
    for file in metadata.get_file_entries()? {
        let path = file.path();
        let raw = path.to_str().context("non-UTF8 RPM file path")?;
        let name = raw
            .strip_prefix('/')
            .context("RPM header path must be absolute")?;
        crate::config::relative(name)?;
        ensure!(
            header_paths.insert(name.to_lowercase()),
            "duplicate RPM header file path"
        );
        let entry = state
            .expected
            .get(name)
            .context("unexpected RPM header file")?;
        ensure!(
            file.digest()
                .is_some_and(|d| d.algorithm() == ::rpm::DigestAlgorithm::Sha2_256
                    && d.as_hex() == entry.sha256)
                && file.flags().bits() == 0
                && file.rdev() == 1,
            "RPM header digest/flags/device differs: digest={:?},flags={:?},rdev={}",
            file.digest(),
            file.flags(),
            file.rdev()
        );
        ensure!(
            u32::from(file.mode()) == 0o100000 | entry.mode
                && file.size() as u64 == entry.size
                && file.user() == "root"
                && file.group() == "root"
                && u64::from(file.modified_at().0) == state.epoch
                && file.caps().is_none_or(str::is_empty)
                && file.linkto().is_none_or(str::is_empty),
            "RPM header file metadata differs"
        );
    }
    ensure!(
        header_paths.len() == state.expected.len(),
        "RPM header file set differs"
    );
    let requires = metadata.get_requires()?;
    let mut actual_dependencies = Vec::new();
    let mut raw_dependencies = Vec::new();
    let mut expected_rpmlib = BTreeMap::from([
        ("rpmlib(CompressedFileNames)", "3.0.4-1"),
        ("rpmlib(FileDigests)", "4.6.0-1"),
        ("rpmlib(PayloadFilesHavePrefix)", "4.0-1"),
    ]);
    for dep in requires {
        let text = if dep.flags.comparator_str().is_empty() {
            dep.name.clone()
        } else {
            format!(
                "{} {} {}",
                dep.name,
                dep.flags.comparator_str(),
                dep.version
            )
        };
        raw_dependencies.push(text.clone());
        if dep.flags.contains(::rpm::DependencyFlags::RPMLIB) {
            ensure!(
                expected_rpmlib.remove(dep.name.as_str()) == Some(dep.version.as_str())
                    && dep.flags == (::rpm::DependencyFlags::RPMLIB | ::rpm::DependencyFlags::LE),
                "unexpected RPM backend requirement"
            );
        } else {
            ensure!(
                dep.flags.bits() & !14 == 0,
                "unsupported RPM dependency flags"
            );
            actual_dependencies.push(text);
        }
    }
    ensure!(
        expected_rpmlib.is_empty(),
        "missing RPM backend requirement"
    );
    let normalize_dep = |value: &str| {
        value
            .replace(['(', ')'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut expected_deps = spec
        .metadata
        .dependencies
        .iter()
        .map(|v| normalize_dep(v))
        .collect::<Vec<_>>();
    actual_dependencies.sort();
    expected_deps.sort();
    ensure!(
        actual_dependencies == expected_deps,
        "RPM declared dependencies differ"
    );
    let mut compressed = CountedPayload {
        inner: GzDecoder::new(&mut input),
        count: 0,
    };
    let mut cpio = BufReader::new(&mut compressed);
    loop {
        let mut prefix = [0u8; 110];
        cpio.read_exact(&mut prefix)?;
        ensure!(
            &prefix[..6] == b"070701",
            "RPM payload must use newc without CRC"
        );
        let name_size = u32::from_str_radix(std::str::from_utf8(&prefix[94..102])?, 16)?;
        ensure!(
            name_size > 0 && name_size <= 4096,
            "RPM cpio name exceeds limit"
        );
        let mut item = cpio::newc::Reader::new(std::io::Cursor::new(prefix).chain(&mut cpio))?;
        let entry = item.entry();
        if entry.is_trailer() {
            ensure!(entry.file_size() == 0, "CPIO trailer has content");
            item.finish()?;
            break;
        }
        let is_dir = entry.mode() & 0o170000 == 0o040000;
        ensure!(
            is_dir || entry.mode() & 0o170000 == 0o100000,
            "nonregular RPM CPIO payload"
        );
        ensure!(
            entry.uid() == 0
                && entry.gid() == 0
                && entry.mode() & 0o7000 == 0
                && entry.rdev_major() == 0
                && entry.rdev_minor() == 0,
            "unsafe RPM CPIO owner/mode/device"
        );
        ensure!(entry.nlink() == 1 || is_dir, "RPM hard links unsupported");
        let name = canonical(entry.name().as_bytes(), is_dir)?;
        let mode = entry.mode() & 0o777;
        let size = u64::from(entry.file_size());
        ensure!(
            u64::from(entry.mtime()) == state.epoch,
            "RPM CPIO timestamp differs"
        );
        state.member(&name, size)?;
        if is_dir {
            ensure!(
                state.parents.contains(&name) && size == 0 && mode == 0o755,
                "unexpected RPM CPIO directory"
            );
        } else {
            state.file(&name, size, mode, &mut item)?;
        }
        item.finish()?;
    }
    zero_tail(&mut cpio)?;
    drop(cpio);
    ensure!(
        compressed.count == expected_cpio_size,
        "RPM uncompressed payload size differs"
    );
    drop(compressed);
    ensure!(
        input.fill_buf()?.is_empty(),
        "extra RPM gzip stream/trailing bytes"
    );
    Ok(BTreeMap::from([
        ("name".into(), vec![metadata.get_name()?.into()]),
        ("version".into(), vec![metadata.get_version()?.into()]),
        ("release".into(), vec![metadata.get_release()?.into()]),
        ("arch".into(), vec![metadata.get_arch()?.into()]),
        ("requires".into(), raw_dependencies),
        ("provides".into(), raw_provides),
        (
            "description".into(),
            vec![metadata.get_description()?.into()],
        ),
        ("license".into(), vec![metadata.get_license()?.into()]),
        ("packager".into(), vec![metadata.get_packager()?.into()]),
        (
            "url".into(),
            metadata
                .get_url()
                .ok()
                .map(str::to_owned)
                .into_iter()
                .collect(),
        ),
        (
            "buildtime".into(),
            vec![metadata.get_build_time()?.to_string()],
        ),
        ("buildhost".into(), vec![metadata.get_build_host()?.into()]),
    ]))
}
