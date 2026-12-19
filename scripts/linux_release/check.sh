#!/bin/bash
# Runs only in the disposable, network-disabled Linux runtime selected by the driver.
set -Eeuo pipefail
# Merge in the container. Docker may forward stderr after the stdout marker.
exec 2>&1
export LC_ALL=C PATH=/usr/sbin:/usr/bin:/sbin:/bin
umask 022

fail() { printf 'Linux acceptance failed at %s\n' "$*" >&2; exit 1; }
trap 'fail "line $LINENO ($BASH_COMMAND)"' ERR
[[ -f /.dockerenv && ${RELSHIP_DISPOSABLE_LINUX:-} == 1 && $EUID == 0 ]] ||
    fail "expected a disposable root container"
[[ $# == 8 ]] || fail "expected KIND TARGET VERSION SOURCE_ID GLIBC PREVIOUS CURRENT PREVIOUS_SOURCE_ID"
kind=$1 target=$2 version=$3 source_id=$4 glibc=$5 previous=$6 current=$7 previous_source_id=$8
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && $source_id =~ ^[0-9a-f]{64}$ && $previous_source_id =~ ^[0-9a-f]{64}$ ]] ||
    fail "invalid product identity"
[[ $previous =~ ^[1-9][0-9]{0,9}$ && $current =~ ^[1-9][0-9]{0,9}$ ]] ||
    fail "invalid package revision"
(( previous < current )) || fail "upgrade must increase the package revision"
case "$target" in
    aarch64-unknown-linux-gnu) deb_arch=arm64 ;;
    x86_64-unknown-linux-gnu) deb_arch=amd64 ;;
    *) fail "unexpected Linux target $target" ;;
esac
arch=${target%%-*}
observed_arch=$(uname -m)
observed_libc=$(getconf GNU_LIBC_VERSION)
[[ $observed_arch == "$arch" && $observed_libc == "glibc $glibc" ]] ||
    fail "runtime does not match $arch glibc $glibc"
case "$kind/$glibc" in
    archive/2.17|archive/2.31|archive/2.39)
        inputs=(candidate.tar.gz candidate.sha256) ;;
    deb/2.31|deb/2.39|rpm/2.17)
        inputs=("candidate.$kind" "previous.$kind" candidate.sha256 previous.sha256) ;;
    *) fail "unexpected runtime for $kind" ;;
esac

# Only the named, read-only inputs may be checked. Do not evaluate checksum files.
cd /packages
listed=()
while IFS= read -r line || [[ -n $line ]]; do
    [[ $line =~ ^[a-f0-9]{64}\ \ [a-z0-9.]+$ ]] || fail "invalid SHA256SUMS entry"
    listed+=("${line:66}")
done < SHA256SUMS
[[ $(printf '%s\n' "${listed[@]}" | sort) == "$(printf '%s\n' "${inputs[@]}" | sort)" ]] ||
    fail "unexpected package inputs"
sha256sum -c SHA256SUMS
# Record what was mounted, independently of the filenames in the host report.
candidate_hash=$(sha256sum "${inputs[0]}")
previous_hash=-
if [[ $kind != archive ]]; then previous_hash=$(sha256sum "previous.$kind"); fi
work=$(mktemp -d)
cd "$work"
files=(relship relship-lab LICENSE README.md CHANGELOG.md SECURITY.md ARTIFACT-USAGE.md BUILD-INFO.txt)

installed_path() {
    case "$1" in
        relship|relship-lab) printf '/usr/bin/%s' "$1" ;;
        LICENSE) printf '/usr/share/licenses/relship/LICENSE' ;;
        *) printf '/usr/share/relship/%s' "$1" ;;
    esac
}

check_commands() {
    local bin=$1 expected_id=$2 stable lab info
    [[ $("$bin/relship" --version) == "relship $version" ]] || fail "stable version"
    [[ $("$bin/relship-lab" --version) == "relship-lab $version" ]] || fail "lab version"
    stable=$("$bin/relship" --help)
    lab=$("$bin/relship-lab" --help)
    grep -Eq '^  rehearse +' <<< "$stable"
    grep -Eq '^  build-info +' <<< "$lab"
    if grep -Eq '^  (github|distribution|build-info|worker|ci) +' <<< "$stable"; then
        fail "experimental command exposed in stable help"
    fi
    if "$bin/relship" github --help >rejected.log 2>&1; then
        fail "stable command accepted github"
    fi
    grep -Fq 'relship-lab github' rejected.log
    if [[ $expected_id == "$source_id" ]]; then
        grep -Eq '^  distribution +' <<< "$lab"
        printf '[]\n' > empty-repositories.json
        "$bin/relship-lab" distribution versions relship --input empty-repositories.json \
            --format json > offline-observation.json 2> offline-observation.log
        grep -Fq '"project_status": "empty"' offline-observation.json
        grep -Fq '"mode": "offline"' offline-observation.json
        grep -Fq '"publication_ready": false' offline-observation.json
    fi
    info=$("$bin/relship-lab" build-info --json --expect-source-id "$expected_id" --expect-version "$version")
    grep -Fq "\"target\": \"$target\"" <<< "$info"
    printf '%s\n' "$info"
}

