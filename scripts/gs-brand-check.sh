#!/usr/bin/env bash
# Checks that this fork presents itself as Gradespace Video, not as upstream's product.
#
# Upstream's brand terms (docs/brand/LICENSE-brand.txt) require forks to remove the ArtCraft and
# FilmCraft names and logos from what users see, and allow the plain statement of origin
# "based on FilmCraft by the ArtCraft team". This script checks the parts a grep can see; the
# tests `brand::` (run here too unless GS_BRAND_SKIP_TESTS=1) check the text the running
# interface shows and that the theme file is valid.
#
# Not checked, on purpose: crate, binary and file names (filmcraft-*), comments, developer docs,
# the translation catalogues' keys (renamed when shown) and the Nightly channel's scripts (this
# fork ships no Nightly). Renaming them would make every upstream release a conflict.
#
#   scripts/gs-brand-check.sh        exit 0 = clean, 1 = something still carries upstream's brand
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
fail=0
bad() { echo "FAIL  $*"; fail=1; }
ok() { echo "ok    $*"; }

# 1. Upstream's logo files are gone, and nothing builds them in.
if compgen -G "docs/brand/artcraft-*" >/dev/null; then bad "upstream logo files remain in docs/brand/"; else ok "no upstream logo files"; fi
if git grep -qE 'docs/brand/artcraft' -- '*.rs' '*.html' '*.md' ':!ATTRIBUTION.md'; then bad "something still refers to upstream's logo files"; else ok "nothing refers to upstream's logo files"; fi

# 2. The app icon is ours.
if grep -q "Gradespace Video" assets/app-icon/filmcraft.svg && cmp -s assets/app-icon/filmcraft.svg assets/app-icon/hicolor/scalable/apps/com.gradespace.video.svg; then
  ok "app icon is the Gradespace Video icon"; else bad "assets/app-icon/filmcraft.svg is not the Gradespace Video icon (run scripts/gs-icons.py)"; fi

# 3. No string in the sources still carries upstream's product names where our renaming tool
#    would change it, and nothing points people at upstream's website or chat.
if left=$(python3 scripts/gs-rebrand.py --check); then ok "no string names upstream's product"; else bad "strings still name upstream's product: run scripts/gs-rebrand.py"; echo "$left" | head -20 | sed 's/^/        /'; fi
links=$(git grep -nE '"[^"]*(getartcraft\.com|discord\.gg/artcraft)[^"]*"' -- '*.rs' '*.html' '*.yml' \
  | grep -vE '^[^:]+/(tests?|testkit|benches)/|^[^:]+/[a-z_]*tests?\.rs:' | grep -vE '^[^:]+:[0-9]+:\s*//' | grep -v 'brand-ok:' || true)
if [ -n "$links" ]; then bad "links to upstream's website or chat remain:"; echo "$links" | cut -c1-200 | sed 's/^/        /'; else ok "no link to upstream's website or chat"; fi
if grep -q 'pub const COMMUNITY_CHAT: bool = false;' crates/ui-egui/src/brand.rs && ! grep -q '"help\.discord"' crates/ui-egui/src/menus.rs crates/ui-egui/src/header.rs apps/filmcraft/src/native_menu.rs \
  && ! grep -qE 'ALL: .*help\.(discord|website|appPage)' crates/ui-egui/src/links.rs; then
  ok "no community chat button or menu item"; else bad "upstream's Discord or website is still offered"; fi

# 4. The updater cannot contact upstream: the desktop app never turns the start-up check on, and
#    every check is answered locally.
if grep -qE 'set_startup_update_check\((true|session_notice[^)]*\)|!is_nightly\(\))\)' apps/filmcraft/src/main.rs; then bad "apps/filmcraft turns upstream's update check on at start"; else ok "start-up update check is off"; fi
if grep -q 'pub fn gradespace_check' crates/ui-egui/src/updates_ui.rs && grep -q 'disabled: true' crates/ui-egui/src/updates_ui.rs && grep -q 'repo: "thegradespace/video"' crates/ui-egui/src/lib.rs; then
  ok "update checks are answered locally"; else bad "update checks still ask upstream's servers"; fi

# 5. The Mac bundle is ours, and the packaging scripts build the bundle the plist describes.
plist=packaging/macos/Info.plist.in
if grep -q '<string>Gradespace Video</string>' "$plist" && grep -q '<string>com.gradespace.video</string>' "$plist" && ! grep -q 'ai.storyteller' "$plist" && ! grep -q '<string>FilmCraft' "$plist"; then
  ok "Mac bundle is named Gradespace Video (com.gradespace.video)"; else bad "$plist still carries upstream's name or id"; fi
