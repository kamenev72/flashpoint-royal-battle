#!/usr/bin/env bash
# Rebuild the public Battle page (https://ffflash.trade/battle/) into site/battle/ from the repository
# (FP-066 step 6). The page lists the battles played on Solana devnet, reads one live with
# ?battle=<address> (read only, no wallet) and runs the MODEL match with ?model.
#
# Run from anywhere inside the worktree:  site/build-battle.sh
# It installs the locked npm tree (npm ci), builds the SDK dist (the web-battle prereqs in
# docs/operations/CHECKS.md), builds apps/web/vite.battle.config.ts with base /battle/ into $TMPDIR,
# then replaces
#   site/battle/index.html         with the build's battle.html,
#   site/battle/assets/            with the build's assets (all of them battle-*),
#   site/battle/journals/          with the match journals the page bundles, byte for byte, so anyone
#                                  can compare their sha256 with a battle's match_id,
#   site/battle/SOURCE.sha256.txt  source tree ids and sha256 of every generated file.
# Fonts and brand images the page loads (/fonts, /brand) stay at the site root and are not copied: the
# script fails if site/ lacks one or holds a different file. The same source tree gives byte-identical
# output. Nothing here deploys: the operator deploys site/ (Vercel).
set -euo pipefail

repo=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
cd "$repo"
# shellcheck disable=SC1091
source scripts/env.sh >/dev/null

npm ci --no-audit --fund=false --no-update-notifier >/dev/null
npm --workspace clients/ts exec -- tsc -p tsconfig.test.json

out="$TMPDIR/fp066-battle-build"
trap 'rm -rf "$out"' EXIT
rm -rf "$out"
FP_BATTLE_OUT="$out" FP_BATTLE_BASE=/battle/ npm --workspace apps/web exec -- vite build --config vite.battle.config.ts --logLevel warn

entry="$out/battle.html"
[ -f "$entry" ] || { echo "build-battle: $entry missing" >&2; exit 1; }
for f in "$out"/*; do
  case "$(basename "$f")" in battle.html|assets) ;; *) echo "build-battle: unexpected output $f" >&2; exit 1;; esac
done
for f in "$out"/assets/*; do
  case "$(basename "$f")" in battle-*.js|battle-*.css) ;; *) echo "build-battle: unexpected asset $f" >&2; exit 1;; esac
done
grep -q '"/battle/assets/battle-' "$entry" || { echo "build-battle: $entry does not load /battle/assets/" >&2; exit 1; }
if grep -qE '/battle/(fonts|brand)/' "$entry" "$out"/assets/*; then
  echo "build-battle: /fonts and /brand must stay at the site root" >&2; exit 1
fi

# Public files the page references must already be in site/ and equal the app's public/ copy.
for ref in $(grep -ohE '/(fonts|brand)/[A-Za-z0-9._-]+\.(woff2|png)' "$entry" "$out"/assets/* | sort -u); do
  cmp -s "apps/web/public$ref" "site$ref" || { echo "build-battle: site$ref missing or differs from apps/web/public$ref" >&2; exit 1; }
done
# brand-mark.tsx builds /brand/flashpoint-f-${tone}.png; the grep above cannot see those names.
for tone in ink lava; do
  cmp -s "apps/web/public/brand/flashpoint-f-$tone.png" "site/brand/flashpoint-f-$tone.png" || { echo "build-battle: site/brand/flashpoint-f-$tone.png differs" >&2; exit 1; }
done

rm -rf site/battle/assets site/battle/journals
mkdir -p site/battle/assets site/battle/journals
cp "$out"/assets/battle-* site/battle/assets/
cp "$entry" site/battle/index.html
# The journals src/battle/journals.ts bundles (KNOWN_JOURNALS), published as the same bytes.
cp clients/ts/src/battle/journal/journals/fp039.json clients/ts/src/battle/journal/journals/eng-arg.json \
  tools/battle/journals/fp065-localhost.json site/battle/journals/

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
{
  echo "# site/build-battle.sh output. source = tree ids of the page's own sources: the durable record"
  echo "# (site/tests/verify-battle.mjs compares them with HEAD; they survive plan ship's squash). commit ="
  echo "# HEAD at build time, usually a plan-branch commit that is not on main after the squash; dirty when"
  echo "# anything the bundle can compile in (apps/web, clients/ts, tools/battle/journals, package-lock.json)"
  echo "# was uncommitted."
  # Captured whole, not through head: under pipefail a closed pipe would kill git (SIGPIPE) and the script.
  dirty=$(git status --porcelain -- apps/web clients/ts tools/battle/journals package-lock.json)
  echo "commit $(git rev-parse HEAD)${dirty:+ dirty}"
  for p in apps/web/src/battle apps/web/src/components apps/web/src/styles apps/web/src/display apps/web/src/copy.ts \
    apps/web/battle.html apps/web/vite.battle.config.ts clients/ts/src/battle/journal clients/ts/src/battle/chain/generated \
    clients/ts/src/config.ts clients/ts/src/amounts.ts tools/battle/journals package-lock.json; do
    dirty=$(git status --porcelain -- "$p")
    echo "source $p $(git rev-parse "HEAD:$p")${dirty:+ dirty}"
  done
  (cd site && sha256 battle/index.html battle/assets/* battle/journals/*)
} > site/battle/SOURCE.sha256.txt

cat site/battle/SOURCE.sha256.txt
