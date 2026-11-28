# TB4.1 Phase 2 self_verify_v2 (pre-submit + anti-shortcut + /shared): 1/6 solves, 133/161 (82.6%), ¥6.20; loses to v1 (138/161, ¥3.89) — prompt reverted, /shared kept

## Setup & provenance

- **Benchmark:** Terminal-Bench 4.1.0 CPU (`4070d6cef56a7d20cb5dc98d5e10ada88a6b9440`), `6` non-visual dev tasks (`4` holdouts untouched; zero `tests/`, `solution/`, or `verifier/` accessed).
- **Model & binary:** `openai/deepseek-flash` via authorized Pi key (`~/.pi/agent/auth.json`, CNY billing, weekend off-peak `2026-11-28 13:57–16:48 UTC+8`), commit `e830230`, frozen runtime bundle `target/phase2-self-verify-v2-20261128/rof` (`runtime-bundle-c6c41771628ca956`, SHA-256 `c6c41771628ca9560b1935e937289d64bd88dc8824724f2edecc54955991357c`), `allow_paths = ["/workspace", "/output", "/data", "/shared"]`, `self_verify = True`.
- **Runner, ledger & log:** `target/tb41-phase2-20261126/run_phase2.py --phase self_verify_v2` (`COMPLETE 44/6`, `0` infra, `0` `usage_unknown`, `0` contamination leaks), `target/tb41-phase2-20261126/ledger.jsonl` (rows `39–44` / 1-indexed `40–45`), `target/tb41-phase2-20261126/phase2-self-verify-v2.log`.

## Results, balance reconciliation & 6-task 4-arm comparison

- **Balance reconciliation:** Balance moved `¥86.08` (end of `control_r2`) `→ ¥85.70` at `self_verify_v2` start (`¥0.38` delayed settlement) `→ ¥79.50 CNY` at completion (`¥6.20 CNY` exact match to sum of the `6` trial deltas; `cum_peak=$12.7047`, `+$1.5217` peak USD vs prior `$11.1830`).
- **6-task totals (`161` graded subtests on clean arms):**
  - `control` (Run 1): `0/6` solves, `129/161` (`80.1%`), `344` turns, `97.72%` cache, `¥3.16 CNY`, `0` infra, `1` `usage_unknown`
  - `control_r2` (Run 2): `0/5` graded (`1` `infra=True` `exit 137`), `132/158` (`83.5%`), `407` turns, `97.02%` cache, `¥3.19 CNY`, `1` infra, `0` `usage_unknown`
  - `self_verify` (v1): **`1/6` solves (`payments` `3/3` `1.0`), `138/161` (`85.7%`), `477` turns, `97.74%` cache, `¥3.89 CNY`, `0` infra, `0` `usage_unknown`**
  - `self_verify_v2`: `1/6` solves (`payments` `3/3` `1.0`), `133/161` (`82.6%`), `705` turns, `98.39%` cache, `¥6.20 CNY` (`1.59×` v1), `sv=6`, `rb=1`, `0` infra, `0` `usage_unknown`

