#!/usr/bin/env bash
# Disposable container fixture test; no keys, package source or publication.
set -euo pipefail
kind=${1:?provide deb, rpm or archlinux}
binding=${2:-linux-x64}
packages=/packages/first/verified/packages/$binding/$kind
case "$kind" in
  deb) dpkg -i "$packages"/*.deb ;;
  rpm) rpm -i "$packages"/*.rpm ;;
  archlinux) pacman --noconfirm -U "$packages"/*.pkg.tar.zst ;;
  *) exit 2 ;;
esac
test "$(sparrow --version)" = 'sparrow 0.4.2'
test "$(sparrow --json)" = '{"message":"chirp","ok":true}'
if sparrow unknown; then exit 1; else test "$?" = 2; fi
case "$kind" in
  deb) dpkg --remove sparrow ;;
  rpm) rpm -e sparrow ;;
  archlinux) pacman --noconfirm -R sparrow ;;
esac
hash -r
if command -v sparrow; then exit 1; fi
printf 'PASS: sparrow installed, executed and removed (%s)\n' "$kind"
