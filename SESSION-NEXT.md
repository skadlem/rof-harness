# Session handoff · 2026-11-26

## Pick up here: Phase 1 + Phase 1b zero-spend engineering & cleanup landed; ready for Phase 2 at `18:00 UTC+8` (`¥142.99 CNY`)

Phase 1 + Phase 1b (peak-window zero-spend engineering, disk cleanup, and policy/doc sync) landed cleanly across all crates and Harbor adapter tooling:

- **Zero-change rollback suppression (`crates/agent-loop`, `crates/snapshot`):**
  - Added `TreeService::head` and `TreeService::reset_to` (`git reset --hard` + `git clean -fdq` without `-x`, preserving `.git/info/exclude` sidecars) in `crates/snapshot/src/git.rs`.
  - Gated failed-batch and completion-predicate rollbacks (`ROLLBACK_NOTICE` + `tree.rollback()` + `refund_batch`) on `!diff.changed.is_empty()` (`has_changes`) in `crates/agent-loop/src/proof.rs` and `run.rs` (eliminates spurious notices on read-only non-zero commands while still rolling back empty/binary new files that yield `0` `@@` hunks).
- **Container `WORKDIR` auto-detect + `--allow-path DIR` (`crates/tools-std`, `crates/rof`, `tools/harbor_rof.py`):**
  - Added `Policy.extra_roots`, `Policy::resolve_path`, `Policy::resolve_path_with_root`, and `Policy::match_root` (preserving `resolve_under` unchanged, enforcing `.git` write-deny, symlink containment, and secret globs across all roots, and keeping the legacy `/app/` alias fallback when unmatched).
  - Wired repeatable `--allow-path DIR` in `crates/rof/src/cli.rs` + `main.rs` (rejects relative paths, `/`, `/logs`, `/tests`).
  - Wired `RofOptions.workdir = "auto"` (runs container `pwd` probe with `/app` fallback) and `RofOptions.allow_paths` in `tools/harbor_rof.py`.
- **Container `ENV`, output/timeout caps & `same_action_cycles` (`crates/tools-std`, `crates/rof`, `tools/harbor_rof.py`):**
  - Raised `VIEW_CAP` (`16_384 -> 32_768`), `OUT_CAP` (`8_000 -> 32_000`), and `EXEC_TIMEOUT` (`300s -> 600s`, per-policy `Policy.exec_timeout` + `--exec-timeout-secs N`).
  - Added opt-in `Policy.inherit_env` (`--inherit-env on|off`) + `Policy.redacted_env` in `tools-std`/`rof` (`runner.rs` inherits process env while always withholding `*_API_KEY`, malformed names, and `--api-key-env`), addressing the `21/66` (`31.8%`) TB 4.1.0 `Dockerfile`s setting non-`PASS_ENV` container `ENV` vars.
  - Added `--same-action-cycles N` (`0` disables the repeat tripwire).
  - Updated `tools/harbor_rof.py` defaults to the TB 4.1.0 discovery baseline (`workdir="auto"`, `allow_paths=["/workspace", "/output", "/data"]`, `inherit_env=True`, `budget_tokens=0`, `budget_steps=400`, `budget_actions=800`, `budget_usd=2.0`, `budget_wallclock_secs=7200`, `max_tokens=0`, `observation_keep=1000`, `thinking_keep=1000`, `workflow="minimal"`, `exec_output="head-tail"`, `rollback_scope="errors"`, `exec_timeout_secs=600`, `same_action_cycles=10`, `stream=True`).
- **Warm-repair adversarial `--review on` (`crates/rof`, `tools/harbor_rof.py`):**
  - Upgraded `review_registry` to include `exec` alongside `view`/`search`, raised `REVIEW_MAX_CALLS = 16` (`was 2`) and `REVIEW_PATCH_CHARS = 32_000` (`was 12_000`), added fenced/balanced JSON extraction in `parse_review_finding`, reset workspace via `tree.reset_to(&pre_review_head)` after review to erase reviewer `exec` side effects, and switched repair to warm continuation via `state.reset_for_input()` + `agent_loop::run` on primary `LoopState` (preserving prefix cache and appending to the primary WAL).
  - Wired opt-in `RofOptions.review: bool = False` in `tools/harbor_rof.py`.
