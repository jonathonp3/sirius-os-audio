#!/bin/bash
set -euo pipefail
APP=bellatrix
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/apps/bellatrix/Cargo.toml" | head -1)
APPDIR=$(mktemp -d)
chmod 755 "$APPDIR"
trap 'rm -rf "$APPDIR"' EXIT
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/lib/sirius-audio" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/scalable/apps" "$APPDIR/usr/share/icons/hicolor/256x256/apps" "$APPDIR/usr/share/metainfo"
install -m755 "$TARGET/release/$APP" "$APPDIR/usr/bin/$APP"
install -m755 "$TARGET/release/sirius-audio" "$APPDIR/usr/lib/sirius-audio/sirius-audio"
install -m644 "$ROOT/apps/$APP/packaging/org.siriusos.Bellatrix.desktop" "$APPDIR/usr/share/applications/org.siriusos.Bellatrix.desktop"
install -m644 "$ROOT/apps/$APP/packaging/org.siriusos.Bellatrix.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/org.siriusos.Bellatrix.svg"
install -m644 "$ROOT/apps/$APP/packaging/org.siriusos.Bellatrix.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/org.siriusos.Bellatrix.png"
install -m644 "$ROOT/apps/$APP/packaging/org.siriusos.Bellatrix.metainfo.xml" "$APPDIR/usr/share/metainfo/org.siriusos.Bellatrix.metainfo.xml"
cp "$APPDIR/usr/share/applications/org.siriusos.Bellatrix.desktop" "$APPDIR/org.siriusos.Bellatrix.desktop"
cp "$APPDIR/usr/share/icons/hicolor/scalable/apps/org.siriusos.Bellatrix.svg" "$APPDIR/org.siriusos.Bellatrix.svg"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/org.siriusos.Bellatrix.png" "$APPDIR/org.siriusos.Bellatrix.png"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/org.siriusos.Bellatrix.png" "$APPDIR/.DirIcon"
cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
HERE=$(dirname "$(readlink -f "$0")")
SOCKET_DIR="${XDG_RUNTIME_DIR:-/tmp}"
SOCKET="$SOCKET_DIR/sirius-audio.sock"
OWNED=0
if ! "$HERE/usr/lib/sirius-audio/sirius-audio" ping --socket "$SOCKET" >/dev/null 2>&1; then
  "$HERE/usr/lib/sirius-audio/sirius-audio" daemon >/tmp/sirius-audio-daemon.log 2>&1 &
  OWNED=1
  i=0
  while [ $i -lt 50 ]; do
    "$HERE/usr/lib/sirius-audio/sirius-audio" ping --socket "$SOCKET" >/dev/null 2>&1 && break
    sleep 0.1
    i=$((i + 1))
  done
fi
export SIRIUS_AUDIO_SHUTDOWN_ON_QUIT="$OWNED"
if [ "${1:-}" = "--mcp" ]; then
  shift
  exec "$HERE/usr/lib/sirius-audio/sirius-audio" mcp "$@"
fi
exec "$HERE/usr/bin/bellatrix" "$@"
RUN
chmod +x "$APPDIR/AppRun"
chmod -R a+rX "$APPDIR"
TOOL="${APPIMAGETOOL:-}"
if [ -z "$TOOL" ] || [ ! -x "$TOOL" ]; then
  TOOL="$APPDIR/appimagetool"
  curl -fsSL -o "$TOOL" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$TOOL"
fi
mkdir -p "$ROOT/dist"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" -n -u "gh-releases-zsync|jonathonp3|sirius-os-audio|latest|Bellatrix-*.AppImage.zsync" "$APPDIR" "$ROOT/dist/Bellatrix-$VERSION.AppImage"
IMAGE="$ROOT/dist/Bellatrix-$VERSION.AppImage"
if command -v zsyncmake >/dev/null 2>&1; then
  zsyncmake -u "gh-releases-zsync|jonathonp3|sirius-os-audio|latest|Bellatrix-*.AppImage.zsync" -o "$IMAGE.zsync" "$IMAGE"
fi
