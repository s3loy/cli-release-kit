#![allow(clippy::items_after_test_module)]
use super::rpm::{rpm_internal_integrity, rpm_preflight};
use super::*;

mod integrity_tests {
    use super::*;
    use ::rpm::{Header, HeaderEntry, IndexData, IndexSignatureTag, IndexTag, Package};
    use std::io::Write;

    fn set_header(package: &mut Package, tag: u32, data: IndexData) {
        let mut entries: Vec<_> = package
            .metadata
            .header
            .get_all_entries()
            .unwrap()
            .into_iter()
            .filter(|(number, _)| *number != 63 && *number != tag)
            .map(|(tag, data)| HeaderEntry::new(tag, data))
            .collect();
        entries.push(HeaderEntry::new(tag, data));
        package.metadata.header = Header::from_entries(entries, IndexTag::RPMTAG_HEADERIMMUTABLE);
    }
    fn signature(package: &mut Package, uncompressed_size: u32) {
        let header = package.metadata.header_bytes().unwrap();
        let mut md5 = md5::Md5::new();
        md5.update(&header);
        md5.update(&package.payload);
        package.metadata.signature = Header::from_entries(
            [
                HeaderEntry::new(
                    269,
                    IndexData::StringTag(format!("{:x}", sha1::Sha1::digest(&header))),
                ),
                HeaderEntry::new(273, IndexData::StringTag(crate::source::digest(&header))),
                HeaderEntry::new(
                    1000,
                    IndexData::Int32(vec![(header.len() + package.payload.len()) as u32]),
                ),
                HeaderEntry::new(1004, IndexData::Bin(md5.finalize().to_vec())),
                HeaderEntry::new(1007, IndexData::Int32(vec![uncompressed_size])),
            ],
            IndexSignatureTag::HEADER_SIGNATURES,
        );
    }
    fn fixture() -> (Package, u32) {
        let mut package =
            ::rpm::PackageBuilder::new("fixture", "1.2.3", "MIT", "x86_64", "fixture")
                .using_config(
                    ::rpm::BuildConfig::v4()
                        .compression(::rpm::CompressionType::None)
                        .source_date(1700000000u32),
                )
                .build()
                .unwrap();
        let uncompressed = package.payload.len() as u32;
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gzip.write_all(&package.payload).unwrap();
        package.payload = gzip.finish().unwrap();
        let sha256 = crate::source::digest(&package.payload);
        set_header(&mut package, 5092, IndexData::StringArray(vec![sha256]));
        set_header(&mut package, 5093, IndexData::Int32(vec![8]));
        signature(&mut package, uncompressed);
        (package, uncompressed)
    }
    fn check(package: &Package, path: &Path) -> Result<u64> {
        package.write(&mut File::create(path)?)?;
        let offset = rpm_preflight(path)?;
        let mut input = BufReader::new(File::open(path)?);
        let parsed = ::rpm::PackageMetadata::parse(&mut input)?;
        rpm_internal_integrity(path, &parsed, offset)
    }
    fn set_signature(package: &mut Package, tag: u32, data: IndexData) {
        let mut entries: Vec<_> = package
            .metadata
            .signature
            .get_all_entries()
            .unwrap()
            .into_iter()
            .filter(|(number, _)| *number != 62 && *number != tag)
            .map(|(tag, data)| HeaderEntry::new(tag, data))
            .collect();
        entries.push(HeaderEntry::new(tag, data));
        package.metadata.signature =
            Header::from_entries(entries, IndexSignatureTag::HEADER_SIGNATURES);
    }

    #[test]
    fn rpm_declared_digests_and_signature_controls_are_verified() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("fixture.rpm");
        let (package, uncompressed) = fixture();
        assert_eq!(check(&package, &path).unwrap(), u64::from(uncompressed));
        let (mut package, uncompressed) = fixture();
        set_header(
            &mut package,
            5092,
            IndexData::StringArray(vec!["0".repeat(64)]),
        );
        signature(&mut package, uncompressed);
        assert!(
            check(&package, &path)
                .unwrap_err()
                .to_string()
                .contains("payload SHA-256 mismatch")
        );
        let (mut package, uncompressed) = fixture();
        set_header(&mut package, 5093, IndexData::Int32(vec![9]));
        signature(&mut package, uncompressed);
        assert!(
            check(&package, &path)
                .unwrap_err()
                .to_string()
                .contains("digest algorithm")
        );
        let (mut package, _) = fixture();
        set_signature(&mut package, 269, IndexData::StringTag("0".repeat(40)));
        assert!(
            check(&package, &path)
                .unwrap_err()
                .to_string()
                .contains("header digest mismatch")
        );
        let (mut package, _) = fixture();
        set_signature(&mut package, 273, IndexData::StringTag("0".repeat(64)));
        assert!(
            check(&package, &path)
                .unwrap_err()
                .to_string()
                .contains("header digest mismatch")
        );
        let (mut package, _) = fixture();
        set_signature(&mut package, 1004, IndexData::Bin(vec![0; 16]));
        assert!(
            check(&package, &path)
                .unwrap_err()
                .to_string()
                .contains("MD5 mismatch")
        );
        let (mut package, _) = fixture();
        set_signature(&mut package, 268, IndexData::Bin(vec![0; 16]));
        assert!(
            check(&package, &path)
                .unwrap_err()
                .to_string()
                .contains("signature control tag")
        );
    }
}
