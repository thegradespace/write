#!/usr/bin/env bash
# Assemble "Gradespace Write.app" from an existing release build, for trying it on this Mac.
#
#   scripts/gs-mac-app.sh [OUT_DIR]      default OUT_DIR: dist/
#
# Needs the release binaries already built (cargo build --release -p wordcraft -p wordcraft-cli
# -p wordcraft-convert). By default the app is ad-hoc signed, so it runs on the Mac that built it
# and nowhere else. Set GS_SIGN_IDENTITY="Developer ID Application: ..." to sign it with the
# Developer ID certificate instead. Other Macs still warn until the app is also notarised, which
# uploads it to Apple and is not done here.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${1:-$ROOT/dist}"
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}/release"
TOOLS="${GS_SIBLING_TOOLS:-}"   # folder holding pdfcraft-cli, deckcraft-cli, gridcraft-cli, if built
APP="$OUT/Gradespace Write.app"
VERSION="$(grep -m1 '^version' "$ROOT/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
SHA="$(git -C "$ROOT" rev-parse --short=12 HEAD 2>/dev/null || echo unknown)"

for bin in wordcraft wordcraft-cli; do
  [ -x "$TARGET/$bin" ] || { echo "error: $TARGET/$bin is missing: build it first" >&2; exit 1; }
done

# The app is stamped with HEAD, so refuse a binary built before HEAD's newest change: an old binary would ship
# under the new commit's name. GS_ALLOW_STALE=1 skips the check.
if [ "${GS_ALLOW_STALE:-0}" != 1 ]; then
  newest="$(git -C "$ROOT" log -1 --format=%ct HEAD)"
  dirty="$(git -C "$ROOT" status --porcelain --untracked-files=no -- crates Cargo.toml Cargo.lock | wc -l | tr -d ' ')"
  built="$(stat -f %m "$TARGET/wordcraft" 2>/dev/null || stat -c %Y "$TARGET/wordcraft")"
  if [ "$built" -lt "$newest" ]; then
    echo "error: $TARGET/wordcraft is older than HEAD ($SHA): run cargo build --release first" >&2; exit 1
  fi
  [ "$dirty" = 0 ] || echo "warning: uncommitted changes under crates/; the app is stamped $SHA" >&2
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/Licences"
cp "$TARGET/wordcraft" "$APP/Contents/MacOS/Gradespace Write"
cp "$TARGET/wordcraft-cli" "$APP/Contents/MacOS/wordcraft-cli"
[ -x "$TARGET/gradespace-convert" ] && cp "$TARGET/gradespace-convert" "$APP/Contents/MacOS/gradespace-convert"
if [ -n "$TOOLS" ]; then
  echo "warning: the licences of the tools in $TOOLS are not collected; add them before giving this app to anyone" >&2
  for tool in pdfcraft-cli deckcraft-cli gridcraft-cli; do
    [ -x "$TOOLS/$tool" ] && cp "$TOOLS/$tool" "$APP/Contents/MacOS/$tool"
  done
fi
cp "$ROOT/assets/app-icon/wordcraft.icns" "$APP/Contents/Resources/GradespaceWrite.icns"
# The fallback fonts built into the app (craft-fonts) are under the SIL Open Font License, which
# asks that its text travels with them: one OFL-<family>.txt for each. The fonts come from
# CRAFT_FONTS_DIR, or from the checkout beside this repository that .cargo/config.toml names.
FONTS="${CRAFT_FONTS_DIR:-}"
if [[ -z "$FONTS" && -d "$ROOT/../craft-fonts/fonts" ]] && grep -qs CRAFT_FONTS_DIR "$ROOT/.cargo/config.toml"; then FONTS="$ROOT/../craft-fonts"; fi
if [[ -n "$FONTS" ]]; then
  for f in "$FONTS"/fonts/*/OFL.txt; do
    if [[ -f "$f" ]]; then cp "$f" "$APP/Contents/Resources/Licences/OFL-$(basename "$(dirname "$f")").txt"; fi
  done
fi
# Every licence the app must carry, in one folder: ours, and that of each package built into it.
python3 "$ROOT/scripts/gs-licences.py" wordcraft,wordcraft-cli,wordcraft-convert "$APP/Contents/Resources/Licences"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@SHORT_VERSION@/${VERSION%%-*}/g" -e "s/@BUILD_SHA@/$SHA/g" \
  "$ROOT/packaging/macos/Info.plist.in" >"$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist" >/dev/null
if [ -n "${GS_SIGN_IDENTITY:-}" ]; then
  # Developer ID: hardened runtime and a secure timestamp on every program, inside out, as Apple's
  # notary service requires. This signs only; notarising (the upload to Apple) is a separate step.
  ENT="$ROOT/packaging/macos/entitlements.plist"
  for exe in "$APP/Contents/MacOS/"*; do
    [ "$exe" = "$APP/Contents/MacOS/Gradespace Write" ] && continue
    codesign --force --options runtime --timestamp --entitlements "$ENT" --sign "$GS_SIGN_IDENTITY" "$exe"
  done
  codesign --force --options runtime --timestamp --entitlements "$ENT" --sign "$GS_SIGN_IDENTITY" "$APP"
  codesign --verify --strict --deep "$APP"
else
  codesign --force --deep --sign - "$APP" 2>/dev/null
fi
echo "$APP"
