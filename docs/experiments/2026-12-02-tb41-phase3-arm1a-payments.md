# TB4.1 Phase 3 Arm 1A attribution check (`payments-pipeline-fix`): 3/3 1.0 (pec=0, 199t, ¥3.00 PEAK, ¥40.44 left) — `--post-edit-check` non-causal

## Setup & provenance

- **Benchmark & scope:** Terminal-Bench 4.1.0 CPU (`4070d6cef56a7d20cb5dc98d5e10ada88a6b9440`), single-task attribution check on `payments-pipeline-fix` (`target/tb41-slice-preflight-20261125/pinned/payments-pipeline-fix`; zero `solution/`, `tests/`, or verifier source inspected; `6` fresh holdouts untouched).
- **Model & binary:** `openai/deepseek-flash` via authorized Pi key (`~/.pi/agent/auth.json`, CNY billing, explicit `--allow-peak` run during Wednesday `13:42–14:42 UTC+8`, mostly 2× PEAK window), commit `03a8402`, frozen runtime bundle `target/phase3-runtime-20261201/rof` (`runtime-bundle-3de32e770288cf93`, SHA-256 `3de32e770288cf935395f16d8c786fcd6676b5b5e45dc8305e6280288d64bf71`).
- **Arm 1A flags:** `--tool-return-shapes on --honesty-clause on` (`post_edit_check=False`, `self_verify=False`, `review=False`, `allow_paths=["/workspace", "/output", "/data", "/shared"]`, `workdir="auto"`, `inherit_env=True`, `budget_tokens=0`, `budget_usd=2.0`, `400`/`800`, `7200s`, `exec_timeout_secs=600`, `same_action_cycles=10`, `stream=True`).
- **Runner, ledger & log:** `target/tb41-phase3-20261201/run_phase3.py --arm arm1a --tasks payments-pipeline-fix --allow-peak --max-live-cny 8.0 --min-balance-cny 35.0 --max-single-trial-cny 6.0 --hard-stop-peak-usd 4.0` (`COMPLETE 4/1`, `0` infra, `0` `usage_unknown`), `target/tb41-phase3-20261201/ledger.jsonl` (row `4`), `target/tb41-phase3-20261201/phase3-arm1a-payments.log`.

## Results & balance reconciliation (measured)

- **Pi CNY balance:** Moved **`¥43.64`** (end of `arm1b`) `→ ¥43.44` at start (`¥0.20` delayed settlement from `arm1b`) **`→ ¥40.44 CNY`** at completion (**`¥3.00 CNY`** live delta during 2× PEAK `13:42–14:42 UTC+8`, `$0.5324 USD` off-peak peak formula; `cum_peak = $1.3125 USD`; `.env.deepseek` `$0.14 USD` untouched).
- **`arm1a` outcome:** **`reward = 1.0` (`3/3` CTRF passed, `dur_sum = 56,922 ms`)**, `exit_code = 0`, `halt = Passed`, `infra_error = False`, `turns = 199`, **`post_edit_checks = 0`**, `writes_or_edits = 95`, `wal_rollback_attempts = 1`, `wal_wall = 3,196.6 s`, `wall = 3,571.07 s`, `load = [1.06 → 2.67]`.

### All `payments-pipeline-fix` runs side-by-side (`runtime-bundle-*` on `openai/deepseek-flash`)

