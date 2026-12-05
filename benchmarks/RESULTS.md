# Engine experiment summary

Raw artifacts are generated under ignored `target/monumla-bench/`. This file is a compact record of selected observations, not an append-only dump of runs. Historical tiny matches are not calibrated ratings; the completed reference calibration is recorded below.

## Initial Stockfish reference (2026-10-23)

AMD Ryzen 7 5800X; release build with rustc 1.97.1. Stockfish 19, one thread, Hash 16 MB, skill 20, unrestricted strength; nominal 1000 ms/move for both engines. One starting-position pair with swapped colors per revision.

| Search revision | Monumla W–D–L | Termination |
|---|---|---|
| `9db54e3` | 0–0–2 | Checkmates at 38/21 plies |
| `89e1bf6` | 0–0–2 | No completed iteration within budget, 18/13 plies |
| `9792e70` | 0–0–2 | Checkmates at 38/31 plies; no forfeits |

Stockfish's binary SHA-256 was `0f83d24cc46d2c66c60f16001af5444873bc112b7d028594513426894c12da19`, from its official `sf_19` Linux universal release. Previous raw runs were preserved locally under `target/monumla-bench/archive/`.

The generic capability-probe fix prevents isolated terminal positions from undervaluing movement. Reading cached effects without cloning states and using lazy quiet witnesses reduced a fixed search on `positions/chess/central-knights.pgn` from 992.94 to 607.73 ms (128 nodes, same score −157). These were single diagnostic runs. The browser midgame test subsequently took about 8 seconds versus about 32 seconds previously. Timing is hardware/workload dependent; no strength gain follows from these measurements alone.

The next strength baseline must use a defined rating pool/time control and uncertainty, with matched Monumla version comparisons for candidate changes. Two losses to an unrestricted top engine cannot determine Monumla's rating.

## Budget comparison and internal Elo pilot (2026-10-25)

The same frozen Monumla binary (`fb1bec40c1db9fd76943063e15b3dbfa8e7765139f77ba2be85358c3d9932f60`, from the `49920fb` search implementation) played eight predeclared chess games at 1 versus 10 seconds per move, in four swapped-color pairs, seeds 0–3 and two ordinary opening plies. Four games ran concurrently on separate physical cores. The runner manifest records a dirty tool workspace; this was a pilot using the preserved binary, not a clean-source release strength certification.

The 10-second entrant won **8–0–0**, all by checkmate, with no excluded pairs. This is encouraging evidence that the extra work can help, but four opening pairs are a small sample. The conservative paired 95% expected-score interval is **[0.3976, 1]**, giving a relative Elo bound **[−72.1, +∞]**, with no finite maximum-likelihood point estimate. Do not publish a finite calibrated Elo from this result. The online league's 1067.5 versus 932.5 ratings merely reflect the explicitly chosen initial rating 1000 and K=20; they are internal provisional bookkeeping.

Separate 50 versus 250 ms protocol pilots used one swapped-color pair per game. Results below are for the 250 ms entrant. These tiny samples do not establish a strength ordering:

| Pool | W–D–L | Complete / excluded pairs |
|---|---|---|
| Russian checkers | 1–0–1 | 1 / 0 |
| International checkers | 1–1–0 | 1 / 0 |
| Battleship | 0–0–2 | 1 / 0 |
| Tic-tac-toe | 1–0–1 | 1 / 0 |
| Go 5×5 | 0–0–0 | 0 / 1 (both reached the move cap) |

More time is not a guarantee of stronger play in the current evaluator. Keep the Battleship losses and unfinished Go games in the record. Each variant/board size needs its own rating pool and representative paired tests.

## Reported chess failures

The supplied repetition sequence reaches threefold/fourfold repetition, not fivefold automatic termination. Threefold and 50-move claims are now ordinary legal actions, including claims by an intended move, so the universal search can consider them through the normal rules interface.

Before `50...Rxe3+??`, the supplied position is `8/4rk2/5p2/2pP1r1p/1pP2P2/4BK1P/3R4/8 b - - 4 50`. Cold depth sweeps 3–7 all selected `Rc7`, but the forced `Rxe3+` probe remained close to equal in Monumla's generic score. An independently run Stockfish 19 five-second search instead chose `h4` near equality and evaluated forced `Rxe3+` at approximately +6.52 pawns for White. **The evaluation weakness remains.** Avoiding the move in a particular run is not evidence that the engine understands its consequences. A separate generic regression verifies that a visible forced win takes precedence over a free material capture.

## Sampling and profiling

In the corrected public Battleship snapshot with damaged hull cells at F3/F5/H5, 512 legal sampled fleet completions occupied F4 in 258 cases, F2 in 179, I5 in 184 and H6 in 172. These are sampler diagnostics, not exact posterior probabilities or proof of optimal firing choices. Only the active player's redacted observation enters the sampler; enemy ship geometry is not supplied. No screenshot-specific tactical bonus was added.

Native shared-hook instrumentation and named V8/WASM CPU sampling identified legal-choice cloning and eager speculative-state hashing as substantial costs. The shared interaction driver now shares its immutable choice list; outcome generation uses cheap action grouping and compares full state only for possible aliases. Hash semantics, legal moves and evaluation were preserved. Both sides of every published speed comparison must still match depth, nodes, score, PV, lines and stop reason.

Linux `perf` and Samply sampling were attempted but denied by the host's profiling policy, including a user-space-only software event. No global kernel security setting was changed. Native hook timings and WASM CPU profiles remain available locally; profiled timings are not mixed into the fixed-work speed matrix.

## Full fixed-work matrix (2026-10-26)

The earlier complete comparison used the same frozen source pair, **`44fa55c` → `07a2c49`**, across 14 cases on native release and the same 14 logical roots on WASM release (Node 24.13.1). AMD Ryzen 7 5800X, rustc 1.97.1, default workspace release settings, native CPU 5 and WASM CPU 4; one warmup followed by five alternating repetitions. No source or binary changed during the measurements. All 28 comparisons preserved completed depth, nodes, score, PV, ranked lines and stop reason within their runtime. The current matrix and chart are updated by the later measurements below.

Native Go 19×19 speedups were 2.34× initially and 2.04× in the generated midgame; WASM was 2.15× and 1.87×. Chess ranged from 1.09–1.27× native and 1.09–1.21× WASM. The chart also retains slower/noisy results: native international checkers had a 0.85× median, WASM 3×3 tic-tac-toe had a 0.85× median, and Battleship setup stayed approximately unchanged. Short-case timing spreads overlap widely. Other user jobs were observed consuming substantial CPU during these runs; pinning does not remove cache, scheduling, thermal or frequency contention. Small ratios are provisional observations, not established effects. Raw timing samples remain local under `target/monumla-bench/verified-{native,wasm}-matrix/`.

[The performance journal](performance.json) contains only fixed-work observations with non-overlapping timing ranges; [its history graph](performance-history.png) retains each suite's accepted chain. The complete matrix retains every excluded/noisy/regressing case. These are throughput measurements, not evidence that playing strength improved.

[Strength statistics](latest-strength.json) and [their graph](strength.png) now show the complete matched tournament below. [The strength improvement journal](strength-history.json) remains empty: none of the comparisons establishes a positive lower confidence bound. Online ratings in [elo-pools.json](elo-pools.json) retain the historical pilots and the new results, with disconnected rating components labeled explicitly. No calibrated absolute Elo or all-game strength improvement is established.


## Matched all-pool strength run (2026-10-27)

The frozen **`44fa55c` → `07a2c49`** pair from the performance matrix played all **98 predeclared games**, 500 ms/move for both entrants. Eight pools had six swapped-side pairs each; Go 19×19 had one explicitly declared pilot pair. Four shared physical-core slots bounded concurrency. The run was interrupted and resumed with the same binaries, seeds, settings and game numbers; completed scores were preserved and interrupted traces archived. Restart metadata remains in the report. A dirty runner workspace at restart contained a separate, unbuilt optimization prototype; the exact experiment binaries remained unchanged.

