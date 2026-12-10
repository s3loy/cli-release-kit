# Verify and use a release artifact

The release workflow produces Linux and macOS tar.gz archives, a Windows ZIP,
one checksum file per archive, and a combined `SHA256SUMS` manifest. These are
checksummed evidence candidates. They are not supported distributions unless a
release note explicitly says so.

## Archive contents

Each archive contains:

- stable `relship` or `relship.exe`;
- experimental `relship-lab` or `relship-lab.exe`;
- `README.md`;
- `CHANGELOG.md`;
- `SECURITY.md`;
- `LICENSE`;
- `BUILD-INFO.txt`; and
- `ARTIFACT-USAGE.md`, a copy of this guide.

`BUILD-INFO.txt` records the package name and version, Rust target, source
commit and ref, workflow run identity, runner operating system, `rustc`
version, both binary SHA-256 values, and `Cargo.lock` SHA-256.

## Verify a downloaded workflow artifact

Download both the native archive and its `.sha256` file from the same workflow
run. Do not mix files from different runs.

Linux:

```sh
sha256sum -c relship-<version>-<target>.tar.gz.sha256
tar -xzf relship-<version>-<target>.tar.gz
./relship-<version>-<target>/relship --version
sed -n '1,120p' relship-<version>-<target>/BUILD-INFO.txt
```

macOS:

```sh
shasum -a 256 -c relship-<version>-<target>.tar.gz.sha256
tar -xzf relship-<version>-<target>.tar.gz
./relship-<version>-<target>/relship --version
sed -n '1,120p' relship-<version>-<target>/BUILD-INFO.txt
```

Windows PowerShell:

```powershell
$archive = 'relship-<version>-<target>.zip'
$expected = (Get-Content "$archive.sha256" -Raw).Split()[0].ToLower()
$actual = (Get-FileHash -Algorithm SHA256 $archive).Hash.ToLower()
if ($actual -ne $expected) { throw "checksum mismatch" }
Expand-Archive $archive -DestinationPath .
.\relship-<version>-<target>\relship.exe --version
Get-Content .\relship-<version>-<target>\BUILD-INFO.txt
```

Check that the archive checksum, `BUILD-INFO.txt` target, `relship --version`
output, workflow run, and source commit all belong together. A checksum match
does not authenticate the author or replace review of the workflow provenance.

## Verify a saved local attempt

A completed `relship` attempt exposes a different evidence layout:

```sh
(cd target/release-kit/attempt-1/verified && sha256sum -c SHA256SUMS)
tar -tzf target/release-kit/attempt-1/verified/<archive>.tar.gz
```

Use `shasum -a 256 -c SHA256SUMS` on macOS. `verify` intentionally rejects
`build-only/` attempts and any changed or extra archive files.

## Combined manifest

The workflow's `relship-release-manifest` artifact contains `SHA256SUMS` for all
three native archives plus `RELEASE-INFO.txt`. Verify the native checksum files
first, then compare the archive hashes with the combined manifest. A combined
manifest is a convenience for review; it is not a signature.

## If verification fails

Stop. Do not run or redistribute the archive when:

- the checksum file is missing or names a different archive;
- the hash does not match;
- `BUILD-INFO.txt` names an unexpected source commit, target, or tool version;
- `relship --version` disagrees with the package version; or
- the archive contains unexpected files.

Report the workflow run, archive name, expected and actual hashes, host details,
and the first failing command through the process in [support](support.md).
Security-sensitive findings belong in the private channel described by
[SECURITY.md](../SECURITY.md).
