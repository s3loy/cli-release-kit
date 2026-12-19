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
version, engine source ID, both binary SHA-256 values and `Cargo.lock` SHA-256.

Before uploading, the workflow checks each extracted program's build target
and engine source ID against the checkout. It compares `relship doctor --json`
(`engine_target`, `engine_source_id`) with `relship-lab build-info --json`
(`target`, `engine_source_id`) and checks the engine ID in a fresh Sparrow
plan. Linux and macOS also build and verify the Sparrow archive.

## Verify a downloaded workflow artifact

Check the repository, commit and workflow run before using a download.
Put one native archive and its matching `.sha256` sidecar in an empty
directory. Run the commands from there. A checksum alone cannot identify
the author. Compare with an independently trusted manifest when available.

### Linux and macOS

Use this block in sh, bash or zsh. It checks the digest and filename before
extracting the archive and displaying the build record.

```sh
(
  set -eu
  set -- relship-*.tar.gz
  if [ "$#" -ne 1 ] || [ ! -f "$1" ]; then
    echo "Expected one relship tar.gz archive" >&2
    exit 1
  fi
  archive=$1
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$archive")
  else
    actual=$(shasum -a 256 "$archive")
  fi
  expected=$(cat "$archive.sha256")
  if [ "$actual" != "$expected" ]; then
    echo "Checksum or filename mismatch" >&2
    exit 1
  fi
  mkdir verified
  tar -xzf "$archive" -C verified
  cat "verified/${archive%.tar.gz}/BUILD-INFO.txt"
)
```

### Windows PowerShell

The Windows workflow writes the lowercase SHA-256 value and the ZIP filename.
Use [Get-FileHash](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.utility/get-filehash)
to check the same pair before [extracting the ZIP](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.archive/expand-archive).

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $archives = @(Get-ChildItem -File -Filter 'relship-*.zip')
    if ($archives.Count -ne 1) { throw 'Expected one relship ZIP' }
    $archive = $archives[0]
    $expected = (Get-Content -LiteralPath ($archive.FullName + '.sha256') -Raw).TrimEnd()
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $archive.FullName).Hash.ToLowerInvariant()
    if ("$hash  $($archive.Name)" -cne $expected) { throw 'Checksum or filename mismatch' }
    $dest = New-Item -ItemType Directory -Path verified
    Expand-Archive -LiteralPath $archive.FullName -DestinationPath $dest.FullName
    $folder = Join-Path $dest.FullName $archive.BaseName
    Get-Content -LiteralPath (Join-Path $folder 'BUILD-INFO.txt')
}
```

Confirm the target, source commit, workflow run and binary hashes in
`BUILD-INFO.txt`. Only after checking the download, change into the extracted
folder under `verified` and run `./relship --version` or
`.\relship.exe --version`. The version should match the build record.

## Verify a saved local attempt

From the [quickstart](../README.md#quickstart) checkout, use the same
`$run` directory to recheck an attempt. To inspect a single tar.gz archive
on Linux, run the following commands.

```sh
relship verify --output "$run/attempt-1" &&
  (cd "$run/attempt-1/verified" && sha256sum -c SHA256SUMS && tar -tzf ./*.tar.gz)
```

Use `shasum -a 256 -c SHA256SUMS` on macOS. For multiple archives replace
`./*.tar.gz` with a single filename, or [open the inventory](distribution.md)
to review all packages. Verification rejects `build-only/` attempts and
any changed or extra archive files.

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
