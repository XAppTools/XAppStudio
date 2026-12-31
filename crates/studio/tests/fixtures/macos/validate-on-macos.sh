#!/bin/sh
# Use Xcode and an active desktop session on macOS.
set -eu

if [ "$#" -ne 2 ] && [ "$#" -ne 3 ]; then
    echo "Usage: sh validate-on-macos.sh LOCAL_APPS arm64|x86_64|universal [--signed]" >&2
    exit 2
fi
apps=$(CDPATH= cd -- "$1" && pwd)
architecture=$2
case "$architecture" in
    arm64|x86_64) archs=$architecture ;;
    universal) archs="arm64 x86_64" ;;
    *) echo "Invalid architecture: $architecture" >&2; exit 2 ;;
esac
require_signatures=${3:-}
if [ -n "$require_signatures" ] && [ "$require_signatures" != "--signed" ]; then
    echo "Unknown option: $require_signatures" >&2
    exit 2
fi
fixture=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
project="$fixture/MacOSFixtures.xcodeproj"

key() {
    /usr/libexec/PlistBuddy -c "Print :$2" "$1"
}

check_macho() {
    bin=$1
    test -x "$bin"
    actual=$(xcrun lipo -archs "$bin" | tr ' ' '\n' | sort)
    expected=$(printf '%s\n' "$archs" | tr ' ' '\n' | sort)
    test "$actual" = "$expected"
    for arch in $archs; do
        xcrun lipo "$bin" -verify_arch "$arch"
        xcrun vtool -arch "$arch" -show-build "$bin" | grep -Eq 'platform[[:space:]]+(MACOS|macos)'
        xcrun vtool -arch "$arch" -show-build "$bin" | grep -Eq 'minos[[:space:]]+13\.0(\.0)?$'
        dependencies=$(xcrun otool -arch "$arch" -L "$bin")
        printf '%s\n' "$dependencies" | awk '
            /^[[:space:]]/ && $1 !~ /^(\/System\/Library\/|\/usr\/lib\/|@(rpath|loader_path|executable_path)\/)/ {
                print "Unexpected dependency path: " $1 > "/dev/stderr"
                invalid = 1
            }
            END { exit invalid }
        '
    done
}

check_bundle() {
    app=$1
    product=$2
    info="$app/Contents/Info.plist"
    plutil -lint "$info"
    test "$(key "$info" CFBundleExecutable)" = "$product"
    test "$(key "$info" CFBundlePackageType)" = APPL
    test "$(key "$info" LSMinimumSystemVersion)" = 13.0
    check_macho "$app/Contents/MacOS/$product"
    if [ "$product" = FrameworkApp ]; then
        framework="$app/Contents/Frameworks/SupportKit.framework"
        test -L "$framework/SupportKit"
        test -L "$framework/Versions/Current"
        check_macho "$framework/Versions/A/SupportKit"
    elif [ "$product" = LocalizedPackage ]; then
        for locale in en it; do
            plutil -lint "$app/Contents/Resources/$locale.lproj/Localizable.strings"
        done
    elif [ "$product" = MainMenu ]; then
        test "$(key "$info" NSMainNibFile)" = MainMenu
        test -e "$app/Contents/Resources/MainMenu.nib"
    elif [ "$product" = StoryboardApp ]; then
        test "$(key "$info" NSMainStoryboardFile)" = Main
        test -f "$app/Contents/Resources/Base.lproj/Main.storyboardc/Info.plist"
    elif [ "$product" = AssetsApp ]; then
        test -f "$app/Contents/Resources/Assets.car"
        icon=$(key "$info" CFBundleIconFile)
        case "$icon" in *.icns) ;; *) icon="$icon.icns" ;; esac
        test -f "$app/Contents/Resources/$icon"
    fi
}

check_signature() {
    if codesign --verify --deep --strict "$1" 2>/dev/null; then
        echo "Signature verified: $1"
        return 0
    fi
    if [ "$require_signatures" = "--signed" ]; then
        echo "Required signature verification failed: $1" >&2
        return 1
    fi
    echo "Original signature did not verify: $1 (unsigned or incompatible)"
}

sign_for_probe() {
    # These are disposable copies. Preserve the submitted build products.
    if [ -d "$1/Contents/Frameworks/SupportKit.framework" ]; then
        codesign --force --sign - "$1/Contents/Frameworks/SupportKit.framework"
    fi
    codesign --force --sign - "$1"
    codesign --verify --deep --strict "$1"
}