check_payload() {
    local label=$1 revision=$2 root=${3:-} file path mode digest
    : > actual.sha256
    for file in "${files[@]}"; do
        if [[ -n $root ]]; then path="$root/$file"; else path=$(installed_path "$file"); fi
        case "$file" in relship|relship-lab) mode=755 ;; *) mode=644 ;; esac
        [[ -f $path && ! -L $path && $(stat -c '%u:%g:%a' "$path") == "0:0:$mode" ]] ||
            fail "file, owner or permissions for $path"
        digest=$(sha256sum "$path")
        printf '%s  %s\n' "${digest%% *}" "$file" >>actual.sha256
    done
    [[ $(sort actual.sha256) == "$(sort "/packages/$label.sha256")" ]] ||
        fail "$label payload differs from the build"
    grep -Fxq "package_revision=$revision" "${root:-/usr/share/relship}/BUILD-INFO.txt"
    if [[ $label == previous ]]; then
        check_commands "${root:-/usr/bin}" "$previous_source_id"
    else
        check_commands "${root:-/usr/bin}" "$source_id"
    fi
}

check_absent() {
    local database base file path
    if [[ $kind == deb ]]; then
        database=$(dpkg-query -W -f='${Package}\n')
        base=libc6
    else
        database=$(rpm -qa --qf '%{NAME}\n')
        base=glibc
    fi
    grep -Fxq "$base" <<< "$database"
    if grep -Fxq relship <<< "$database"; then fail "unexpected relship package record"; fi
    for file in "${files[@]}"; do
        path=$(installed_path "$file")
        [[ ! -e $path && ! -L $path ]] || fail "unexpected file at $path"
    done
    [[ $(cat sentinel) == keep ]] || fail "unrelated file was changed"
}

install_and_check() {
    local label=$1 revision=$2 operation=$3 package="/packages/$1.$kind" identity
    printf '%s %s %s-%s\n' "$operation" "$kind" "$version" "$revision"
    if [[ $kind == deb ]]; then
        dpkg --install "$package"
        identity=$(dpkg-query -W -f='${Package} ${Version} ${Architecture} ${Status}\n' relship)
        [[ $identity == "relship $version-$revision $deb_arch install ok installed" ]] ||
            fail "dpkg identity $identity"
    else
        rpm "--$operation" "$package"
        identity=$(rpm -q --qf '%{NAME} %{VERSION}-%{RELEASE} %{ARCH}\n' relship)
        [[ $identity == "relship $version-$revision $arch" ]] || fail "rpm identity $identity"
        rpm --verify relship
    fi
    printf 'Installed %s\n' "$identity"
    check_payload "$label" "$revision"
}

remove_and_check() {
    if [[ $kind == deb ]]; then dpkg --purge relship; else rpm --erase relship; fi
    check_absent
    printf 'Removed %s and verified the unrelated file\n' "$kind"
}

if [[ $kind == archive ]]; then
    directory="relship-$version-$target"
    members=$(tar -tzf /packages/candidate.tar.gz | sort)
    [[ $members == "$(printf "$directory/%s\n" "${files[@]}" | sort)" ]] || fail "archive inventory"
    tar -xzf /packages/candidate.tar.gz
    check_payload candidate "$current" "$work/$directory"
else
    printf keep >sentinel
    check_absent
    install_and_check candidate "$current" install
    remove_and_check
    install_and_check previous "$previous" install
    install_and_check candidate "$current" upgrade
    remove_and_check
fi
printf 'RELSHIP_LINUX_RUNTIME=%s arch=%s glibc=%s revision=%s candidate_sha256=%s previous_sha256=%s\n' \
    "$kind" "$observed_arch" "${observed_libc#glibc }" "$current" "${candidate_hash%% *}" "${previous_hash%% *}"
printf 'RELSHIP_LINUX_ACCEPTED=%s\n' "$kind"
