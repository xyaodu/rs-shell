#!/usr/bin/env bash
# Package the macOS universal release into an .app bundle, a UDZO DMG, and a
# zip. Uses only macOS built-in tools: sips, iconutil, codesign, hdiutil,
# ditto, lipo.
#
# Usage (from the repository root, after building the universal binary):
#   ./scripts/package-macos.sh
#
# The universal binary is expected at target/universal-release/rs-shell
# (override with UNIVERSAL_BIN). Produces:
#   dist/rs-shell-v<version>-macos-universal.dmg
#   dist/rs-shell-v<version>-macos-universal.zip
# The .app bundle ships LICENSE-MIT and LICENSE-APACHE in Contents/Resources.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

version="$(sed -n 's/^[[:space:]]*version[[:space:]]*=[[:space:]]*"\(.*\)"/\1/p' Cargo.toml | head -n1)"
if [ -z "$version" ]; then
  echo "error: workspace.package.version not found in Cargo.toml" >&2
  exit 1
fi
echo "version: $version"

app_name="rs-shell"
dist="$repo_root/dist"
app_dir="$dist/$app_name.app"
contents="$app_dir/Contents"
macos_dir="$contents/MacOS"
resources_dir="$contents/Resources"

# Locate the universal binary (the ad-hoc signature is applied later).
universal="${UNIVERSAL_BIN:-$repo_root/target/universal-release/rs-shell}"
if [ ! -f "$universal" ]; then
  echo "error: universal binary not found: $universal" >&2
  echo "       build both apple-darwin targets and lipo -create them first" >&2
  exit 1
fi

# Verify the binary is really universal (contains both arm64 and x86_64).
archs="$(lipo -archs "$universal")"
echo "rs-shell universal binary archs: $archs"
for arch in arm64 x86_64; do
  if ! echo "$archs" | grep -qw "$arch"; then
    echo "error: universal binary is missing '$arch' (archs: $archs)" >&2
    exit 1
  fi
done

# --- .app bundle -----------------------------------------------------------
rm -rf "$app_dir"
mkdir -p "$macos_dir" "$resources_dir"

cp "$universal" "$macos_dir/$app_name"
chmod +x "$macos_dir/$app_name"

# --- License texts ---------------------------------------------------------
# Dual-licensed MIT OR Apache-2.0; ship both texts inside the .app bundle so
# the DMG/ZIP always carry the full license terms.
for lic in LICENSE-MIT LICENSE-APACHE; do
  lic_src="$repo_root/$lic"
  if [ ! -f "$lic_src" ]; then
    echo "error: license file not found: $lic_src" >&2
    exit 1
  fi
  cp "$lic_src" "$resources_dir/$lic"
done

cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key>
  <string>$app_name</string>
  <key>CFBundleIdentifier</key>
  <string>com.xyaodu.rs-shell</string>
  <key>CFBundleName</key>
  <string>$app_name</string>
  <key>CFBundleDisplayName</key>
  <string>$app_name</string>
  <key>CFBundleShortVersionString</key>
  <string>$version</string>
  <key>CFBundleVersion</key>
  <string>$version</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>LSMinimumSystemVersion</key>
  <string>11.0</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.developer-tools</string>
</dict>
</plist>
PLIST

# --- App icon (AppIcon.icns) ----------------------------------------------
icon_source="$repo_root/docs/images/brand/rs-shell-icon-1024.png"
if [ ! -f "$icon_source" ]; then
  echo "error: icon source not found: $icon_source" >&2
  exit 1
fi

iconset="$dist/AppIcon.iconset"
rm -rf "$iconset"
mkdir -p "$iconset"

sips -z 16 16     "$icon_source" --out "$iconset/icon_16x16.png"       >/dev/null
sips -z 32 32     "$icon_source" --out "$iconset/icon_16x16@2x.png"    >/dev/null
sips -z 32 32     "$icon_source" --out "$iconset/icon_32x32.png"       >/dev/null
sips -z 64 64     "$icon_source" --out "$iconset/icon_32x32@2x.png"    >/dev/null
sips -z 128 128   "$icon_source" --out "$iconset/icon_128x128.png"     >/dev/null
sips -z 256 256   "$icon_source" --out "$iconset/icon_128x128@2x.png"  >/dev/null
sips -z 256 256   "$icon_source" --out "$iconset/icon_256x256.png"     >/dev/null
sips -z 512 512   "$icon_source" --out "$iconset/icon_256x256@2x.png"  >/dev/null
sips -z 512 512   "$icon_source" --out "$iconset/icon_512x512.png"     >/dev/null
sips -z 1024 1024 "$icon_source" --out "$iconset/icon_512x512@2x.png"  >/dev/null

iconutil -c icns "$iconset" -o "$resources_dir/AppIcon.icns"
rm -rf "$iconset"

# --- Ad-hoc code signing ---------------------------------------------------
# Ad-hoc signature ("-") only: no Developer ID, no notarization. It satisfies
# macOS code-signature integrity checks but NOT Gatekeeper's "identified
# developer" requirement.
codesign --force --deep --sign - "$app_dir"
if codesign --verify --deep --strict "$app_dir" 2>/dev/null; then
  echo "ad-hoc code signature verified"
else
  echo "warning: codesign --verify reported a problem (ad-hoc signatures are not Developer ID)" >&2
fi

# --- DMG -------------------------------------------------------------------
dmg_name="rs-shell-v$version-macos-universal.dmg"
rm -f "$dist/$dmg_name"

dmg_stage="$dist/dmg-stage"
rm -rf "$dmg_stage"
mkdir -p "$dmg_stage"
cp -R "$app_dir" "$dmg_stage/"
ln -s /Applications "$dmg_stage/Applications"

hdiutil create -volname "$app_name" -srcfolder "$dmg_stage" -ov -format UDZO "$dist/$dmg_name"
rm -rf "$dmg_stage"

# --- Zip (convenience archive of the .app) ---------------------------------
zip_name="rs-shell-v$version-macos-universal.zip"
rm -f "$dist/$zip_name"
(
  cd "$dist"
  ditto -c -k --keepParent "$app_name.app" "$zip_name"
)

echo "Packaged:"
ls -la "$dist"