- **`≤1.3×` discovery guardrail lifted + ablation doc drift fixed:**
  - Owner directive (`2026-11-26`): tokens-per-solved-task is **uncapped** during capability discovery (`AGENTS.md`, `research/DECISIONS.md`, `docs/decisions.md`, `docs/roadmap.md`, `docs/research-next-steps.md`); still log token and live CNY/USD ratios under hard campaign/trial balance caps.
  - Corrected `docs/experiments/2026-11-26-tb41-dev-ablation-self-verify-shell.md:24` to match `run_ablation.py` (`openai/deepseek-flash`, `budget_steps=200`, `budget_actions=400`, `budget_usd=0.80`, `budget_wallclock_secs=7200`, `observation_keep=1000`, `thinking_keep=1000`, `rollback_scope="all"`).

### Start here in Phase 2 (off-peak window `≥18:00 UTC+8`, 50% off)

1. **`target/tb41-slice-preflight-20261126/` oracle preflight completed (`3/6` passed):**
   - **Passing (`3` added to Phase 2 dev slice, `9` dev tasks total):** **`layout-config-recreation2`** (`1.0`, `9/9`, `1427.43s`), **`freecad-platform-drawing`** (`1.0`, `3/3`, `2288.53s`), **`intrastat-meldung`** (`1.0`, `47/47`, `740.89s`) — recorded in `expanded-dev-candidates.json` and `preflight-results.jsonl`.
   - **Excluded (`3`):** `layout-config-recreation` (`EnvironmentStartTimeoutError`, `909.96s`), `protein-autointerp-disulfide` (`0.0`, `0/2`, `743.52s`), `vpp-loss-divergence` (`EnvironmentStartTimeoutError`, `1208.59s`).
   - `target/tb41-phase2-20261126/run_phase2.py` dynamically resolved all **9** passing dev tasks (`--phase all --dry-run` = 18 trials).
2. **Run clean post-fix control baseline (`~¥4–8 CNY` off-peak):**
   - Committed at `ae7516a` with clean frozen bundle `target/phase1-runtime-20261126/rof` (`runtime-bundle-97f88014c62dc1f2`, SHA-256 `97f88014c62dc1f24d91ce8c5e0484b434b4a2a3b08ea35bdb026dea3f0413ee`).
   - Prepared & dry-run verified runner: `target/tb41-phase2-20261126/run_phase2.py` (`PYTHONPATH=~/.local/share/rof-tb/work/campaign/harbor-rootlogfix:/home/madiyar/prod/rof-harness ~/.local/share/uv/tools/harbor/bin/python target/tb41-phase2-20261126/run_phase2.py --phase control`, then `--phase all` for paired `--review on` and `--phase resample` for `control_r2`).
   - Uses updated `RofAgent` defaults (`workdir="auto"`, `allow_paths=["/workspace", "/output", "/data"]`, `inherit_env=True`, `budget_tokens=0`, `budget_steps=400`, `budget_actions=800`, `budget_usd=2.0`, `budget_wallclock_secs=7200`, `max_tokens=0`, `observation_keep=1000`, `thinking_keep=1000`, `workflow="minimal"`, `exec_output="head-tail"`, `rollback_scope="errors"`, `exec_timeout_secs=600`, `same_action_cycles=10`, `stream=True`) across the 9-task dev slice.
3. **Run paired single-knob `--review on` ablation (`~¥8–14 CNY` off-peak):**
   - Compare Control vs `review=True` (`--phase all` interleaves them) + token-matched resampled Control (`--phase resample`) on dev tasks; confirm survivors on the `4` untouched holdouts (`pretrain-shard-corruption`, `kv-live-surgery`, `coq-block-bound`, `vf2-speedup-networkx`) only after a dev win. Keep `deepseek-v4-pro` excluded.

### Live state (2026-11-26 16:37 UTC+8, DeepSeek PEAK window until `18:00 UTC+8`)

