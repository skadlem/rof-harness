# Off-peak TB4.1 dev ablation (`--self-verify on` +9 subtests, `--shell on` 0 gain)

- **Date:** 2026-11-26 (off-peak window `00:54:49 UTC+08:00` onward)
- **Status:** record (`run_ablation.py` stopped cleanly at `14/15` on `2` consecutive container-death errors in `payments-pipeline-fix`)
- **ROF binary:** `target/ablation-runtime-20261126/rof` (`runtime-bundle-364b166f47fcd607`, SHA-256 `364b166f47fcd6072cc3fcba47f8c680988e5199c8eec444196cf430e8089eda`), built with `CARGO_INCREMENTAL=0` from commit `e5684fb83314078149e7f35a2e61bdb08c1f2a07` (`feat(budget,loop,harbor): add opt-in --budget-wallclock-secs and --self-verify`).
- **Benchmark:** Terminal-Bench `4.1.0` CPU (`4070d6cef56a7d20cb5dc98d5e10ada88a6b9440`), frozen split `target/tb41-slice-preflight-20261125/slice-manifest.json` (`5` dev tasks; `4` untouched holdouts `pretrain-shard-corruption`, `kv-live-surgery`, `coq-block-bound`, `vf2-speedup-networkx`; `1` excluded `vllm-deepseek-streaming`).
- **Provider balance:** Pi key (`~/.pi/agent/auth.json`, authorized for ablation): `¥150.98 → ¥143.05 CNY` (**`¥7.93 CNY`** spent across `14` trials; cumulative campaign live spend `~$6.26 USD` including `$5.16 USD` prior on `.env.deepseek`).
- **Raw artifacts:** `target/tb41-ablation-20261126/` (`run_ablation.py`, `ledger.jsonl`, `ablation.log`, `jobs/`).

## Provenance

### Task SHA-256 hashes (from `ledger.jsonl`)

| Task | `task.toml` SHA-256 | `instruction.md` SHA-256 |
|---|---|---|
| `cargo-flight-dispatch` | `16e5f13ae8b9fdadb5f18950850afdcf8f0252fab625126780dc926562304570` | `a7b0333a36ba08895d4858a6f216de7802b4e584566149acbb2ccb4420be165d` |
| `foodstuff-beta-activity` | `f7c66b73f4a11d9bdee9a5502f2df868e7d81c04dae37ebd6efc563940410912` | `6e3b2a3e05a93ed5ba06bc691f786e6597ba914d5ca0131dfca860d3db45e965` |
| `bun-sourcemap-leak` | `39758e9277d309d57ef45c7e710699537308ad016ec95bfc5aa7d13a07000b5b` | `665d8100ad29dd7fbf42e3ec5f00fbde8c04141183319deb30bd6722caf0f7a2` |
| `heat-pump-warranty` | `36985f757f62823687c0881108b39746c6c4a973f1b2505d3fbe922356b23c93` | `70e707bc7ee459a25ab7f1d34d21abd64a7952894a96cefd365dafe13e4dbbaf` |
| `payments-pipeline-fix` | `26df789aa30781b6275214875b501da686dfd5a618d12b81ca6e0412a7ce3ab0` | `791a0b832032970263283374703c6fd7c4c6ba275d7d285c0bd362c0724a45c3` |

### Arm configuration (defaults unchanged)

All three arms shared `model=openai/deepseek-flash`, `budget_steps=200`, `budget_actions=400`, `budget_tokens=0` (uncapped), `budget_usd=0.80`, `budget_wallclock_secs=7200`, `max_tokens` omitted (`0`), `observation_keep=1000`, `thinking_keep=1000`, `stream=True`, `workflow="legacy"`, `exec_output="legacy"`, `rollback_scope="all"`, `steer=False`:

| Arm | Single-knob override vs `control` |
|---|---|
| `control` | None (`shell=False`, `self_verify=False`) |
| `shell` | `shell=True` (`--shell on --exec-policy any`, `exec` still registered) |
| `self_verify` | `self_verify=True` (`--self-verify on`, one-shot post-`Done` in-context verify nudge) |

## Paired summary — Tasks 1–4 (12/12 clean trials, 0 infra errors)

