#!/usr/bin/env bash
# FP-065 battle 3: one demo battle on the public England-Argentina reconstruction (journal
# `eng-arg`, real team names, minute-precision goals at 55', 85' and 90+3') with four wallets of
# one operator and fixed picks, for the submission video. docs/battle/RUNBOOK.md, section 9a.
#
#   tools/battle/demo-eng-arg.sh devnet|localhost [--plan] [--no-fallback]
#
# It runs the Battle CLI (`tools/battle/battle.mjs`) and nothing else: `check`, the keeper's
# `create` and `run`, the joins and a top-up, two lanes of picks, the claims and, with ADMIN_KEY,
# `withdraw-fee`. Every command signs with the key FILE the environment names; the script never
# reads, prints or copies a key, and never prints an RPC URL. At most three CLI processes run at
# once (the keeper's `run` and two player commands: the cap of an own RPC, runbook section 7);
# on devnet it refuses to start without BATTLE_DEVNET_RPC_URL (the public RPC allows one process
# per IP). `--plan` prints the choreography and the expected result, and exits. `--no-fallback`
# unsets BATTLE_DEVNET_RPC_FALLBACK_URL for this run (master plan question 14).
#
# Environment (addresses are public; *_KEY are key file paths):
#   BATTLE_ID, MINT, UPGRADE_AUTHORITY, KEEPER_KEY, P1_KEY, P2_KEY, P3_KEY, P4_KEY  required
#   KEEPER        the keeper's address (default: solana-keygen pubkey "$KEEPER_KEY")
#   RPC, GENESIS  localhost only: the loopback RPC URL and its genesis hash
#   ADMIN_KEY     optional: the Config admin, for withdraw-fee after the match
#   RULES_HASH    default: sha256 of docs/submission/RULES.md in this checkout
#   ENTRY         ticket price in base units (default 1000000: one token of the 6-decimal mint)
#   JOIN_IN_S     seconds from now to the join deadline, the kickoff (default 600)
#   STATE         CLI state dir (default .local/battle-state/<mode>)
#   LOG_DIR       where every JSON line and progress event goes. Default on devnet, when the
#                 checkout sits next to `flashpoint-wt-archives/` (the Mac layout, AGENTS.md
#                 section 9): flashpoint-wt-archives/FP-065/battle-<BATTLE_ID>, whose MANIFEST.md
#                 gives `plan sweep` its retention; else .local/tmp/battle-demo/<BATTLE_ID>
#                 (a plan worktree's scratch, which `plan sweep` also cleans).
# A rerun with the same BATTLE_ID and LOG_DIR continues: it keeps the join deadline once a create
# was sent with it, and every CLI command is safe to rerun (runbook section 7).
set -euo pipefail
umask 077

usage() {
  echo "usage: tools/battle/demo-eng-arg.sh devnet|localhost [--plan] [--no-fallback]" >&2
  exit 2
}
MODE=${1:-}
[ $# -gt 0 ] && shift
PLAN_ONLY=0
NO_FALLBACK=0
for a in "$@"; do
  case $a in
    --plan) PLAN_ONLY=1 ;;
    --no-fallback) NO_FALLBACK=1 ;;
    *) usage ;;
  esac
done
case $MODE in devnet | localhost) ;; *) usage ;; esac
cd "$(dirname "$0")/../.."

JOURNAL=clients/ts/src/battle/journal/journals/eng-arg.json
BIRTHS=clients/ts/src/battle/journal/journals/eng-arg.births.json
MIN_PLAYERS=2
# Tickets: P1 joins with 7 and tops up to 9; the others join once.
JOIN_P1=7 TOPUP_P1=9 JOIN_P2=2 JOIN_P3=1 JOIN_P4=1
# Picks, WALLET:ROUND:OUTCOME, run one after another in each lane (a wallet stays in one lane:
# its state lock admits one command at a time). A round left out is the majority's pick.
LANE_A="P1:0:3 P4:1:1 P1:1:2 P4:2:1 P4:4:2 P4:6:2"
LANE_B="P3:0:1 P2:1:1 P2:2:2 P2:3:1 P2:4:2 P2:5:3"
PICK_WALL_S=900
# The lanes start this long before the kickoff (or at once if the joins end later): the last
# first-pick wait is then about LANE_LEAD_S + 360 s + the keeper's lateness, under PICK_WALL_S.
LANE_LEAD_S=240
# A `run` that ends before done or cancelled (RPC trouble, a signal) is started again this often.
RUN_TRIES=5

