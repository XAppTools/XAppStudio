#!/bin/sh
# Run with Xcode selected in an active macOS desktop session.
set -eu
if [ "$#" -ne 1 ]; then
    echo "Usage: sh capture-storyboard-on-macos.sh NEW_REFERENCE_DIRECTORY" >&2
    exit 2
fi
parent=$(CDPATH= cd -- "$(dirname -- "$1")" && pwd)
destination="$parent/$(basename -- "$1")"
if [ -e "$destination" ] || [ -L "$destination" ]; then
    echo "Select a new reference directory: $destination" >&2
    exit 2
fi
fixture=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d "$parent/.xapp-storyboard.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
mkdir "$work/reference"
native_arch=$(uname -m)
xcodebuild -project "$fixture/MacOSFixtures.xcodeproj" -scheme StoryboardApp \
    -configuration Release -sdk macosx -destination 'generic/platform=macOS' \
    -derivedDataPath "$work/derived" -skipPackageUpdates CODE_SIGNING_ALLOWED=NO \
    ONLY_ACTIVE_ARCH=NO "ARCHS=$native_arch" MACOSX_DEPLOYMENT_TARGET=13.0 \
    build >"$work/reference/xcodebuild.log" 2>&1 || {
    cat "$work/reference/xcodebuild.log" >&2
    exit 1
}
app="$work/derived/Build/Products/Release/StoryboardApp.app"
resource="$app/Contents/Resources/Base.lproj/Main.storyboardc"
test -d "$resource"
ditto "$resource" "$work/reference/Main.storyboardc"
plutil -lint "$work/reference/Main.storyboardc/Info.plist"
plutil -p "$work/reference/Main.storyboardc/Info.plist" >"$work/reference/index.txt"
xcodebuild -version >"$work/reference/Xcode.txt"
xcrun --sdk macosx --show-sdk-version >"$work/reference/SDK.txt"
(
    cd "$fixture"
    shasum -a 256 StoryboardApp/Base.lproj/Main.storyboard
) >"$work/reference/source.sha256"
(
    cd "$work/reference"
    find Main.storyboardc -type f -exec shasum -a 256 {} \; >files.sha256
)
runtime=unverified
if codesign --force --sign - "$app" && codesign --verify --strict "$app"; then
    XAPP_FIXTURE_PROBE=1 "$app/Contents/MacOS/StoryboardApp" >"$work/reference/runtime.log" 2>&1 &
    pid=$!
    elapsed=0
    while kill -0 "$pid" 2>/dev/null; do
        if [ "$elapsed" -ge 60 ]; then
            kill "$pid" 2>/dev/null || true
            echo "Storyboard launch probe timed out" >>"$work/reference/runtime.log"
            break
        fi
        sleep 1
        elapsed=$((elapsed + 1))
    done
    if wait "$pid" && grep '^XAPP_FIXTURE StoryboardApp OK$' "$work/reference/runtime.log"; then
        runtime=verified
    fi
fi
printf '%s\n' "$runtime" >"$work/reference/runtime-status.txt"
mv "$work/reference" "$destination"
echo "Storyboard reference saved in $destination; runtime $runtime"
test "$runtime" = verified
