#!/usr/bin/env python3
"""Parity vectors for the late-buyer bonus (FP-064, rule 1) from the integer reference.

The functions below are copied from the round-5 integer reference
`research/finish_bonus_2026_10_26/work/g_live_windows/onchain_ref.py`
(branch claude/project-thread-p0988i, commit 18c6dff, sha256 b220257a9b1331b5909ab0996994da67d7e7dc1e40cb5fc213665b383b3d4cf5),
which was checked against the float rule and reviewed twice. Only the hold changes: the program counts
it from the on-chain pause, `since + 195 < open_secs at the pause`, which equals the reference's
`since + 180 < answer` when the pause lands 15 s after the answer (plan FP-064, Decisions).

The markets are synthetic (no match data): mixed profitable and under-gross winning buys and forced
edge cases. `since` is already open time (a running counter), so pauses are not modelled here; the
open-time clock has its own tests. Output is a plain text file the Rust tests in `src/bonus/tests.rs`
replay batch by batch. Every number is SIMULATED.

usage: python3 -I programs/market/fixtures/gen_bonus_vectors.py > programs/market/fixtures/bonus_parity.txt
"""
from __future__ import annotations

import hashlib
import random
import struct

ONE = 1 << 64
TAX_Q = ONE // 5
CAP_Q = ONE
HOLD_S = 195
CRANK_BATCH = 27
SEED = 20261110
MARKETS = 200


