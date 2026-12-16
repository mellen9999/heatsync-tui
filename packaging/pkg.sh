#!/bin/sh
# .deb, .rpm and .apk packages of one release: its own linux binaries inside nfpm packages (packaging/nfpm.yaml),
# so a package holds the exact bytes the release ships and nothing is rebuilt.
#   sh packaging/pkg.sh vX.Y.Z [OUT]          download the release's linux files into OUT (default ./pkg-vX.Y.Z), check
#                                             them against its SHA256SUMS, build the packages beside them
#   sh packaging/pkg.sh vX.Y.Z OUT --from     the same, from files already in OUT (the release workflow's) with the
#                                             SHA256SUMS that sits there
# either way the package lines are added to OUT/SHA256SUMS (a line for a file it already lists is replaced), so the
# file can go straight back onto the release. nothing is published
#   heatsync-tui-x86_64.deb  heatsync-tui-aarch64.deb  heatsync-tui-x86_64.rpm  heatsync-tui-aarch64.rpm
#   heatsync-tui-x86_64.apk (the static musl build: alpine has no glibc)
# the names carry no version and name the machine as the release's other files do (uname -m), so github's
# /releases/latest/download/<name> is always the newest package
set -eu
cd "$(git rev-parse --show-toplevel)"
repo=mellen9999/heatsync-tui
# nfpm is pinned: its version and the sha256 of the linux x86_64 tarball it comes in
nfpm_ver=2.49.2
nfpm_sum=494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15

fail() {
  echo "$1" >&2
  exit 1
}

[ "$#" -ge 1 ] && [ "$#" -le 3 ] || fail "usage: sh packaging/pkg.sh vX.Y.Z [OUT [--from]]"
tag=$1
ver=${tag#v}
case "$tag" in v[0-9]*) ;; *) fail "that isn't a release tag: $tag" ;; esac
case "$ver" in *[!0-9.]* | *..* | *.) fail "that isn't a release tag: $tag" ;; esac
out=${2:-pkg-$tag}
from=
if [ "${3:-}" = --from ]; then
  from=1
elif [ -n "${3:-}" ]; then
  fail "usage: sh packaging/pkg.sh vX.Y.Z [OUT [--from]]"
fi
mkdir -p "$out"
out=$(cd "$out" && pwd)

# the pinned nfpm, from the cache or downloaded and checked. NFPM=/path overrides it (not for releases)
nfpm=${NFPM:-}
if [ -z "$nfpm" ]; then
  [ "$(uname -m)-$(uname -s)" = x86_64-Linux ] || fail "packages are built on x86_64 linux (or set NFPM)"
  cache=${XDG_CACHE_HOME:-$HOME/.cache}/heatsync-pkg/nfpm-$nfpm_ver
  nfpm=$cache/nfpm
  if [ ! -x "$nfpm" ]; then
    mkdir -p "$cache"
    tgz=$cache/nfpm.tar.gz
    curl -fsSL "https://github.com/goreleaser/nfpm/releases/download/v$nfpm_ver/nfpm_${nfpm_ver}_Linux_x86_64.tar.gz" -o "$tgz" \
      || fail "can't download nfpm $nfpm_ver"
    [ "$(sha256sum "$tgz" | cut -d' ' -f1)" = "$nfpm_sum" ] || { rm -f "$tgz"; fail "nfpm's download isn't the pinned one: not using it"; }
    tar -xzf "$tgz" -C "$cache" nfpm
    rm -f "$tgz"
  fi
fi

base="https://github.com/$repo/releases/download/$tag"
if [ -z "$from" ]; then
  curl -fsSL "$base/SHA256SUMS" -o "$out/SHA256SUMS" || fail "can't fetch $tag's SHA256SUMS: is $tag out?"
fi
[ -s "$out/SHA256SUMS" ] || fail "no SHA256SUMS in $out"