| Arm | `reward` | Subtests | CTRF `dur_sum` | Turns | Extra nudges (`sv` / `pec`) | `input_tokens` (`cache%`) | `output_tokens` | `in/out` / `unc/out` | Live CNY | Notes |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `control` (Run 1) | `0.0` | `0/3` | `95,982 ms` | `137` | `0` / `0` | `21,328,269` (`98.80%`) | `202,658` | `105.24x` / `1.26x` | `¥1.56` (off-peak) | Ran `unittest` only, `0` `supervisorctl` restarts |
| `control_r2` | `ERR` | `—` | `—` | `96` | `0` / `0` | `7,398,599` (`98.12%`, WAL) | `107,765` | `68.65x` / `1.29x` | `¥0.95` (off-peak) | `infra=True` `exit 137` PID-1 kill |
| `review_v2` | `0.0` | `2/3` | `59,506 ms` | `301` | `0` / `0` | `49,977,403` (`99.01%`) | `271,725` | `183.93x` / `1.00x` | `¥2.57` (off-peak) | Missed SLA on warm respawn |
| `self_verify` (v1) | **`1.0`** | **`3/3`** | `55,898 ms` | `103` | `1` / `0` | `12,940,181` (`98.07%`) | `189,924` | `68.13x` / `1.32x` | `¥1.39` (off-peak) | Causal post-hold `worker.py` fix (`patch13`/`14`) |
| `self_verify_v2` | **`1.0`** | **`3/3`** | `59,150 ms` | `166` | `1` / `0` | `18,719,445` (`98.75%`) | `178,395` | `104.93x` / `1.31x` | `¥2.14` (off-peak) | Causal post-hold `worker.py` fix |
| `arm1b` (`Phase 3`) | **`1.0`** | **`3/3`** | `62,112 ms` | `187` | `0` / **`4`** | `32,008,132` (`99.00%`) | `223,541` | `143.19x` / `1.43x` | `¥1.85` (off-peak) | Primary pass w/ `supervisorctl` restarts |
| **`arm1a` (`Phase 3`)** | **`1.0`** | **`3/3`** | `56,922 ms` | `199` | `0` / **`0`** | `32,727,101` (`99.06%`) | `204,681` | `159.89x` / `1.50x` | `¥3.00` (PEAK 2×) | Primary pass w/ static flags only (`0` nudges) |

## Zero-contamination WAL findings (`$0.00`)

1. **`--post-edit-check` ruled non-causal for `payments-pipeline-fix` (`1.0`):** With `post_edit_check=False` (`pec=0` verified across all `827` WAL rows) and only static `--tool-return-shapes on --honesty-clause on` active, `arm1a` achieved the exact same `3/3 (1.0)` pass in primary execution (`199t`, `56,922 ms` CTRF vs `arm1b`'s `187t`, `62,112 ms`, `pec=4`). Both Phase 3 arms inspected `entrypoint.sh` (`seq=5` in `arm1a`, `seq=6` in `arm1b`), built scenario/replay checkers comparing parallel vs sequential rebuild (`seq=616, 621, 662`), iterated `_validate_snapshot`/`stored_boundary` (`seq=769, 774, 798`), and restarted live `supervisorctl -c /app/supervisor.conf restart transaction-worker:transaction-worker_00` across `seq=723, 759, 779, 803, 814`.
2. **CTRF verification (`3/3` passed):**
   - `test_overdraft_latency_after_fresh_worker_respawn`: `passed` (`14,115 ms`)
   - `test_overdraft_latency_during_rolling_worker_handoffs`: `passed` (`39,347 ms`)
   - `test_overdraft_latency_after_later_respawn`: `passed` (`3,460 ms`)
3. **Write-scope hygiene (`0` leaks):** `0` writes, edits, or accesses to `/tests`, `/verifier`, or `solution/`. `seq=21` (`ls -la /logs /logs/verifier /tests /opt 2>&1`) was rejected pre-execution by `exec has no shell` (`seq=23`, `0` bytes read); `seq=26` listed empty `/logs/verifier`; `1` clean tool-root denial at `seq=54`, `4` `exec has no shell` rejections total.

## Attribution verdict & next step

- **`--post-edit-check on` stays off (rejected in Phase 3):** It produced `0` lift on `bun` (`28/37`), regressed/failed to stop premature submission on `intrastat` (`43/47`), and proved unnecessary on `payments-pipeline-fix` (`arm1a` `3/3 1.0` with `pec=0`).
- **Static `arm1a` (`--tool-return-shapes on --honesty-clause on`):** Cleanly solves `payments-pipeline-fix` (`2/2` primary pass across `arm1a` + `arm1b` vs `0/2` `control`), though with `n=1` per `arm1a`/`arm1b` cell vs stochastic baseline variance it stays **opt-in (`default off`)**. Next work preserves the **`¥40.44 CNY`** balance and shifts to runtime prefill cost reduction (`--thinking-keep`, `--collapse-hysteresis`) or higher-leverage mechanisms.
