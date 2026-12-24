#!/usr/bin/env bash
# Packs the executables built by CI into the files attached to a release.
#
# usage: package-release.sh <artifact-dir> <output-dir>
#
# <artifact-dir> holds one rosamta-<target>/ directory per release target.
# Each archive carries the licenses of everything linked into the executable.
set -euo pipefail

artifacts="$1"
out="$2"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

version="$(cargo metadata --locked --no-deps --format-version 1 |
  jq -er '.packages[] | select(.name == "rosamta") | .version')"

# Prints the license files of every crate linked on any platform.
crate_licenses() {
  local linked id license manifest files
  linked="$(cargo tree --locked -p rosamta -e normal,no-proc-macro \
    --target all --prefix none -f '{p}' | awk '{print $1, substr($2, 2)}')"
  cargo metadata --locked --format-version 1 |
    jq -r '.packages[] | select(.source != null)
      | [.name + " " + .version, .license, .manifest_path] | @tsv' |
    sort |
    while IFS=$'\t' read -r id license manifest; do
      grep -Fxq "$id" <<<"$linked" || continue
      files="$(find "$(dirname "$manifest")" -maxdepth 1 -type f \
        \( -iname 'license*' -o -iname 'copyright*' -o -iname 'copying*' \
        -o -iname 'notice*' -o -iname 'unlicense*' \) | sort)"
      if [ -z "$files" ]; then
        echo "no license file: $id" >&2
        exit 1
      fi
      printf '==== %s (%s)\n\n' "$id" "$license"
      while read -r file; do
        printf -- '---- %s\n\n' "$(basename "$file")"
        cat "$file"
        printf '\n'
      done <<<"$files"
    done
}

# The Linux executable links musl statically. The Rust toolchain does not
# ship its license, so musl-COPYRIGHT.txt is the COPYRIGHT file of musl 1.2.5,
# the version Rust 1.99.1 builds. Check it when the toolchain changes.
musl_license() {
  printf '==== musl 1.2.5, Linux executable only\n\n'
  cat "$(dirname "${BASH_SOURCE[0]}")/musl-COPYRIGHT.txt"
}

mkdir -p "$out"
out="$(cd "$out" && pwd)"

{
  crate_licenses
  musl_license
} >"$work/THIRD-PARTY-LICENSES.txt"
cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" \
  "$work/RUST-STD-LICENSES.html"

for dir in "$artifacts"/rosamta-*/; do
  target="$(basename "$dir")"
  target="${target#rosamta-}"
  name="rosamta-v$version-$target"
  mkdir "$work/$name"
  cp LICENSE "$work/THIRD-PARTY-LICENSES.txt" "$work/RUST-STD-LICENSES.html" \
    "$work/$name/"
  # Workflow artifacts do not keep the executable bit.
  if [ -e "$dir/rosamta.exe" ]; then
    install -m 755 "$dir/rosamta.exe" "$work/$name/"
    (cd "$work" && zip -qr "$out/$name.zip" "$name")
  else
    install -m 755 "$dir/rosamta" "$work/$name/"
    tar -C "$work" --owner=0 --group=0 --numeric-owner \
      -czf "$out/$name.tar.gz" "$name"
  fi
done

(cd "$out" && sha256sum rosamta-* >SHA256SUMS)