for f in packaging/macos/package.sh scripts/gs-mac-app.sh; do
  if grep -q 'Contents/MacOS/Gradespace Video"' "$f" && grep -q 'GradespaceVideo.icns' "$f" && ! grep -q 'FilmCraft\.app' "$f"; then
    ok "$f uses the bundle's names"; else bad "$f does not match Info.plist.in (the app it builds would not start)"; fi
done

# 6. Settings live in our own folder; the old one is only read from.
if grep -q 'pub const DATA_FOLDER: &str = "Gradespace Video";' crates/engine/src/autosave.rs && grep -q 'fn adopt_upstream_data' crates/engine/src/autosave.rs && grep -q 'adopt_upstream_data' apps/filmcraft/src/main.rs; then
  ok "data folder is Gradespace Video's own, and the old one is copied, not moved"; else bad "data folder is still upstream's"; fi

# 7. The origin is stated, as upstream's terms ask, and the copyright notices are kept.
if grep -q 'based on FilmCraft by the ArtCraft team' crates/ui-egui/src/brand.rs README.md && grep -q 'ArtCraft Team and the FilmCraft contributors' LICENSE-MIT && grep -q 'ArtCraft Team and the FilmCraft contributors' NOTICE; then
  ok "origin is stated and upstream's copyright kept"; else bad "the statement of origin or upstream's copyright notice is missing"; fi

# 8. The other places people meet the name before the app opens.
if grep -q '^# Gradespace Video' README.md && ! grep -qE 'artcraft-logo|getartcraft\.com|discord\.gg' README.md; then ok "README presents Gradespace Video"; else bad "README.md still presents upstream's product"; fi
if grep -q '<title>Gradespace Video</title>' apps/filmcraft-web/web/index.html; then ok "browser page is titled Gradespace Video"; else bad "apps/filmcraft-web/web/index.html is still titled for upstream"; fi
if ! grep -hE '^description' apps/*/Cargo.toml | grep -qE 'FilmCraft|ArtCraft'; then ok "the programs describe Gradespace Video"; else bad "an app's Cargo.toml description still names upstream's product"; fi
if grep -q '"CompanyName", "Gradespace Ltd"' apps/filmcraft/build.rs; then ok "Windows program names Gradespace Ltd"; else bad "Windows version resource still names upstream's company"; fi
if grep -q 'SERVER_NAME: &str = "gradespace-video"' crates/automation/src/server.rs; then ok "agent (MCP) server is named gradespace-video"; else bad "the MCP server still carries upstream's name"; fi

# 9. Windows and Linux packaging.
if python3 scripts/gs-packaging.py --check >/dev/null 2>&1; then ok "Windows and Linux packaging carry our names, links, upgrade code and app id"; else bad "Windows or Linux packaging still has upstream names (run scripts/gs-packaging.py)"; fi

# 10. Upstream's GitHub automation does not run in our repository. Ours are named gs-*.
if git ls-files -co --exclude-standard .github/workflows | grep -qv "/gs-" || [ -e .github/dependabot.yml ]; then bad "upstream's GitHub workflows or dependabot config are back (git rm them)"; else ok "no upstream GitHub workflows"; fi

# 11. No sparkle or magic-wand icons (Gradespace's rule).
if git grep -nE 'Icon::(Sparkles?|Wand[A-Za-z]*)|"(sparkles|sparkle|wand_sparkles|wand-sparkles|wand)"|✨|✦|✧' -- '*.rs' '*.svg' '*.html' ':!crates/engine/src/graphic_templates/tests.rs' | grep -q .; then
  bad "a sparkle or magic-wand icon is used"; else ok "no sparkle or magic-wand icons"; fi

# 12. The theme file parses as JSON (the test below checks it is a valid theme).
if python3 -c 'import json,sys; json.load(open(sys.argv[1]))' crates/ui-egui/src/gradespace-theme.json 2>/dev/null; then ok "theme file is JSON"; else bad "crates/ui-egui/src/gradespace-theme.json does not parse"; fi

# 13. What the running interface shows.
if [ "${GS_BRAND_SKIP_TESTS:-0}" != 1 ]; then
  log="${TMPDIR:-/tmp}/gs-brand-test.log"
  if cargo test -q -p filmcraft-ui-egui --lib brand:: >"$log" 2>&1 && grep -qE 'test result: ok\. [1-9]' "$log"; then ok "interface text and theme tests pass"; else bad "interface text tests fail or did not run (see $log)"; fi
fi

[ "$fail" = 0 ] && echo "brand check: clean" || echo "brand check: NOT clean"
exit "$fail"
