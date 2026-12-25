#!/usr/bin/env bash
# Runs a command in a private, invisible Wayland session with software rendering only (KWin's virtual output, Mesa llvmpipe).
# For the ignored GTK player tests; it uses its own D-Bus session and runtime folder and never touches the running desktop.
set -euo pipefail
[ $# -gt 0 ] || { echo "usage: $0 COMMAND [ARG...]" >&2; exit 2; }
for need in kwin_wayland dbus-run-session; do
  command -v "$need" >/dev/null || { echo "needs $need" >&2; exit 3; }
done
runtime=$(mktemp -d)
trap 'rm -rf "$runtime"' EXIT
chmod 700 "$runtime"
mesa=/usr/share/glvnd/egl_vendor.d/50_mesa.json
env -u WAYLAND_DISPLAY -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS \
  XDG_RUNTIME_DIR="$runtime" XDG_CONFIG_HOME="$runtime/config" XDG_CACHE_HOME="$runtime/cache" \
  LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe __GLX_VENDOR_LIBRARY_NAME=mesa __EGL_VENDOR_LIBRARY_FILENAMES="$mesa" \
  KWIN_COMPOSE=Q QT_QPA_PLATFORM=offscreen GDK_BACKEND=wayland \
  dbus-run-session -- bash -c '
    kwin_wayland --virtual --width 1280 --height 800 --no-lockscreen --no-global-shortcuts --socket deas-test >"$XDG_RUNTIME_DIR/kwin.log" 2>&1 &
    kwin=$!
    trap "kill $kwin 2>/dev/null; wait $kwin 2>/dev/null || true" EXIT
    for _ in $(seq 100); do [ -S "$XDG_RUNTIME_DIR/deas-test" ] && break; sleep 0.1; done
    [ -S "$XDG_RUNTIME_DIR/deas-test" ] || { cat "$XDG_RUNTIME_DIR/kwin.log" >&2; exit 4; }
    WAYLAND_DISPLAY=deas-test "$@"' bash "$@"
