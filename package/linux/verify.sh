#!/usr/bin/env bash
# Run under Xvfb on the packaging runner. Keep account and renewal state isolated.
set -euo pipefail
image=$(realpath "$1")
panel=$(realpath ../xibtool/tests/fixtures/Panel.xib)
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
test "$("$image" --appimage-extract-and-run --cli renewal list)" = '[]'
"$image" --appimage-extract >/dev/null
test -x squashfs-root/usr/bin/xapp-signer
test -x squashfs-root/usr/bin/xapp-gui
tools=squashfs-root/usr/toolchain
test -s "$tools/xibtool/LICENSE-Paron"
test -s "$tools/assetkit/THIRD-PARTY.txt"
"$tools/assetkit/xactool" --version --output-format human-readable-text
"$tools/xibtool/xibtool" --compile Panel.nib "$panel" --minimum-deployment-target 27.0 --module Demo
echo '58111baa416defde4ed8633f67b1e4d17ff9093c8e3fa7501f44e8dfb30db343  Panel.nib' | sha256sum -c -
test -s squashfs-root/usr/share/applications/xapp-gui.desktop
test -s squashfs-root/usr/share/icons/hicolor/192x192/apps/xapp-gui.png
squashfs-root/AppRun &
gui=$!
timeout 30s xdotool search --sync --onlyvisible --all --pid "$gui" --name '^XAppStudio$'
kill -0 "$gui"