| Task | `control` | `control_r2` | `self_verify` (v1) | `self_verify_v2` | Notes |
|---|---:|---:|---:|---:|---|
| `bun-sourcemap-leak` | 28/37 (`26t, ¥0.06`) | 28/37 (`74t, ¥0.45`) | **33/37** (`87t, ¥0.33`) | 28/37 (`142t, ¥1.31`) | `sv2` ran 70 post-hold calls (`verify-final.ts`), regressed `-5` vs `v1` |
| `cargo-flight-dispatch` | 32/40 (`28t, ¥0.20`) | 32/40 (`50t, ¥0.35`) | 32/40 (`59t, ¥0.44`) | 32/40 (`100t, ¥0.88`, `rb=1`) | Invariant `32/40` domain ceiling across all 4 arms |
| `intrastat-meldung` | **45/47** (`77t, ¥0.30`) | 44/47 (`77t, ¥0.38`) | 44/47 (`99t, ¥0.84`) | **45/47** (`137t, ¥0.78`) | `28` `/shared` calls, `0` denials; still filed `@227` pre-audit |
| `heat-pump-warranty` | 14/21 (`43t, ¥0.51`) | **16/21** (`74t, ¥0.64`) | **16/21** (`95t, ¥0.71`) | 15/21 (`112t, ¥0.73`) | Inside `14..16` baseline variance (`4` post-hold calls) |
| `foodstuff-beta-activity` | 10/13 (`33t, ¥0.53`) | **12/13** (`36t, ¥0.42`) | 10/13 (`34t, ¥0.18`) | 10/13 (`48t, ¥0.36`) | Remained on `E=0.551107` (`12` post-hold calls) |
| `payments-pipeline-fix` | 0/3 (`137t, ¥1.56`, `unk`) | `ERR 137` (`96t, ¥0.95`, `infra`) | **3/3 `1.0`** (`103t, ¥1.39`) | **3/3 `1.0`** (`166t, ¥2.14`) | **2/2 causal SV solve** via `50` post-hold calls (`@393–@536`) |

## Zero-contamination WAL findings (`0` leaks across all `6` WALs)

1. **`payments-pipeline-fix` is reproducibly solved by `--self-verify on` (`2/2` SV vs `0/2` Control):** Just as in Phase 2C, `self_verify_v2` declared done pre-hold (`hold@[391]`) and used `50` post-hold calls (`@393–@536`) to inspect `entrypoint.sh` + baseline git history, build independent replay/burst checkers (`verify.py`, `real_check.py`, `burst.py`, `rebuild_real.py`), and patch `_rebuild`/offset bugs in `worker.py` to reach `3/3` (`1.0`).
2. **`/shared` access cleanly fixed; passive system-prompt pre-submit rule did not reorder `intrastat-meldung`:** Adding `"/shared"` to `tools/harbor_rof.py` `allow_paths` eliminated every `/shared` denial (`28` `/shared` calls, `0` denials), lifting `intrastat` from `44/47` to `45/47`. However, the static `SELF_VERIFY_WORKFLOW_LINE` did not prevent the agent from calling `POST .../submit` to IDEV at `@227` right after a minimal check; its deeper guide audit ran only after `hold@[305]` (`@306–@402`, where it spotted the `M-054` VAT-country mismatch after immutable submission and updated `memo.py`).
3. **Heavier generalized-input directive inflated churn without gains:** Asking for untested/generalized-input checks drove `bun-sourcemap-leak` to `70` post-hold calls (`142t`, `¥1.31`, patching `verify-final.ts` to 2,283 checks and `scripts/release.ts` twice, slipping from v1's `33/37` to `28/37`) and `cargo-flight-dispatch` to `69` post-hold calls (`100t`, `rb=1`) with no score change (`32/40`). Overall turns rose `1.48×` (`477 → 705`) and CNY cost rose `1.59×` (`¥3.89 → ¥6.20`) while dropping `5` subtests vs v1 (`133/161` vs `138/161`).

## Verdict

- Revert `SELF_VERIFY_WORKFLOW_LINE` in `crates/agent-loop/src/request.rs` and the verbose `SELF_VERIFY_DIRECTIVE` in `crates/agent-loop/src/verify.rs` back to winning `self_verify` v1 (`crates/agent-loop/` byte-identical to `ae7516a`).
- Keep `allow_paths = ["/workspace", "/output", "/data", "/shared"]` in `tools/harbor_rof.py` and `docs/architecture.md` (clean container root fix with zero denials).
- Advance `--self-verify on` (v1) to the strictly paired **Control vs `--self-verify on`** confirmation gate on the `4` untouched holdouts (`¥79.50 CNY` remaining, continuous weekend off-peak).
