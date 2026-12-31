#!/bin/sh
# Use Xcode and an active macOS desktop session.
set -eu

if [ "$#" -ne 2 ]; then
    echo "Usage: sh validate-on-macos.sh NESTED_APP arm64|x86_64|universal" >&2
    exit 2
fi
parent=$(CDPATH= cd -- "$(dirname -- "$1")" && pwd)
app="$parent/$(basename -- "$1")"
case "$2" in
    arm64|x86_64) archs=$2; run_arch=$2 ;;
    universal) archs="arm64 x86_64"; run_arch=$(uname -m) ;;
    *) echo "Invalid architecture: $2" >&2; exit 2 ;;
esac
fixture=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

key() {
    /usr/libexec/PlistBuddy -c "Print :$2" "$1"
}

check_product() {
    product=$1
    executable=$2
    identifier=$3
    kind=$4
    info="$product/Contents/Info.plist"
    bin="$product/Contents/MacOS/$executable"
    test -x "$bin"
    plutil -lint "$info"
    test "$(key "$info" CFBundleExecutable)" = "$executable"
    test "$(key "$info" CFBundleIdentifier)" = "$identifier"
    test "$(key "$info" CFBundlePackageType)" = "$kind"
    test "$(key "$info" LSMinimumSystemVersion)" = 13.0
    test "$(xcrun lipo -archs "$bin" | tr ' ' '\n' | sort)" = "$(printf '%s\n' "$archs" | tr ' ' '\n' | sort)"
    for architecture in $archs; do
        xcrun vtool -arch "$architecture" -show-build "$bin" | grep -Eq 'platform[[:space:]]+(MACOS|macos)'
        xcrun vtool -arch "$architecture" -show-build "$bin" | grep -Eq 'minos[[:space:]]+13\.0(\.0)?$'
    done
    codesign --verify --strict "$product"
    test -f "$product/Contents/_CodeSignature/CodeResources"
}

check_app() {
    bundle=$1
    service="$bundle/Contents/XPCServices/GreetingService.xpc"
    helper="$bundle/Contents/Library/LoginItems/FixtureHelper.app"
    check_product "$bundle" NestedCodeApp org.example.xappfixtures.nested APPL
    check_product "$service" GreetingService org.example.xappfixtures.nested.service 'XPC!'
    check_product "$helper" FixtureHelper org.example.xappfixtures.nested.helper APPL
    test "$(key "$service/Contents/Info.plist" XPCService:ServiceType)" = Application
    codesign --verify --deep --strict "$bundle"
}

probe() {
    bundle=$1
    log="$2"
    arch "-$run_arch" "$bundle/Contents/MacOS/NestedCodeApp" >"$log" 2>&1 || {
        cat "$log" >&2
        return 1
    }
    grep 'XAPP_NESTED_OK' "$log"
    arch "-$run_arch" "$bundle/Contents/Library/LoginItems/FixtureHelper.app/Contents/MacOS/FixtureHelper" >>"$log" 2>&1 || {
        cat "$log" >&2
        return 1
    }
    grep 'XAPP_HELPER_OK' "$log"
}

echo "Checking supplied signed app and nested code"
check_app "$app"
probe "$app" "$work/local.log"

echo "Building Apple reference"
xcodebuild -project "$fixture/NestedCode.xcodeproj" -scheme NestedCodeApp -configuration Release \
    -sdk macosx -destination 'generic/platform=macOS' -derivedDataPath "$work/derived" \
    CODE_SIGNING_ALLOWED=NO ONLY_ACTIVE_ARCH=NO "ARCHS=$archs" MACOSX_DEPLOYMENT_TARGET=13.0 build \
    >"$work/xcodebuild.log" 2>&1 || {
    cat "$work/xcodebuild.log" >&2
    exit 1
}
reference="$work/derived/Build/Products/Release/NestedCodeApp.app"
codesign --force --sign - "$reference/Contents/Library/LoginItems/FixtureHelper.app"
codesign --force --sign - "$reference/Contents/XPCServices/GreetingService.xpc"
codesign --force --sign - "$reference"
check_app "$reference"
probe "$reference" "$work/apple.log"
echo "Local and Apple reference nested-code runtime probes passed"
