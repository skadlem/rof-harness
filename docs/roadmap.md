# Roadmap

Ordered and spend-gated plan of open work. Decision records and measurements live in
[decisions](decisions.md); current state, deferred gates and campaign handoff live in
[research-next-steps](research-next-steps.md).

## Open work (ordered)

1. **TB4.1 CPU capability loop (`0/48` at 300k → `1/3` floor → Phase 1+1b & Phase 2 dev → 4-holdout gate `2/13` vs `2/13`, 2026-11-25..29):**
   [2026-11-25-tb41-option-screen](experiments/2026-11-25-tb41-option-screen.md),
   [2026-11-25-tb41-uncapped-calib](experiments/2026-11-25-tb41-uncapped-calib.md),
   [2026-11-25-tb41-offpeak-streaming](experiments/2026-11-25-tb41-offpeak-streaming.md),
   [2026-11-25-tb41-floor-and-trace-audit](experiments/2026-11-25-tb41-floor-and-trace-audit.md),
   [2026-11-26-tb41-dev-ablation-self-verify-shell](experiments/2026-11-26-tb41-dev-ablation-self-verify-shell.md),
   [2026-11-26-tb41-ablation-wal-audit](experiments/2026-11-26-tb41-ablation-wal-audit.md),
   [2026-11-27-tb41-phase2-control-and-review](experiments/2026-11-27-tb41-phase2-control-and-review.md),
   [2026-11-27-tb41-phase2-wal-audit](experiments/2026-11-27-tb41-phase2-wal-audit.md),
   [2026-11-27-tb41-phase2c-self-verify](experiments/2026-11-27-tb41-phase2c-self-verify.md),
   [2026-11-28-tb41-phase2c-residual-miss-audit](experiments/2026-11-28-tb41-phase2c-residual-miss-audit.md),
   [2026-11-28-tb41-phase2-resample-control](experiments/2026-11-28-tb41-phase2-resample-control.md),
   [2026-11-28-tb41-phase2-self-verify-v2](experiments/2026-11-28-tb41-phase2-self-verify-v2.md), and
   [2026-11-29-tb41-holdout-self-verify](experiments/2026-11-29-tb41-holdout-self-verify.md).
   Plumbing landed in `bd482ba` + `47e9811` (uncapped tokens, USD spend cap, omitted `max_tokens`,
   384K ceiling, SSE per-chunk idle timeout, `usage_unknown` propagation, Harbor `stream`), `e5684fb`
   (opt-in `--budget-wallclock-secs` and `--self-verify on|off`), `bd57f48` (`harbor_rof.py`
   `stdout=None` guard), `ae7516a` (Phase 1+1b: zero-change rollback suppression, `workdir="auto"`,
   repeatable `--allow-path`, `--inherit-env`, `VIEW_CAP`/`OUT_CAP`/`EXEC_TIMEOUT` lifts,
   `--same-action-cycles`, warm adversarial `--review on`), and `60c02c8` (`REVIEW_MAX_CALLS = 48`
   + forced toolless final verdict). Earlier 4-task ablation + WAL audit (`12/12` clean) proved
   `--shell on` gave `0` subtest gain (`82/111`, `1.73×` CNY) and `--exec-output head-tail` +
   `--rollback-scope errors` + `--workflow minimal` non-causal on Tasks 1–4 (`0/74` reverted edits,
   `0/61` hidden error tails). On the expanded 9-task dev slice, Phase 2A Control scored **`1/9`
   solves / `144/179` subtests** (resampled `control_r2`: **`1/9` solves / `147/176`** graded),
   `review_v2` scored **`0/9` solves / `146/179`** (warm `--review on` stays off), and
   `--self-verify on` (v1) scored **`1/9` solves / `152/179`** (`+8` vs Control Run 1, causal
   `payments-pipeline-fix` `1.0`); `self_verify_v2` (`e830230`) scored `1/6` (`133/161` vs v1
   `138/161`) and was reverted in `58588e4` to v1 while keeping `"/shared"` in Harbor `allow_paths`.
   On the paired **4-holdout confirmation gate**, Control and `--self-verify on` (v1) tied
   symmetrically at **`1/4` vs `1/4` solves** and **`77/81` vs `77/81` subtests** (`2/13` vs `2/13`
   combined across all 13 dev + holdout tasks: causal SV `vf2-speedup-networkx` `0 → 1` and
   `pretrain-shard-corruption` `11/12` vs Control `kv-live-surgery` `6/6` `1.0`). Decision: retain
   `self_verify: bool = False` as a **validated opt-in flag**, not Harbor default. Remaining budget:
   **`¥53.01 CNY`** on Pi key (`.env.deepseek` `$0.14 USD`). Next: choose the next capability lever
   (e.g., guardrails against post-hold live-service interference, pre-hold algorithm/domain hints, or
   selective test-time compute) or pause paid TB4.1 runs.
