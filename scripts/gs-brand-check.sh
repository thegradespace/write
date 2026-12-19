#!/usr/bin/env bash
# Checks that this fork presents itself as Gradespace Write, not as upstream's product.
#
# Upstream's brand terms (docs/brand/LICENSE-brand.txt) require forks to remove the ArtCraft and
# WordCraft names and logos from what users see, and allow the plain statement of origin
# "based on WordCraft by the ArtCraft team". This script checks the parts a grep can see; the
# test `brand::tests` (run here too unless GS_BRAND_SKIP_TESTS=1) checks the text the running
# interface shows.
#
# Not checked, on purpose: crate, binary and file names (wordcraft-*), comments and developer
# docs. They are code identifiers, and renaming them would make every upstream release a conflict.
#
#   scripts/gs-brand-check.sh        exit 0 = clean, 1 = something still carries upstream's brand
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
fail=0
bad() { echo "FAIL  $*"; fail=1; }
ok() { echo "ok    $*"; }

# 1. Upstream's logo files are gone.
if compgen -G "docs/brand/artcraft-*" >/dev/null; then bad "upstream logo files remain in docs/brand/"; else ok "no upstream logo files"; fi

# 2. The app icon is ours.
if grep -q "Gradespace Write" assets/app-icon/wordcraft.svg; then ok "app icon is the Gradespace Write icon"; else bad "assets/app-icon/wordcraft.svg is not the Gradespace Write icon"; fi

# 3. No string in the sources still carries upstream's product names where our renaming tool
#    would change it (it skips comments, translation keys, the origin and copyright lines, and
#    lines marked `brand-ok:`), and nothing points people at upstream's website or chat as ours.
if left=$(python3 scripts/gs-rebrand.py --check); then ok "no string names upstream's product"; else bad "strings still name upstream's product: run scripts/gs-rebrand.py"; echo "$left" | head -20 | sed 's/^/        /'; fi
links=$(grep -rnE '"[^"]*(getartcraft\.com|discord\.gg/artcraft)[^"]*"' --include='*.rs' crates apps \
  | grep -vE '^[^:]+/(tests?|testkit|benches)/|^[^:]+/[a-z_]*tests?\.rs:' | grep -vE '^[^:]+:[0-9]+:\s*//' | grep -v 'brand-ok:' || true)
if [ -n "$links" ]; then bad "links to upstream's website or chat remain:"; echo "$links" | cut -c1-200 | sed 's/^/        /'; else ok "no link to upstream's website or chat"; fi

# 4. The updater cannot contact upstream: the desktop app never turns the start-up check on, and
#    the manual check is answered locally.
if grep -qE 'set_startup_update_check\(true\)' apps/wordcraft/src/main.rs; then bad "apps/wordcraft turns upstream's update check on at start"; else ok "start-up update check is off"; fi
if grep -q 'fn gradespace_check' crates/ui-egui/src/updates_ui.rs 2>/dev/null; then ok "manual update check is answered locally"; else bad "manual update check still asks upstream's servers"; fi

# The update dialog names its app, publisher and repository from UPDATE_APP; a field left out is
# lent by upstream's entry (developer "ArtCraft", repo storytold/wordcraft).
update_app=$(sed -n '/^pub const UPDATE_APP/,/^};/p' crates/ui-egui/src/lib.rs)
missing=""
for field in name repo developer bundle_id_override; do
  echo "$update_app" | grep -qE "^\s+$field:" || missing="$missing $field"
done
if [ -n "$update_app" ] && [ -z "$missing" ] && ! echo "$update_app" | grep -q 'storytold/'; then ok "update dialog names Gradespace Write, Gradespace Ltd and our repository"
else bad "UPDATE_APP in crates/ui-egui/src/lib.rs inherits upstream's${missing:- fields}"; fi

# 5. The Mac bundle is ours.
plist=packaging/macos/Info.plist.in
if grep -q '<string>Gradespace Write</string>' "$plist" && grep -q '<string>com.gradespace.write</string>' "$plist" && ! grep -q 'ai.storyteller' "$plist"; then
  ok "Mac bundle is named Gradespace Write (com.gradespace.write)"; else bad "$plist still carries upstream's name or bundle identifier"; fi

# 6. Settings live in our own folder, so this app never reads or writes an upstream install's.
if grep -q 'Application Support/Gradespace Write' crates/control-key/src/lib.rs; then ok "settings folder is Gradespace Write's own"; else bad "settings folder is still upstream's"; fi

# 7. The origin is stated, as upstream's terms ask.
if grep -rq 'based on WordCraft by the ArtCraft team' crates/ui-egui/src/brand.rs 2>/dev/null; then ok "origin is stated (based on WordCraft by the ArtCraft team)"; else bad "the statement of origin is missing"; fi

# 8. The other places people meet the name before the app opens.
if grep -q '^# Gradespace Write' README.md && ! grep -qE 'artcraft-logo|getartcraft\.com|discord\.gg' README.md; then ok "README presents Gradespace Write"; else bad "README.md still presents upstream's product"; fi
if grep -q '<title>Gradespace Write</title>' apps/wordcraft-web/index.html; then ok "browser page is titled Gradespace Write"; else bad "apps/wordcraft-web/index.html is still titled for upstream"; fi
if grep -q 'Contents/MacOS/Gradespace Write"' packaging/macos/package.sh && ! grep -q 'WordCraft\.app' packaging/macos/package.sh; then
  ok "signed Mac packaging uses the bundle's names"; else bad "packaging/macos/package.sh does not match Info.plist.in (the app it builds would not start)"; fi
# The shared library gives agents no default folder for a name that is not one plain word.
if grep -qE 'AGENT_APP_NAME: &str = "[A-Za-z0-9_-]+";' crates/ui-egui/src/agents.rs && grep -qE 'AGENT_FOLDER_NAME: &str = "[A-Za-z0-9_-]+";' crates/mcp/src/live.rs; then
  ok "agent folder name is one plain word"; else bad "the agent folder name has a space or symbol: agents get no default folder"; fi

# 9. Known and not yet done. These do not fail the check, because nothing is built from them
#    yet; each must be done before a build for that system is given to anyone.
todo() { echo "todo  $*"; }
if python3 scripts/gs-packaging.py --check >/dev/null 2>&1; then ok "Windows and Linux packaging carry our names, links, upgrade code and app id"; else bad "Windows or Linux packaging still has upstream names (run scripts/gs-packaging.py)"; fi
todo "Windows installer and Linux packages have never been built: no packaging tools on the Mac this was made on"
todo "files this app saves name the shared writer in their metadata (ODT, RTF, LaTeX): needs a hook in upstream's library"
todo "agent folder parent Documents/ArtCraft/Agents and the dictionaries folder are named by upstream's library"

# 10. What the running interface shows.
if [ "${GS_BRAND_SKIP_TESTS:-0}" != 1 ]; then
  if cargo test -q -p wordcraft-ui-egui --lib brand:: >"${TMPDIR:-/tmp}/gs-brand-test.log" 2>&1 && grep -qE 'test result: ok\. [1-9]' "${TMPDIR:-/tmp}/gs-brand-test.log"; then ok "interface text test passes"; else bad "interface text test fails or did not run (see /tmp/gs-brand-test.log)"; fi
fi

[ "$fail" = 0 ] && echo "brand check: clean" || echo "brand check: NOT clean"
exit "$fail"
