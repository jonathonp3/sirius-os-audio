#!/usr/bin/env bash
# Build an offline-buildable Rigel or Bellatrix SRPM.
#
# Both apps depend on the sibling sirius-os-media checkout. Both repositories
# are packed into each source tarball so COPR has the shared crate.
set -euo pipefail

APP="${1:-}"
case "$APP" in
  rigel|bellatrix) ;;
  *)
    echo "usage: $0 <rigel|bellatrix>" >&2
    exit 2
    ;;
esac

NAME="sirius-os-$APP"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MEDIA_ROOT="${SIRIUS_MEDIA_ROOT:-$(cd "$REPO_ROOT/../sirius-os-media" && pwd)}"
OUT="${OUT:-$REPO_ROOT/dist}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$REPO_ROOT/apps/$APP/Cargo.toml" | head -1)"
PLACEHOLDER="@$(printf '%s' "$APP" | tr '[:lower:]' '[:upper:]')_VERSION@"

if [ -z "$VERSION" ]; then
  echo "error: could not read version from apps/$APP/Cargo.toml" >&2
  exit 1
fi
if [ ! -f "$MEDIA_ROOT/Cargo.toml" ]; then
  echo "error: sirius-os-media checkout not found at $MEDIA_ROOT" >&2
  exit 1
fi
echo "==> app:     $APP"
echo "==> version: $VERSION"
echo "==> media:   $MEDIA_ROOT"

rpmdev-setuptree 2>/dev/null || mkdir -p ~/rpmbuild/{SOURCES,SPECS,RPMS,SRPMS,BUILD,BUILDROOT}

SOURCE_TAR="$HOME/rpmbuild/SOURCES/$NAME-${VERSION}.tar.gz"
SOURCE_DIR="$(mktemp -d)"
VENDOR_DIR="$(mktemp -d)"
trap 'rm -rf "$SOURCE_DIR" "$VENDOR_DIR"' EXIT

echo "==> source tarball"
SOURCE_TOP="$SOURCE_DIR/$NAME-${VERSION}"
mkdir -p "$SOURCE_TOP/sirius-os-audio" "$SOURCE_TOP/sirius-os-media"
tar -C "$REPO_ROOT" \
  --exclude='./.git' --exclude='./target' --exclude='./dist' \
  --exclude='./squashfs-root' --exclude='*.AppImage' --exclude='*.zsync' \
  -cf - . | tar -C "$SOURCE_TOP/sirius-os-audio" -xf -
tar -C "$MEDIA_ROOT" \
  --exclude='./.git' --exclude='./target' --exclude='./dist' \
  --exclude='./squashfs-root' --exclude='*.AppImage' --exclude='*.zsync' \
  -cf - . | tar -C "$SOURCE_TOP/sirius-os-media" -xf -
tar -C "$SOURCE_DIR" -czf "$SOURCE_TAR" "$NAME-${VERSION}"
ls -lh "$SOURCE_TAR"

echo "==> vendor tarball"
(
  cd "$REPO_ROOT"
  cargo vendor --locked "$VENDOR_DIR/vendor" >/dev/null
)
VENDOR_TAR="$HOME/rpmbuild/SOURCES/$NAME-${VERSION}-vendor.tar.xz"
tar -C "$VENDOR_DIR" -cJf "$VENDOR_TAR" vendor
ls -lh "$VENDOR_TAR"

echo "==> template spec"
SPEC_SRC="$REPO_ROOT/rpm/$NAME.spec"
SPEC_DST="$HOME/rpmbuild/SPECS/$NAME.spec"
sed "s|$PLACEHOLDER|${VERSION}|g" "$SPEC_SRC" > "$SPEC_DST"
if grep -q "$PLACEHOLDER" "$SPEC_DST"; then
  echo "error: $PLACEHOLDER placeholder still present in generated spec" >&2
  exit 1
fi

echo "==> rpmbuild -bs"
MARKER="$HOME/rpmbuild/SRPMS/.last-build-$$"
touch "$MARKER"
cd "$HOME/rpmbuild/SPECS"
rpmbuild -bs "$SPEC_DST"

echo "==> copy SRPM to $OUT"
mkdir -p "$OUT"
found=0
while IFS= read -r srpm; do
  cp -v "$srpm" "$OUT/"
  found=$((found + 1))
done < <(find "$HOME/rpmbuild/SRPMS" -maxdepth 1 -name "$NAME-*.src.rpm" -newer "$MARKER")
rm -f "$MARKER"

if [ "$found" -eq 0 ]; then
  echo "error: rpmbuild -bs did not produce a new .src.rpm" >&2
  exit 1
fi
ls -lh "$OUT"/"$NAME"-*.src.rpm