1. **Balances:** Pi key (`~/.pi/agent/auth.json`): **`¥142.99 CNY`** (`USD: -0.06`). `.env.deepseek`: **`$0.14 USD`**. Cumulative campaign live spend `~$6.26 USD` (`<$10`). `~/.config/jcode/deepseek.env` is dead; do not use it.
2. **Off-peak schedule (`api-docs.deepseek.com`):** Peak Mon–Fri `01:00–04:00 UTC` (09:00–12:00 UTC+8) and `06:00–10:00 UTC` (14:00–18:00 UTC+8); **50% off all other hours**.
3. **Active policy:** Tokens-per-solved **uncapped** during capability discovery (`2026-11-26`); drop `--shell on` alone (`0` gain at `1.73×` CNY); Harbor discovery defaults updated (`inherit_env=True`, `head-tail`, `errors`, `minimal`, `workdir="auto"`, `allow_paths`, `budget_usd=2.0`, `400`/`800`, `exec_timeout_secs=600`, `same_action_cycles=10`) while host `rof run` safety defaults stay strict (`inherit_env=false`, allowlist); keep `4` holdouts untouched.
4. **Frozen runtime & verification (Phase 1 + Phase 1b, commit `ae7516a`):**
   - Runtime bundle: `target/phase1-runtime-20261126/rof` (SHA-256 `97f88014c62dc1f24d91ce8c5e0484b434b4a2a3b08ea35bdb026dea3f0413ee`, Harbor version `runtime-bundle-97f88014c62dc1f2`).
   - Verification green: `483` Rust tests passed (`+ 2` ignored live-smoke), `cargo clippy --workspace --tests -- -D warnings` clean, `cargo fmt --all -- --check` clean, `48/48` Python tests (`tools/test_*.py`) + `tools/harbor_rof.py` passed; Phase 2 dry-runs (`--phase all` 18 trials / 9 tasks, `--phase resample`, fail-closed `--tasks` holdout guard) green.
   - Prior raw ledgers kept (`jobs/` cleaned for disk headroom): `target/tb41-ablation-20261126/`, `target/tb41-slice-preflight-20261125/slice-manifest.json`, `target/tb41-floor-20261125/`.

Disk: `/mnt/models` **`17.52 GiB` free** (`61%` used); `/` **`6.52 GiB` free** (`96%` used). Build with `CARGO_INCREMENTAL=0`.

## Earlier 2026-11-26 (WAL audit & dev ablation)

- **Zero-spend ablation WAL audit (`2026-11-26-tb41-ablation-wal-audit`):** Audited all `14` ablation WALs (`100%` parity), proving `--exec-output head-tail`, `--rollback-scope errors`, and `--workflow minimal` non-causal on Tasks 1–4 (`0/74` reverted edits, `57/74` read-only `exec` rollbacks, `4/74` tool-root escapes on `/output` or `/workspace`, `0/61` hidden error tails) and isolating `--self-verify +9` (`bun +7` post-hold, `heat-pump +2` pre-hold, `cargo` MTOW bug, `foodstuff` radiochemistry miss).
- **Harbor stdout guard + ablation record (`bd57f48`):** Fixed `result.stdout or ""` in `tools/harbor_rof.py` + unit test (`45` Python tests OK) and recorded the `14/15` Pi-key ablation ([2026-11-26-tb41-dev-ablation-self-verify-shell](docs/experiments/2026-11-26-tb41-dev-ablation-self-verify-shell.md), `¥7.93 CNY`, `¥143.05 → ¥143.01 CNY`).
- **Opt-in wallclock & self-verify plumbing (`e5684fb`):** Added `--budget-wallclock-secs` and `--self-verify on|off` (`324` Rust tests, clippy, fmt clean; defaults unchanged).

## Done 2026-11-25

