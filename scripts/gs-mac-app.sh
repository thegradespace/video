#!/usr/bin/env bash
# Assemble "Gradespace Video.app" for Apple Silicon from an existing release build.
#
#   scripts/gs-mac-app.sh [OUT_DIR]      default OUT_DIR: dist/
#
# Needs the release binaries already built (cargo build --release -p filmcraft
# -p filmcraft-cli --features filmcraft/whisper; the Assistant needs whisper to hear speech).
# By default the app is ad-hoc signed, so it runs on the Mac that built it and nowhere else. Set
# GS_SIGN_IDENTITY="Developer ID Application: ..." to sign it with the Developer ID certificate
# instead. Other Macs still warn until the app is also notarised, which uploads it to Apple and is
# not done here. The command-line program travels inside the app (Contents/MacOS/filmcraft-cli);
# upstream ships it as a separate zip (packaging/macos/package.sh).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${1:-$ROOT/dist}"
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}/release"
APP="$OUT/Gradespace Video.app"
VERSION="$(grep -m1 '^version' "$ROOT/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
SHA="$(git -C "$ROOT" rev-parse --short=12 HEAD 2>/dev/null || echo unknown)"

for bin in filmcraft filmcraft-cli; do
  [ -x "$TARGET/$bin" ] || { echo "error: $TARGET/$bin is missing: build it first" >&2; exit 1; }
  if [ "$(lipo -archs "$TARGET/$bin")" != arm64 ]; then echo "error: $TARGET/$bin is not an Apple Silicon (arm64) program" >&2; exit 1; fi
done

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/Licences"
cp "$TARGET/filmcraft" "$APP/Contents/MacOS/Gradespace Video"
cp "$TARGET/filmcraft-cli" "$APP/Contents/MacOS/filmcraft-cli"
cp "$ROOT/assets/app-icon/filmcraft.icns" "$APP/Contents/Resources/GradespaceVideo.icns"
# The interface fonts built into the app are under the SIL Open Font License, which asks that its
# text travels with them.
cp "$ROOT"/assets/fonts/OFL-*.txt "$APP/Contents/Resources/Licences/"
# So are the fallback fonts of a build made with CRAFT_FONTS_DIR: one OFL-<family>.txt for each.
if [[ -n "${CRAFT_FONTS_DIR:-}" ]]; then
  for f in "$CRAFT_FONTS_DIR"/fonts/*/OFL.txt; do
    if [[ -f "$f" ]]; then cp "$f" "$APP/Contents/Resources/Licences/OFL-$(basename "$(dirname "$f")").txt"; fi
  done
fi
# Every licence the app must carry, in one folder: ours, and that of each package built into it.
python3 "$ROOT/scripts/gs-licences.py" filmcraft,filmcraft-cli "$APP/Contents/Resources/Licences"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@SHORT_VERSION@/${VERSION%%-*}/g" -e "s/@BUILD_SHA@/$SHA/g" \
  "$ROOT/packaging/macos/Info.plist.in" >"$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist" >/dev/null
printf 'APPL????' >"$APP/Contents/PkgInfo"
if [ -n "${GS_SIGN_IDENTITY:-}" ]; then
  # Developer ID: hardened runtime and a secure timestamp on every program, inside out, as Apple's
  # notary service requires. This signs only; notarising (the upload to Apple) is a separate step.
  ENT="$ROOT/packaging/macos/entitlements.plist"
  codesign --force --options runtime --timestamp --entitlements "$ENT" --sign "$GS_SIGN_IDENTITY" "$APP/Contents/MacOS/filmcraft-cli"
  codesign --force --options runtime --timestamp --entitlements "$ENT" --sign "$GS_SIGN_IDENTITY" "$APP"
  codesign --verify --strict --deep "$APP"
elif [ "${GS_UNSIGNED:-0}" != 1 ]; then
  codesign --force --deep --sign - "$APP" 2>/dev/null
fi
echo "$APP"
