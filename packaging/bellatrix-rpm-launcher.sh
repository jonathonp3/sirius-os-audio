#!/bin/sh
set -eu

DAEMON=/usr/libexec/sirius-audio-bellatrix/sirius-audio
APP=/usr/libexec/sirius-audio-bellatrix/bellatrix
SOCKET_DIR="${XDG_RUNTIME_DIR:-/tmp}"
SOCKET="$SOCKET_DIR/sirius-audio.sock"
export SIRIUS_AUDIO_SOCKET="$SOCKET"

OWNED=0
if ! "$DAEMON" ping --socket "$SOCKET" >/dev/null 2>&1; then
  "$DAEMON" daemon >"$SOCKET_DIR/sirius-audio-daemon.log" 2>&1 &
  OWNED=1
  i=0
  while [ "$i" -lt 50 ]; do
    if "$DAEMON" ping --socket "$SOCKET" >/dev/null 2>&1; then
      break
    fi
    sleep 0.1
    i=$((i + 1))
  done
fi

export SIRIUS_AUDIO_SHUTDOWN_ON_QUIT="$OWNED"
exec "$APP" "$@"