- **TB4.1 floor calibration, preflights & trace/`goose/` audits (`2026-11-25-tb41-floor-and-trace-audit`):** 5/6 free oracle preflights passed (`reward=1.0`); froze 5-dev / 4-holdout TB4.1 CPU split; completed `gemini-4-hydrogen` WAL audit + `opencode/hy4-flash-free` `goose/` diff (exposing `--review on` 2-call/12K-cut/cold-repair flaws); ran 4 dev floor trials (`$0.73` live, `.env.deepseek` `$0.87 → $0.14`, **98.6% cache**, `1/3` graded solves + `1` `InfraFailure` on `freight-dispatch-shift`, separate replay `6/9` `reward=0.0`). Defaults unchanged.

- **Off-peak streaming + append-only pass (`bdef143`):** 4/4 TB4.1 CPU tasks completed cleanly
  with `0` timeouts, `0` `usage_unknown`, `20` WAL rollback notices (0 destroyed writes), `95.5%–98.0%` prefix cache hit,
  `66/85` subtests passing (3/4 declared Done voluntarily at `$0.06–$0.19` live/run), `$0.71`
  live / `$1.4171` peak (`0/4` binary solves; defaults unchanged)
  ([2026-11-25-tb41-offpeak-streaming](docs/experiments/2026-11-25-tb41-offpeak-streaming.md)).
- **SSE idle-timeout & `usage_unknown` fix (`47e9811`):** removed client-wide `reqwest`
  `.timeout(REQUEST_TIMEOUT)` so SSE streaming uses per-phase/per-chunk idle timeouts (fixing the
  600 s timeout silent double-billing bug), added `Response.usage_unknown` propagation to
  `agent-loop` (`provider-usage-unknown` + cleared `cost_usd`), and wired opt-in Harbor
  `stream: bool = False` → `--stream on`.
- **Uncapped-token plumbing (`bd482ba`) & peak calibration pair (`256bdc2`):** added
  `--budget-tokens 0` (uncapped; omitted from `budget_line()`), `--budget-spend-cents N` / Harbor
  `budget_usd`, `--max-tokens 0|omit` (omitted on wire → DeepSeek 64K default), and raised
  `MAX_TOKENS_CEILING` `32_768 → 393_216` (DeepSeek 384K ceiling). Verified 11 coding-agent
  harnesses (0/11 cap cumulative gross tokens). Free oracle preflights on shortest TB4.1 tasks:
  `photonic-waveguide-routing` (0.75 h) **1.0**, `html-js-filter` (0.75 h) excluded
  (`VerifierTimeoutError`). Paired peak calibration on `photonic-waveguide-routing` confirmed
  `append_1000` lifted cache hit `62.4% → 92.9%` (`99.5%` steady-state, 7.1× lower cache-miss
  spend) and caught the 600 s non-streaming timeout bug
  ([2026-11-25-tb41-uncapped-calib](docs/experiments/2026-11-25-tb41-uncapped-calib.md)).
- **Behavior-preserving cleanup (`1aef3fa`):** removed `crates/trace`, 3 unused Cargo deps
  (`eval/tokio`, `bets/serde_json`, `agent-budget/serde_json`), unwired Bet C (`bets/src/race.rs`),
  test-only `drive_tick` + `EffectGate` + no-op `ContextAssembler`, 0-caller `eval`/`snapshot`/
  `provider`/`tools-std`/`agent-event` APIs, and duplicated `cli.rs`/`eval_cmd.rs`/`rof` setup
  and runner logic (−3,760 net LOC across 86 files; 522 Rust + 41 Python tests green; deleted
  merged local branch `docs-housekeeping`).
- **Pre-benchmark bug fixes & WAL metadata (`5159e17`):** fixed `write("/app/<newdir>/<file>")`
  parent creation via shared `policy::strip_app_alias`, aligned `TreeService::is_repo` with
  `workdir_state`'s `.git/HEAD` check, routed `MultiEdit` through `common::overwrite`, dropped
  lock before `kill_tree().await` in `ProcessTool`, propagated `cancel.child_token()` to agent-tree
  children, persisted optional `raw_stop_reason` and `attempts` on WAL `Assistant` rows, and fixed
  `USAGE`/`EVAL_USAGE`/`decisions.md` drift (526 Rust tests green).
