#!/usr/bin/env bash
# Rebuild the public MODEL demo (https://ffflash.trade/demo/) into site/ from the repository (FP-062).
#
# Run from anywhere inside the worktree:  site/build-demo.sh
# It installs the locked npm tree (npm ci), builds the SDK dist (the web-demo prereqs in
# docs/operations/CHECKS.md), builds apps/web/vite.demo.config.ts into $TMPDIR, then replaces
#   site/assets/fp039-match-*      with the build's assets (all of them must be fp039-match-*),
#   site/demo/app.html             with the build's HTML plus the public wrapper behaviour:
#                                  title/description, robots noindex, redirect to /demo/ when the
#                                  page is opened outside the /demo/ iframe,
#   site/demo/SOURCE.sha256.txt    source tree ids and sha256 of every generated file.
# Fonts and brand images the bundle loads (/fonts, /brand) are not copied: the script fails if
# site/ lacks one or holds a different file. The same source tree gives byte-identical output.
set -euo pipefail

repo=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
cd "$repo"
# shellcheck disable=SC1091
source scripts/env.sh >/dev/null

npm ci --no-audit --fund=false --no-update-notifier >/dev/null
npm --workspace clients/ts exec -- tsc -p tsconfig.test.json

out="$TMPDIR/fp062-demo-build"
rm -rf "$out"
FP_DEMO_OUT="$out" npm --workspace apps/web exec -- vite build --config vite.demo.config.ts --logLevel warn

entry="$out/e2e/fixtures/fp039-match.html"
[ -f "$entry" ] || { echo "build-demo: $entry missing" >&2; exit 1; }
for f in "$out"/assets/*; do
  case "$(basename "$f")" in fp039-match-*.js|fp039-match-*.css) ;; *) echo "build-demo: unexpected asset $f" >&2; exit 1;; esac
done

# Public files the bundle references must already be in site/ and equal the app's public/ copy.
for ref in $(grep -ohE '/(fonts|brand)/[A-Za-z0-9._-]+\.(woff2|png)' "$entry" "$out"/assets/* | sort -u); do
  cmp -s "$out$ref" "site$ref" || { echo "build-demo: site$ref missing or differs from apps/web/public$ref" >&2; exit 1; }
done
# brand-mark.tsx builds /brand/flashpoint-f-${tone}.png; the grep above cannot see those names.
for tone in ink lava; do
  cmp -s "$out/brand/flashpoint-f-$tone.png" "site/brand/flashpoint-f-$tone.png" || { echo "build-demo: site/brand/flashpoint-f-$tone.png differs" >&2; exit 1; }
done

rm -f site/assets/fp039-match-*
cp "$out"/assets/fp039-match-* site/assets/

python3 -I - "$entry" site/demo/app.html <<'PY'
import sys
src, dst = sys.argv[1], sys.argv[2]
html = open(src, encoding='utf-8').read()
swaps = [
    ('<title>Flashpoint · England vs Argentina · MODEL preview</title>',
     '<title>Flashpoint demo · England vs Argentina (scripted)</title>'),
    ('<meta name="description" content="Local MODEL preview of a scripted match and order flow. TEST USDC; no funds move.">',
     '<meta name="description" content="Flashpoint demo: a scripted match with invented events, test USDC and a simulated wallet. No real money moves.">\n'
     '<meta name="robots" content="noindex">\n'
     '<script>if(window.top===window.self)location.replace("/demo/");</script>'),
]
for old, new in swaps:
    if html.count(old) != 1:
        sys.exit(f'build-demo: expected exactly one {old!r} in {src}')
    html = html.replace(old, new)
open(dst, 'w', encoding='utf-8', newline='\n').write(html)
PY

{
  echo "# site/build-demo.sh output; source = git tree ids at build time (dirty = uncommitted changes)"
  for p in apps/web clients/ts package-lock.json; do
    dirty=$(git status --porcelain -- "$p" | head -c1)
    echo "source $p $(git rev-parse "HEAD:$p")${dirty:+ dirty}"
  done
  (cd site && sha256sum demo/app.html assets/fp039-match-*)
} > site/demo/SOURCE.sha256.txt

rm -rf "$out"
cat site/demo/SOURCE.sha256.txt
