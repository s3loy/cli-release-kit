# See what shipped

`relship-lab distribution` answers three separate questions. The package
inventory shows the bytes that passed local checks. The GitHub view compares
those bytes with assets on a specific release. The repository view shows
versions observed by Repology, including packages maintained by third parties.

## Review the files in a completed attempt

Use the same checkout and shell as the [quickstart](../README.md#quickstart).
In a new shell set `run` to your existing run directory, the one containing
`plan.json` and `attempt-1/`. The default report is a terminal table.

```sh
relship-lab distribution report --attempt "$run/attempt-1"
relship-lab distribution report --attempt "$run/attempt-1" \
  --format html --output "$run/inventory.html"
```

Open `$run/inventory.html` locally. Search by filename, installed path or
digest, filter by architecture and format, and select a package to see its
members, permissions, sizes, SHA-256 values and recorded checks. The HTML
includes its data, styles and scripts. Opening it makes no requests. Use the
language switch for English or Chinese. Select `--format json` for an
inventory a program can consume or `--format markdown` for a CI summary.
`--output` needs an existing parent and a fresh file outside the attempt.
Keep the inventory out of the verified package directory.

The reader selects a verifier from the saved plan. It does not rebuild or run
the software being reviewed.

| Input | What the report requires |
| --- | --- |
| Schema 1 or 2 attempt | Matching checkout, verified receipt, exact archives, members and checksums |
| Protocol 3, 4 or 5 local run | Complete checked assignment covering the entire plan. It is identified as a local run |
| Protocol 3, 4 or 5 merged collection | `--attempt` points to the collection root. Add `--policy` with the matching trust policy for the existing collection verifier |
| Protocol 6 attempt | All planned builds and packages verified from the retained evidence. The checkout is unnecessary |
| Linux self-distribution | Use `--linux-run` with each run root as shown below |

For other checkout locations use `relship-lab --project /path/to/checkout`
before `distribution`. Relative output paths refer to the caller's working
directory. A partial or build-only run, a missing required policy or changed
artifact bytes stop the report. A successful local report provides no release
authorization.

## Inspect the Linux distribution of relship

The [Linux rehearsal](linux-self-release.md) produces a local report for
each architecture. To combine two matching runs into one view, use the
following commands from this checkout. If you already created
`target/linux-packages.html` in that guide, open it or choose a fresh filename.

```sh
python3 -B -m scripts.linux_release.verify target/linux-arm64 target/linux-x86_64
relship-lab distribution report \
  --linux-run target/linux-arm64 --linux-run target/linux-x86_64 \
  --format html --output target/linux-packages.html
```

One run is sufficient. When both runs are supplied they must cover distinct
architectures and share the source snapshot, engine identity and revision.
The reader checks the candidate checksum files, reads the tar.gz, deb and rpm
payloads and checks the runtime log hashes and lifecycle events. It lists the
three candidate files per CPU. The older packages under `upgrade-from/` serve
only as upgrade inputs. The separate Python verifier also checks the checkout,
tool and image pins, driver hashes and prior-revision records. Run that
verifier before trusting a downloaded rehearsal.

To check those same six files against the public records for relship 0.1.0,
keep the two run directories and write a new file.

```sh
relship-lab distribution report \
  --linux-run target/linux-arm64 --linux-run target/linux-x86_64 \
  --github s3loy/cli-release-kit --tag v0.1.0 --repology relship \
  --format html --output target/linux-distribution.html
```

The [local run](linux-self-release.md#local-results) found six checked
files, no accessible GitHub Release for that tag and no entries for the
selected Repology project. The two online results can change independently.

## Compare the exact release and downstream repositories

Add either lookup, or both, to the same report. Replace the example repository,
tag and Repology project with the public names for the selected product.
For a Repology comparison the entire inventory must describe a single
product and upstream version. For a workspace with multiple products,
compare GitHub assets together and run `relship-lab distribution versions
PROJECT --version VERSION` separately for each product.

```sh
relship-lab distribution report --attempt "$run/attempt-1" \
  --github OWNER/REPOSITORY --tag v1.2.3 \
  --repology PROJECT --expect arch --expect homebrew \
  --format html --output "$run/distribution.html"
```

No service is contacted unless its option is selected. The public clients
use HTTPS without signing in. They send the selected identifiers and no
local archives, digests, credentials or source files. Online observations
record the response hash and time. The services can change between reads.

### Read a real comparison

After building the [xh example](../examples/consumers/README.md) with
the quickstart commands, run this from that checkout.

```sh
relship-lab distribution report --attempt "$run/attempt-1" \
  --github ducaale/xh --tag v0.26.2 --repology xh \
  --format html --output "$run/xh-comparison.html"
```

In the 2026-12-12 ARM64 check, the local archive was
`xh-0.26.2-aarch64-unknown-linux-gnu.tar.gz`.
The [upstream release](https://github.com/ducaale/xh/releases/tag/v0.26.2)
offered `xh-v0.26.2-aarch64-unknown-linux-musl.tar.gz` for that CPU.
The local GNU archive was missing from that release. Eight repositories
in the [Repology snapshot](https://repology.org/project/xh/versions)
had version `0.26.2`. Those repositories may build their own packages.

With [git-cliff v2.14.2](https://github.com/orhun/git-cliff/releases/tag/v2.14.2)
the ARM64 file was named `git-cliff-2.14.2-aarch64-unknown-linux-gnu.tar.gz`
in both places. The locally checked archive was 7,290,844 bytes and the
GitHub asset was 7,181,645 bytes. The comparison returned `size_mismatch`.
Select the filename on the GitHub tab to compare the two hashes as well.

A [separate inspection of the four upstream archives](linux-self-release-results.json)
checked the downloads against their GitHub SHA-256 values and compared the
members without running them. After removing the upstream top-level directory
from paths, both architectures showed the same differences.

| Project | What changed inside the archive |
| --- | --- |
| git-cliff | All 13 paths agreed. Ten files matched byte for byte. The main executable and both generator executables differed. |
| xh | Both archives held 11 files. The GNU and musl executables differed. The manual and changelog had identical bytes under `xh.1` and `CHANGELOG.md` locally and `doc/` upstream. The other eight files matched. |

The CLI comparison uses release metadata only. It never downloads or
executes remote binaries.

### Interpret the results

**GitHub.** The reader requests the [release for the exact tag](https://docs.github.com/en/rest/releases/releases#get-a-release-by-tag-name)
and checks its asset set against the [paginated release assets](https://docs.github.com/en/rest/releases/assets#list-release-assets).
The two lists must agree. Requests are bounded to 16 MiB in total and 2,000
assets. The API provides the remote digest. Files are not downloaded again.

| Comparison | Meaning |
| --- | --- |
| `matched` | Same filename, uploaded state, size and SHA-256 |
| `unverified` | Same name and size but no remote digest |
| `missing` or `extra` | Only present locally or only present on the release |
| `size_mismatch` or `digest_mismatch` | Same name, different bytes |
| `not_uploaded` | The remote asset is incomplete |
| `not_found` | The public lookup did not find an accessible release for the tag |

Only a live match on a published, non-prerelease counts toward
`published_count`. Drafts, prereleases and saved responses remain separate.
The comparison is about release assets. It does not authenticate a signer or
prove that a tag points to a particular source commit.

**Repology.** The [project API](https://repology.org/api) groups related
packages under a project name, which can differ from the executable or
repository package name. The report retains split packages, original version
strings, normalized versions and upstream statuses. A version comparison
checks equality with the normalized string. For example, a deb at `1.2.3-2`
uses the upstream version `1.2.3` for this check. `newest` is Repology's
classification and can describe a different version. Unrecognized statuses
are displayed as other values with their original text. The separate
`exact_match` field still compares the normalized version, regardless of
status. An empty array means no packages were
observed in that snapshot. A watched repository can be absent from the
response even if it distributed the package before. A project lookup
returning HTTP 404 sets `project_status` to `not_found` and leaves
`missing_repositories` empty because coverage is unknown.
The report does not infer installs, downloads or binary identity from
downstream version strings.

The combined comparison requires a single product and upstream version.
For a workspace with several products, keep the full local report and check
each Repology project separately. Try the [navi versions page](https://repology.org/project/navi/versions)
with a project ID or the full page URL.

```sh
relship-lab distribution versions https://repology.org/project/navi/versions \
  --version 2.24.0 --expect arch --expect homebrew \
  --format html --output target/navi-versions.html
```

Use at most one Repology API request per second, including across parallel
processes. Each lookup makes a single request and does not retry. Use a
saved response for repeated rendering. A service error, timeout or malformed
response fails the command. Run the local inventory alone if the network
is unavailable.

If the GitHub lookup returns HTTP 403 or 429, the command has no release
comparison to show. The CLI uses [GitHub's rate limit headers](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api#exceeding-the-rate-limit)
to suggest how long to wait. It never retries automatically. You can omit the GitHub
options and check local packages and Repology. A failed lookup gives no
information about which files are missing from the release.

## Replay a saved observation offline

Supply the raw **single-release JSON object** from GitHub and the **array**
from `https://repology.org/api/v1/project/PROJECT`. Keep these responses
private if they contain contact or uploader data. The report projects only
the fields needed for comparison.

```sh
relship-lab distribution report --attempt "$run/attempt-1" \
  --github OWNER/REPOSITORY --tag v1.2.3 --github-input target/release.json \
  --repology PROJECT --repology-input target/repology.json \
  --format json --output "$run/distribution.json"
relship-lab distribution versions PROJECT --input target/repology.json \
  --format markdown --output target/versions.md
```

The GitHub object must identify the requested repository and tag. A raw
Repology array does not carry a verified project binding. Choose the matching
input explicitly. Offline responses have no observation time inferred from
their file timestamps. Errors stop generation. Missing, extra, different
and unverified assets appear in a successful report so users and CI tools
can review each difference. Check the JSON fields for a release decision.
`publication_ready` stays false in every report.

## Test the offline page

The integration tests build a small package and compare it with synthetic
GitHub and Repology responses. To exercise the actual controls as well, set
`RELSHIP_TEST_CHROMIUM` to a local Chrome or Chromium executable that supports
[headless DOM output](https://developer.chrome.com/docs/automation-and-testing/headless-cli).

```sh
RELSHIP_TEST_CHROMIUM=/path/to/chromium \
  cargo test --locked --test distribution_observation -- --nocapture
```

The browser uses a temporary profile and a copy of the offline fixture.
The test checks that a saved GitHub response cannot confirm publication,
that unknown repository statuses retain their meaning, and that searching,
opening a row and switching languages preserve the intended results.
