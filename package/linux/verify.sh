#!/usr/bin/env bash
# Run under Xvfb on the packaging runner. Keep account and renewal state isolated.
set -euo pipefail
image=$(realpath "$1")
export XDG_CONFIG_HOME
XDG_CONFIG_HOME=$(mktemp -d "$(realpath "${TMPDIR:-/tmp}")/xapp-signer.XXXXXXXX")
gui=
cleanup() {
    if [[ -n $gui ]]; then
        kill "$gui" 2>/dev/null || true
        wait "$gui" 2>/dev/null || true
    fi
    cd /
    rm -rf -- "${XDG_CONFIG_HOME:?}"
}
trap cleanup EXIT
cd "$XDG_CONFIG_HOME"
"$image" --appimage-extract-and-run --cli --version
"$image" --appimage-extract-and-run --cli anisette --help | grep -q -- '--check-rotation'
test "$("$image" --appimage-extract-and-run --xapp-install -ListSchedules)" = '[]'
"$image" --appimage-extract >/dev/null
test -x squashfs-root/usr/bin/xapp-signer
test -x squashfs-root/usr/bin/xapp-gui
test -s squashfs-root/usr/share/applications/xapp-gui.desktop
test -s squashfs-root/usr/share/icons/hicolor/192x192/apps/xapp-gui.png
squashfs-root/AppRun &
gui=$!
timeout 30s xdotool search --sync --onlyvisible --all --pid "$gui" --name '^XAppStudio$'
kill -0 "$gui"