| Pool | Candidate paired W–D–L | Complete / excluded pairs | Relative Elo estimate | 95% bound | Search forfeits, all games |
|---|---|---|---|---|---|
| Chess | 6–2–4 | 6 / 0 | +58.5 | −347.6 to +519.0 | 1 |
| Russian checkers | 3–5–4 | 6 / 0 | −29.0 | −469.9 to +385.2 | 0 |
| International checkers | 3–3–6 | 6 / 0 | −88.7 | −574.6 to +312.1 | 0 |
| Go 9×9 | 3–0–1 | 2 / 4 | +190.8 | −547.8 to +1672.4 | 8 |
| Go 19×19 | 1–0–1 | 1 / 0 | 0.0 | −1522.4 to +1522.4 | 2 |
| Battleship | 4–0–8 | 6 / 0 | −120.4 | −639.1 to +278.2 | 0 |
| Tic-tac-toe 3×3 | 5–2–5 | 6 / 0 | 0.0 | −425.7 to +425.7 | 0 |
| Tic-tac-toe 5×5, connect 4 | 3–7–2 | 6 / 0 | +29.0 | −385.2 to +469.9 | 0 |
| Tic-tac-toe 7×5, connect 5 | 0–12–0 | 6 / 0 | 0.0 | −425.7 to +425.7 | 0 |

The Go 9×9 raw scored-game W–D–L was 7–0–1, with four additional unfinished games. Four finished wins had unfinished counterparts and therefore did **not** contribute to the paired Elo estimate. The report now gives both raw and paired W–D–L. Go 19×19 split two search forfeits; this is an operational failure result, not evidence of normal Go playing strength. In total, the run contains 11 search forfeits and four move-cap exclusions. None of the intervals establishes an improvement. The negative Battleship/checkers estimates are retained rather than discarded.

The native harness requires a completed search iteration before choosing a move. At this short control it sometimes fails to return one. Those losses identify an actual search-budget limitation; they must not be relabeled checkmates, hidden as draws, or used to claim a tactical improvement. Two ordinary opening plies can already create a forced win in tic-tac-toe, so wins from such paired starts do not imply that perfect play from the empty board should be decisive.

## Rejected validation-cache experiment (2026-10-27)

Candidate `92e4586` cached successful structural validation on immutable state snapshots, invalidating it on every mutable projection. It passed 215 release tests and Clippy and preserved depth, nodes, score, PV, ranked lines and stop reason in **all 28 native/WASM comparisons**. The same 14-case suite used one warmup and five alternating measurements against frozen `07a2c49`.

It did not improve performance: the geometric mean of case speed ratios was **0.9843× native** and **0.9966× WASM**. Five native cases and three WASM cases had slower timing ranges with no overlap; WASM Battleship setup fell to **0.9323×**. These are observed ranges, not confidence intervals. The candidate was rejected and kept off `main` on `perf/validation-cache-rejected`; no gain was added to the performance journal. The full per-case measurements remain under ignored `target/monumla-bench/validation-cache-{native,wasm}-matrix/`. Passing correctness tests alone was insufficient to ship this optimization.

## Stop at proven outcomes (2026-10-27)

`16cb748` propagates terminal-outcome proofs through the shared alpha-beta traversal, bound-aware tables, mandatory quiescence responses and resumed MultiPV passes. A terminal principal variation alone does not prove the root: visited heuristic siblings prevent the solved flag. Once every requested variation is proven, iterative deepening stops and subsequent calls reuse the solved result. Hidden-world sampling remains an estimate, never a proof.

The former 3×3 display of **depth 32** was a nominal iteration counter. It did not represent a legal 32-ply line. Reductions can also make the final nominal iteration exceed physical game length: the current reduced search solves the initial board at iteration 11 while reaching only **9 plies**. The finished UI therefore reports **Solved · reached 9 plies**. The empty board is a proven draw, including all three requested variations; optimal self-play also ends in a draw. No game-specific table or depth cap was added.

Cold empty 3×3, one PV, nominal limit 32, 50 million node limit, no deadline; frozen `2811f1c` versus `16cb748`, one warmup and five alternating repetitions on the same pinned CPU within each runtime:

| Runtime | Before median (observed range) | After median (observed range) | Nodes before → after |
|---|---|---|---|
| Native release, CPU 5 | 960.6 ms (928.1–1069.1) | 173.3 ms (167.6–179.7) | 66,247 → 11,604 |
| WASM release, Node 24.13.1, CPU 4 | 1128.3 ms (1118.8–1144.0) | 223.0 ms (222.2–233.4) | 64,885 → 11,360 |

This is avoided search work, **not a fixed-work NPS gain or an Elo improvement**, and the remaining runtime is still substantial for this small game. Raw reports, binary hashes and all samples remain under `target/monumla-bench/proof-solve-{native,wasm}-final.json`. The separate shallow 14-case suite preserved work and answers on native and WASM; its raw runs are `proof-{native,wasm}-matrix/`. All 100 desktop/mobile browser tests passed, including continuous and fallback workers stopping at the proof. Native hook profiling attributes most remaining 3×3 runtime to legal-turn generation and repeated full-history identity computation; that is the next measured optimization target.

## Cache timeline identity (`d0ab8ac`)

The shared timeline now memoizes its existing digest and invalidates it on successful commit, undo and redo. History remains part of the key; digest contents are unchanged. Cache state is excluded from serialization and logical equality. This avoids hashing the same immutable history repeatedly during generation, outcome checks and move application. It changes no game rules, evaluation, pruning or legal actions.

[The current complete matrix](latest-matrix.json) and [chart](performance.png) compare **`07a2c49` → `d0ab8ac`** on all 14 native and 14 WASM cases, with the same controls and five alternating repetitions described above. The rebuilt historical native baseline exactly matched its previously recorded SHA-256, preserving the performance journal's chain. All 28 searches preserved depth, nodes, score, PV, lines and stop reason. Native chess speedups were **1.13–1.20×**, WASM **1.13–1.19×**; the geometric means across all cases were 1.065× and 1.055×. Smaller/noisy effects remain visible, including native initial Go 19×19 at 0.983× and WASM Battleship medians of 0.995–0.998×. Their timing ranges overlap. Only seven native and seven WASM observations met the journal's non-overlapping-range criterion; the other observations did not enter the gain history.

An additional isolated comparison against the immediately preceding search implementation, `16cb748`, measured **1.12–1.18×** native chess speedups on the same three positions. For the proven empty 3×3 search with one PV, the cache reduced native median time **167.7 → 121.1 ms**, WASM **208.0 → 148.2 ms**, retaining 11,604 and 11,360 nodes respectively. These are fixed-work comparisons, separate from the earlier reduction in repeated iterations. Their raw samples are `timeline-cache-isolated-{chess-native,solved-native,solved-wasm}.json` under ignored `target/monumla-bench/`; full matrices are `timeline-cache-{native,wasm}-matrix/`.

All **226 release Rust tests**, Clippy, the production build and **100 desktop/mobile browser tests** passed, including history navigation and both worker modes. The performance and gain-history images have been regenerated. No Elo gain is inferred from these speed measurements.

## First Stockfish reference calibration

The first finished reference match scored **10 wins, 0 draws, 2 losses** against **Stockfish 19, UCI_Elo 1320**, at **120 seconds + 1 second increment**, one search thread per engine. All six swapped-color pairs finished; every game ended by checkmate, with no time/search forfeits or exclusions. The frozen host source is `f05cb34`, with the shared engine implementation from `d0ab8ac` unchanged. Binary identities and all options are retained in the result.

The estimate is **1599.6 Elo on the Stockfish UCI_Elo reference scale**, with a conservative paired 95% interval of **1172.0–2428.7**. Twelve games give only a coarse initial calibration, not a precise human rating or evidence of an improvement over an older Monumla version. Additional reference levels are being tested to find a closer, approximately equal-strength opponent.

