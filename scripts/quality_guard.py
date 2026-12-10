#!/usr/bin/env python3
"""Enforce explicit Rust source-quality baselines and emit a machine report."""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from collections import Counter
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCE_ROOT = ROOT / "src"
FILE_LINE_LIMIT = 1_200

# Existing large modules are pinned at their current maximum size. A refactor may
# shrink them at any time; growth or a newly oversized file requires deliberate
# review and a baseline update.
LARGE_FILE_BASELINE: dict[str, int] = {
    'src/compatibility/acquire.rs': 1671,
    'src/cmake.rs': 1689,
    'src/ci/render.rs': 1308,
    'src/interactive_catalog.rs': 1342,
    'src/interactive_qualified.rs': 1507,
    'src/v2/builder.rs': 1794,
    'src/v5/run.rs': 1687,
    'src/cohort/run.rs': 1257,
    'src/github/run.rs': 1447,
    'src/github/api.rs': 1518,
    'src/delivery/run.rs': 1524,
    'src/main.rs': 2102,
    'src/interactive.rs': 1380,
}

# Keys are (repository-relative path, category, normalized source line). Values
# are (maximum occurrences, reason). Stale entries also fail so the baseline can
# never silently absorb unrelated future violations.
ALLOWLIST: dict[tuple[str, str, str], tuple[int, str]] = {
    ('src/catalog.rs', 'panic-like', '.map(|id| resolve(&id).expect("catalog ID"))'): (1, 'Reviewed named call-site invariant; pinned because malformed input must not reach this branch.'),
    ('src/catalog.rs', 'panic-like', '_ => unreachable!(),'): (1, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/catalog.rs', 'panic-like', 'let (goos, goarch) = compiler_target.split_once(\'/\').expect("catalog Go target");'): (1, 'Reviewed named call-site invariant; pinned because malformed input must not reach this branch.'),
    ('src/catalog_cli.rs', 'panic-like', 'for format in row["formats"].as_array().unwrap() {'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/ci/config.rs', 'panic-like', '_ => unreachable!(),'): (1, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/ci/qualified.rs', 'panic-like', '&toml::to_string(cfg).expect("validated config"),'): (1, 'In-memory serialization is infallible at this call site; pinned until errors are propagated explicitly.'),
    ('src/ci/qualified.rs', 'panic-like', 'serde_json::to_string(&runner.runs_on).unwrap()'): (1, 'In-memory serialization is infallible at this call site; pinned until errors are propagated explicitly.'),
    ('src/ci/qualified.rs', 'panic-like', 'serde_json::to_string(needs).unwrap()'): (1, 'In-memory serialization is infallible at this call site; pinned until errors are propagated explicitly.'),
    ('src/ci/render.rs', 'panic-like', '&& old.as_ref().unwrap().files.get(name)'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/ci/render.rs', 'panic-like', '&serde_json::to_string(&profiles).unwrap(),'): (1, 'In-memory serialization is infallible at this call site; pinned until errors are propagated explicitly.'),
    ('src/ci/render.rs', 'panic-like', 'let host = config::rust_host(runner).expect("validated rust host");'): (1, 'Reviewed named call-site invariant; pinned because malformed input must not reach this branch.'),
    ('src/ci/render.rs', 'panic-like', 'serde_json::to_string(&runner.runs_on).unwrap()'): (1, 'In-memory serialization is infallible at this call site; pinned until errors are propagated explicitly.'),
    ('src/ci/render.rs', 'panic-like', 'serde_json::to_string(needs).unwrap()'): (1, 'In-memory serialization is infallible at this call site; pinned until errors are propagated explicitly.'),
    ('src/ci/render.rs', 'panic-like', 'serde_json::to_string(value).expect("string serialization")'): (1, 'In-memory serialization is infallible at this call site; pinned until errors are propagated explicitly.'),
    ('src/cmake.rs', 'panic-like', 'let (name, path) = candidates.pop().unwrap();'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/cmake/inputs.rs', 'panic-like', '.unwrap();'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/cohort/bundle.rs', 'unsafe', 'let result = unsafe {'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/cohort/bundle.rs', 'unsafe', 'unsafe { libc::renamex_np(source.as_ptr(), destination.as_ptr(), libc::RENAME_EXCL) };'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/compatibility/acquire.rs', 'panic-like', ".map(|p| p.split('/').next().unwrap())"): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/compatibility/acquire.rs', 'panic-like', 'ArchiveEntry::Link { .. } => unreachable!("resolved archive link"),'): (1, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/compatibility/acquire.rs', 'panic-like', "let basename = child.rsplit('/').next().unwrap();"): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/compatibility/acquire.rs', 'panic-like', "let top = name.split('/').next().unwrap();"): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/compatibility/acquire.rs', 'panic-like', 'tops.first().unwrap().to_string()'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/compatibility/acquire/cache.rs', 'unsafe', 'metadata.uid() == unsafe { libc::geteuid() } && metadata.mode() & 0o022 == 0,'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/compatibility/environment.rs', 'panic-like', 'let tools = matches.into_iter().next().unwrap().tools;'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/delivery/config.rs', 'panic-like', "legacy::relative(path.strip_prefix('/').unwrap())?;"): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/delivery/inspect/metadata.rs', 'panic-like', 'let target = &mut result.get_mut(key).unwrap()[0];'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/delivery/inspect/pacman.rs', 'panic-like', 'controls.get(".PKGINFO").unwrap(),'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/delivery/inspect/rpm.rs', 'panic-like', '_ => unreachable!(),'): (1, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/delivery/native.rs', 'panic-like', '_ => unreachable!(),'): (1, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/delivery/native.rs', 'panic-like', 'let parent = output.parent().unwrap();'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/delivery/native.rs', 'panic-like', 'spec.format.nfpm_name().unwrap().into(),'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/delivery/plan.rs', 'panic-like', 'write!(&mut result, "_{byte:02x}").expect("write to String");'): (1, 'Reviewed named call-site invariant; pinned because malformed input must not reach this branch.'),
    ('src/environment_cli.rs', 'panic-like', 'let expectation = relship::cohort::io::read_json(&root.join(sdk.unwrap()))?;'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/github/api.rs', 'panic-like', 'unreachable!()'): (4, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/github/auth.rs', 'panic-like', 'let stdout = child.stdout.take().expect("piped gh stdout");'): (1, 'Reviewed named call-site invariant; pinned because malformed input must not reach this branch.'),
    ('src/github/auth.rs', 'unsafe', 'unsafe {'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/interactive.rs', 'unsafe', 'let mut action: libc::sigaction = unsafe { std::mem::zeroed() };'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/interactive.rs', 'unsafe', 'let status = unsafe {'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/interactive.rs', 'unsafe', 'previous_sigint: unsafe { previous.assume_init() },'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/interactive.rs', 'unsafe', 'unsafe {'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/interactive_catalog.rs', 'panic-like', '("name", native.name.as_deref().unwrap()),'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/interactive_delivery.rs', 'panic-like', '("name", native.name.as_deref().unwrap()),'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/interactive_qualified.rs', 'panic-like', 'unreachable!()'): (2, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/main.rs', 'panic-like', 'GithubCommand::Status { .. } | GithubCommand::Auth { .. } => unreachable!(),'): (1, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/main.rs', 'panic-like', 'println!("credential source: {}", view["source"].as_str().unwrap());'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/main.rs', 'panic-like', 'unreachable!("catalog dispatch handled above")'): (1, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/process.rs', 'unsafe', 'unsafe {'): (2, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/qualified/environment.rs', 'panic-like', '_ => unreachable!(),'): (1, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/qualified/model.rs', 'panic-like', 'value.as_object_mut().unwrap().remove("kind");'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/qualified/plan.rs', 'panic-like', 'c.environment_lock.as_deref().unwrap(),'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/qualified/plan.rs', 'panic-like', 'environment_lock.as_deref().unwrap(),'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/qualified/planning_tools.rs', 'panic-like', 'ci.coordinator.go_version.as_deref().unwrap(),'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/qualified/planning_tools.rs', 'panic-like', 'program: programs.remove("cargo").unwrap(),'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/qualified/planning_tools.rs', 'panic-like', 'rust_context_selected(&toolchain, runner.rust_version.as_deref().unwrap(), capture)'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/qualified/planning_tools.rs', 'panic-like', 'versions.go_version.as_deref().unwrap(),'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/qualified/planning_tools.rs', 'panic-like', 'versions.rust_version.as_deref().unwrap(),'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/qualified/run/driver.rs', 'panic-like', 'let registry = driver.source.parent().unwrap().join("registry");'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/qualified/run/driver.rs', 'unsafe', 'let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/qualified/run/validation.rs', 'panic-like', 'u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16)'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/qualified/run/verification.rs', 'panic-like', 'let logs = path.parent().unwrap().join("logs");'): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/settings.rs', 'panic-like', 'arch: parts.next().expect("normalized architecture").into(),'): (1, 'Reviewed named call-site invariant; pinned because malformed input must not reach this branch.'),
    ('src/settings.rs', 'panic-like', 'let c = base.as_ref().expect("schema 2/3 base config");'): (1, 'Reviewed named call-site invariant; pinned because malformed input must not reach this branch.'),
    ('src/settings.rs', 'panic-like', 'os: parts.next().expect("normalized OS").into(),'): (1, 'Reviewed named call-site invariant; pinned because malformed input must not reach this branch.'),
    ('src/settings.rs', 'panic-like', 'rust_triple(&target).expect("catalog contains Rust targets")'): (1, 'Reviewed named call-site invariant; pinned because malformed input must not reach this branch.'),
    ('src/v2/builder.rs', 'panic-like', 'unreachable!()'): (1, 'Reviewed exhaustive dispatch/state invariant; malformed external input must be rejected before this branch.'),
    ('src/v5/config.rs', 'panic-like', '&catalog::resolve(&t.id).expect("validated target").os,'): (1, 'Reviewed named call-site invariant; pinned because malformed input must not reach this branch.'),
    ('src/v5/config.rs', 'panic-like', "legacy::relative(path.strip_prefix('/').unwrap())?;"): (1, 'Reviewed prior call-site invariant; pinned because malformed input must not reach this unwrap.'),
    ('src/v5/runtime.rs', 'unsafe', 'let machine = unsafe { std::ffi::CStr::from_ptr(value.machine.as_ptr()) }.to_str()?;'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/v5/runtime.rs', 'unsafe', 'let os = unsafe { std::ffi::CStr::from_ptr(value.sysname.as_ptr()) }'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/v5/runtime.rs', 'unsafe', 'let result = unsafe {'): (3, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/v5/runtime.rs', 'unsafe', 'let value = unsafe { value.assume_init() };'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/v5/runtime.rs', 'unsafe', 'unsafe { libc::uname(value.as_mut_ptr()) } == 0,'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/v5/runtime/windows.rs', 'unsafe', 'if unsafe { query(GetCurrentProcess(), &mut process, &mut native) } == 0 {'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/v5/runtime/windows.rs', 'unsafe', 'let module = unsafe { GetModuleHandleA(c"kernel32.dll".as_ptr()) };'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/v5/runtime/windows.rs', 'unsafe', 'let query = unsafe { std::mem::transmute::<*mut c_void, Query>(symbol) };'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/v5/runtime/windows.rs', 'unsafe', 'let symbol = unsafe { GetProcAddress(module, c"IsWow64Process2".as_ptr()) };'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/v5/runtime/windows.rs', 'unsafe', 'type Query = unsafe extern "system" fn(*mut c_void, *mut u16, *mut u16) -> i32;'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
    ('src/v5/runtime/windows.rs', 'unsafe', 'unsafe extern "system" {'): (1, 'Reviewed OS/FFI boundary; call-site pointer, layout and lifetime invariants remain mandatory.'),
}

UNSAFE_RE = re.compile(r"\bunsafe\s*(?:\{|fn\b|impl\b|trait\b|extern\b)")
PANIC_RE = re.compile(
    r"(?:\bpanic!|\bunreachable!|\btodo!|\bunimplemented!|"
    r"\b(?:debug_)?assert(?:_eq|_ne)?!|"
    r"\.\s*unwrap(?:_unchecked)?\s*\(|\.\s*expect\s*\()"
)
TEST_CFG_RE = re.compile(
    r"#\s*\[\s*cfg\s*\(\s*(?:test|all\s*\([^()]*\btest\b[^()]*\))\s*\)\s*\]"
)


@dataclass(frozen=True)
class Finding:
    path: str
    line: int
    category: str
    source: str

    @property
    def key(self) -> tuple[str, str, str]:
        return self.path, self.category, self.source


def clean_rust(line: str) -> str:
    """Blank comments and literals while preserving braces and byte positions."""

    out: list[str] = []
    index = 0
    state = "code"
    block_depth = 0
    raw_hashes = 0
    while index < len(line):
        rest = line[index:]
        char = line[index]
        pair = line[index : index + 2]
        if char == "\n":
            out.append("\n")
            index += 1
            if state in {"line-comment", "char", "string"}:
                state = "code"
            continue
        if state == "line-comment":
            out.append(" ")
            index += 1
            continue
        if state == "block-comment":
            if pair == "/*":
                block_depth += 1
                out.extend("  ")
                index += 2
            elif pair == "*/":
                block_depth -= 1
                out.extend("  ")
                index += 2
                if block_depth == 0:
                    state = "code"
            else:
                out.append("\n" if char == "\n" else " ")
                index += 1
            continue
        if state == "string":
            if char == "\\" and index + 1 < len(line):
                out.append(" ")
                index += 1
                if line[index] == "\n":
                    out.append("\n")
                    index += 1
                else:
                    out.append(" ")
                    index += 1
            else:
                out.append("\n" if char == "\n" else " ")
                index += 1
                if char == '"':
                    state = "code"
            continue
        if state == "raw-string":
            terminator = '"' + "#" * raw_hashes
            if rest.startswith(terminator):
                out.extend(" " * len(terminator))
                index += len(terminator)
                state = "code"
            else:
                out.append("\n" if char == "\n" else " ")
                index += 1
            continue
        if state == "char":
            if char == "\\" and index + 1 < len(line):
                out.append(" ")
                index += 1
                if line[index] == "\n":
                    out.append("\n")
                    index += 1
                else:
                    out.append(" ")
                    index += 1
            else:
                out.append("\n" if char == "\n" else " ")
                index += 1
                if char == "'":
                    state = "code"
            continue
        if pair == "//":
            out.extend("  ")
            index += 2
            state = "line-comment"
            continue
        if pair == "/*":
            out.extend("  ")
            index += 2
            state = "block-comment"
            block_depth = 1
            continue
        if char == "r":
            raw = re.match(r'r(#{0,32})"', rest)
            if raw:
                marker = raw.group(0)
                raw_hashes = len(raw.group(1))
                out.extend(" " * len(marker))
                index += len(marker)
                state = "raw-string"
                continue
        if char == '"':
            out.append(" ")
            index += 1
            state = "string"
            continue
        if char == "'":
            # A lifetime starts with an apostrophe followed by an identifier;
            # a character literal has a closing apostrophe within a few bytes.
            lifetime = re.match(r"'(?:[A-Za-z_][A-Za-z0-9_]*)", rest)
            char_end = re.match(r"'(?:\\.|[^'\\])'", rest)
            if lifetime and not char_end:
                out.append(char)
                index += 1
                continue
            out.append(" ")
            index += 1
            state = "char"
            continue
        out.append(char)
        index += 1
    return "".join(out)


def production_lines(path: Path) -> list[tuple[int, str]]:
    text = path.read_text(encoding="utf-8")
    lines = text.splitlines()
    cleaned_lines = clean_rust(text).splitlines()
    production: list[tuple[int, str]] = []
    test_depth = 0
    pending_test = False
    for number, (raw, cleaned) in enumerate(zip(lines, cleaned_lines, strict=True), 1):
        if test_depth:
            test_depth += cleaned.count("{") - cleaned.count("}")
            continue
        test_attribute = TEST_CFG_RE.search(cleaned)
        if test_attribute and "{" in cleaned[test_attribute.end() :]:
            test_depth = cleaned.count("{") - cleaned.count("}")
            continue
        if test_attribute:
            pending_test = True
            continue
        if pending_test:
            opens = cleaned.count("{")
            if opens:
                pending_test = False
                test_depth = opens - cleaned.count("}")
            elif ";" in cleaned or "," in cleaned:
                pending_test = False
            continue
        production.append((number, raw))
    return production


def normalized(source: str) -> str:
    value = " ".join(source.strip().split())
    return value[:180]


def inspect_source() -> tuple[list[Finding], dict[str, int]]:
    findings: list[Finding] = []
    sizes: dict[str, int] = {}
    for path in sorted(SOURCE_ROOT.rglob("*.rs")):
        relative = path.relative_to(ROOT).as_posix()
        sizes[relative] = len(path.read_text(encoding="utf-8").splitlines())
        if path.name == "tests.rs":
            continue
        for number, raw in production_lines(path):
            for category, pattern in (("unsafe", UNSAFE_RE), ("panic-like", PANIC_RE)):
                if pattern.search(clean_rust(raw)):
                    findings.append(Finding(relative, number, category, normalized(raw)))
    return findings, sizes


def git_value(*args: str) -> str | None:
    try:
        result = subprocess.run(
            ["git", *args],
            cwd=ROOT,
            check=True,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        )
    except (OSError, subprocess.CalledProcessError):
        return None
    return result.stdout.strip()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--report", type=Path, help="write a JSON quality report")
    parser.add_argument("--show-baseline-keys", action="store_true")
    args = parser.parse_args()

    findings, sizes = inspect_source()
    actual = Counter(finding.key for finding in findings)
    failures: list[str] = []
    used_allowlist: set[tuple[str, str, str]] = set()

    for finding in findings:
        allowed = ALLOWLIST.get(finding.key)
        if allowed and actual[finding.key] <= allowed[0]:
            used_allowlist.add(finding.key)
            continue
        failures.append(
            f"{finding.path}:{finding.line}: {finding.category}: {finding.source}"
        )

    for key, (maximum, reason) in sorted(ALLOWLIST.items()):
        count = actual.get(key, 0)
        if key not in used_allowlist:
            failures.append(
                f"stale/overbroad allowlist for {key[0]} [{key[1]}]: "
                f"actual={count}, allowed={maximum}, reason={reason!r}"
            )

    oversized: dict[str, int] = {}
    for path, lines in sorted(sizes.items()):
        maximum = LARGE_FILE_BASELINE.get(path)
        if maximum is not None:
            if lines > maximum:
                failures.append(
                    f"{path}: {lines} lines exceeds baseline maximum {maximum}; "
                    "split the module or explicitly justify a new baseline"
                )
        elif lines > FILE_LINE_LIMIT:
            oversized[path] = lines
            failures.append(
                f"{path}: {lines} lines exceeds the {FILE_LINE_LIMIT}-line limit "
                "without an explicit baseline"
            )
    for path in sorted(LARGE_FILE_BASELINE.keys() - sizes.keys()):
        failures.append(f"stale large-file baseline for removed path: {path}")

    report = {
        "schema": 1,
        "commit": git_value("rev-parse", "HEAD"),
        "source_files": len(sizes),
        "source_lines": sum(sizes.values()),
        "large_file_limit": FILE_LINE_LIMIT,
        "large_file_baseline": LARGE_FILE_BASELINE,
        "oversized_unbaselined": oversized,
        "allowlist": [
            {
                "path": key[0],
                "category": key[1],
                "source": key[2],
                "maximum": maximum,
                "actual": actual.get(key, 0),
                "reason": reason,
            }
            for key, (maximum, reason) in sorted(ALLOWLIST.items())
        ],
        "findings": [
            {
                "path": finding.path,
                "line": finding.line,
                "category": finding.category,
                "source": finding.source,
            }
            for finding in findings
        ],
        "failures": failures,
    }

    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    if args.show_baseline_keys:
        for key in sorted(actual):
            print(f"{actual[key]}\t{key[0]}\t{key[1]}\t{key[2]}")

    if failures:
        print("Quality guard failed:", file=sys.stderr)
        for failure in failures:
            print(f"- {failure}", file=sys.stderr)
        return 1

    print(
        f"Quality guard passed: {len(sizes)} source files, {sum(sizes.values())} lines, "
        f"{len(findings)} baselined unsafe/panic-like occurrences, "
        f"{len(LARGE_FILE_BASELINE)} pinned large modules."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
