# TB4.1 Phase 3 Arm 1A 3-task screen & `reasoning_effort` probe: `1/3` solves (`payments 1.0`, `intrastat 46/47`, `bun 28/37`), `77/87` (`88.5%`), probe `<30%`

## Setup & provenance

- **Benchmark & scope:** Terminal-Bench 4.1.0 CPU (`4070d6cef56a7d20cb5dc98d5e10ada88a6b9440`), completing the `3`-task `insufficient validation` dev screen for **Arm 1A** (`bun-sourcemap-leak`, `intrastat-meldung`, paired with `payments-pipeline-fix` from `9bb636a`; `6` fresh holdouts untouched; zero `solution/`, `tests/`, or verifier source inspected) plus a `3`-call `reasoning_effort` API probe.
- **Model & binary:** `openai/deepseek-flash` via authorized Pi key (`~/.pi/agent/auth.json`, CNY billing, off-peak `2026-12-02 18:14–18:40 UTC+8` for `bun` + `intrastat`), commit `9bb636a`, frozen runtime bundle `target/phase3-runtime-20261201/rof` (`runtime-bundle-3de32e770288cf93`, SHA-256 `3de32e770288cf935395f16d8c786fcd6676b5b5e45dc8305e6280288d64bf71`).
- **Arm 1A flags:** `--tool-return-shapes on --honesty-clause on` (`post_edit_check=False`, `self_verify=False`, `review=False`, `allow_paths=["/workspace", "/output", "/data", "/shared"]`, `workdir="auto"`, `inherit_env=True`, `budget_tokens=0`, `budget_usd=2.0`, `400`/`800`, `7200s`, `exec_timeout_secs=600`, `same_action_cycles=10`, `stream=True`).
- **Runner, ledger & logs:** `target/tb41-phase3-20261201/run_phase3.py --arm arm1a --tasks bun-sourcemap-leak,intrastat-meldung` (`environment_build_timeout_multiplier=3.0` active, `0` infra errors, `0` `usage_unknown`), `target/tb41-phase3-20261201/ledger.jsonl` (rows `4–6`), `target/tb41-phase3-20261201/phase3-arm1a-dev2.log`, and `target/tb41-phase3-20261201/effort-probe.json`.

## 1. Live `reasoning_effort` API probe (`deepseek-flash`, `max_tokens=4096`, measured)

Single fixed algorithmic modular-congruence prompt against `https://api.deepseek.com/v1/chat/completions` (`model="deepseek-flash"`):

| Setting | HTTP | `wall_sec` | `prompt_tokens` | `completion_tokens` | `reasoning_tokens` | Δ vs `omitted` / vs `high` |
|---|---:|---:|---:|---:|---:|---|
| `omitted` (`null`) | 200 | 9.10s | 86 | 1,483 | 819 | `—` |
| `low` | 200 | 7.00s | 86 | 1,235 | 624 | `-23.81%` / `-11.36%` |
| `high` | 200 | 7.93s | 86 | 1,406 | 704 | `-14.04%` / `—` |

- **Gate result:** Neither `-23.81%` (vs `omitted`) nor `-11.36%` (vs `high`) met the `>= 30%` reasoning-token reduction gate, consistent with the 2026-10-19 single-prompt `api.deepseek.com` check (`crates/provider-openai/src/client.rs`). The conditional `arm1a_low` trial on `payments-pipeline-fix` was skipped at **`¥0.00` spent**.

## 2. Complete 3-task Arm 1A results & 4-arm comparison (measured)

- **Pi CNY balance:** Moved **`¥40.44`** (post-probe/pre-run) **`→ ¥40.15`** (`bun`, `¥0.29`) **`→ ¥39.67 CNY`** (`intrastat`, `¥0.48`), spending **`¥0.77 CNY`** across the 2 off-peak trials (`cum_peak = $1.5608 USD`, `live_spent = ¥6.57 CNY` across all 6 ledger rows from `¥46.24`).
- **Arm 1A 3-task totals (`3/3` native graded, `0` infra):** **`1/3` solves (`payments-pipeline-fix` `3/3 1.0`)**, **`77/87` (`88.5%`, `+4` vs Control Run 1)** subtests, `341` turns, `42,662,328` input / `42,132,608` cache / `307,457` output (**`98.76%` cache hit**, `138.76x` `in/out`, `1.72x` `unc/out`), `0` `post_edit_checks`, `¥3.77 CNY` (`¥3.00` 2× PEAK `payments` + `¥0.29` `bun` + `¥0.48` `intrastat`).