| Arm | Binary solves | Subtests | Turns | Input tokens | Cache tokens | Pooled cache% | Output tokens | Live CNY | Reported peak USD | WAL wall | Harbor wall | `sv_holds` | `shell` calls | `rb` | `sh_rej` | `trunc` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `control` | `0/4` | `82/111` (73.9%) | `159` | `6,738,535` | `6,429,824` | `95.4%` | `203,221` | `¥1.35` | `$0.3059*` | `1,651.7 s` | `2,281.45 s` | `0/4` | `0` | `16` | `3` | `12` |
| `shell` | `0/4` | `82/111` (73.9%) | `220` | `12,422,759` | `12,007,040` | `96.7%` | `278,097` | `¥2.34` | `$0.5305` | `2,155.4 s` | `2,697.83 s` | `0/4` | `118` | `29` | `3` | `25` |
| `self_verify` | `0/4` | **`91/111` (82.0%)** | `248` | `13,383,029` | `12,972,672` | `96.9%` | `267,171` | `¥2.34` | `$0.5215` | `2,131.3 s` | `2,610.26 s` | `4/4` | `0` | `29` | `3` | `24` |

`*` `bun-sourcemap-leak-control` logged `provider-usage-unknown` on turn `34` (`attempts=2`), so Harbor cleared `cost_usd` (`null`) while `TurnEnd.usage_totals.cost_usd` accumulated `$0.009517212` post-reset; `live_delta_cny` recorded `¥0.22`.

## Per-trial measurements (`ledger.jsonl`, 14/15 trials)

| # | Task | Arm | Reward | Subtests | Exit | Turns | Input (`cache%`) | Output (`reasoning`) | Writes/edits | `TurnEnd` peak USD | Live CNY | `sv` / `shell` | `rb` / `rej` / `trunc` | WAL / Harbor (s) | Trial dir |
|---:|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| 1 | `cargo-flight-dispatch` | `control` | `0.0` | `32/40` | `0` | `43` | `1,848,555` (`95.9%`) | `51,297` (`38,322`) | `14` | `$0.0951` | `¥0.56` | `0` / `0` | `3` / `1` / `3` | `399.4` / `631.67` | `cargo-flight-dispatch__ae8CdaR` |
| 2 | `cargo-flight-dispatch` | `self_verify` | `0.0` | `32/40` | `0` | `60` | `3,082,046` (`97.0%`) | `65,487` (`38,348`) | `17` | `$0.1245` | `¥0.91` | `1` / `0` | `10` / `1` / `3` | `540.0` / `676.64` | `cargo-flight-dispatch__UuZbYaV` |
| 3 | `cargo-flight-dispatch` | `shell` | `0.0` | `32/40` | `0` | `28` | `1,078,627` (`93.8%`) | `47,312` (`35,959`) | `11` | `$0.0829` | `¥0.59` | `0` / `14` | `2` / `1` / `4` | `344.0` / `474.67` | `cargo-flight-dispatch__qJ9aQD6` |
| 4 | `foodstuff-beta-activity` | `self_verify` | `0.0` | `10/13` | `0` | `30` | `1,023,507` (`92.7%`) | `53,699` (`40,814`) | `12` | `$0.0924` | `¥0.35` | `1` / `0` | `3` / `1` / `2` | `357.7` / `450.21` | `foodstuff-beta-activity__7MbyewQ` |
| 5 | `foodstuff-beta-activity` | `shell` | `0.0` | `10/13` | `0` | `47` | `3,346,783` (`96.0%`) | `109,140` (`97,893`) | `18` | `$0.1901` | `¥0.82` | `0` / `13` | `6` / `1` / `1` | `736.5` / `838.53` | `foodstuff-beta-activity__e4dHz3C` |
| 6 | `foodstuff-beta-activity` | `control` | `0.0` | `10/13` | `0` | `24` | `474,764` (`90.5%`) | `34,716` (`30,871`) | `7` | `$0.0578` | `¥0.19` | `0` / `0` | `3` / `1` / `0` | `315.4` / `427.54` | `foodstuff-beta-activity__TaDQchx` |
| 7 | `bun-sourcemap-leak` | `shell` | `0.0` | `26/37` | `0` | `88` | `4,059,277` (`98.0%`) | `51,558` (`29,116`) | `31` | `$0.1101` | `¥0.43` | `0` / `43` | `15` / `1` / `9` | `528.6` / `676.44` | `bun-sourcemap-leak__yZipt7K` |
| 8 | `bun-sourcemap-leak` | `control` | `0.0` | `26/37` | `0` | `37` | `1,352,666` (`95.9%`) | `45,264` (`30,596`) | `5` | `$0.0095*` | `¥0.22` | `0` / `0` | `7` / `1` / `0` | `339.0` / `490.63` | `bun-sourcemap-leak__DEKJW6J` |
| 9 | `bun-sourcemap-leak` | `self_verify` | `0.0` | **`33/37`** | `0` | `86` | `3,954,210` (`98.0%`) | `53,703` (`34,360`) | `25` | `$0.1114` | `¥0.39` | `1` / `0` | `15` / `1` / `7` | `528.8` / `647.27` | `bun-sourcemap-leak__CigZpja` |
| 10 | `heat-pump-warranty` | `control` | `0.0` | `14/21` | `0` | `55` | `3,062,550` (`95.7%`) | `71,944` (`57,556`) | `14` | `$0.1435` | `¥0.38` | `0` / `0` | `3` / `0` / `9` | `597.9` / `731.61` | `heat-pump-warranty__9Q535RC` |
| 11 | `heat-pump-warranty` | `self_verify` | `0.0` | **`16/21`** | `0` | `72` | `5,323,266` (`96.9%`) | `94,282` (`66,932`) | `19` | `$0.1932` | `¥0.69` | `1` / `0` | `1` / `0` / `12` | `704.8` / `836.14` | `heat-pump-warranty__CR2aVjB` |
| 12 | `heat-pump-warranty` | `shell` | `0.0` | `14/21` | `0` | `57` | `3,938,072` (`96.6%`) | `70,087` (`53,617`) | `14` | `$0.1474` | `¥0.50` | `0` / `48` | `6` / `0` / `11` | `546.3` / `708.19` | `heat-pump-warranty__ixjzwte` |
| 13 | `payments-pipeline-fix` | `self_verify` | `infra` | `n/a` | `—` | `123` | `n/a` | `n/a` | `61` | `n/a` | `¥1.17` | `0` / `0` | `14` / `3` / `7` | `2,223.3` / `2,372.91` | `payments-pipeline-fix__9koqYse` |
| 14 | `payments-pipeline-fix` | `shell` | `infra` | `n/a` | `—` | `70` | `n/a` | `n/a` | `21` | `n/a` | `¥0.73` | `0` / `54` | `14` / `0` / `1` | `1,596.5` / `1,757.24` | `payments-pipeline-fix__qGqpx3a` |

