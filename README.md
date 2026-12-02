# ROF

**An instrumented Rust coding-agent harness and controlled evaluation rig — built to measure which harness mechanisms actually hold up on Terminal-Bench 4.1.0, and to kill the ones that don't.**

[![CI](https://github.com/skadlem/rof-harness/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/skadlem/rof-harness/actions/workflows/ci.yml)
![License](https://img.shields.io/badge/license-Apache--2.0-blue)
&nbsp; [Case Study](docs/experiments/2026-12-02-tb41-ablation-case-study.md) · [Architecture](docs/architecture.md) · [Threat Model](docs/threat-model.md) · [Experiments](docs/INDEX.md#experiments-records) · [Roadmap](docs/roadmap.md)

## What stands out

- **Controlled single-variable ablations & negative-result discipline:** `132` Docker-isolated Terminal-Bench 4.1.0 trials (`38` underlying experiment/audit notes plus the summary case study), frozen SHA-256 runtime bundles, zero-leak WAL audits (`56` pairs, `0` `/tests` or `solution/` accesses), and paired holdout permutation gates. Unproven heuristics stay off by default.
- **Wire-level systems & billing forensics:** Fail-closed JSONL WAL, SSE per-chunk idle timeouts with `usage_unknown` taint propagation, token-for-token reconciliation against live provider invoices, and zero-LLM artifact replay separating container build timeouts from agent capability.
- **Modular Rust workspace (`12` crates, `~33k` LOC):** Per-batch Git snapshots, automatic fault rollback (`16/16` fault-injection pass), opt-in proof-gated hunk savepoints ([`crates/bets`](crates/bets/)), and an explicit, honest [Threat Model](docs/threat-model.md).

## Headline findings (`Terminal-Bench 4.1.0 CPU · deepseek-flash`)

| Finding / Ablation | Outcome | Engineering Decision |
|---|---|---|
| **Append-only prefix retention** | Cache hit **`62.4% → 92.9%`** (`99.3%–99.6%` steady-state), **`7.1×`** fewer uncached input tokens | Verified critical vs sliding eviction thrash |
| **SSE idle timeout + `usage_unknown`** | Fixed `$0.5777` logged vs `$0.88` billed `600s` silent retry double-billing; `0` `usage_unknown` in Phase 2C/3 | Shipped as streaming default path in Harbor |
| **`--shell on`** (`4` dev tasks) | `+0` subtests (`82/111` vs `82/111`) at **`1.73×` CNY** (`0/4` vs `0/4` solves) | **Rejected** (stays off) |
| **`--review on`** (`review_v2`, `9` dev tasks) | `0/9` vs `1/9` solves (`146/179` vs `144/179`) at **`1.67×` CNY**; `3/3` real catches, `6/9` false negatives | **Rejected from default** (stays opt-in) |
| **`--self-verify on` v1** (`9` dev + `4` holdout) | Replicated `+9` / `+8` on dev, then **tied `1/4` vs `1/4` solves & `77/81` vs `77/81` subtests** on holdout (`p = 1.0000` / `0.6563`) | **Withheld from default**; validated opt-in |
| **`self_verify_v2`** (`6` non-visual dev) | Regressed **`138/161 → 133/161`** (`-5` subtests) at **`1.59×` CNY** and `1.48×` turns | **Prompt reverted to v1** (`/shared` root kept) |
| **`--post-edit-check on` vs static `arm1a`** | Static `arm1a` (`pec=0`) matched `payments 3/3 (1.0)` and led `77/87` (`88.5%`) vs `74/87` (`85.1%`) | **`--post-edit-check` rejected**; `arm1a` stays opt-in |
| **Offline WAL forensics** | **`57/74` (`77.0%`)** early rollbacks were spurious read-only `exec` notices (`→ 0` in Phase 2A Control); **`6/11`** misses in `insufficient validation`, **`0/13`** `mislocalization` | Gated notices to workspace diffs; stopped localization tweaks |

Full analysis, methodology, and per-task tables → **[TB4.1.0 Ablation Case Study](docs/experiments/2026-12-02-tb41-ablation-case-study.md)**

*Baseline checks: scripted local harness tests confirmed `72%` fewer cumulative request bytes (`8 KiB` reads), `1 MiB` byte-for-byte archive recovery, and `16/16` fault-injection rollbacks ([2026-11-23-local-harness-checks.md](docs/experiments/2026-11-23-local-harness-checks.md)); an earlier TB 2.1 Slice A baseline solved `5/18` at a `300k` token cap ([2026-11-11-slice-a-faithful.md](docs/experiments/2026-11-11-slice-a-faithful.md)).*

## Architecture (`12` Rust crates + Harbor adapter)

```mermaid
flowchart LR
    W["WAL (agent-log)"] --> C["Context (context)"]
    C --> P["SSE Provider (provider-openai)"]
    P --> G["Budget & Policy Gates (agent-budget, tool-core)"]
    G --> S["Git Snapshot (snapshot)"]
    S --> T["Workspace Tools (tools-std)"]
    T --> R["Rollback / Savepoint (snapshot, bets)"]
    R --> W
    T --> V["Harbor Native Verifier (tools/harbor_rof.py)"]
```

| Component | Role |
|---|---|
| [`crates/rof`](crates/rof/) | Headless CLI (`rof run`, `rof chat`), flag resolution, `--review` & `--agents` orchestration |
| [`crates/agent-loop`](crates/agent-loop/) | Sequential tool loop, batch rollback, `--self-verify`, `--post-edit-check`, proof gate, cancellation |
| [`crates/agent-log`](crates/agent-log/) | Fail-closed `fsync` JSONL write-ahead log (WAL) and history restoration |
| [`crates/agent-event`](crates/agent-event/) | Live event vocabulary (`11` variants) and token/cost telemetry structures |
| [`crates/agent-budget`](crates/agent-budget/) | Step, action, gross/miss-plus-out token, USD cent, wallclock, and cycle guards |
| [`crates/context`](crates/context/) | WAL-derived prompt reconstruction, retention folding, file map, opt-in compaction |
| [`crates/provider-core`](crates/provider-core/) | Provider-neutral `LlmClient` trait, streaming sink, request/response & usage contracts |
| [`crates/provider-openai`](crates/provider-openai/) | OpenAI-compatible SSE client, per-chunk idle timeouts, retry ladder, pricing book |
| [`crates/tool-core`](crates/tool-core/) | Tool trait, registry gate, fail-closed `ToolOutcome` (`success` default `false`) |
| [`crates/tools-std`](crates/tools-std/) | Policy-gated `view`, `search`, `edit`, `write`, `exec`, `test`, opt-in `shell`/MCP/archive |
| [`crates/snapshot`](crates/snapshot/) | Git-overlay baselines, batch rollbacks, bounded vs full start-HEAD diff deliverables |
| [`crates/bets`](crates/bets/) | Opt-in claim tracking and proof-gated hunk savepoints |
| [`tools/harbor_rof.py`](tools/harbor_rof.py) | Containerized Harbor adapter, SHA-256 runtime bundle upload, byte-safe WAL usage parser |

## Quickstart & local verification

Requires Rust and Cargo. Set `DEEPSEEK_API_KEY` before invoking live provider runs.

```sh
cargo test --locked --workspace
cargo build --release -p rof

workdir=$(mktemp -d)
./target/release/rof run \
  --goal "Write a short README for this scratch project" \
  --workdir "$workdir" \
  --model deepseek-flash --endpoint https://api.deepseek.com/v1 \
  --api-key-env DEEPSEEK_API_KEY --budget-steps 10
```

Use a disposable workspace: ROF edits it in place and writes the full unified diff from the run-start HEAD to stdout.

| Command | Use |
|---|---|
| `rof run` | Run an autonomous headless session on `--goal` and emit its unified diff |
| `rof chat` | Run an interactive line-based session sharing history over the same flags |
| `tools/harbor_rof.py` | Execute containerized Terminal-Bench trials inside Harbor (`tools.harbor_rof:RofAgent`) |

## Scope & honest limits

- **No host OS sandbox:** Host `exec`/`test` enforce command allowlists and root-anchored file policies rather than kernel namespaces or Landlock/Seatbelt isolation; container/network isolation is provided by Docker/Harbor ([Threat Model](docs/threat-model.md)).
- **Single-model Flash-class study:** Terminal-Bench 4.1.0 trials target `openai/deepseek-flash` (`2/13` binary solves, `85.0%–88.1%` CTRF subtests across paired dev + holdout tasks) to isolate harness effects under constrained budgets rather than claiming frontier leaderboard parity.
- **Headless CLI & eval rig:** No IDE plugin or interactive TUI; built as a deterministic evaluation and forensics workbench.

[Documentation index](docs/INDEX.md) · [Architecture details](docs/architecture.md) · [Apache-2.0 License](LICENSE)