| Task | `control` (Run 1) | `control_r2` | `arm1b` (`+ pec`) | **`arm1a` (static)** | `self_verify` (v1) | `arm1a` details (`pec=0`, `0` infra) |
|---|---:|---:|---:|---:|---:|---|
| `bun-sourcemap-leak` | `28/37` (`26t, ¥0.06`) | `28/37` (`74t, ¥0.45`) | `ERR`→`28/37` rep (`30t, ¥0.20`) | `28/37` (`50t, ¥0.29`) | **`33/37`** (`87t, ¥0.33`) | `96.51%` cache, `42.28x` `in/out`, `9` `HC_variant_*` fails |
| `intrastat-meldung` | `45/47` (`77t, ¥0.30`) | `44/47` (`77t, ¥0.38`) | `43/47` (`76t, ¥0.55`) | **`46/47`** (`92t, ¥0.48`) | `44/47` (`99t, ¥0.84`) | `98.14%` cache, `159.03x` `in/out`, `case-C21` only fail |
| `payments-pipeline-fix` | `0/3` (`137t, ¥1.56`) | `ERR 137` (`96t, ¥0.95`) | **`3/3 1.0`** (`187t, ¥1.85`) | **`3/3 1.0`** (`199t, ¥3.00`*) | **`3/3 1.0`** (`103t, ¥1.39`) | `99.06%` cache, `159.89x` `in/out`, `56,922 ms` CTRF |
| **3-task pooled** | `0/3`, `73/87` (`83.9%`), `240t`, `¥1.92` | `0/2` gr, `72/84` (`85.7%`), `247t`, `¥1.78` | `1/2` nat / `1/3`+rep (`74/87` `85.1%`), `¥2.60` | **`1/3`, `77/87` (`88.5%`), `341t`, `¥3.77*`** | **`1/3`, `80/87` (`92.0%`), `289t`, `¥2.56`** | `98.76%` cache, `138.76x` `in/out`, `0` `/tests`+`solution/` access |

*\*`arm1a` `payments-pipeline-fix` ran during explicit `--allow-peak` 2× PEAK (`¥3.00`), whereas all other rows ran 50% off-peak.*

## Zero-contamination WAL findings (`$0.00`)

1. **`environment_build_timeout_multiplier=3.0` eliminated cold-build verifier failures:** `bun-sourcemap-leak` and `intrastat-meldung` both completed native verification (`infra=False`, `714.43s` and `843.53s`).
2. **`bun-sourcemap-leak` (`28/37`, `50t`, `¥0.29`) confirmed `7/7` non-SV ceiling at `<=28`:** Failed the exact same `9` `HC_variant_*` sourcemap-privacy checks (`0` leaks; `1` clean `/tmp` tool-root denial at `seq=146`; `1` shell reject).
3. **`intrastat-meldung` (`46/47`, `92t`, `¥0.48`) hit only `case-C21`:** Tied the all-time dev high (`46/47`, beating Control Run 1 `45/47`, `control_r2` `44/47`, `self_verify` v1 `44/47`, `self_verify_v2` `45/47`, and `arm1b` `43/47`) with `0` tool-root denials; `submit-to-portal` ran at `seq=218/233/236`, missing only `case-C21` out of `47`.
4. **Hygiene (`2/2` new WALs):** `0` writes, edits, or accesses to `/tests`, `/verifier`, or `solution/`.

## Verdict & next step

- **`--post-edit-check on` stays rejected/off (`74/87` vs `77/87` `arm1a`).**
- **Static `arm1a` (`--tool-return-shapes on --honesty-clause on`) beat Control on this 3-task screen (`1/3`, `77/87 = 88.5%` vs `0/3`, `73/87 = 83.9%`, solving `payments 3/3` cleanly and reaching `46/47` on `intrastat`), while still trailing validated opt-in `--self-verify on` v1 on `bun` (`28/37` vs `33/37`, `80/87 = 92.0%`).** Both flags stay opt-in (`default off`).
- **Next options (`¥39.67 CNY` left):** Either pause paid Phase 3 discovery here, test `arm1a + self_verify` / `arm1a` on the remaining non-visual dev tasks, or focus on runtime cost/prefill work outside `reasoning_effort` (which does not move `api.deepseek.com` reasoning tokens by `>=30%`).
