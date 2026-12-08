# Battle: built before the hackathon and during the week

Source of the README section of the same name and of the submission description (FP-061 step 1,
2026-11-28; step 7, 2026-12-07). The public repository for judges is built from snapshots of the
private main branch: its first commit, tagged `pre-hackathon`, is the code as of 30 November 2026
with that date, and each later commit is a snapshot made during the hackathon [R1]. Every row
rests on a row of [facts.md](facts.md) (IDs in brackets, removed when the text is pasted
elsewhere). Dates are UTC days when the work landed in our main branch.

## Before the hackathon (it opened on 1 December 2026, 13:30 UTC)

The Battle program, its devnet deployment, its command-line tool and the Battle page were all
built before the hackathon opened.

| Date | What |
|---|---|
| 21–22 Sep 2026 | Work on Flashpoint starts at the Superteam Ukraine ideathon [H1] |
| 24 Sep 2026 | First commit [H2] |
| 30 Sep – Oct 2026 | The earlier engine: curve markets, a program and a web app that run on a local chain [H3]. "Built for the Colosseum Crypto World's Fair hackathon. Also entered Superteam Ukraine's regional track and pitched at its Demo Day (10 Oct 2026); not a Colosseum prize track." [F1] |
| 17 Nov 2026 | Battle chosen for this hackathon; the first Battle program with on-chain lives [H4] |
| 18 Nov 2026 | The lives rule with the second-half bonus life; tickets [H5] |
| 19 Nov 2026 | The keeper runner, the command-line tool, a full local-validator cycle through it; the program's devnet address and the pinned build that runs on devnet [H6] |
| 20 Nov 2026 | Deployed to devnet; two battles played there [H7, D3] |
| 25 Nov 2026 | A fallback RPC for the command-line tool [H8] |
| 30 Nov 2026 | The Battle page: the screen with the current rules, a demo that plays a scripted match with simulated players, and a read-only viewer of the devnet battles [H11] |

We do not change the program, its IDL or its devnet deployment until 15 December 2026 [K9].

## During the hackathon (1–8 December 2026)

Only work that landed after 1 December 2026, 13:30 UTC goes here. Updated at each export of the
public repository.

| Date | What |
|---|---|
| 1 Dec 2026 | Submission texts checked against the hackathon rules published at the start [W1] |
| 2 Dec 2026 | The landing page ffflash.trade rewritten for Battle [W2] |
| 7 Dec 2026 | The landing's demo buttons open the Battle page; a link to the public code; the public repository built from snapshots [W3, R1] |
| 7 Dec 2026 | The demo's piggy bank: knocked-out players keep answering for points; a tenth of every ticket goes to the match piggy bank, split by points into a boost on the next ticket at the same table; a model, not on chain [W5] |
| 8 Dec 2026 | The demo became a self-playing arena: live questions, a ring of players, the multiplier (the pot over the tickets still alive) and the claim at full time; a simulation, not on chain; the landing restyled to match [W6] |

The program, its client and the command-line tool did not change during the hackathon [K9, W4].
