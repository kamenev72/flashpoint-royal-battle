# FP-001 CP3 v13 fixture provenance

The inputs are owner-authored, synthetic files from the pinned local
`hackathon_2026-09-22/v13` study.
The backup `~/FLASHPOINT_BACKUP/flashpoint_v13_package_2026-09-27.tar.zst`
has SHA-256 `a6682b57811a7d234d848cb546464eba056417ae29147f98b3e83c76e8d8a185`.
All selected source bytes, including the three imported documents, matched
the corresponding archive entries before extraction. Source file hashes are
listed in `docs/SOURCE_MANIFEST.md` and enforced by `generate_fixtures.py` for
the source JSON and simulator inputs.

The imported documents were screened before copying: the project secret scan
reported zero findings, and the TxLINE mentions were descriptive text with no
private correspondence or raw data. No key, credential, wallet, `.env`, live
provider result, or private replay was read or copied for these fixtures.

## Reproduction

Build the pinned v13 native `probe` offline with `CARGO_TARGET_DIR` on a volume
with enough free space. Then, from the pinned v13 source directory:

```sh
.svm-venv/bin/python -B history_precision_checks.py \
  --native-binary /path/to/native/probe \
  --output /path/to/temp/alpha2_histories.json \
  --alpha-results alpha_comparison_results.json --alphas 2
```

From the Flashpoint root:

```sh
/path/to/pinned/v13/.svm-venv/bin/python -B research/v13/generate_fixtures.py \
  --source-dir /path/to/pinned/v13 \
  --history-results /path/to/temp/alpha2_histories.json \
  --native-binary /path/to/native/probe \
  --output-dir research/v13/fixtures
python3 -B -m unittest discover -s research/v13 -p 'test_fixture_generation.py'
```

The generation run produced 103 alpha=2 histories with 4056 buys and matched
the published source `inputs_sha256`
`70428941a694fb54060b1521902b4e63c5966b49b1a4f285645d4b7506a5d42d`,
all purchase tapes and all terminal result rows. Source hashes stayed unchanged.
The three quote TSV files preserve 582, 1746 and 1307 scenario IDs. The last
set has 999 unique native input tuples; repeated inputs remain because the
scenario IDs and observations are distinct. Every native triple equals the
decoded 64-byte SBF return data, including observed return data for the 1307
budget cases. The seventh native input field was zero in every source row and
is checked before omission from the 10-column TSV.

Extraction requires `return_data_hex` in every alpha=2 and stress case. Each
budget case requires saved and fresh native quotes, `expected_return_hex`, and
a successful `observed` result with matching return bytes. Missing evidence
is a generation error.

`math_reference.py` is a byte-identical local copy of the independent Decimal(80)
oracle: SHA-256 `2ad99ab1da5de9f6837a1fa201356f77ac1516ddbc39b80d76969b547a6e2077`.
The pinned `history_precision_checks.py` source has SHA-256
`c619eaae149906ecbb85299460b75068458a7278fe6091da7471b97a89a48162`.
The generator checks both source hashes and the published history JSON hash
`415cd32c945864595f341a571e11939688f336724d0ddb83351c4a5eda2d569d`.
The eight-file `fixtures/SHA256SUMS` covers the compact outputs;
raw study JSON remains excluded by `.gitignore`.

## Decimal characterization for the local demo

Evidence class: simulated, synthetic only. The test runs the pinned Decimal(80)
oracle over all 3635 quote rows: 582 alpha=2, 1746 stress, 1307 quote-budget.
On native branches 0-2, every quantity and price meets the former
`max(4 Q64 ticks, x* × 2^-43)` diagnostic bound (applied separately to each
output). At the exact cap boundary, 426 native
branch-1 rows are labelled branch 3 by the unquantized oracle; no numeric
bound violation occurs there. Native branch 3 has 139 bound deviations:
28, 83, and 28 by set. `fixtures/decimal_quote_deviations.tsv` enumerates
their case IDs, both branches, quantities and errors. The test pins all source
TSV hashes, oracle hash, counts and per-set result fingerprints, then compares
every computed deviation with the committed table. Its mutation control moves
a branch-0 quantity by five Q64 ticks and requires rejection.
For price, 130 branch-3 rows exceed the same diagnostic bound: 25, 80 and 25
by set. `fixtures/decimal_price_deviations.tsv` lists them independently.
The test pins a price fingerprint for all 3635 rows and rejects a 2,000,000-tick
branch-0 price mutation (above its price-relative diagnostic bound). Neither
branch-3 count is a live frequency estimate.

`fixtures/decimal_history_103.jsonl` retains every unrounded Decimal(100)
native and reference wallet payout reported by the pinned history study: 103 histories,
4056 buys, 2191 wallet comparisons. The test joins every native rounded claim
to the existing `ledger_alpha2_103.jsonl` and checks both raw-to-rounded floors.
`decimal_history_replay.py` also independently recomputes the unrounded
Decimal(100) state from every committed purchase tape. Its continuous quote and
state update adapt the pinned owner-authored `history_precision_checks.py:36-95`
and `:98-158`; the claim calculation adapts `:171-190`. The replay compares
all 2191 raw reference Decimal claims with the pinned rows, checks rounded
native ledger claims and the source-reported native raw claim floors,
fees, pot, VOID refunds and dust, and preserves the flat-cap and terminal
newcomer identities. An in-memory raw-claim mutation that leaves the rounded
claim unchanged must fail the comparison. Native raw claims are not recomputed
independently from shares here: the compact tape omits the native share ledger.
For a sole winning wallet, the native raw claim must equal the full pot; a
same-floor false raw claim is rejected by a mutation control.
The fixture generator separately checks full regenerated history results and
input hashes against the pinned owner-authored study; CP5 tests native ledger
parity in the market implementation.
The study's Decimal(100) payout divides shares before multiplying by the pot.
Finite precision can round a mathematically integral cap payout just below an
integer. The replay preserves source-compatible raw values and separately
applies the exact net identity to a flat-cap suffix of newcomer purchases;
any later different-outcome or non-cap purchase clears that identity. Three
wallets on one cap and three newcomers after a crossing are regression cases.
Within the frozen corpus, exactly one source payout floor changes under the
analytic identity: `ordinary-0-16`, winner 1, wallet-2, source floor
6,057,145,258 micro-USDC versus exact cap entitlement 6,057,145,259.
Its native floor is 6,057,145,258. This correction is pinned by the test;
the historical raw Decimal string is preserved for provenance.
Of 100 ordinary histories (3000 buys, 2137 claims), the source reports seven
rounded differences in four histories, each at most 1 micro-USDC. The
analytic cap correction gives eight in five histories, still at most 1.
The long history (1050 buys, 48 claims) has
zero rounded differences. Two sparse histories (6 buys, 6 claims) have four
rounded differences, up to 13,553 micro-USDC around a $1 trillion pool.
In ordinary cases all eight differing native claims after the analytic cap
correction are below Decimal; sparse
cases have two above and two below.
These counts characterize frozen synthetic inputs; they are not a universal
money-error bound or a prediction of live market frequency.

Portable focused verification from the Flashpoint root:

```sh
/usr/bin/python3 -B -m unittest discover -s research/v13 -p 'test_decimal_characterization.py'
/usr/bin/python3 -B -m unittest discover -s research/v13 -p 'test_decimal_history_replay.py'
```
