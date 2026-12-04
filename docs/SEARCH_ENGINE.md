# Universal search

`monumla-search` owns search, the default position estimate, move ordering, tactical continuations, and caching. An optional core `PositionScoreRule` supplies game knowledge as one position-and-perspective estimate; it defines no piece values or check-specific hooks. Game crates provide their ordinary `InteractionRules` and outcome rules. They have no search modules and do not depend on `monumla-search`.

`RuntimeDomain` is the single connection between the core runtime and the search algorithm. It enumerates complete turns through authoritative choices, including draft inputs, promotion options, and capture continuations. Selection cycles and duplicate completed turns are discarded. Returned actions contain the core `TurnInput`, so a browser worker can send them back for validation and replay through the same rules as a human move. `EntityActionPath` also lives in core; draughts rules use it for legal capture paths.

Rules can summarize the choices at the start of a turn and describe the effects of a unique one-step move. The shared runtime uses those summaries for mobility and quiescence. It replays the ordinary choice when search visits a deferred move. Choices that gather further input still run through full turn enumeration.

The WASM host registers the existing chess, Russian/international draughts, Go, Battleship, or tic-tac-toe rules. Its game-specific switches create ordinary rules and format notation; they do not implement search or evaluation. Go uses this same route, including pass and scoring-review choices. Resignation is discarded when a non-losing continuation exists, based on the declared outcome rather than an action name.

## Algorithm

- Iterative deepening with alpha-beta pruning and principal variation search.
- Aspiration windows, with full-window re-search when needed.
- Bounded transposition storage with verified 128-bit keys, score bounds, and depth/generation replacement.
- Principal variation, killer, history, and generic effect-based action ordering.
- Bounded quiescence over entity removals, transformations, and control changes. A lazy complete-turn witness permits early stand-pat cutoffs only when a non-losing quiet continuation exists. Rules can require an immediate response, so quiescence searches every legal evasion from chess check, including quiet king moves and blocks. Cached turn effects are inspected without cloning their states.
- Up to eight ranked root continuations (the browser exposes one, three, or five).
- Node budgets, cancellation, and progress after complete iterations.

Incomplete iterations preserve the last completed primary result. Cancellation before the first completed iteration returns no score or best action. It never substitutes the first legal action. Scores use a fixed perspective; explicit maximizing/minimizing roles support extra turns and allied players. History participates in position identity, including action data, so repetition and superko contexts are preserved. History records are shared between cloned branches.

The shared heuristic estimates entity control, centrality, and legal-choice mobility. It probes the ordinary rules to estimate movement capacity for entity types and their state, preserving enough surrounding entities to keep probes nonterminal. This avoids treating a piece as immobile simply because isolation ended the game. It contains no piece IDs, game-specific values, state-key names, or game-specific move generators. Terminal outcomes dominate heuristic scores; mate-distance adjustment prefers faster wins and slower losses. Heuristic values are not calibrated centipawns, Go territory, or win probabilities.

This is finite search, not perfect play. A draw under perfect play does not imply that bounded self-play must draw. The heuristic has limited strategic knowledge, particularly in Go; it is not comparable in strength to Stockfish or specialist Go engines. The alpha-beta algorithm targets deterministic, sequential, perfect-information games with two opposed utilities. Hidden information uses the separate shared sampling path described below. General chance nodes, simultaneous turns, and independent multiplayer utilities are not implemented.

## Hidden information and placement games

The optional core `InformationRule` defines player visibility and valid completion of an observation into a possible world. It contains no search code. `RuntimeDomain` delegates these constraints to the rules; `analyze_information` owns sampling and action comparison. Ordinary perfect-information analysis rejects hidden-information domains rather than reading private authority accidentally.

While a Battleship game is live, workers receive a freshly projected timeline with **no enemy entities, no private seeds, no historical or redo states**. At a terminal result both fleets become public; undoing to a live position restores fog. Results replay only the core `TurnInput` against the authoritative game, which resolves the actual shot. The perspective follows the active player, including extra turns after hits. Setup uses the same ordinary choices and validation as human input.

The shared sampler compares every available root action against the same candidate worlds and publishes only complete batches. Completed sample totals survive worker chunks. It evaluates the resulting public observation, reporting one-step estimates and the number of sampled layouts rather than claiming a deep perfect-information search. The fleet constraint solver enforces the ten-ship composition, straight hulls, board edges, no touching (including diagonals), all public hits, misses, and sunk hulls. The initial completion uses backtracking, then pairwise Gibbs updates draw uniformly from legal replacements for two ships. Replacing pairs lets the chain reconsider which remaining ship length explains a hit. The stationary target is uniform over legal labeled fleets under the stated constraints; a finite chain may remain correlated and has no convergence guarantee at a particular budget. Completed layout counts are **not independent effective sample sizes**. Neither the utility scores nor their grades are calibrated win probabilities or Elo.