# a release file, checked against SHA256SUMS before anything is built from it
need() {
  want=$(awk -v f="$1" '$2 == f { print $1 }' "$out/SHA256SUMS")
  [ -n "$want" ] || fail "$tag has no $1"
  if [ -z "$from" ]; then
    curl -fsSL "$base/$1" -o "$out/$1" || fail "can't download $1"
  fi
  [ "$(sha256sum "$out/$1" | cut -d' ' -f1)" = "$want" ] || fail "$1 doesn't match $tag's SHA256SUMS: not building"
  chmod +x "$out/$1"
}
# the file runs and says it is this release (the machine's own arch only: the arm build can't run here)
runs() {
  [ "$(uname -m)" = "$2" ] || return 0
  [ "$("$out/$1" --version)" = "heatsync-tui $ver" ] || fail "$1 doesn't say it is heatsync-tui $ver"
}

# $1 format, $2 nfpm arch (amd64, arm64), $3 release file, $4 package file name
build() {
  fmt=$1
  work=$(mktemp -d)
  printf '%s\n' "$fmt" > "$work/package"
  git show "$ref:LICENSE" > "$work/LICENSE"
  git show "$ref:tui/THIRD-PARTY-NOTICES.txt" > "$work/THIRD-PARTY-NOTICES.txt" \
    || fail "$tag has no tui/THIRD-PARTY-NOTICES.txt: packages are built from tags that carry it"
  # the glibc the binary needs is the newest symbol version it names (a static build names none)
  glibc=$(readelf --version-info "$out/$3" | grep -o 'GLIBC_[0-9][0-9.]*' | sort -uV | tail -n1 | cut -c7-)
  PKG_ARCH=$2 PKG_VERSION=$ver PKG_RELEASE=${PKG_RELEASE:-1} PKG_BIN=$out/$3 PKG_MARKER=$work/package PKG_LICENSE=$work/LICENSE PKG_NOTICES=$work/THIRD-PARTY-NOTICES.txt PKG_GLIBC=${glibc:-2.17} \
    "$nfpm" package -f packaging/nfpm.yaml -p "$fmt" -t "$out/$4" >/dev/null
  rm -rf "$work"
  built="$built $4"
}

# the license and the third-party notices go in as the release had them: from the tag if it is here, else from this checkout (the workflow's)
ref=HEAD
git rev-parse -q --verify "$tag^{commit}" >/dev/null && ref=$tag

# the same packages from the same files are the same bytes: stamp them with the tag's commit time
if [ -z "${SOURCE_DATE_EPOCH:-}" ]; then
  SOURCE_DATE_EPOCH=$(git log -1 --format=%ct "$tag^{commit}" 2>/dev/null || true)
  if [ -n "$SOURCE_DATE_EPOCH" ]; then export SOURCE_DATE_EPOCH; else unset SOURCE_DATE_EPOCH; fi
fi

built=
for a in x86_64 aarch64; do
  need "heatsync-tui-$a-linux"
  runs "heatsync-tui-$a-linux" "$a"
done
need heatsync-tui-x86_64-linux-musl
runs heatsync-tui-x86_64-linux-musl x86_64
build deb amd64 heatsync-tui-x86_64-linux heatsync-tui-x86_64.deb
build deb arm64 heatsync-tui-aarch64-linux heatsync-tui-aarch64.deb
build rpm amd64 heatsync-tui-x86_64-linux heatsync-tui-x86_64.rpm
build rpm arm64 heatsync-tui-aarch64-linux heatsync-tui-aarch64.rpm
build apk amd64 heatsync-tui-x86_64-linux-musl heatsync-tui-x86_64.apk

# the package lines join SHA256SUMS: one per file, a rerun replaces its own
tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT
cp "$out/SHA256SUMS" "$tmp"
for f in $built; do
  awk -v f="$f" '$2 != f' "$tmp" > "$tmp.n"
  mv "$tmp.n" "$tmp"
  (cd "$out" && sha256sum "$f") >> "$tmp"
done
cp "$tmp" "$out/SHA256SUMS"
echo "built in $out:"
for f in $built; do
  echo "  $f"
done