2. **Phased capability sequence (2026-11-11):**
   [capability-phases](superpowers/plans/2026-11-11-capability-phases.md). Phases 0–4 landed
   locally and opt-in ([phase-0-2](phase-0-2-implementation.md),
   [phase-3-5](phase-3-5-implementation.md)); Phase 5 paused on an unknown-usage reset.
   Remaining open sequence: development screening → held-out confirmation on untouched TB4.1.0
   CPU tasks, admitting promotions on net held-out solve gain within the hard USD/CNY campaign
   ceiling (owner directive 2026-11-26: `≤1.3×` tokens-per-solved guardrail lifted/uncapped during
   capability discovery; still log token and live spend ratios).
3. **Opt-in mechanisms awaiting benchmark validation or observed-need gates:**
   - `--compaction FRAC` (with `--context-capacity` and `--output-reserve`),
     `--history-read on` and `--checkpoint-sources on`: implemented off; gated on observed
     prompt pressure and irrecoverable-evidence loss in traces (`architecture.md`,
     `research-next-steps.md`).
   - `--repo-lookup on` / `--repo-evidence on`, `--completion-check`, `--archive-output on`,
     `--shell on`, `--budget-line requests`: implemented off; single-knob development arms when
     prioritized (`harness-experiments.md`, `research-next-steps.md`).
   - `--agents FILE` (stage 1 read-only `spawn`/`wait`): implemented off, unwired from
     Harbor; stages 2–3 rejected at load (`decisions.md`).
   - **Parked nits** (only if earned): search depth cap, `/app` word-boundary in goal mapping,
     assemble budget accounting, `finalize_dump` exit code.
   - **Superseded Slice A items (2026-11-06):** broader portfolio baseline (0b: `dna-assembly`,
     `raman-fitting`, `model-extraction-relu-logits`, `break-filter-js-from-html`,
     `make-mips-interpreter`, ~$0.60) and near-miss rep top-ups (item 6) are parked/superseded
     under the TB2.1 → TB4.1.0 benchmark transition ([deepseek-official-pilot](deepseek-official-pilot.md)).

## Historical state and closed items (collapsed)

- `2026-11-11` Output fidelity handoff, $2.82 ceiling, $0.661849662 subledger and Phase 5 stop:
  see [phase-3-5-implementation](phase-3-5-implementation.md) and
  [research-next-steps](research-next-steps.md#objective-and-current-state).
- `2026-11-10` Official DeepSeek campaign, TB4.1.0 selection and direction reset: see
  [deepseek-official-pilot](deepseek-official-pilot.md),
  [harness-capability-plan](harness-capability-plan.md) and
  [harness-leaderboard-review](harness-leaderboard-review.md).
- `2026-11-06` Corrected-pipeline capability map, `dphn-steer2`, `dphn-seedfix-base`/`base2`,
  `--exec-policy any` (`dphn-env1`), workspace/tests/timeout/git fixes, and `mcmc` exclusion: see
  [decisions](decisions.md).
- `2026-11-05` Steering pilot ($10 cumulative cap, HTTP 403/524 stop, voided 2026-11-06): see
  [steering-experiment](steering-experiment.md) and [decisions](decisions.md).
- `2026-11-03` Reliability fixes (`32f6b36`) and parser replay: see [fix-plan](fix-plan.md) and
  [decisions](decisions.md).
- `2026-10-19` Reasoning effort (`dphn-effort`, `dphn-effort2` killed), model-swap retirement,
  literature sweep and measurement rules: see [decisions](decisions.md).
- `2026-10-18` Five in-container arms (envelope kill, exec policy, `/app` parity, completion
  checklist): see [decisions](decisions.md),
  [allowlist-and-named-deliverable](experiments/2026-11-11-allowlist-and-named-deliverable.md) and
  [next-after-slice-a](superpowers/plans/2026-11-11-next-after-slice-a.md).
- `2026-10-16` Second vLLM gateway endpoint and compaction premise refutation: see
  [decisions](decisions.md).
- `2026-10-12/14` In-container eval estimand, provenance block, `--budget-shape` arm and rivals
  grid: see [decisions](decisions.md) and [current-benchmark-pilot](current-benchmark-pilot.md).
- Deferred work register (`harness-search`, `adaptive predictors`, `memory/compaction`, `MAS`,
  `review/candidates`, `schema/KV`, `Bet C`): see
  [research-next-steps](research-next-steps.md#deferred-work-register).
- Known container/rollback ceilings (`--cpus=2 / --memory=4096m`, docker-exec descendants,
  root-owned artifact rollback): see [decisions](decisions.md) and
  [architecture](architecture.md#guarantee-limits-and-runner-scope).