plan() {
  cat <<'EOF'
Battle 3 on eng-arg (England = 1, Argentina = 2; rule s1_h2: one life, a right second-half pick
that fewer than a third of the round's tickets chose gives a second life; a skipped round takes the
majority's pick). Rounds open at the kickoff plus the seconds below (births file schedule).

Round  Opens  Question                         Answer       P1 (9)  P2 (2)  P3 (1)  P4 (1)
0        0 s  first-half goal: 1, 2, 3 none     3 none       3       skip    1       skip
1      360 s  next goal: 1, 2, 3 none           1 (55')      2       1       out     1
2      450 s  next goal: 1, 2, 3 none           2 (85')      out     2       out     1
3      450 s  Argentina equalise: 1 yes, 2 no   1 yes        out     1       out     skip
4      630 s  next goal: 1, 2, 3 none           2 (90+3')    out     2       out     2
5      720 s  next goal: 1, 2, 3 none           3 none       out     3       out     skip
6      720 s  England equalise: 1 yes, 2 no     2 no         out     skip    out     2

Expected (per-player model, to be met on chain; 13 tickets at ENTRY, 7 counted rounds at 2%):
  round 0: P3 out (picked England); P2 and P4 skip, take the majority (P1's "none") and stay in.
  round 1: tally Argentina 9, England 3 of 12: England has fewer than a third, so P2 and P4,
           right, get a second life; P1, wrong with one life, is out.
  round 2: P4 picked England, wrong: back to one life, still in. P2 right.
  rounds 3-6: right picks or skips; nobody is out.
  survivors P2 (2 tickets) and P4 (1); pot 13 -> 11.285634 after fees 1.714366 (ENTRY = 1 token),
  prize 3.761878 per ticket: P2 7.523756, P4 3.761878; P1 and P3 have nothing to claim.
Lanes (each a chain of picks, one CLI process each):
  A: P1 r0, P4 r1, P1 r1, P4 r2, P4 r4, P4 r6
  B: P3 r0, P2 r1, P2 r2, P2 r3, P2 r4, P2 r5
Two windows hold a second pick sent after the first in its lane: round 1 (P1's, lane A) and
round 3 (P2's, lane B). If one misses its 60 s window, that wallet takes the majority's pick (round
1) or round 3 has no pick and does not count (6 counted rounds): the numbers above then change.
EOF
}
if [ "$PLAN_ONLY" = 1 ]; then
  plan
  exit 0
fi

need() {
  local v
  for v in "$@"; do
    if [ -z "${!v:-}" ]; then
      echo "demo: $v is not set" >&2
      exit 2
    fi
  done
}
need BATTLE_ID MINT UPGRADE_AUTHORITY KEEPER_KEY P1_KEY P2_KEY P3_KEY P4_KEY
for v in KEEPER_KEY P1_KEY P2_KEY P3_KEY P4_KEY ${ADMIN_KEY:+ADMIN_KEY}; do
  [ -f "${!v}" ] || { echo "demo: $v names no file" >&2; exit 2; }
done
ARCHIVE=
if [ "$MODE" = devnet ]; then
  EP=(--cluster devnet --upgrade-authority "$UPGRADE_AUTHORITY")
  # printenv sees exactly what the CLI gets; only the kind is printed (runbook section 7).
  if ! printenv BATTLE_DEVNET_RPC_URL | grep -q .; then
    echo "demo: BATTLE_DEVNET_RPC_URL is not exported here: the public RPC allows one CLI process per IP and this script runs three. Source rpc.env in this terminal first (set +xv first)." >&2
    exit 2
  fi
  [ "$NO_FALLBACK" = 1 ] && unset BATTLE_DEVNET_RPC_FALLBACK_URL
  if printenv BATTLE_DEVNET_RPC_FALLBACK_URL | grep -q .; then FALLBACK=on; else FALLBACK=off; fi
  if [ -z "${LOG_DIR:-}" ] && [ -d ../flashpoint-wt-archives ]; then
    ARCHIVE=$(cd ../flashpoint-wt-archives && pwd)/FP-065
    LOG_DIR=$ARCHIVE/battle-$BATTLE_ID
  fi
else
  need RPC GENESIS
  EP=(--rpc "$RPC" --genesis "$GENESIS" --upgrade-authority "$UPGRADE_AUTHORITY")
  FALLBACK=n/a
fi
LOG_DIR=${LOG_DIR:-.local/tmp/battle-demo/$BATTLE_ID}
STATE=${STATE:-.local/battle-state/$MODE}
ENTRY=${ENTRY:-1000000}
JOIN_IN_S=${JOIN_IN_S:-600}
KEEPER=${KEEPER:-$(solana-keygen pubkey "$KEEPER_KEY")}
if [ -z "${RULES_HASH:-}" ]; then
  RULES_HASH=$(node -e 'const c=require("node:crypto"),f=require("node:fs");process.stdout.write(c.createHash("sha256").update(f.readFileSync("docs/submission/RULES.md")).digest("hex"))')
fi
mkdir -p "$STATE" "$LOG_DIR"
chmod 700 "$STATE" "$LOG_DIR"
if [ -n "$ARCHIVE" ] && [ ! -e "$ARCHIVE/MANIFEST.md" ]; then
  cat >"$ARCHIVE/MANIFEST.md" <<'EOF'
# FP-065: Battle CLI logs of the demo battles on devnet (battle 3 and its trial)

Keep until: 2027-01-31

Written by tools/battle/demo-eng-arg.sh: one folder per battle id with every JSON line and
progress event of its CLI commands. No key, key path or RPC URL; transaction signatures are public
on devnet but stay out of Git (the secret scan's base58 rule). The report in Git carries aggregates
only: reports/battle/devnet-runs.md. `scripts/plan sweep` removes this entry after the date above.
EOF
fi

T0=$(date +%s)
say() { printf '[%s +%4ss] %s\n' "$(date -u +%H:%M:%S)" "$(($(date +%s) - T0))" "$*"; }
shown() { case $1 in "$HOME"/*) printf '~%s' "${1#"$HOME"}" ;; *) printf '%s' "$1" ;; esac; }
cli() { node tools/battle/battle.mjs "$@"; }
# One CLI command named NAME: its one JSON line (stdout) goes to LOG_DIR/NAME.out and is appended
# to NAME.jsonl; stderr (progress events, or an early `battle refused:` line) to NAME.progress.
# A command that refused before its first network call prints no JSON line: NAME.out stays empty.
clirun() {
  local name=$1
  shift
  cli "$@" >"$LOG_DIR/$name.out" 2>>"$LOG_DIR/$name.progress" || true
  cat "$LOG_DIR/$name.out" >>"$LOG_DIR/$name.jsonl"
}
# The first "outcome" and "detail" of a JSON line are the command's own (runbook section 7).
outcome_of() { grep -o '"outcome":"[a-z_-]*"' "$LOG_DIR/$1.out" 2>/dev/null | head -n 1 | cut -d'"' -f4 || true; }
detail_of() {
  if [ -s "$LOG_DIR/$1.out" ]; then
    grep -o '"detail":"[^"]*"' "$LOG_DIR/$1.out" | head -n 1 | cut -d'"' -f4 || true
  else
    grep '^battle refused' "$LOG_DIR/$1.progress" 2>/dev/null | tail -n 1 || true
  fi
}
category_of() { grep -o '"category":"[a-z-]*"' "$LOG_DIR/$1.out" 2>/dev/null | head -n 1 | cut -d'"' -f4 || true; }
# Whether NAME's command is worth a rerun: it ended without an answer (stopped, no line), on RPC
# trouble (refused rpc or stalled), or with a packet that can still land. A refusal by the program
# or the chain state is final.
rerun_worth() {
  case "$(outcome_of "$1")/$(category_of "$1")" in
    refused/rpc | refused/stalled) return 0 ;;
    refused/*) grep -q '"in_flight":true' "$LOG_DIR/$1.out" ;;
    *) return 0 ;;
  esac
}
key_of() { local v="${1}_KEY"; printf '%s' "${!v}"; }

COMMON=(--mint "$MINT" --state "$STATE" --battle-id "$BATTLE_ID")
PLAYER=(--keeper "$KEEPER")

say "battle 3 demo: mode $MODE, battle id $BATTLE_ID, fallback RPC $FALLBACK, rules hash $RULES_HASH"
say "entry $ENTRY base units per ticket, join window $JOIN_IN_S s, keeper $KEEPER, logs $(shown "$LOG_DIR")"
[ "$ENTRY" = 1000000 ] || say "note: ENTRY is not 1000000; the expected numbers of --plan assume one token per ticket"

clirun check check --journal "$JOURNAL" --births "$BIRTHS"
if [ "$(outcome_of check)" != ok ]; then
  say "journal check: $(outcome_of check) $(detail_of check); stop"
  exit 1
fi
say "journal check: ok"

# A rerun keeps the saved deadline once a create was sent with it (created, exists, or a packet
# still in flight, which only the same parameters may resend), or while it leaves the joins and the
# lanes' lead time (300 s). Else a fresh one: the CLI refuses a create with other parameters while
# an earlier packet can still land, so a fresh deadline never makes a second battle.
SAVED=$(cat "$LOG_DIR/join_deadline" 2>/dev/null || true)
if [ -n "$SAVED" ] && { grep -q '"outcome":"\(created\|exists\)"' "$LOG_DIR/create.jsonl" 2>/dev/null ||
  grep -q '"in_flight":true' "$LOG_DIR/create.out" 2>/dev/null || [ "$SAVED" -gt $((T0 + 300)) ]; }; then
  JOIN_DEADLINE=$SAVED
  say "rerun: keeping the join deadline $JOIN_DEADLINE"
else
  JOIN_DEADLINE=$((T0 + JOIN_IN_S))
  echo "$JOIN_DEADLINE" >"$LOG_DIR/join_deadline"
fi

clirun create create "${EP[@]}" --keypair "$KEEPER_KEY" "${COMMON[@]}" --journal "$JOURNAL" \
  --births "$BIRTHS" --entry-amount "$ENTRY" --min-players "$MIN_PLAYERS" \
  --join-deadline "$JOIN_DEADLINE" --rules-hash "$RULES_HASH"
C=$(outcome_of create)
BATTLE=$(grep -o '"battle":"[1-9A-HJ-NP-Za-km-z]*"' "$LOG_DIR/create.out" | head -n 1 | cut -d'"' -f4 || true)
case $C in
  created | exists) say "create: $C, battle account $BATTLE, kickoff (join deadline) $JOIN_DEADLINE" ;;
  *) say "create: ${C:-no line} $(detail_of create); stop (rerun this script)"; exit 1 ;;
esac

PIDS=""
stop_all() {
  local p
  for p in $PIDS; do kill -TERM "$p" 2>/dev/null || true; done
}
trap 'say "signal: stopping every command (each prints its line); rerun this script to continue"; stop_all; wait; exit 130' INT TERM

# The keeper: waits for the kickoff, starts, opens, closes and resolves the rounds, finalizes. A run
# that refused or died without a line is started again (runbook section 9: a stopped run continues
# when rerun); one that stopped on a signal is not, so Ctrl-C leaves no keeper behind. On TERM the
# running one stops and its JSON line is kept.
keeper() {
  local i r child=''
  trap 'if [ -n "$child" ]; then kill -TERM "$child" 2>/dev/null || true; wait "$child" 2>/dev/null || true; cat "$LOG_DIR/run.out" >>"$LOG_DIR/run.jsonl"; fi; exit 130' TERM
  for i in $(seq 1 "$RUN_TRIES"); do
    cli run "${EP[@]}" --keypair "$KEEPER_KEY" "${COMMON[@]}" --journal "$JOURNAL" \
      --births "$BIRTHS" --progress >"$LOG_DIR/run.out" 2>>"$LOG_DIR/run.progress" &
    child=$!
    wait "$child" || true
    cat "$LOG_DIR/run.out" >>"$LOG_DIR/run.jsonl"
    child=''
    r=$(outcome_of run)
    case $r in done | cancelled | stopped) return 0 ;; esac
    say "keeper run: ${r:-no line} $(detail_of run) (try $i of $RUN_TRIES)"
    [ "$i" -lt "$RUN_TRIES" ] && sleep 5
  done
  return 1
}
touch "$LOG_DIR/run.progress"
FEED_FROM=$(wc -l <"$LOG_DIR/run.progress")
keeper &
RUN_PID=$!
PIDS="$PIDS $RUN_PID"
say "keeper run started"

# A compact live view of the keeper, from this run's lines on: its RPC checks, each transaction it
# sends (with its lateness against the plan) and each round that opens for picks.
feed() {
  local n=$((FEED_FROM + 0)) line ev op late up=1
  while [ "$up" = 1 ]; do
    kill -0 "$RUN_PID" 2>/dev/null || up=0 # one last read after the keeper ends
    while IFS= read -r line; do
      n=$((n + 1))
      case $line in
        *'"event":"opened"'*)
          if [[ $line =~ \"round\":([0-9]+) ]]; then say "keeper: round ${BASH_REMATCH[1]} is open for picks"; fi ;;
        *'"event":"sent"'* | *'"event":"resent"'* | *'"event":"expired"'*)
          if [[ $line =~ \"event\":\"([a-z]+)\",\"op\":\"([^\"]+)\" ]]; then
            ev=${BASH_REMATCH[1]} op=${BASH_REMATCH[2]} late=
            if [[ $line =~ \"late_s\":\"([0-9]+)\" ]]; then late=" (${BASH_REMATCH[1]} s late)"; fi
            say "keeper: $ev $op$late"
          fi ;;
        # These name the RPC's kind and check, never its URL (runbook section 7).
        *'"event":"rpc"'* | *'"event":"rpc_check"'* | *'"event":"rpc_switch"'*) say "keeper: $line" ;;
      esac
    done < <(tail -n +$((n + 1)) "$LOG_DIR/run.progress" 2>/dev/null)
    [ "$up" = 0 ] || sleep 1
  done
}
feed &
FEED_PID=$!

# Player commands: up to three tries while the clock is before RETRY_UNTIL and the last try is
# worth a rerun (rerun_worth); a rerun resends the same packet or reports already.
player() {
  local name=$1 wallet=$2 ok=$3
  shift 3
  local i o c
  for i in 1 2 3; do
    clirun "$name" "$@" "${EP[@]}" --keypair "$(key_of "$wallet")" "${COMMON[@]}" "${PLAYER[@]}"
    o=$(outcome_of "$name") c=$(category_of "$name")
    case " $ok " in *" $o "*) say "$name: $o"; return 0 ;; esac
    say "$name: ${o:-no line} ${c:+$c: }$(detail_of "$name") (try $i of 3)"
    rerun_worth "$name" && [ "$(date +%s)" -lt "$RETRY_UNTIL" ] || return 1
  done
  return 1
}
RETRY_UNTIL=$((JOIN_DEADLINE - 30))
player join-P1 P1 "joined already" join --tickets "$JOIN_P1" || true
player topup-P1 P1 "confirmed already" top-up --to "$TOPUP_P1" || true
player join-P2 P2 "joined already" join --tickets "$JOIN_P2" || true
player join-P3 P3 "joined already" join --tickets "$JOIN_P3" || true
player join-P4 P4 "joined already" join --tickets "$JOIN_P4" || true

WAIT=$((JOIN_DEADLINE - LANE_LEAD_S - $(date +%s)))
if [ "$WAIT" -gt 0 ]; then
  say "joins done; the pick lanes start in $WAIT s ($LANE_LEAD_S s before the kickoff)"
  sleep "$WAIT"
fi

# One lane: its picks one after another; each waits (signing nothing) until its round opens. A
# pick refused on RPC trouble or left in flight gets one rerun (it resends the same packet); one
# that only reached its wall bound does not, its round is over. On TERM the running pick stops and
# its JSON line is kept.
lane() {
  local tag=$1 spec wallet round out child='' o c try
  shift
  trap 'if [ -n "$child" ]; then kill -TERM "$child" 2>/dev/null || true; wait "$child" 2>/dev/null || true; cat "$LOG_DIR/lane-$tag.out" >>"$LOG_DIR/lane-$tag.jsonl"; fi; exit 130' TERM
  for spec in "$@"; do
    IFS=: read -r wallet round out <<<"$spec"
    for try in 1 2; do
      cli pick "${EP[@]}" --keypair "$(key_of "$wallet")" "${COMMON[@]}" "${PLAYER[@]}" \
        --round "$round" --outcome "$out" --max-wall-s "$PICK_WALL_S" --progress \
        >"$LOG_DIR/lane-$tag.out" 2>>"$LOG_DIR/lane-$tag.progress" &
      child=$!
      wait "$child" || true
      cat "$LOG_DIR/lane-$tag.out" >>"$LOG_DIR/lane-$tag.jsonl"
      child=''
      o=$(outcome_of "lane-$tag") c=$(category_of "lane-$tag")
      say "lane $tag: $wallet round $round outcome $out: ${o:-no line} ${c:+$c: }$(detail_of "lane-$tag")"
      [ "$o" = refused ] && rerun_worth "lane-$tag" && [ "$try" = 1 ] || break
    done
  done
}
# shellcheck disable=SC2086 # the lane specs are words on purpose
lane A $LANE_A &
LANE_A_PID=$!
# shellcheck disable=SC2086
lane B $LANE_B &
LANE_B_PID=$!
PIDS="$PIDS $LANE_A_PID $LANE_B_PID"
say "pick lanes started: A ($LANE_A), B ($LANE_B)"

RUN_RC=0
wait "$RUN_PID" || RUN_RC=$?
wait "$FEED_PID" 2>/dev/null || true # it ends by itself right after the keeper
R=$(outcome_of run)
say "keeper run: ${R:-no line} $(detail_of run)"
if [ "$R" != "done" ] && [ "$R" != "cancelled" ]; then
  # The match cannot go on without the keeper: waiting picks would only wait out their bound.
  say "the keeper ended ${R:-without a line} (exit $RUN_RC; it restarts a refused run up to $RUN_TRIES times): stopping the pick lanes; rerun this script with the same BATTLE_ID to continue"
  kill -TERM "$LANE_A_PID" "$LANE_B_PID" 2>/dev/null || true
  wait
  exit 1
fi
# After the end every waiting pick is refused at once (NotLive), so the lanes end now.
wait "$LANE_A_PID" "$LANE_B_PID" || true

RETRY_UNTIL=$(($(date +%s) + 300))
if [ "$R" = "done" ]; then
  for w in P1 P2 P3 P4; do player "claim-$w" "$w" "confirmed already" claim || true; done
  if [ -n "${ADMIN_KEY:-}" ]; then
    clirun fee withdraw-fee "${EP[@]}" --keypair "$ADMIN_KEY" "${COMMON[@]}"
    say "withdraw-fee: $(outcome_of fee) $(detail_of fee)"
  fi
else
  for w in P1 P2 P3 P4; do player "refund-$w" "$w" "confirmed already" refund || true; done
fi
say "battle account $BATTLE; every JSON line is in $(shown "$LOG_DIR")"
