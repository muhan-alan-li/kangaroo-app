#!/bin/sh
set -eu

swift_bin="$1"
server="$2"
app="$3"
contents="$app/Contents"
resources="$contents/Resources"
helper="$contents/Helpers/KangarooHelper.app/Contents"

rm -rf "$app"
mkdir -p "$contents/MacOS" "$contents/Frameworks" "$resources/config" "$helper/MacOS"
framework=$(find "${SPARKLE_ARTIFACTS:-target/swift/artifacts}" -name Sparkle.framework -type d -print -quit)
if [ -z "$framework" ]; then
    echo "Sparkle.framework not found in SwiftPM artifacts" >&2
    exit 1
fi
ditto "$framework" "$contents/Frameworks/Sparkle.framework"
cp client/Info.plist "$contents/Info.plist"
cp "$swift_bin/Kangaroo" "$contents/MacOS/Kangaroo"
cp client/Helper-Info.plist "$helper/Info.plist"
cp "$server" "$helper/MacOS/kangaroo-server"
for bundle in "$swift_bin"/Kangaroo_Kangaroo.bundle "$swift_bin"/Kangaroo_Kangaroo.resources; do
    if [ -d "$bundle" ]; then
        ditto "$bundle" "$resources/$(basename "$bundle")"
    fi
done
# The asset catalog contains the layered icon. actool also writes the
# flattened .icns for macOS versions without Liquid Glass.
icon_metadata=$(mktemp -d "${TMPDIR:-/tmp}/kangaroo-icon.XXXXXX")
trap 'rm -rf "$icon_metadata"' EXIT
minimum_os=$(/usr/bin/plutil -extract LSMinimumSystemVersion raw "$contents/Info.plist")
xcrun --sdk macosx actool --compile "$resources" --platform macosx \
    --minimum-deployment-target "$minimum_os" --app-icon AppIcon \
    --output-partial-info-plist "$icon_metadata/Info.plist" client/assets/AppIcon.icon
/usr/libexec/PlistBuddy -c "Merge '$icon_metadata/Info.plist'" "$contents/Info.plist"
cp client/assets/kangaroo-menubar.svg "$resources/KangarooMark.svg"
cat > "$resources/Credits.html" <<'CREDITS'
<p>City and region data from <a href="https://www.geonames.org/">GeoNames</a>,
licensed under <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>.
The bundled data is a Canada and United States subset.</p>
CREDITS
for config in data/config/*; do
    if [ -f "$config" ]; then
        cp "$config" "$resources/config/"
    fi
done