The exact calibration control and CCRL anchor are documented in [Stockfish's UCI reference](https://official-stockfish.github.io/docs/stockfish-wiki/UCI-Protocol-and-Stockfish-Commands.html#uci_elo). All 840 imported positions were audited through ordinary chess rules: final winners agreed with every result, and no claimable-draw positions occurred. All twelve settings files matched the declared reference level and clock. PGNs, move logs and the audit remain under ignored `target/monumla-bench/chess-reference-1320-d0ab8ac/`; clock settings in the manifest and `settings.tsv` are authoritative, while the legacy PGN `SearchBudgetMs` tag still describes the unused fixed-budget fallback.

## Find an even Stockfish opponent (2026-10-28)

The same frozen Monumla host and Stockfish 19 binaries completed the second predeclared discovery batch at **UCI_Elo 1600**, still at **120s+1s**. Monumla scored **5 wins, 0 draws, 7 losses (41.7%)**. All six color-swapped pairs finished by checkmate, without forfeits or exclusions. The interrupted run preserved its three completed games and archived incomplete traces before resuming. All **1,113 positions** passed the rules audit; actual level and clock settings matched the plan. The expanded intended-move claim audit is described below.

[The discovery curve](elo-calibration.png) shows both tested settings: 10–0–2 at 1320 and 5–0–7 at 1600. These are different opponents for the same engine, not successive engine improvements. The per-setting 95% bounds remain broad. The 1600 result is inside the predeclared 40–60% target band, selecting it for a **fresh 48-game confirmation**, whose complete schedule was recorded before play. The confirmation subsequently completed; its result replaces the older preliminary estimate below.

The durable driver in `scripts/bench/reference_ladder.py` records every batch before play and resumes the same schedule after interruption. Discovery chooses the reference setting; only the independent confirmation determines the final fixed-sample Elo interval. Raw discovery, confirmation, plans and restart metadata remain under ignored `target/monumla-bench/chess-calibration-d0ab8ac/` and the original reference directories.

## Fixed chess confirmation (2026-10-28)

[The Elo graph](elo.png) and [complete reference result](elo.json) now use all **48 predeclared confirmation games** against Stockfish 19 at **UCI_Elo 1600**, **120s+1s**, one search thread each: **13 wins, 1 draw, 34 losses (28.125%)**. All 24 swapped-color pairs finished, with **zero forfeits, unfinished games or exclusions**. There were 47 checkmates and one rules-defined dead-position draw. All **5,047 positions** passed the frozen WASM rules audit, without result mismatches; each settings file matched the declared clocks and reference level. The expanded intended-move claim audit is described below.

The estimate is **1437.0 Elo on the Stockfish UCI_Elo reference scale**, with a conservative paired 95% interval of **1195.5–1638.5**. The original 12-game pilot's higher point estimate was uncertain; this is a larger calibration of the **same frozen engine**, not a measured regression or improvement. The host remains `f05cb34`, shared engine implementation `d0ab8ac`, and the binary SHA-256 remains `2f0fbe22f5af0e110f872aac361f42f828dd579c9f94efe88358799dc206b0a6`. The small three-prefix opening suite limits how representative this reference is; it is not a FIDE or Lichess rating.

The confirmation shows that 1600 is stronger than the desired even opponent in this sample. A follow-up selection plan, recorded when 24 confirmation games had completed, calls for further full 12-game level checks if needed. These checks use the existing bracket rule and retain every result. **The original 48-game confirmation always determines the primary estimate and interval**, regardless of later scores; later checks cannot replace or improve that result selectively. The level checks appear separately in [the calibration curve](elo-calibration.png). Raw results, PGNs, immutable declarations and audits remain under ignored `target/monumla-bench/chess-calibration-d0ab8ac/`.

## Intended-move draw audit

The first auditor checked current-position draw flags. It now also checks claims by an intended move and verifies claimed terminations without trusting PGN result tags. The first **96 completed games** were re-audited with the frozen WASM rules. The 48-game primary match contains **15 optional intended-move claim positions**: 13 offered to Stockfish in games it eventually won, and two offered to Monumla in a game it won. No Stockfish draw opportunity was missed in a game Monumla won. Scores and the primary estimate are unchanged.

The 1375 follow-up batch finished **8–1–3**. Its draw is a valid fifty-move claim by an intended move at halfmove 99. The exported PGN imports it as a generic recorded draw and omits the original intended SAN. The auditor independently verified legal witnesses `Kf5` and `Kf4`, applied a legal claim through the frozen API, and checked the exact resulting outcome. It records a witness rather than claiming to recover the original choice. Three optional repetition claims earlier in that game were available to Stockfish; the game ultimately ended drawn. Seven frozen-WASM integration checks cover valid current/intended claims, fabricated results, the claiming player and natural checkmate. These audit changes affect no engine, rules or match result.

## Six-level chess calibration completed (2026-10-28)

All **120 games** finished at **120s+1s**, with the same frozen Monumla and Stockfish binaries, one thread per engine, paired openings and four CPU slots. No game was discarded, forfeited or left unfinished.

| Stockfish UCI_Elo | Stage | Monumla W–D–L | Score |
|---|---|---|---|
| 1320 | Initial pilot | 10–0–2 | 83.3% |
| 1375 | Follow-up check | 8–1–3 | 70.8% |
| 1400 | Follow-up check | 11–0–1 | 91.7% |
| 1425 | Follow-up check | 9–0–3 | 75.0% |
| 1450 | Follow-up check | 2–0–10 | 16.7% |
| 1600 | Discovery probe | 5–0–7 | 41.7% |
| 1600 | Independent fixed confirmation | 13–1–34 | 28.1% |

[The complete level curve](elo-calibration.png) retains every batch, including the sharp and nonmonotone sample results. The **observed crossover is 1425–1450**, at the search's 25-Elo grid resolution. This is descriptive evidence from small batches, **not an exact equal-strength setting or a rating confidence interval**. Stockfish 19 chooses its weakened move at a depth determined by an integer skill component ([control definition](https://github.com/official-stockfish/Stockfish/blob/sf_19/src/search.h), [selection during search](https://github.com/official-stockfish/Stockfish/blob/sf_19/src/search.cpp)); this can introduce steps between nearby settings. Sampling noise remains substantial.

The follow-up initially allowed up to eight probe/check batches. After inspecting that limiter, a separate resolution-stop declaration was recorded **before inspecting the completed 1425 result**: finish that entire batch, then stop at an observed near-even score or a crossover bracket no wider than the existing grid. This timing and the reason are retained in the published metadata. The final bracket has no fresh interior setting on that grid, so endpoint batches were not repeated to obtain an apparently even score. No Stockfish code or calibration coefficients were copied into Monumla.

[The primary Elo result](elo.json) and [rating image](elo.png) remain **1437.0 [1195.5, 1638.5]** on the Stockfish UCI_Elo reference scale, using only the original **48-game confirmation**. Later checks did not refit, replace or select that estimate. This is a calibration baseline for the unchanged engine, not an Elo gain for its history journal.

All **120 PGNs and 11,973 positions** passed the expanded frozen-WASM audit. It recorded **28 intended-move claim opportunities**, zero current-position claims, one independently reconstructed legal fifty-move claim, and zero invalid results. No unclaimed Stockfish draw opportunity occurred in a game Monumla won. The published JSON retains aggregate audit counts and the frozen WASM checksum; detailed records remain in ignored run directories. **38 Python benchmark tests, seven frozen-WASM result/claim checks, formatting and changed-file ESLint passed.**

## Allocation-free action keys on stable (2026-10-28)

The shared search now hashes borrowed action inputs directly instead of allocating a byte buffer and formatting choices through `Debug`. Rules, evaluation, pruning and move ordering are unchanged. Native hook profiles measured action-key time falling from **9.073 to 1.376 ms** for solved tic-tac-toe, **4.308 to 1.122 ms** for chess, and **29.885 to 5.582 ms** for midgame Go 19×19. These instrumented times identify the removed cost; the separate uninstrumented matrix measures whole-search performance.

[The complete matrix](latest-matrix.json) and [comparison image](performance.png) compare **`2575c09` → `bf2049a`** on **15 native and 15 WASM cases**, adding a complete classic tic-tac-toe solve to the existing suite. Both sides were freshly built with **stable Rust 1.99.1**; historical Rust 1.97.1 measurements are not joined to this compiler series. The measured candidate was built from an uncommitted patch whose exact contents were subsequently verified against the commit; the report retains that provenance and both artifact checksums. AMD Ryzen 7 5800X, native CPU 5, WASM CPU 4, Node 24.13.1, default release settings. Every case runs at least **five paired warmups and 1,000 ms of warmup work per binary**, followed by **nine measured alternating pairs**. Initial one-warmup measurements exposed V8 tier-up during a short case; those raw results remain preserved, and the entire matrix was rerun under the declared longer warmup rather than rerolling individual cases.

All 30 comparisons preserve depth, selective depth, nodes, score, PV, ranked lines and stop reason on every recorded iteration. The full tic-tac-toe solve reaches **nine actual plies**, taking **125.678 → 117.704 ms native (1.068×)** and **127.618 → 118.043 ms WASM (1.081×)**. Its displayed cap of 32 is only the configured limit. Across all cases the geometric mean is **1.018× native and 1.023× WASM**. Most chess and Go changes remain inside overlapping observed timing ranges. **Native Battleship setup is 2.7% slower with non-overlapping ranges**, and remains visible in the matrix; this localized cleanup is not an all-game performance win.

Only **five** observations satisfy the gain journal's non-overlapping-range rule: native solved, 5×5 and rectangular tic-tac-toe; WASM solved and 5×5 tic-tac-toe. They start separately identified stable/compiler and warmup series in [the gain history](performance-history.png); all earlier series remain intact. Ranges describe observed extrema, not confidence intervals. No Elo improvement is inferred. Raw runs, build manifests and native/V8 profiles remain under ignored `target/monumla-bench/action-hash-stable-*`; the repository contains compact summaries and images only.

All **227 release Rust tests**, warning-free Clippy, **40 Python benchmark tests**, Svelte checks, the production build and **100 desktop/mobile browser tests** passed. Profiling still attributes substantial Go time to occupancy lookups and superko board-key reconstruction; those remain the next optimization targets.

## Borrow occupancy for Go superko keys (2026-10-28)

**`d8af31c`** exposes the core board's existing occupancy as a read-only row-major slice. Go's normal superko rules use it to reconstruct the same color bytes without recreating coordinates and calling `entity_at` for every empty intersection. No cached rule result, search adapter, evaluation term or legality shortcut was added. A rectangular core-board test checks ordering; Go's independent coordinate-based reference verifies exact keys throughout capture/suicide/superko sequences on four board sizes, including owner validation and dangling-occupant behavior.

The frozen **`bf2049a` → `d8af31c`** comparison uses the same stable Rust 1.99.1, CPUs, 15-case suite, five/1,000-ms minimum warmups and nine measured pairs as above. **All 30 native/WASM cases preserve depth, selective depth, nodes, score, PV, ranked lines and stop reason on every recorded iteration.** Later accepted passes update the complete matrix and comparison image.

| Go case | Native median, ms | Native ratio | WASM median, ms | WASM ratio |
|---|---:|---:|---:|---:|
| 9×9 initial | 62.602 → 58.002 | 1.079× | 79.255 → 74.956 | 1.057× |
| 19×19 initial | 1706.049 → 1451.501 | 1.175× | 2292.625 → 1731.269 | 1.324× |
| 19×19 midgame | 2273.297 → 1984.736 | 1.145× | 2962.055 → 2384.998 | 1.242× |

All three native Go gains and both 19×19 WASM gains have non-overlapping observed ranges and enter the gain-only journal. The WASM 9×9 ranges overlap. Every other case remains visible with overlapping ranges; **there is no non-overlapping-range regression in this pass**. The all-case geometric means are **1.026× native and 1.045× WASM**. No Elo improvement is claimed, and the earlier action-hash pass's Battleship regression remains in its record.

Native instrumentation on the same 1,915-node Go midgame search measured **2332.75 → 2064.38 ms**, including actions **760.689 → 634.285 ms** and evaluation **217.668 → 161.749 ms**. Separate named V8 profiles reduced the combined self-sample share of board-key construction and `entity_at` from **29.62% to 14.00%**; sample shares are diagnostics, not timing confidence bounds. State-delta construction and validation remain prominent costs. Raw matrices, matching source-patch/build manifests and both profiles remain under ignored `target/monumla-bench/go-occupancy-*`.

Verification passed: **229 release Rust tests**, warning-free Clippy, **40 Python benchmark tests**, Svelte checks, production build, **100 desktop/mobile browser tests**, and native/WASM compatibility checks on Rust **1.80.0**. The browser WASM exactly matches the measured candidate's SHA-256.

## Rejected sorted-map delta scan (2026-10-28)

Candidate **`894442b`**, preserved off `main` on `perf/delta-scan-rejected`, replaced repeated ID lookups during core state-delta construction with a linear alignment of sorted maps. **231 release Rust tests** and warning-free Clippy passed, including all 65,536 pairs of eight-key sparse map subsets and exact removal/update/addition ordering. All **30 native/WASM comparisons** preserved work, answers and selective depth under the same stable compiler, cases, warmups and nine measured pairs.

The end-to-end result did not justify shipping it: geometric means were **1.0004× native and 1.0017× WASM**, with **no non-overlapping-range gain in any case** and a **3.3% native Battleship setup regression**. Native instrumented Go time was **1922.32 → 1937.48 ms**. V8 self samples inside `StateDelta::between` fell from about 439 to 404 ms, but that local reduction did not produce a whole-search speedup. The candidate was removed from `main`; the accepted Go matrix and gain-history images remain unchanged. Complete raw matrices, profiles and source/build manifests remain under ignored `target/monumla-bench/delta-scan-*`. No journal point or Elo gain was recorded, and no journal bridge comparison was needed.

## Single-traversal fingerprints (2026-10-29)

**`d589aa4`** feeds the two existing fingerprint hash states during one traversal of each value. The hashing helper now has its own core module, with the same public entry point. It retains the existing salt and byte encodings. Independent two-pass compatibility tests cover every primitive write, string prefixes, byte/string lengths, nested state values and signed zero on both stable and Rust 1.80.0. A separate protocol audit confirms that **all 15 native root position keys are unchanged**.

[The complete matrix](latest-matrix.json) and [comparison image](performance.png) compare **`d8af31c` → `d589aa4`** under the same stable Rust 1.99.1, 15-case native/WASM suite, five/1,000-ms minimum warmups and nine measured alternating pairs. Every recorded iteration preserves depth, selective depth, nodes, score, PV, ranked lines and stop reason. The all-case geometric means are **1.0004× native and 1.0169× WASM**: there is no demonstrated native speedup. **WASM international checkers improves 5.6%**, from **110.961 to 105.109 ms**, with observed ranges **108.327–116.017 ms** and **104.157–107.943 ms**. That is the only case with non-overlapping gain ranges; every other comparison overlaps, and no case has a non-overlapping-range regression.

Only that WASM observation enters [the gain history](performance-history.png). Its series starts at the directly measured predecessor; no bridge comparison is needed and all earlier series remain intact. The full source patch was matched to the commit after measuring the frozen candidate. Raw records, build provenance, unchanged-key audit, native hook timings and named V8 profiles remain under ignored `target/monumla-bench/fingerprint-walk-*`. These measurements establish a limited WASM performance gain, not an Elo gain.

Verification passed: **231 release Rust tests**, warning-free Clippy, Svelte checks, production build, **100 desktop/mobile browser tests**, native/WASM checks on Rust **1.80.0**, and the fingerprint compatibility tests on that minimum compiler. The browser WASM checksum exactly matches the measured candidate. Development continues to follow unpinned `stable`.

## Native instruction profiles (2026-11-08)

Valgrind Callgrind **3.27.1** successfully profiled the normal frozen **`d589aa4`** release worker on CPU 5, without kernel sampling access or a special instrumented Rust build. The official Fedora package and its annotation scripts were extracted under ignored `target/monumla-bench/tools/`; no project dependency or system installation was added. Each trace includes initialization/prelude followed by one fixed-depth, node-limited search with no time deadline. All five results match the uninstrumented worker's depth, selective depth, nodes, score, PV, lines and stop reason.

| Representative case | Reported tree nodes | Whole-process instruction references |
|---|---:|---:|
| Chess, Italian position | 2,879 | 5,593,119,107 |
| Russian checkers | 281 | 422,783,108 |
| Go 19×19 midgame | 1,915 | 19,482,849,825 |
| Battleship, damaged fleets | 10,000 | 8,052,202,820 |
| Classic tic-tac-toe solve | 11,604 | 1,102,987,504 |

[The compact report](profiling.json) retains the binary checksum and leading exclusive costs. The chess single-square attack query accounts for **28.10% of process instruction references including its callees**. Go's board-key construction, state validation and delta construction account for about **11.82%, 11.43% and 10.35% exclusively**. Battleship repeatedly formats shot metadata keys; the `shot` query accounts for **53.65% including callees**. Tic-tac-toe spends **21.72% exclusively** in the hash-writing routine. These identify different optimization targets across games.

Instruction references are diagnostics, **not NPS or native wall time**. Inclusive costs overlap and cannot be summed. Valgrind reported its emulated brk-region limit during these runs, allowing libc to take its mmap fallback; that limitation is recorded per case. The searches still completed with identical work and answers. All complete traces, requests, responses, annotation reports and logs remain under ignored `target/monumla-bench/native-callgrind/`. No performance-journal or Elo point is inferred from profiling alone.

## Direct chess attack queries (2026-11-08)

**`a7ed9ac`** optimizes the existing chess legality query used for check, king moves and castling. Built-in pieces can answer whether they attack one requested square without allocating their full attack list. Sliding pieces reject unrelated directions immediately and inspect only the path to the target. The full attack-list API remains available, and custom pieces inherit a default single-square query using their existing list. The shared search continues to consume the same ordinary rules interface.

Independent comparisons against the original attack lists cover **6,534,912** combinations of every built-in piece, side, origin, target and single blocker, including friendly blockers, occupied targets, board edges and out-of-bounds targets. All **233 release workspace tests** pass, along with all three ignored perft gates: initial depth four, Kiwipete depth three, and the en-passant/discovered-check position at depth four.

[The complete 30-case matrix](latest-matrix.json) and [comparison image](performance.png) compare **`d589aa4` → `a7ed9ac`**, stable Rust 1.99.1, with the same CPUs, case suite, five/1,000-ms minimum warmups and nine measured alternating pairs. Every recorded search preserves completed depth, selective depth, nodes, score, PV, ranked lines and stop reason.

| Chess case | Native median, ms | Native ratio | WASM median, ms | WASM ratio |
|---|---:|---:|---:|---:|
| Italian | 505.088 → 408.149 | 1.238× | 635.603 → 530.411 | 1.198× |
| Central knights | 423.632 → 360.488 | 1.175× | 520.745 → 450.475 | 1.156× |
| Queenside | 271.314 → 227.257 | 1.194× | 340.738 → 293.471 | 1.161× |

All six chess gains have non-overlapping observed ranges and enter the gain-only journal. **Native Battleship-ready is 1.4% slower with non-overlapping ranges** and remains visible in the complete matrix. Every other case overlaps. The all-case geometric means are **1.039× native and 1.031× WASM**; this pass establishes chess speedups, not an all-game win or Elo improvement. No journal predecessor bridge is needed, and earlier gain series remain intact.

Callgrind on the identical saved 2,879-node chess request reports **5,593,119,107 → 4,544,791,267** process instruction references, about **18.7% fewer**, with identical results. [The profile report](profiling.json) retains the matched comparison. Separate native hook instrumentation measured **524.10 → 423.10 ms** on the same search; named V8 profiles are also retained. These diagnostics are separate from the uninstrumented timing matrix. Raw matrices, profiles, request replay, source-patch mapping and frozen artifact checksums remain under ignored `target/monumla-bench/attack-query-*`.

Verification passed: **233 release Rust tests**, all **three slow perft gates**, warning-free Clippy, Svelte checks, the production build, **100 desktop/mobile browser tests**, and native/WASM compatibility checks on Rust **1.80.0**. The browser WASM checksum exactly matches the measured candidate.

## Battleship shot handling and chess rule lookups (2026-12-04)

`189edb1` validates each Battleship shot directly and counts damaged decks from existing shot records. `61aa7aa` reuses borrowed chess entities in attack checks and limits en passant probes to the capturing rank.

The paired release comparisons use Rust 1.99.1, Node 24.13.1, CPU 5, at least five warmup pairs and 1,000 ms of warmup work per binary, followed by nine alternating measured pairs. The Battleship comparison is `e9e2dc6` → `189edb1`. The chess comparison is `189edb1` → `61aa7aa`. Both candidates were frozen from the corresponding source patches before commit. All six positions preserve completed and selective depth, nodes, score, principal variation, ranked lines, stop reason, and sample counts in native and WASM.

| Position | Native median, ms | WASM median, ms |
|---|---:|---:|
| Battleship setup | 160.0 → 47.7 | 220.0 → 56.3 |
| Battleship ready | 556.8 → 186.7 | 655.3 → 198.2 |
| Battleship twelve shots | 631.0 → 216.2 | 760.8 → 227.7 |
| Chess Italian | 422.7 → 392.2 | 538.4 → 499.0 |
| Chess central knights | 363.0 → 340.8 | 460.8 → 429.2 |
| Chess queenside | 231.6 → 214.2 | 302.3 → 277.4 |

In a separate 100 ms native run on CPU 6, the median layout counts increased from 31 to 86 in setup, 10 to 31 after both fleets were ready, and 16 to 47 after twelve shots. Layout counts measure completed sampling work. The sample chains can be correlated.

`a86fa7e` adds quiet check evasions to tactical horizon search. On the regression fixture a depth-one probe of `Rxe7+` now includes `Kd8` and reaches the same score as an explicit depth-two search with quiescence disabled. In the 200 and 700 ms native probes, all three opening positions retained their baseline completed depths. The central-knights recommendation at depth three changed from `c5` to `c6`. Its longer line follows `Qa5+` through the quiet block `Nc3`.

Compared with the speed-only chess build, the WASM search at depth three took 11.6% longer in the Italian and 11.0% longer in central knights. Queenside was within 0.1%. These runs include different search work.

The final candidate scored **5 wins, 1 draw, 2 losses** against `e9e2dc6` in eight games at 250 ms per move. All four swapped-color opening pairs finished. The conservative paired 95% score interval spans 11.2–99.3%, so the pilot leaves the playing-strength change uncertain.

Verification covered the release Rust workspace, all three slow chess perft tests, Clippy, formatting, the web production build, Svelte diagnostics, 10 server tests and 70 desktop/mobile browser search tests.

Raw comparisons and the frozen executables are under `target/monumla-bench/engine-dec/`.

## Shared runtime throughput against Stockfish 19 (2026-12-04)

`chess_throughput.py` measures six shared-runtime chess positions against native Stockfish 19. Both run one thread for one second on CPU 5 of the Ryzen 7 5800X. The initial Rust 1.99.1 release build reached 0.70–1.21% of the reference node rate. The benchmark requires 50% on every position.

The threshold applies to `RuntimeDomain` with ordinary rules and the shared evaluation. Raw reports remain under `target/monumla-bench/chess-throughput-dec/`.

Baseline validation and deferred moves preserve the search work and answers on the three fixed-depth chess positions. The generic occupancy validator saved 2.7–5.3% of elapsed time. Deferring ordinary turn execution saved a further 22.6–26.6% in its paired comparison. An incremental control-evaluation experiment preserved results but produced overlapping timing ranges across the three positions, so it remains outside the shipped engine.

The shared build at `bef27e4` reached 3.03–4.65% of Stockfish's node rate. The 15-case native matrix preserved scores, moves and ranked lines. Chess ran 3.78–4.72× as fast at depth three. Changes to the transposition keys shifted node counts in three chess and two tic-tac-toe cases. The matrix identified a Battleship regression in the eager history-digest update. Deferring the update until a caller requests the key restored the Battleship-ready fixture to its earlier timing range with the same samples and result.

`502cd83` reuses king safety across ordinary legal move generation. The three timed depth-three positions ran 1.09–1.12× as fast with identical node counts, scores and lines. The six-position Stockfish comparison ranged from 3.44% in the rook ending to 5.88% in the initial position. Sharing the turn log and reusing outcome status in `5c03cd1` saved another 2.1–2.9% of median time in the three depth-three positions.

A six-game paired pilot at 250 ms per move compared the shared state-identity prototype with `b07f0a4`. The prototype won four games by checkmate, and two games reached the 120-ply limit. Only one swapped-color pair finished, so the pilot leaves the playing-strength change uncertain.

The shared board masks and tactical choice generation reduced legality and interaction work. The native matrix for `19b5407` ran the three depth-three chess cases 5.45–6.09× as fast as `b07f0a4` with the same scores and ranked lines. The empty 19×19 Go case was 7.8% slower in that matrix. After `211c172` cached board occupancy and placement identity, a paired rerun recovered the earlier Go timing range with the same nodes, score and lines. The observed timings varied across repetitions.

The `fb57516` candidate won five of six 250 ms games against `b07f0a4` by checkmate. The remaining game reached the 140-ply limit. Both games finished in two opening pairs. The small pilot still leaves playing strength uncertain.

`abe5cb8` proves some quiescence cutoffs from the shared control score and an ordinary legal quiet move. The four measured chess fixtures preserved completed depth, scores, principal variations and ranked lines. Node counts shifted from 3,088 to 3,144 in Italian and from 2,416 to 2,517 in central knights. The six-position native suite reached 6.10–9.31% of Stockfish's node rate. The benchmark remains open at 50% per position.

`c198263` includes shared state validation, typed entity edits, persistent history prefixes and cheaper search caches. Against `e088749`, the native depth-three comparisons ran 1.08–1.18× as fast across the three middlegame fixtures and the rook ending. All four preserved depth, nodes, scores, principal variations, ranked lines and stop reasons. The 15-case native comparison of the history prototype preserved the same fields on every fixture. The empty 19×19 Go wall times varied substantially. A fixed-work profile of the same Go game recorded 10.84 billion instructions before and 10.83 billion after sharing the history prefix.

| Position | Monumla NPS | Stockfish 19 NPS | Ratio |
|---|---:|---:|---:|
| Initial | 123,869 | 798,432 | 15.51% |
| Italian | 87,077 | 698,072 | 12.47% |
| Central knights | 104,062 | 794,077 | 13.10% |
| Queenside | 74,325 | 700,000 | 10.62% |
| Kiwipete | 90,710 | 758,943 | 11.95% |
| Rook ending | 133,599 | 1,559,820 | 8.57% |

The `c198263` build won seven games by checkmate against `b07f0a4` at 250 ms per move. The eighth game hit the 160-ply limit. Three swapped-color pairs finished, and the conservative paired 95% score interval was 29.2–100%. The result leaves the playing-strength change uncertain.

The fixed-work comparison, Stockfish report and paired matches are saved under `target/monumla-bench/chess-throughput-dec/shared-history-view-*`.

`33eee13` stores single-choice inputs inline and indexes densely assigned entity IDs directly. The 15-case native matrix against `8cd06df` preserved nodes, scores and lines on all cases. Chess ran 1.10–1.19× as fast and checkers ran 1.12–1.18× as fast. The solved tic-tac-toe wall-time ranges overlapped. Its fixed-work instruction count fell from 652.9 million to 648.1 million, then to 628.4 million with inline active players.

`12d7c8e` retains ordinary choice preparation while search explores sibling moves. Compared with `b77418e`, all four fixed-depth chess fixtures preserved nodes, scores and lines and ran 1.08–1.10× as fast. The rook ending's 10,000-node profile fell from 420.0 million to 399.0 million instructions. The latest one-thread Stockfish run measured 10.02–22.04% across the six positions, with 170,561 NPS in the rook ending. The 50% threshold remains open.

Verification covered the release workspace, Clippy, the three slow perft tests, 15 unchanged protocol position keys, the production build, Svelte diagnostics, 70 browser search tests and 10 server tests. Raw measurements are under `target/monumla-bench/chess-throughput-dec/` with the prefixes `shared-compact-turns`, `shared-inline-player` and `shared-action-context`.

## Shared runtime benchmark update (2026-12-05)

[The complete matrix](latest-matrix.json) and [comparison chart](performance.png)
compare `b07f0a4` with `90e5358` on all 15 native and 15 WASM cases. The
comparison uses the shipped release profiles for both revisions, including
ThinLTO in the candidate. Each binary warmed up for at least five runs and
1,000 ms of search before nine alternating measured repetitions. Native ran
on CPU 5 and WASM on CPU 4 of the same Ryzen 7 5800X.

The three depth-three chess cases finished **22.67–24.76× faster in native**
and **16.67–19.12× faster in WASM**. Scores, lines, and completed and
selective depths matched. Node counts changed, as they did in the international
checkers and solved tic-tac-toe cases. The other ten cases in each runtime
preserved work and answers. Eight native cases and nine WASM cases had
non-overlapping gains, including all three Battleship cases in each runtime.
Native empty 19×19 Go, native 3×3 tic-tac-toe, and WASM 5×5 tic-tac-toe
had overlapping timing ranges.

[The fixed-work history](performance-history.png) and [its journal](performance.json)
include these 17 observations and ten backfilled gains from the December
Battleship and chess rule changes above. Each comparison has its own measured
baseline. Raw reports and frozen binaries are under
`target/monumla-bench/chess-publish-dec/`. The native rerun is under
`verified/`. Its worker matched a clean-source rebuild byte for byte, and
all 15 snapshots matched the snapshots timed in WASM.

At completed depth seven, the capture barrier in `90e5358` reduced central
knights from 333,493 to 300,775 nodes and the rook ending from 38,194 to
31,454 against `ade12e1`. Both scores and principal variations matched.
Median time fell from 2,177 to 1,975 ms and from 168 to 138 ms, respectively.

[The Stockfish throughput chart](chess-throughput.png) and [checkpoint data](chess-throughput.json)
track eleven shared-engine revisions. At `90e5358`, the initial position
reached **209,168 NPS** and the rook ending reached **195,395 NPS**. Monumla
measured **11.04–25.66%** of Stockfish 19 across the six one-thread positions.
The rook ending remains the furthest from the 50% target.

[The strength report](latest-strength.json), [its chart](strength.png), and
[the internal Elo pools](elo-pools.json) now include the four December chess
pilots. The completed `a86fa7e` pilot scored 5–1–2 against `e9e2dc6` for
**+137 relative Elo**, with a conservative paired 95% interval of **−360 to
+854**. The other three pilots had all-win complete pairs and at least one
unfinished pair apiece. Their evidence supports no finite point estimate.
The earlier confirmed Stockfish estimate for `f05cb34` was 1437.0 Elo,
with a conservative paired 95% interval of 1195.5–1638.5.

The [calibration chart](elo-calibration.png) and [its data](elo-calibration.json)
include the first 12 games for `90e5358`. At Stockfish 19's UCI_Elo 1800
setting, Monumla scored **3 wins, 1 draw, and 8 losses**. All six color-swapped
pairs finished. The discovery sample estimates **1645.9 Elo** on the
Stockfish reference scale, with a conservative paired 95% interval of
**1083.9–2045.4**. This probe used the reference host's full-history
transposition identity. The production search also enables capture-based
reuse. The reference host now takes its configuration from the same
factory as the browser and the native search worker. A separate 48-game
production comparison uses the 1600 setting from the previous confirmed
rating and a fresh schedule with its own binary.

The frozen WASM rules replayed all **1,647 positions** from the 12 games
and verified the reported terminations. The audit and raw calibration
runs are under `target/monumla-bench/chess-publish-dec/verified/`.

## Early transposition lookup (2026-12-05)

`c877d39` checks the shared transposition tables before terminal rule
queries. A usable cached bound avoids a second rules lookup for the same
position, and an ordering hint borrows its stored move. The native
15-case matrix preserved search work and answers. All 262 release
workspace tests and shared-search Clippy checks passed.

The four 30,000-node chess comparisons preserved scores, lines, and
stop reasons. Median elapsed time improved by 0.4–3.5%, with overlapping
observed ranges on all four positions. The rook ending's Callgrind
instruction references fell from 1.063 billion to 1.043 billion with the
same 4,608 transposition hits. Raw data is under
`target/monumla-bench/chess-throughput-dec/shared-early-transposition-*`.

The [throughput history](chess-throughput.png) now includes `c877d39`.
The shared worker reached **11.62–23.64%** of Stockfish 19 across the six
positions. The rook ending measured **205,350 NPS** against Stockfish's
**1,766,827 NPS**, so it still sets the lowest ratio against the 50% target.

## Production chess rating (2026-12-05)

The [rating chart](elo.png) and [rating data](elo.json) now use the completed
48-game comparison for `c87cfff`. The shared engine scored **19 wins, 0 draws,
and 29 losses** against Stockfish 19 set to **1600**, at **120s+1s** with
one search thread per engine. All 24 swapped-color pairs finished by
checkmate. The estimate is **1526.5 Elo** on the Stockfish reference scale,
with a conservative paired 95% interval of **1316.2–1720.9**. The previous
confirmed interval overlaps this result.

The frozen WASM rules replayed all **4,863 positions** and verified the
terminations. The runner preserved completed games across interruptions and
resumed the original schedule. The frozen builds and raw runs are under
`target/monumla-bench/chess-publish-dec/production-reference/`.

## Shared variation paths (2026-12-05)

`893e1c4` shares variation suffixes between the search, transposition
tables, and resumable root. Reports still return the same ordered moves.
All 15 native matrix cases preserved the work and answers. All 262
release workspace tests and all three slow chess perft tests passed.

On the four 30,000-node chess comparisons, median elapsed time fell by
1.3–2.2% with the same depth, scores, lines, and stop reasons. The rook
ending improved from 134.2 to 131.3 ms with non-overlapping observed
ranges, and Callgrind instruction references fell from 1.043 to 1.034
billion. Raw data is under
`target/monumla-bench/chess-throughput-dec/shared-variation-path-*`.

In the six-position [throughput suite](chess-throughput.png), the
shared worker measured **11.81–25.92%** of Stockfish 19. The floor was the
rook ending at **204,061 NPS** versus **1,727,456 NPS**.

The full matrix now compares `893e1c4` with the previous checkpoint, `90e5358`.
All 30 native and WASM cases preserved completed and selective depth, nodes,
samples, score, principal variation, ranked lines, and stop reason. Native
chess ran 1.013–1.029× as fast, and WASM chess ran 1.022–1.024× as fast.
Nine cases had non-overlapping timing ranges in favor of `893e1c4` and
were added to the fixed-work history. The three
slower WASM medians, in Go 19, Go 19 midgame, and Battleship damaged, had
overlapping ranges. Both revisions used thin-LTO release builds. The raw
matrices and frozen builds are under
`target/monumla-bench/chess-publish-dec/variation-checkpoint/`.
[Comparison chart](performance.png) · [Complete matrix](latest-matrix.json) ·
[Fixed-work history](performance-history.png)

## Shared variation chess rating (2026-12-05)

The frozen `893e1c4` build scored **27 wins, 0 draws, and 21 losses** in the
48-game match against Stockfish 19 set to **1600**, at **120s+1s** with one
search thread per engine. All games ended by checkmate across 24
color-swapped pairs.
The estimate is **1643.7 Elo** on the Stockfish reference scale, with a
conservative paired 95% interval of **1449.0–1847.6**. The interval overlaps
the previous confirmed result for `c87cfff`. [Elo chart](elo.png) ·
[Rating data](elo.json)

The frozen WASM rules replayed all **4,977 positions** and verified the
terminations. The audit found 18 optional draw-claim positions. Three
belonged to Stockfish in game 24, which Monumla won by checkmate. A draw
claim by an intended move was available on each of those three turns.
The frozen binaries, games, and audit are under
`target/monumla-bench/chess-publish-dec/variation-checkpoint/`.

## Shared ordinary action lists (2026-12-05)

`c3a5640` borrows prepared interactions when reading choices and shares the
ordinary legal-action list with interior search nodes. Those nodes sort
indices, keeping rule order for ties. All 30 native and WASM cases preserved
search work and results. All 262 release tests, three slow chess perft tests,
and shared-search Clippy checks passed. [Comparison](performance.png) ·
[Complete matrix](latest-matrix.json)

The 30,000-node rook ending went from **129.2 to 125.6 ms** versus `893e1c4`,
with non-overlapping observed ranges. Callgrind instruction references fell
from **1.034 to 1.004 billion** with the same score, principal variation,
and 4,608 transposition hits. The other three fixed-work chess positions
had overlapping ranges. Native Battleship setup was 2.0% slower in the
full matrix. A 15-repeat recheck reduced that difference to 0.4%, with
overlapping ranges.

The six-position same-core suite reached **12.26–25.51%** of Stockfish 19.
The rook ending measured **211,459 NPS** versus **1,724,893 NPS**. The
queenside ratio fell to **14.93%** in that run. A separate set of seven
alternating one-second searches on the same position gave nearly identical
medians and overlapping ranges for the two Monumla builds. Both runs are
retained. [Throughput history](chess-throughput.png) ·
[Checkpoint data](chess-throughput.json)

Four fixed-budget games against `893e1c4` finished by checkmate. The two
builds replayed and agreed on every move, and each color-swapped pair
repeated the same searched moves. The match checks play and legality.
The calibrated Elo still comes from the 48-game `893e1c4` match. Raw
measurements are under
`target/monumla-bench/chess-publish-dec/shared-action-list-checkpoint/`
and `target/monumla-bench/chess-throughput-dec/shared-order-by-index-*`.

## Incremental control and fingerprint hashing (2026-12-05)

`857db76` updates the shared control score using the core's tracked entity
edits when the parent score can be reused. It falls back to a full sum when
the tracking, teams, board dimensions, or weights require it. `9f54749`
batches writes to the public fingerprint and computes both internal hash
streams in one pass. Compatibility tests preserved the fingerprint values.

Compared with `c3a5640`, the combined build preserved all four 30,000-node
chess results and all three 10,000-node checks at 80, 160, and 240 game
plies. All those timing ranges overlapped. The rook ending's median moved
from 130.0 to 127.0 ms, and Callgrind instruction references fell from
**1.004 billion to 976.7 million** with the same score, principal variation,
depth, and 4,608 transposition hits.

All 30 native and WASM matrix cases preserved the work and results. Native
central knights and WASM Battleship damaged improved by 2.9% and 6.0% in
throughput with non-overlapping ranges versus `c3a5640`. Both rechecks
against the last accepted binaries in the timing journal had overlapping
ranges. [Comparison](performance.png) · [Complete matrix](latest-matrix.json)

The evaluator checkpoint reached **12.24–26.98%** of Stockfish 19 in the
six-position suite. The combined build reached **12.32–28.51%** with
**217,824 NPS** in the rook ending. The benchmark requires 50% in every
position. [Throughput history](chess-throughput.png) ·
[Checkpoint data](chess-throughput.json)

Both builds agreed on every move replay in four fixed-budget chess games,
and all four games ended by checkmate. All 264 release tests and three
slow perft cases passed. The published Elo remains the 48-game `893e1c4`
estimate. Raw results are under
`target/monumla-bench/chess-publish-dec/control-hash-checkpoint/` and
`target/monumla-bench/chess-throughput-dec/shared-incremental-control-*`
and `shared-batched-hash-*`.

## Repetition occupancy prefilter (2026-12-05)

`ee6ea87` uses the core's cached occupancy mask to reject impossible chess
repetition matches. Possible matches still compare the complete rule key,
including side, piece types and owners, castling rights, and effective en
passant. The capture identity queries the required en passant rights
directly. The occupancy cache also retains the occupied count for larger
boards through the shared board API.

Against `9f54749`, all four 30,000-node chess comparisons preserved their
work and results and used **7.2–8.2% less median time**, with non-overlapping
observed ranges. The rook ending went from **122.7 to 113.2 ms** and from
**976.7 to 921.8 million** Callgrind instruction references. It preserved
4,608 transposition hits. The 10,000-node checks at 80, 160, and 240 plies
of the same archived game preserved their work and used **6.7%, 26.2%, and
25.7% less median time**, respectively, with non-overlapping ranges.

The six-position same-core suite reached **13.21–33.55%** of Stockfish 19.
The rook ending measured **229,553 NPS** versus **1,737,091 NPS**. The
initial position reached **274,089 NPS**. The 50% target remains open.
[Throughput history](chess-throughput.png) · [Checkpoint data](chess-throughput.json)

All 30 native and WASM cases preserved work and results. Three matrix gains
had non-overlapping ranges. The timing history also includes the qualifying
chess comparisons against the frozen `893e1c4` baseline, adding four points
in total. [Comparison](performance.png) · [Timing history](performance-history.png)

All 267 release tests and three slow perft tests passed. Both builds
agreed on every move replay in four fixed-budget games. The new WASM build
also replayed all **4,977 positions** from the archived 48-game rating
match and matched the original audit, including all 18 draw-claim
opportunities. The calibrated rating remains tied to `893e1c4`. Raw results
are under `target/monumla-bench/chess-publish-dec/repetition-checkpoint/`
and `target/monumla-bench/chess-throughput-dec/shared-repetition-final-*`.

## Reuse ordinary move data (2026-12-05)

`61bc33d` shares the immutable data for ordinary chess moves with common
entity IDs across positions. The destination remains in the choice and the
rules still generate and apply every move through the shared runtime. Large
entity IDs and special moves use the ordinary map constructor.

Against `ee6ea87`, the three native chess matrix cases used **4.4–5.1% less
median time** with identical work and results. The knights and queenside
timing ranges were non-overlapping. The seven deeper fixed-node cases also
preserved their work and results. The rook ending used **884.3 million**
Callgrind instruction references at 30,000 nodes, down from **921.8 million**.
It preserved 4,608 transposition hits. Wall-clock samples in the deeper
runs had overlapping ranges.

All 30 native and WASM matrix cases preserved work and results. The timing
history records the verified native chess gains for knights and queenside.
The first WASM matrix measured slower Battleship setup and 3×3 tic-tac-toe
times with non-overlapping ranges. A 25-repeat recheck had overlapping
ranges and median times within 0.2% on both cases.
[Timing history](performance-history.png)

The six one-second native searches reached **13.95–33.97%** of Stockfish 19
on the same core. The rook ending measured **226,995 NPS** versus
**1,627,458 NPS**. [Throughput history](chess-throughput.png) ·
[Checkpoint data](chess-throughput.json)

All 268 release tests, three slow perft cases, and seven frozen-WASM audit
checks passed. Both builds agreed on every move replay in four fixed-budget
games, all ending by checkmate. The frozen WASM build reproduced all 4,977
positions and 18 claim opportunities from the archived rating match. The
calibrated Elo comes from the earlier 48-game `893e1c4` run. Raw results are
under `target/monumla-bench/chess-publish-dec/move-data-checkpoint/` and
`target/monumla-bench/chess-throughput-dec/shared-ordinary-move-data-*`.

## Hash shared choice data (2026-12-05)

`286b22f` builds ordering keys in the shared runtime from each choice kind and
the cached content fingerprint of its data. It includes the number and order
of choices, so replayed inputs and directly issued choices use the same key
when they contain equal data.

Against `61bc33d`, the 30,000-node rook ending went from **117.1 to 112.0
ms** median and from **884.3 to 851.8 million** Callgrind instruction
references. Compared directly against `ee6ea87`, the two changes together
used **7.4–9.8% less median time** across four 30,000-node chess fixtures,
with non-overlapping observed ranges for Italian and central knights. The
three archived prefixes at 80, 160, and 240 plies used **1.3–3.3% less median
time** with overlapping ranges. All seven preserved work and results.

All 30 native and WASM matrix cases preserved work and results. Timing
ranges overlapped in the direct comparison with `61bc33d`. Against
`ee6ea87`, WASM central knights used **4.5% less median time** with a
non-overlapping range, which is recorded in the timing history. The
25-repeat WASM rechecks against `ee6ea87` had overlapping ranges for
Battleship setup and 3×3 tic-tac-toe. [Comparison](performance.png) ·
[Timing history](performance-history.png)

The six one-second native searches reached **15.38–34.62%** of Stockfish 19
on the same core. The rook ending measured **218,876 NPS** versus
**1,423,156 NPS** and remains the furthest from the 50% target. Both engines
reported lower rook-ending NPS than at the preceding checkpoint.
[Throughput history](chess-throughput.png) · [Checkpoint data](chess-throughput.json)

All 268 release tests, three slow perft cases, and seven frozen-WASM audit
checks passed. Both builds agreed on every move replay in four more
fixed-budget games, all ending by checkmate. The calibrated estimate of
**1643.7 Elo** comes from the earlier 48-game `893e1c4` reference run.
Raw results are under `target/monumla-bench/chess-publish-dec/choice-digest-checkpoint/`
and `target/monumla-bench/chess-throughput-dec/shared-choice-data-digests-*`.

## Reuse move geometry and king safety (2026-12-05)

`3a57271` reuses destination lookups in ordinary chess move generation. The
normal king-safety calculation locates the king in the attack masks, and
castling reuses the check and attack results for the same position. The
rules still issue and apply those moves through the shared runtime.

All six 30,000-node chess cases and three archived 10,000-node prefixes
preserved their work and results against `286b22f`. The initial position
and queenside pressure used **5.9% and 4.2% less median time**, respectively,
with non-overlapping observed ranges. The Italian and Kiwipete medians
fell **5.7% and 5.4%**, with overlapping ranges. The central-knights result
varied in the first run. A 15-repeat run on CPU 6 measured **2.9% less
median time** with overlapping ranges. Rechecks of the 80-, 160-, and
240-ply prefixes used **1.3%, 2.8%, and 0.7% less median time**, respectively,
with overlapping ranges.

At 30,000 nodes, Callgrind instruction references fell from **1,347.7 to
1,272.4 million** on the Italian position and **851.8 to 839.0 million** on
the rook ending. The rook ending kept 4,608 transposition hits.

All 30 native and WASM matrix cases preserved work and results. The three
chess cases used **3.1–4.3% less native median time** and **6.4–7.9% less
WASM median time**. The first WASM matrix measured slower Go 9×9 and two
Battleship cases with non-overlapping ranges. A 25-repeat recheck had
overlapping ranges and median times within 1.4% on all three cases.
[Comparison](performance.png) · [Timing history](performance-history.png)

The six one-second same-core comparisons reached **13.58–36.76%** of
Stockfish 19. The initial position reached **295,228 NPS**. The rook ending
reached **235,619 NPS** compared with **1,734,882 NPS** for Stockfish. Both
measured more rook-ending NPS than at the preceding checkpoint. Stockfish's
larger increase reduced Monumla's measured share on that position.
[Throughput history](chess-throughput.png) · [Checkpoint data](chess-throughput.json)

All 270 release tests, three slow perft cases, and seven frozen-WASM audit
checks passed. Both builds agreed on every move replay in four fixed-budget
games, all ending by checkmate. The archived 48-game rating match reproduced
all **4,977 positions** and **18 draw-claim opportunities**. The calibrated
**1643.7 Elo** estimate comes from the earlier `893e1c4` reference run.
Raw results are under `target/monumla-bench/chess-publish-dec/king-safety-checkpoint/`
and `target/monumla-bench/chess-throughput-dec/shared-king-safety-final-*`.

## Share timeline branches and prefilter intended draw claims (2026-12-05)

`c169200` commits each simulated turn on a branch that shares the parent
history. It avoids copying the redo stack and materialized history view.
The fork uses the same commit validation as an ordinary turn. Against
`3a57271`, all nine fixed-node chess checks preserved their work and results.
The rook ending used **6.5% less median time**, with overlapping ranges.

`14614d2` checks whether the board occupancy after a quiet non-pawn move
occurred twice before projecting a threefold claim. Every surviving move
still goes through the full ordinary position-key check. The filter keeps
ordinary projection for captures, pawn moves, special moves, and positions
outside the fast path's validation conditions.

At 10,000 nodes, the 160-ply archive prefix went from **381.4 to 183.1 ms**
and the 240-ply prefix from **294.5 to 152.6 ms**, with non-overlapping
observed ranges and identical answers. The 160-ply profile projected
**13,961** moves, down from **79,106**, and used **1,556.5 million**
Callgrind instruction references, down from **3,326.4 million**. The six
30,000-node searches and the 80-ply prefix also preserved work and results.
Four other archived prefixes preserved work and results with overlapping
timing ranges.

All 30 native and WASM matrix cases preserved work and results, with
overlapping timing ranges. The native Go 19×19 midgame benchmark had a
slower median in the main matrix. A same-work recheck on CPU 6 measured
**1.4% less median time**, also with overlapping ranges.
[Comparison](performance.png)

The six one-second same-core comparisons reached **14.61–35.99%** of
Stockfish 19. The rook ending measured **250,609 NPS** versus **1,714,772
NPS** for Stockfish. [Throughput history](chess-throughput.png) ·
[Checkpoint data](chess-throughput.json)

All 273 release tests, three slow perft cases, and seven frozen-WASM audit
checks passed. Both builds agreed on every move replay in four fixed-budget
games, all ending by checkmate. Replaying the archived rating match
reproduced **4,977 positions** and **18 draw-claim opportunities**. The
calibrated **1643.7 Elo** estimate comes from the earlier `893e1c4` reference
run. Raw results are under
`target/monumla-bench/chess-publish-dec/repetition-projection-checkpoint/`
and `target/monumla-bench/chess-throughput-dec/shared-{fork-turn,repetition-projection}-*`.