def ceil_div(a, b):
    return -((-a) // b)


def pack(rec):
    o, since, shares, gross = rec
    return struct.pack("<BI", o, since) + shares.to_bytes(16, "little") + struct.pack("<Q", gross)


def chain_step(h, rec):
    return hashlib.sha256(h + pack(rec)).digest()


def give_of(prof, since, lam):
    return prof * min(CAP_Q, lam * since) >> 64


def classify(rec, w, R, S, ans):
    o, since, shares, gross = rec
    if o != w:
        return 0, None, False
    base = R * shares // S
    prof = base - gross
    return base, prof, prof > 0 and since + HOLD_S < ans


def crank(records, chain_end, count, w, R, S, ans, lam):
    lam = min(max(0, lam), CAP_Q)
    lam_hi = lam + max(1, lam >> 24)
    h, n = b"\0" * 32, 0
    P = N = G = G_hi = capmax = 0
    for rec in records:
        h, n = chain_step(h, rec), n + 1
        if n > count:
            raise ValueError("too_many")
        _, prof, el = classify(rec, w, R, S, ans)
        if prof is None:
            continue
        if prof > 0:
            P += prof
            if el:
                G += give_of(prof, rec[1], lam)
                G_hi += give_of(prof, rec[1], lam_hi)
                capmax += give_of(prof, rec[1], CAP_Q)
        elif prof < 0:
            N += -prof
    sums = (P, N, G, G_hi, capmax)
    if h != chain_end or n != count:
        raise ValueError("chain")
    if P == 0:
        return sums, dict(tau=0, k=0, lam=0)
    rate = min(ONE, max(TAX_Q, ceil_div(N * ONE, P)))
    pot = rate * P >> 64
    k = min(ONE, pot * ONE // N) if N else 0
    top = N * k >> 64
    pot2 = pot - top
    if G > pot2:
        return sums, "too_high"
    if not (G_hi > pot2 or G == capmax):
        return sums, "not_tight"
    tau = ceil_div((top + G) * ONE, P)
    return sums, dict(tau=tau, k=k, lam=lam)


def adj_of(rec, sc, w, R, S, ans):
    _, prof, el = classify(rec, w, R, S, ans)
    if prof is None or prof == 0:
        return 0
    if prof < 0:
        return (-prof) * sc["k"] >> 64
    tax = ceil_div(prof * sc["tau"], ONE)
    return -tax + (give_of(prof, rec[1], sc["lam"]) if el else 0)


def claim(pos_records, w, R, S, ans, sc):
    shares = sum(r[2] for r in pos_records if r[0] == w)
    sq = R * shares // S if shares else 0
    pay = sq + sum(adj_of(r, sc, w, R, S, ans) for r in pos_records)
    assert 0 <= pay <= R
    return pay


def valve(shares, buy_count, R, S, sc):
    base = R * shares // S if shares else 0
    return max(0, base - ceil_div(base * sc["tau"], ONE) - buy_count)


def keeper_lam(records, w, R, S, ans):
    P = N = 0
    el = []
    for rec in records:
        _, prof, e = classify(rec, w, R, S, ans)
        if prof is None:
            continue
        if prof > 0:
            P += prof
            if e:
                el.append((prof, rec[1]))
        elif prof < 0:
            N += -prof
    if P == 0 or not el:
        return 0
    rate = min(ONE, max(TAX_Q, ceil_div(N * ONE, P)))
    pot = rate * P >> 64
    k = min(ONE, pot * ONE // N) if N else 0
    pot2 = pot - (N * k >> 64)

    def G(lam):
        return sum(give_of(p, s, lam) for p, s in el)

    if G(CAP_Q) <= pot2:
        return CAP_Q
    lo, hi = 0, CAP_Q
    while hi - lo > 1:
        mid = (lo + hi) // 2
        if G(mid) <= pot2:
            lo = mid
        else:
            hi = mid
    return lo


# ------------------------------------------------------------------ synthetic markets

def market(rng, idx):
    """One market: (k, w, records with wallets, R, S, ans). Shapes cycle through edge cases."""
    shape = idx % 8
    k = rng.randint(2, 5)
    w = rng.randrange(k)
    n = {0: rng.randint(1, 3), 1: rng.randint(30, 90)}.get(shape, rng.randint(5, 50))
    wallets = rng.randint(1, min(12, n))
    since, recs, R = 0, [], 0
    price = rng.uniform(0.3, 0.9)
    for _ in range(n):
        since += rng.choice([0, 0, 1, 3, 15, 60, 240])
        o = w if (shape == 3 or rng.random() < 0.45) else rng.randrange(k)
        gross = rng.choice([rng.randint(1, 50), rng.randint(1_000, 5_000_000), rng.randint(10**7, 5 * 10**8)])
        price = min(0.99, max(0.02, price * rng.uniform(0.85, 1.2)))
        shares = max(1, int(gross / price * (1 << 20)))
        if shape == 3:      # everyone on the winner at one price: nobody beats gross, P = 0
            shares = max(1, int(gross * (1 << 20)))
        recs.append((rng.randrange(wallets), (o, since, shares, gross)))
        R += gross - ceil_div(gross, 50)
    if not any(r[0] == w for _, r in recs):
        o, s, sh, g = recs[0][1]
        recs[0] = (recs[0][0], (w, s, sh, g))
    S = sum(r[2] for _, r in recs if r[0] == w)
    pause_gap = rng.choice([0, 5, 30, 200])
    ans = since + pause_gap
    if shape == 5:          # answered within the hold of every buy: nobody is eligible
        ans = rng.randint(0, HOLD_S)
    if shape == 6:          # a large losers' pot and few eligible buys: every eligible buy reaches its cap
        R *= 6
        ans = HOLD_S + 1 + since // 12
    return k, w, recs, R, S, ans


def main():
    rng = random.Random(SEED)
    out = ["# bonus parity vectors v1: gen_bonus_vectors.py seed %d markets %d hold %d batch %d (SIMULATED)"
           % (SEED, MARKETS, HOLD_S, CRANK_BATCH)]
    for idx in range(MARKETS):
        k, w, recs, R, S, ans = market(rng, idx)
        chain = b"\0" * 32
        for _, rec in recs:
            chain = chain_step(chain, rec)
        records = [rec for _, rec in recs]
        out.append("market %d k %d w %d R %d S %d ans %d n %d" % (idx, k, w, R, S, ans, len(recs)))
        for who, (o, s, sh, g) in recs:
            out.append("rec %d %d %d %d %d" % (who, o, s, sh, g))
        out.append("chain %s" % chain.hex())
        lam0 = keeper_lam(records, w, R, S, ans)
        probes = [lam0, lam0 + max(1, lam0 >> 20) * 7, lam0 // 2, lam0 + 1, CAP_Q, CAP_Q + 12345, 0]
        sc0 = None
        for lam in probes:
            sums, sc = crank(records, chain, len(records), w, R, S, ans, lam)
            head = "probe %d sums %d %d %d %d %d" % ((lam,) + sums)
            if isinstance(sc, str):
                out.append(head + " reject " + sc)
            else:
                out.append(head + " accept %d %d %d" % (sc["tau"], sc["k"], sc["lam"]))
                if lam == lam0 and sc0 is None:
                    sc0 = sc
        assert sc0 is not None, "the keeper's lam must be accepted"
        pchains = {}
        for who, rec in recs:
            pchains.setdefault(who, []).append(rec)
        paid = 0
        for who in sorted(pchains):
            prs = pchains[who]
            h = b"\0" * 32
            for rec in prs:
                h = chain_step(h, rec)
            pay = claim(prs, w, R, S, ans, sc0)
            vl = valve(sum(r[2] for r in prs if r[0] == w), len(prs), R, S, sc0)
            assert vl <= pay
            paid += pay
            out.append("wallet %d count %d chain %s pay %d valve %d" % (who, len(prs), h.hex(), pay, vl))
        assert paid <= R
        out.append("end paid %d" % paid)
    print("\n".join(out))


if __name__ == "__main__":
    main()
