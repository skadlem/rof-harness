# TB4.1 Phase 2 Control vs warm-repair --review on: 1/9 vs 0/9 solves (144/179 vs 146/179 subtests); review stays opt-in

## Setup & provenance

- **Benchmark:** Terminal-Bench 4.1.0 CPU (`4070d6cef56a7d20cb5dc98d5e10ada88a6b9440`). Nine oracle-`1.0` dev tasks (`6` base + `3` newly preflighted in `target/tb41-slice-preflight-20261126/expanded-dev-candidates.json`: `layout-config-recreation2`, `freecad-platform-drawing`, `intrastat-meldung`). Four holdouts remain untouched (`pretrain-shard-corruption`, `kv-live-surgery`, `coq-block-bound`, `vf2-speedup-networkx`). Zero `solution/` or `tests/` files inspected.
- **Model & provider:** `openai/deepseek-flash` via authorized Pi key (`~/.pi/agent/auth.json`, CNY billing, starting balance `¥140.91 CNY`); `deepseek-v4-pro` excluded.
- **Frozen runtime bundles & commits:**
  - **Control & `review_v1`:** `target/phase1-runtime-20261126/rof` (`runtime-bundle-97f88014c62dc1f2`, commit `ae7516a`, SHA-256 `97f88014c62dc1f24d91ce8c5e0484b434b4a2a3b08ea35bdb026dea3f0413ee`).
  - **`review_v2`:** `target/phase2-review-v2-20261127/rof` (`runtime-bundle-f2bd2865ba17ff35`, commit `60c02c8`, SHA-256 `f2bd2865ba17ff35514528df166331796ad348396aa41433e1501a5501447614`). Diff vs `ae7516a` modifies only `CappedProvider`, `REVIEW_MAX_CALLS`, and `review_prompt` under `--review on`.
- **Shared configuration (`tools/harbor_rof.py` Phase 1b discovery defaults):** `workdir="auto"`, `allow_paths=["/workspace", "/output", "/data"]`, `inherit_env=True`, `budget_tokens=0`, `budget_steps=400`, `budget_actions=800`, `budget_usd=2.0`, `budget_wallclock_secs=7200`, `max_tokens=0`, `budget_shape="gross"`, `observation_keep=1000`, `thinking_keep=1000`, `workflow="minimal"`, `exec_output="head-tail"`, `rollback_scope="errors"`, `exec_timeout_secs=600`, `same_action_cycles=10`, `stream=True`. Single-knob treatment: `review=True`.
- **Ledger & runner:** `target/tb41-phase2-20261126/run_phase2.py`, `target/tb41-phase2-20261126/ledger.jsonl`.

## Results & balance reconciliation

1. **Phase 2A Control (`9/9` graded + `1` zero-turn DNS infra retry, off-peak):**
   - Solves: **`1/9`** (`interleaved-vigenere` **`1.0`**, `6/6` subtests, `393` turns, `99.5%` cache, `¥6.14 CNY`).
   - Subtests: **`144/179` (`80.4%`)**; weighted cache hit: **`99.09%`** (`199,399,546` in / `197,583,872` cached / `1,185,165` out).
   - Rollbacks & exec timeouts: **`0` rollbacks** (eliminated all 57 spurious read-only rollbacks seen pre-Phase 1), **`0` exec timeouts** (vs `600s`), `21` truncations (`>=32k`), `18` `exec has no shell` rejections.
   - Early stops: **`7/8` failures stopped voluntarily (`halt=Passed`, `exit=0`)**; only `layout-config-recreation2` (`8/9`) hit `7200s` wallclock.
   - Live CNY: `¥140.91 → ¥128.90 CNY` (**`¥12.01 CNY` spent**, sum of graded deltas `¥11.99 CNY`); `payments-pipeline-fix` first attempt hit a host DNS blip (`turns=0`, `infra=True`, `¥0`).
2. **Aborted `review_v1` (`2` trials on `runtime-bundle-97f88014c62dc1f2`, stopped on Trial 3):**
   - `2/2` failed review with **`review-unknown`**: both `intrastat-meldung` (`45/47`, `80` turns = `64` + `16`, `¥0.47`) and `cargo-flight-dispatch` (`30/40`, `56` turns = `40` + `16`, `¥0.33`) hit `REVIEW_MAX_CALLS = 16` mid-inspection (`LlmError::Transport("review stage provider-step cap reached")`, 3 retries, `0` warm repairs). Balance `¥128.78 → ¥127.82 CNY` (incl. partial Trial 3 cancellation).
   - Fixed in `60c02c8` (`crates/rof/src/main.rs`): `REVIEW_MAX_CALLS = 48`, step-budget notice in `review_prompt`, forced toolless JSON-verdict prompt on step 48 (`idx + 1 == self.max`), and non-retryable `LlmError::Metered { exhausted: true }` on overflow.
3. **Phase 2B `review_v2` (`9/9` graded on `runtime-bundle-f2bd2865ba17ff35`, `0` infra errors, `0` `usage_unknown`, `0/9` `review-unknown`):**
   - Solves: **`0/9`** (`interleaved-vigenere` regressed `6/6 → 5/6`); subtests: **`146/179` (`81.6%`)**; weighted cache hit: **`98.51%`** (`278,675,708` in / `274,510,720` cached / `1,786,128` out); `1` rollback (`payments-pipeline-fix`), `29` truncations, `18` `sh_rej`.
   - Review mechanism executed cleanly `9/9` times (`3/9` `review-defect` with warm repair, `6/9` `review-no-defect`), but failed to convert any `0.0 → 1.0`.
   - Live CNY: `¥127.82 → ¥107.78 CNY` (**`¥20.04 CNY` spent**, `1.67×` Control CNY; note Trial 9 `layout-config-recreation2` started `08:55:54 UTC+8` and ran largely past `09:00 UTC+8` weekday peak rates, costing `¥6.72 CNY` for `$1.0116` peak USD vs off-peak `~¥3.3/USD`).

