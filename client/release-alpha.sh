#!/bin/sh
set -eu

if [ -f client/.env.alpha ]; then
    set -a
    . ./client/.env.alpha
    set +a
fi

: "${VERSION:?Set VERSION (for example 0.1.1)}"
: "${BUILD_NUMBER:?Set BUILD_NUMBER to an increasing integer}"
: "${FEED_URL:?Set FEED_URL to the HTTPS appcast URL}"
: "${SPARKLE_PUBLIC_KEY:?Set SPARKLE_PUBLIC_KEY to the Ed25519 public key}"
: "${RELEASE_NOTES:?Set RELEASE_NOTES to a release notes HTML or Markdown file}"
: "${SPARKLE_TOOLS:?Set SPARKLE_TOOLS to the bin directory from Sparkle 2.10.1}"
if ! printf '%s\n' "$VERSION" | /usr/bin/grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
    echo 'VERSION must have the form major.minor.patch' >&2
    exit 1
fi
case "$BUILD_NUMBER" in [1-9]*) ;; *) echo 'BUILD_NUMBER must be a positive integer' >&2; exit 1;; esac
case "$BUILD_NUMBER" in *[!0-9]*) echo 'BUILD_NUMBER must be a positive integer' >&2; exit 1;; esac
case "$FEED_URL" in https://*/*.xml) ;; *) echo 'FEED_URL must be an HTTPS URL ending in .xml' >&2; exit 1;; esac
case "$RELEASE_NOTES" in *.html) ext=html;; *.md) ext=md;; *) echo 'RELEASE_NOTES must end in .html or .md' >&2; exit 1;; esac
[ -f "$RELEASE_NOTES" ] && [ -x "$SPARKLE_TOOLS/generate_appcast" ] && [ -x "$SPARKLE_TOOLS/sign_update" ] ||
    { echo 'Release notes or Sparkle tools missing' >&2; exit 1; }

root=$(pwd)
stage="$root/target/alpha/$VERSION-$BUILD_NUMBER"
[ ! -e "$stage" ] || { echo "Stage already exists: $stage" >&2; exit 1; }
mkdir -p "$stage"
trap 'echo "Release failed; remove the incomplete stage before retrying: $stage" >&2' HUP INT TERM EXIT
swift_build() {
    swift build --package-path client --scratch-path "$root/target/swift" -c release "$@"
}
minimum_os=$(/usr/bin/plutil -extract LSMinimumSystemVersion raw client/Info.plist)
sdk_version=$(xcrun --sdk macosx --show-sdk-version)
swift_build -Xlinker -platform_version -Xlinker macos -Xlinker "$minimum_os" -Xlinker "$sdk_version" \
    -Xlinker -rpath -Xlinker @executable_path/../Frameworks
${CARGO:-cargo} build --release --manifest-path server/Cargo.toml -p kangaroo-server
swift_bin=$(swift_build --show-bin-path)
app="$stage/Kangaroo.app"
sh client/package-app.sh "$swift_bin" server/target/release/kangaroo-server "$app"
plist="$app/Contents/Info.plist"
helper="$app/Contents/Helpers/KangarooHelper.app"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $BUILD_NUMBER" "$plist"
/usr/bin/plutil -insert CFBundleShortVersionString -string "$VERSION" "$helper/Contents/Info.plist"
/usr/bin/plutil -replace CFBundleVersion -string "$BUILD_NUMBER" "$helper/Contents/Info.plist"
/usr/bin/plutil -insert SUFeedURL -string "$FEED_URL" "$plist"
/usr/bin/plutil -insert SUPublicEDKey -string "$SPARKLE_PUBLIC_KEY" "$plist"
/usr/libexec/PlistBuddy -c 'Add :SUEnableAutomaticChecks bool false' "$plist"
/usr/libexec/PlistBuddy -c 'Add :SUAllowsAutomaticUpdates bool false' "$plist"
/usr/libexec/PlistBuddy -c 'Add :SUVerifyUpdateBeforeExtraction bool true' "$plist"
/usr/libexec/PlistBuddy -c 'Add :SURequireSignedFeed bool true' "$plist"
# Sign nested code before the enclosing bundle; Sparkle includes XPC services and an updater.
codesign --force --deep --sign - "$app/Contents/Frameworks/Sparkle.framework"
codesign --force --sign - "$helper"
codesign --force --sign - "$app"
codesign --verify --deep --strict --verbose=2 "$app"
name="Kangaroo-$VERSION-$BUILD_NUMBER"
mkdir "$stage/dmg-root"
ditto "$app" "$stage/dmg-root/Kangaroo.app"
ln -s /Applications "$stage/dmg-root/Applications"
hdiutil create -quiet -volname Kangaroo -srcfolder "$stage/dmg-root" -format UDZO "$stage/$name.dmg"
rm -rf "$stage/dmg-root"
cp "$RELEASE_NOTES" "$stage/$name.$ext"
feed="$stage/${FEED_URL##*/}"
set -- --account com.muhanli.kangaroo
if [ -n "${SPARKLE_PRIVATE_KEY_FILE:-}" ]; then
    set -- "$@" --ed-key-file "$SPARKLE_PRIVATE_KEY_FILE"
fi
"$SPARKLE_TOOLS/generate_appcast" "$@" --download-url-prefix "${FEED_URL%/*}/" \
    --embed-release-notes -o "$feed" "$stage"
[ -f "$feed" ] || { echo "Expected appcast not generated: $feed" >&2; exit 1; }
"$SPARKLE_TOOLS/sign_update" "$@" --verify "$feed"
signature=$(python3 - "$feed" "$name.dmg" <<'PYCODE'
import sys
import xml.etree.ElementTree as ET
root = ET.parse(sys.argv[1]).getroot()
ns = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"
items = [e for e in root.iter("enclosure") if e.get("url", "").endswith("/" + sys.argv[2])]
if len(items) != 1 or not items[0].get(ns + "edSignature"):
    raise SystemExit("Missing or ambiguous signed archive in appcast")
print(items[0].get(ns + "edSignature"))
PYCODE
)
swift client/verify-alpha.swift "$stage/$name.dmg" "$SPARKLE_PUBLIC_KEY" "$signature"
rm -rf "$app"
rm -f "$stage/$name.$ext"
trap - HUP INT TERM EXIT
printf 'Staged release at %s\n' "$stage"