- **Strategic pruning (`0aab2ab`):** retired legacy `rof eval`, `crates/eval/`, and four frozen
  historical Slice A scripts (`triage_report.py`, `envelope_report.py`, `readme_chart.py`,
  `deliverable_ab1.sh`) (−7,682 net LOC; 463 Rust + 41 Python tests green).
- **Harbor adapter reliability (`dd4f8a6` + post-screen JSONL fix):** switched Debian `git` install
  to `--no-install-recommends` (78 → 49 packages, fixing `bun-sourcemap-leak` 360 s setup timeout),
  and replaced `.splitlines()` with `.split("\n")` in `tools/harbor_rof.py` and
  `tools/rof_candidates.py` after Unicode line separators (`\u2028`/`\u2029`) in `music-harmony`
  PDF output silently dropped usage to `null` on 6/12 runs.
- **48-run TB4.1 option screen:** completed 48/48 with 0 infra errors, 0/48 solved
  ([2026-11-25-tb41-option-screen](docs/experiments/2026-11-25-tb41-option-screen.md)).

## Done 2026-11-24

- **Docs housekeeping** (merged 2026-11-24): 49 notes condensed under a
  decision-bearing rule (keep every conclusion, caveat and our own measurement; external
  side detail and finished plan items collapse to pointers). Tracked `.md` words
  104,955 → 74,791 (−29%). `roadmap.md` is now open work only; its history moved to
  `decisions.md`. Superseded/void notes are stubs (full text in git at `ebf720b`;
  `NEXT.md` original in `target/docs-housekeeping-originals/`). Corrections, checked
  against raw reports: envelope arm 10 of 11 token halts (not 5), easy-miss binary
  `af0002b`, `hf-model-inference` 3 of 4 recorded runs solved. From the note's own
  table: slice-a-vs-published has four ≥0.88 misses (adds `sam-cell-seg`). Recount of a
  lost script: reread census 59 of 1,698 (original 61). Originals, drafts, logs and
  checks: `target/docs-housekeeping-originals/hk/` (`STATUS.txt` is the ledger).
  Untouched by choice: `docs/decisions/design*.md` and `docs/architecture/design.md`
  (reviewed briefs).
- [Harness audit](https://claude.ai/artifact/7SUFD4vh2TaUC4DskWZeAG): 109 choices with
  backing labels; inventories in `target/no-evidence-census-20261124/`.
- [No-evidence census](docs/experiments/2026-11-24-no-evidence-census.md): zero model
  calls, 286 logged runs plus a nine-harness source survey.
- `dbf52b6`: opt-in `--exec-output head-tail` and `--rollback-scope errors` (unmeasured on
  benchmark tasks), plus default-on correctness fixes (exec/test descriptions drop
  "allowlisted" under `any`; adapter grades only exits 0/3/8, withholds usage after
  usage-unknown errors, versions trials by binary hash; hysteresis contract text).
- **Benchmark:** TB 4.1.0 CPU (2026-11-03), the only recent cheap option with a
  leaderboard; OpenThoughts-TBLite dropped (2026-02-20, fails the September cutoff).
- **Budget:** under $10 for this campaign.

## Agents

Pi DeepSeek flash children each start a rust-analyzer via pi-lens (0.5–1 GB): keep ≤ 6
concurrent on this 14 GB machine (2 concurrent worked reliably). OpenCode HY4 free failed
every task at 9 concurrent but worked cleanly at 1 concurrent. Gemini Hydrogen and Neon
(Antigravity) both handled codebase audits/refactors well (watch Neon individual quota).

## Repository

- `master` is pushed to `origin/master` through the 2026-11-25 streaming/calibration handoff
  (`bd482ba`, `256bdc2`, `47e9811`, `bdef143` + this handoff). CI's stale-reference guard skips
  `docs/`, `SESSION-NEXT.md`, and `NOTES_FOR_PI.md`. `goose/` is an untracked separate repo.
  Open from housekeeping: parked Slice A roadmap items (drop or keep?) and the unverified
  "20 driver invocations" line in `decisions.md`.
- Run adapter tests with Harbor's Python from `tools/` (`19/19` `test_harbor_rof.py` + `25/25`
  `test_rof_*` = `44/44` green; Rust workspace `provider-core`/`provider-openai`/`agent-loop`/
  `rof` tests + `clippy --tests -- -D warnings` + `cargo fmt --check` green). The pre-commit
  hook requires every `.md` under `docs/` and the local research notes to appear in
  `docs/INDEX.md`.