A hit constrains completions to cover that square, naturally concentrating subsequent candidate shots around compatible hulls. Regression tests require a certain adjacent continuation to outrank the farther square that is occupied only by a compatible four-deck hull. A small exhaustive legal-pair model verifies the Gibbs draw distribution. A sunk ship fixes its known hull and excludes neighboring water. No algorithm receives the true enemy orientation or untouched deck positions. Tests replace the actual enemy fleet and compare observations and fixed-budget recommendations, replay both players' worker inputs, and play a sampled match to a real terminal result.

Tic-tac-toe uses ordinary alpha-beta search with a position estimate based on open winning lines. Presets include 3×3/connect-3, 4×4/connect-3, 5×5/connect-4, and 7×5/connect-5; custom boards allow each dimension from 3 through 9 and a reachable winning length. Solved 3×3 self-play is tested to draw.

## Move review across rulesets

Core turn records retain the generic `TurnInput` accepted by the interaction driver. Resetting an unplayed draft clears that trace. Directly recorded/imported turns can have an empty trace; this remains backwards-compatible on deserialization.

Chess, checkers, Go, and tic-tac-toe use the shared equal-horizon review. For hidden-information games, `reviewSnapshot` carries only the actor's **pre-move observation** and recorded input, without the authoritative outcome or private history. The same sampled worlds evaluate the played choice and every alternative. A lucky hit and an unlucky miss from identical prior knowledge therefore receive identical estimates. Tests exercise both outcomes explicitly.

Sampled review reports its layout count, uses variance between blocks to estimate noise, and suppresses strong classifications when the available evidence is inadequate. Block errors remain approximate for finite correlated chains. The UI labels this basis separately from search depth, shows readable quality names and colored symbols in analysis mode, and hides assessments during ordinary play. Setup actions receive a preparation label rather than a fabricated strategic grade.

## Browser

**Play** defaults to a computer opponent, which moves automatically. Choose a side or a local opponent; thinking time is under engine settings. Engine scores, suggestions, and assessments are hidden in Play.

**Analysis** starts a background worker automatically and deepens until paused or a resource limit is reached. It shows the last completed score, ranked continuations, and ranked candidate arrows on the board, without number badges. The best arrow is blue; alternatives fade in grey. Two-to-one leaps follow an L-shaped path. Selecting a line emphasizes its arrow. Settings control lines, arrows, evaluation, assessments, and coordinates. Evaluation is labeled as a generic heuristic. Entering Analysis starts a separate cancellable game review, beginning with the latest played move. It searches the best move and the played candidate from the same original position and compares their scores at the same completed depth. History entries and the last-move badge show the resulting assessments; tooltips give depth, score loss, and the preferred move. Shallow searches remain unassessed except when a large tactical loss is already visible. These are heuristic assessments, with no fabricated opening-book labels.

Move navigation supports buttons, history entries, and left/right arrow keys. Position changes, imports, mode changes, and unfinished turns cancel obsolete workers. Each result is tied to the original position and is revalidated before application. Bot play retries with a longer budget when its first iteration cannot complete. Undo pauses computer play so it does not immediately replay the undone move. FEN/PGN controls and game actions are in collapsible sections.

Workers keep the UI responsive. Cancellation yields between bounded chunks while a persistent `SearchSession` retains transpositions and completed iterations. Node/deadline checks occur between nodes, so one rule-generation call can exceed the nominal deadline. Browser analysis has a ten-minute, 50-million-node, depth-32 cap per run; resume starts a new run. The generic turn enumerator has a 128-input continuation guard and bounded action cache.

## Verification

```sh
cargo test --workspace
cargo run --release -p monumla-wasm --example analyze -- chess 2 10000
cargo run --release -p monumla-wasm --example analyze -- checkers 4 10000
cargo run --release -p monumla-wasm --example analyze -- checkers-international 4 10000
cargo run --release -p monumla-wasm --example analyze -- go 1 10000
pnpm check
pnpm test:browser
```

Tests compare abstract trees with exhaustive minimax, check caching and budgets, and search a new rules-only take-away game without a game search implementation. Host tests cover every built-in game, worker-style action replay, stale results, incomplete search, promotion continuations, mate, the reported chess midgame, the queen-hanging regression, and equal-depth move review. Browser tests cover automatic computer play, analysis-only hints, Go analysis, navigation, cancellation, settings, and desktop/mobile layout.

## Playing strength

Use [matches against Stockfish](../benchmarks/stockfish/README.md) as the chess strength benchmark for the shared engine. The runner saves matched color pairs, settings, per-move statistics, and PGNs. Rule tests and search-tree tests remain correctness gates; they are not playing-strength measurements.