### Side-by-side table (`Control` vs `review_v2`)

| Task | Control subtests | Control turns (writes) | Control halt / ¥ | `review_v2` subtests (Δ) | `review_v2` phases `(msgs,writes)` | `review_v2` verdict | `review_v2` ¥ |
|---|---:|---:|---|---:|---|---|---:|
| `intrastat-meldung` | 45/47 | 77 `(15)` | `Passed` / ¥0.30 | 46/47 (`+1`) | `(77,16) → (48,0)` | `review-no-defect` | ¥0.51 |
| `cargo-flight-dispatch` | 32/40 | 28 `(10)` | `Passed` / ¥0.20 | 32/40 (`0`) | `(44,15) → (28,0)` | `review-no-defect` | ¥0.70 |
| `bun-sourcemap-leak` | 28/37 | 26 `(3)` | `Passed` / ¥0.06 | 28/37 (`0`) | `(54,19) → (41,0)` | `review-no-defect` | ¥0.48 |
| `foodstuff-beta-activity` | 10/13 | 33 `(6)` | `Passed` / ¥0.53 | 10/13 (`0`) | `(20,7) → (22,0) → (9,3)` | **`review-defect`** | ¥0.40 |
| `heat-pump-warranty` | 14/21 | 43 `(10)` | `Passed` / ¥0.51 | 14/21 (`0`) | `(84,24) → (38,0)` | `review-no-defect` | ¥1.09 |
| `freecad-platform-drawing` | 1/3 | 93 `(25)` | `Passed` / ¥0.64 | 1/3 (`0`) | `(172,70) → (48,0)` | `review-no-defect` | ¥2.25 |
| `payments-pipeline-fix` | 0/3 | 137 `(58)` | `Passed` / ¥1.56 | 2/3 (`+2`) | `(253,143) → (48,0)` | `review-no-defect` | ¥2.57 |
| `interleaved-vigenere` | **6/6** (`1.0`) | 393 `(128)` | `Passed` / ¥6.14 | 5/6 (`-1`) | `(228,110) → (48,0) → (56,25)` | **`review-defect`** | ¥5.32 |
| `layout-config-recreation2` | 8/9 | 226 `(88)` | `wallclock` / ¥2.05 | 8/9 (`0`) | `(384,142) → (12,0) → (3,1)` | **`review-defect`** | ¥6.72 |
| **Total** | **144/179 (80.4%)** | **1/9 solved** | **¥11.99 deltas (¥12.01 bal)** | **146/179 (81.6%)** | **0/9 solved (`+2` sub)** | **3 defect / 6 clean** | **¥20.04** |

## Forensic WAL findings (`events.jsonl` & `.rof-events.jsonl`)

1. **Zero false-positive `review-defect` verdicts (`3/3` caught real defects):**
   - `interleaved-vigenere`: reviewer caught that the primary solver memorized sentences from `/app/data/sample_plaintext.txt` (`build_pool()` letter-run signatures), dropping to `0.357` mean accuracy leave-one-out (`0.065` on unseen English prose). Warm repair wrote a generalizing solver (`56` repair steps, `25` edits), scoring `5/6` (`0.0` vs Control `6/6`).
   - `foodstuff-beta-activity`: reviewer caught wrong Currie detection-limit constant `4.65` (unknown blank) vs `3.29` (well-known blank: `9.98` vs `14.0 Bq/kg`); warm repair updated it (`9` steps, `3` edits), but both primary and reviewer missed the remaining `3/13` assertions.
   - `layout-config-recreation2`: reviewer ran `/app/render.py` and measured `78.6%` exact pixel equality (`< 98%`) with specific empty bands, but the shared `budget_steps = 400` cap left only `3` repair turns (`384 + 12 + 3 = 399`), unable to recover `9/9`.
2. **`6/9` false-negative `review-no-defect` verdicts on flawed solutions:**
   - Same-model review (`deepseek-flash` reviewing `deepseek-flash`) missed subtle edge cases on all 6 remaining imperfect solutions (`intrastat-meldung` 46/47, `cargo-flight-dispatch` 32/40, `bun-sourcemap-leak` 28/37, `heat-pump-warranty` 14/21, `freecad-platform-drawing` 1/3, `payments-pipeline-fix` 2/3). On 3 of those (`intrastat-meldung`, `freecad-platform-drawing`, `payments-pipeline-fix`), the reviewer used all 48 steps inspecting before emitting `no-defect` on the final toolless step.

## Decision & next

- **Keep `--review on` off by default.** Skip `--phase resample` and holdouts for `--review on` (`0/9` vs `1/9` solves at `1.67×` live CNY; `+2/179` subtests from primary rollout variance on `payments-pipeline-fix`).
- Remaining balance: **`¥107.78 CNY`**. Next peak-window (zero-spend) step: inspect Control WALs/artifacts on near-miss tasks (`intrastat-meldung` 45/47, `layout-config-recreation2` 8/9, `cargo-flight-dispatch` 32/40, `bun-sourcemap-leak` 28/37, `foodstuff-beta-activity` 10/13, `heat-pump-warranty` 14/21) to identify why primary solutions miss those final subtests, then pick the next off-peak single-knob experiment (`--self-verify on`, step/budget headroom on `layout-config-recreation2`, or structural workflow/tool improvements).