## Evidence pointers

- [TB4.1 floor & trace/`goose/` audits](docs/experiments/2026-11-25-tb41-floor-and-trace-audit.md)
  (5/6 free oracles, 5-dev/4-holdout split, WAL/`goose/` audits, off-peak floor `1/3` graded solves:
  `payments-pipeline-fix` 1.0 `3/3` `$0.25` live + `1` `InfraFailure` on `freight-dispatch-shift`
  with separate `6/9` replay; **98.6% cache**, `$0.73` live USD, `.env.deepseek` `$0.14` left).
- [TB4.1 off-peak streaming pass](docs/experiments/2026-11-25-tb41-offpeak-streaming.md) (4
  Harbor runs: `append_1000` + `stream=True` + uncapped tokens; 0/4 binary solves, 66/85 subtests
  passing, 3/4 voluntary `Done`, 95.5%–98.0% cache hit, 0 timeouts, `$0.71` live / `$1.4171` peak).
- [TB4.1 uncapped calibration pair](docs/experiments/2026-11-25-tb41-uncapped-calib.md) (2 peak
  Harbor runs on `photonic-waveguide-routing`: `control_5_2` vs `append_1000`; confirmed prefix
  cache fix `62.4% → 92.9%` and exposed 600 s non-streaming timeout double-billing; `$1.88` live).
- [TB4.1 CPU option screen](docs/experiments/2026-11-25-tb41-option-screen.md) (48 Harbor runs
  at 300k: 0/48 solved across control, `exec_output`, `rollback_scope`, `max_tokens: 32768`;
  `$1.81` live / `$3.6813` peak; mechanisms verified, defaults unchanged).
- [Local harness checks](docs/experiments/2026-11-23-local-harness-checks.md),
  [budget-line A/B](docs/experiments/2026-11-23-budget-line-ab.md) (requests 1/4, legacy
  0/4, did not repeat; flag stays opt-in).
- ROF vs Hermes: both 18/18 on six internal multi-file tasks × 3 reps, mean billed tokens
  7,906.5 vs 40,527.9 (~80% fewer for ROF). Suite `~/.local/share/rof-crossbench/`, usage
  `~/.local/share/rof-cost/mf-billed-by-rep.json`.
- The earlier 8/8 environment-state claim was wrong (archived arm: 2/8 native passes);
  audit `target/tb41-cpu-baseline-20261123/fidelity-audit.json`.
- TB4.1 CPU preflight (`target/tb41-cpu-baseline-20261123/` & `target/tb41-oracle-20261125/`,
  tasks pinned at `4070d6cef56a`): oracle reward 1 on `photonic-waveguide-routing` (0.75 h),
  `music-harmony` (1.0 h), `bun-sourcemap-leak` (1.5 h), `heat-pump-warranty` (4.0 h),
  `ontology-kg-querying` (20.0 h), plus `freight-dispatch-shift` & `cargo-flight-dispatch` in
  `~/.local/share/rof-tb/datasets/tb41-next-slice-20261111-full/tasks/`; `production-planning`,
  `risk-scorer-replay`, `rs-archive-clone` fail in image build; `nextjs-performance` and
  `html-js-filter` ended in `VerifierTimeoutError`.
- Slice A faithful baseline 5/18 at 300k/60/120; 47 of 52 failures halted on tokens.
  Exclude `dna-insert`, `dna-assembly`, `make-mips-interpreter` from validating
  diagnosis-motivated changes (oracle solutions were read).
- Agent tree is opt-in and unwired from Harbor (`rof eval` retired in `0aab2ab`).
  `--rollback-scope errors` is built and screened (0/12 at 300k; stays opt-in); write-plus-exec
  workflow changes remain unbuilt.