(`[15/15] abl-payments-pipeline-fix-control` was aborted before launch when `run_ablation.py` hit `STOP 2 consecutive infra errors`.)

## Findings

1. **`--shell on` alone produced zero capability lift (`82/111` vs `82/111`) at `1.73×` CNY:** On Tasks 1–4, `shell` scored the exact same subtest count as `control` on all four tasks (`32/40`, `10/13`, `26/37`, `14/21`) while costing `¥2.34` vs `¥1.35 CNY` (`220` vs `159` turns). Because `exec` stayed registered alongside `shell`, the agent still hit `3` `exec has no shell` rejections (`1` each on `cargo`, `foodstuff`, `bun`).
2. **`--self-verify on` improved subtests on `2/4` tasks with `0` regressions (`+9` subtests):** Keeping the verification nudge inside the existing session preserved `96.9%` pooled cache hit (`4/4` holds fired) and pushed `bun-sourcemap-leak` from `26/37` to `33/37` (`+7`) and `heat-pump-warranty` from `14/21` to `16/21` (`+2`), while matching `control` on `cargo-flight-dispatch` (`32/40`) and `foodstuff-beta-activity` (`10/13`). However, all 4 tasks still exited `0` with `reward=0.0`, so post-hoc `self_verify` alone did not eliminate the remaining failure modes.
3. **`payments-pipeline-fix` container death + `tools/harbor_rof.py` `NoneType` bug:** In `[13/15]` (`self_verify`, `supervisorctl shutdown` at WAL `seq=430`) and `[14/15]` (`shell`, `kill -TERM 9` at `seq=253`), stopping PID-1 `supervisord` caused `entrypoint.sh`'s `wait "$supervisord_pid"` to exit the container mid-`docker exec`. Harbor returned `result.stdout = None`, crashing `tools/harbor_rof.py` with `TypeError: argument of type 'NoneType' is not iterable`. Fixed post-ablation in `tools/harbor_rof.py` (`stdout = result.stdout or ""`) with a unit test in `tools/test_harbor_rof.py` so missing stdout raises `RuntimeError` instead of `TypeError`.

## Next step

Before spending any of the remaining **`¥143.05 CNY`** on the Pi key (and without touching holdouts or changing defaults), run a **zero-spend WAL trace audit** of the frozen Tasks 1–4 artifacts (`cargo-flight-dispatch` `32/40` ceiling, `foodstuff-beta-activity` `10/13` ceiling, and the remaining `4/37` misses on `bun-sourcemap-leak-self_verify`) to see whether the remaining gaps come from diagnostic friction (`--exec-output head-tail` + `--rollback-scope errors` + `--workflow minimal`) or task-domain reasoning/verification gaps.