probe() {
    app=$1
    product=$2
    log=$3
    if [ "$architecture" = universal ]; then
        host_arch=$(uname -m)
    else
        host_arch=$architecture
    fi
    XAPP_FIXTURE_PROBE=1 arch "-$host_arch" "$app/Contents/MacOS/$product" >"$log" 2>&1 &
    pid=$!
    elapsed=0
    while kill -0 "$pid" 2>/dev/null; do
        if [ "$elapsed" -ge 60 ]; then
            kill "$pid" 2>/dev/null || true
            wait "$pid" 2>/dev/null || true
            cat "$log" >&2
            echo "Application probe timed out: $product" >&2
            return 1
        fi
        sleep 1
        elapsed=$((elapsed + 1))
    done
    if ! wait "$pid"; then
        cat "$log" >&2
        return 1
    fi
    grep '^XAPP_FIXTURE ' "$log"
}

for product in SwiftUIApp AssetsApp AppKitApp MainMenu LocalizedPackage FrameworkApp StoryboardApp; do
    local_app="$apps/$product.app"
    echo "Checking local bundle and Mach-O files: $product"
    check_bundle "$local_app" "$product"
    check_signature "$local_app"

    echo "Building Apple reference: $product"
    xcodebuild -project "$project" -scheme "$product" -configuration Release \
        -sdk macosx -destination 'generic/platform=macOS' \
        -derivedDataPath "$work/derived-$product" \
        -clonedSourcePackagesDirPath "$work/packages" \
        -skipPackageUpdates CODE_SIGNING_ALLOWED=NO ONLY_ACTIVE_ARCH=NO \
        "ARCHS=$archs" MACOSX_DEPLOYMENT_TARGET=13.0 build >"$work/$product.xcodebuild.log" 2>&1 || {
        cat "$work/$product.xcodebuild.log" >&2
        exit 1
    }
    reference="$work/derived-$product/Build/Products/Release/$product.app"
    check_bundle "$reference" "$product"

    for field in CFBundleExecutable CFBundleIdentifier CFBundlePackageType LSMinimumSystemVersion; do
        test "$(key "$local_app/Contents/Info.plist" "$field")" = "$(key "$reference/Contents/Info.plist" "$field")"
    done

    if [ "$product" = AssetsApp ]; then
        for variant in local reference; do
            if [ "$variant" = local ]; then asset_app=$local_app; else asset_app=$reference; fi
            xcrun assetutil --info "$asset_app/Contents/Resources/Assets.car" >"$work/$variant-assets.json"
            grep -q '"Name"[[:space:]]*:[[:space:]]*"Badge"' "$work/$variant-assets.json"
            grep -q '"Name"[[:space:]]*:[[:space:]]*"FixtureAccent"' "$work/$variant-assets.json"
            icon=$(key "$asset_app/Contents/Info.plist" CFBundleIconFile)
            case "$icon" in *.icns) ;; *) icon="$icon.icns" ;; esac
            iconutil --convert iconset --output "$work/$variant.iconset" "$asset_app/Contents/Resources/$icon"
            for logical in 16 32 128 256 512; do
                for density in 1 2; do
                    suffix=
                    if [ "$density" = 2 ]; then suffix=@2x; fi
                    representation="$work/$variant.iconset/icon_${logical}x${logical}${suffix}.png"
                    pixels=$((logical * density))
                    test "$(sips -g pixelWidth "$representation" | awk '/pixelWidth:/ {print $2}')" = "$pixels"
                    test "$(sips -g pixelHeight "$representation" | awk '/pixelHeight:/ {print $2}')" = "$pixels"
                done
            done
        done
    fi

    copy="$work/Local-$product.app"
    ditto "$local_app" "$copy"
    if ! codesign --verify --deep --strict "$copy" >/dev/null 2>&1; then
        sign_for_probe "$copy"
    fi
    sign_for_probe "$reference"
    probe "$copy" "$product" "$work/local.log" >"$work/local.result"
    probe "$reference" "$product" "$work/apple.log" >"$work/apple.result"
    diff -u "$work/apple.result" "$work/local.result"
    echo "Application launched and runtime probe matched: $product"
done
