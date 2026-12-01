use crate::request::CHECKPOINT_PREFIX;
use crate::*;
use agent_event::AgentEvent;
use agent_event::Emitter;
use agent_log::ItemKind;
use provider_core::LlmError;
use provider_core::Request;
use provider_core::StopReason;
use provider_core::Usage;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::time::Instant;
use tokio_util::sync::CancellationToken;
use tool_core::{
    CallStatus as CoreCallStatus, GrantGate, Invocation as CoreInvocation,
    Registry as CoreRegistry, Tool as CoreTool, ToolCall as CoreToolCall,
    ToolDefinition as CoreToolDef, ToolError as CoreToolError, ToolOutcome as CoreToolOutcome,
};

use super::{
    compaction, full_event_order, last_totals, response, run_kinds, run_registry, run_script,
    run_tmp, script_resp, summary_resp, text_resp, text_response, write_round, FakeLlm, Scripted,
    WriteFile,
};

struct StreakView;
#[async_trait::async_trait]
impl CoreTool for StreakView {
    fn definition(&self) -> CoreToolDef {
        CoreToolDef {
            name: "view".into(),
            description: "view".into(),
            schema: serde_json::json!({"type":"object"}),
        }
    }
    fn prepare(&self, call: &CoreToolCall) -> CoreCallStatus {
        CoreCallStatus::Dispatch(CoreInvocation {
            call_id: call.call_id.clone(),
            name: call.name.clone(),
            args: call.args.clone(),
        })
    }
    async fn execute(
        &self,
        inv: CoreInvocation,
        _: CancellationToken,
    ) -> Result<CoreToolOutcome, CoreToolError> {
        Ok(CoreToolOutcome {
            content: inv.args.to_string(),
            truncated: false,
            success: true,
        })
    }
}

#[tokio::test]
async fn streak_crossing_and_response_delivery_are_distinct() {
    for treatment in [false, true] {
        let root = run_tmp("streak-e2e");
        std::fs::write(root.join("seed"), "x").unwrap();
        let mut registry = CoreRegistry::new(Arc::new(GrantGate::new(
            [("agent".to_owned(), vec!["view".to_owned()])].into(),
        )));
        registry.register(Arc::new(StreakView));
        let calls: Vec<_> = (0..6)
            .map(|n| (format!("c{n}"), serde_json::json!({"n":n})))
            .collect();
        let response_calls = calls
            .iter()
            .map(|(id, args)| (id.as_str(), "view", args.clone()))
            .collect();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let client = FakeLlm {
            order: Arc::new(Mutex::new(Vec::new())),
            queue: Mutex::new(VecDeque::from(vec![
                script_resp(response_calls, StopReason::ToolUse),
                text_resp("done"),
            ])),
            requests: requests.clone(),
        };
        let mut state = LoopState::new();
        let mut emitter = Emitter::new();
        let outcome = run(
            &mut state,
            Run {
                provider: &client,
                registry: &registry,
                agent: "agent",
                workdir: &root,
                emitter: &mut emitter,
                bets: &NoBets,
                cfg: RunConfig {
                    streak_steer: treatment,
                    ..RunConfig::default()
                },
            },
            vec![Input::User("go".into())],
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(outcome, Outcome::Done));
        let attempts: Vec<String> = state
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                ItemKind::Attempt { error, .. } => Some(error.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            attempts
                .iter()
                .filter(|a| a.contains("streak-crossed"))
                .count(),
            1
        );
        assert_eq!(
            attempts
                .iter()
                .filter(|a| a.contains("streak-delivered"))
                .count(),
            usize::from(treatment)
        );
        let req = requests.lock().unwrap();
        assert_eq!(
            req[1]
                .messages
                .iter()
                .any(|m| m.content.contains("You have read six files")),
            treatment
        );
        let _ = std::fs::remove_dir_all(root);
    }
}

#[tokio::test]
async fn streak_at_action_cap_never_claims_delivery() {
    let root = run_tmp("streak-budget");
    std::fs::write(root.join("seed"), "x").unwrap();
    let mut registry = CoreRegistry::new(Arc::new(GrantGate::new(
        [("agent".to_owned(), vec!["view".to_owned()])].into(),
    )));
    registry.register(Arc::new(StreakView));
    let calls: Vec<_> = (0..6)
        .map(|n| (format!("c{n}"), serde_json::json!({"n":n})))
        .collect();
    let response_calls = calls
        .iter()
        .map(|(id, args)| (id.as_str(), "view", args.clone()))
        .collect();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: Arc::new(Mutex::new(Vec::new())),
        queue: Mutex::new(VecDeque::from(vec![script_resp(
            response_calls,
            StopReason::ToolUse,
        )])),
        requests: requests.clone(),
    };
    let mut state = LoopState::new();
    state.budget = agent_budget::BudgetGuard::new(
        agent_budget::BudgetConfig {
            actions_per_trial: 6,
            ..agent_budget::config_for(agent_budget::Capability::UnattendedBatch)
        },
        Instant::now(),
    );
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                streak_steer: true,
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Halted(_)));
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert!(state.items.iter().any(
        |i| matches!(&i.kind, ItemKind::Attempt {error, ..} if error.contains("streak-crossed"))
    ));
    assert!(!state.items.iter().any(
        |i| matches!(&i.kind, ItemKind::Attempt {error, ..} if error.contains("streak-delivered"))
    ));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn streak_cancelled_request_never_claims_delivery() {
    let root = run_tmp("streak-cancel");
    std::fs::write(root.join("seed"), "x").unwrap();
    let mut registry = CoreRegistry::new(Arc::new(GrantGate::new(
        [("agent".to_owned(), vec!["view".to_owned()])].into(),
    )));
    registry.register(Arc::new(StreakView));
    let calls: Vec<_> = (0..6)
        .map(|n| (format!("c{n}"), serde_json::json!({"n":n})))
        .collect();
    let response_calls = calls
        .iter()
        .map(|(id, args)| (id.as_str(), "view", args.clone()))
        .collect();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: Arc::new(Mutex::new(Vec::new())),
        queue: Mutex::new(VecDeque::from(vec![
            script_resp(response_calls, StopReason::ToolUse),
            Scripted::Hang,
        ])),
        requests: requests.clone(),
    };
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    let observer = requests.clone();
    let task = tokio::spawn(async move {
        loop {
            if observer.lock().unwrap().len() >= 2 {
                trigger.cancel();
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                streak_steer: true,
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &cancel,
    )
    .await;
    task.abort();
    assert!(matches!(outcome, Outcome::Cancelled));
    assert!(state.items.iter().any(
        |i| matches!(&i.kind, ItemKind::Attempt {error, ..} if error.contains("streak-request"))
    ));
    assert!(!state.items.iter().any(
        |i| matches!(&i.kind, ItemKind::Attempt {error, ..} if error.contains("streak-delivered"))
    ));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn streak_followed_by_write_in_batch_does_not_deliver() {
    let root = run_tmp("streak-write");
    std::fs::write(root.join("seed"), "x").unwrap();
    let mut registry = CoreRegistry::new(Arc::new(GrantGate::new(
        [(
            "agent".to_owned(),
            vec!["view".to_owned(), "write".to_owned()],
        )]
        .into(),
    )));
    registry.register(Arc::new(StreakView));
    registry.register(Arc::new(WriteFile { root: root.clone() }));
    let calls: Vec<_> = (0..6)
        .map(|n| (format!("c{n}"), serde_json::json!({"n":n})))
        .collect();
    let mut response_calls: Vec<_> = calls
        .iter()
        .map(|(id, args)| (id.as_str(), "view", args.clone()))
        .collect();
    response_calls.push((
        "w",
        "write",
        serde_json::json!({"path":"result", "content":"ok"}),
    ));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: Arc::new(Mutex::new(Vec::new())),
        queue: Mutex::new(VecDeque::from(vec![
            script_resp(response_calls, StopReason::ToolUse),
            text_resp("done"),
        ])),
        requests: requests.clone(),
    };
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                streak_steer: true,
                steer: false,
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done));
    assert!(state.items.iter().any(
        |i| matches!(&i.kind, ItemKind::Attempt {error, ..} if error.contains("streak-crossed"))
    ));
    assert!(!state.items.iter().any(
        |i| matches!(&i.kind, ItemKind::Attempt {error, ..} if error.contains("streak-delivered"))
    ));
    assert!(!requests.lock().unwrap()[1]
        .messages
        .iter()
        .any(|m| m.content.contains("You have read six files")));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn cancel_token_drives_stop() {
    let root = run_tmp("precancel");
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([text_resp("never")])),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("go".into())],
        &cancel,
    )
    .await;
    assert!(matches!(outcome, Outcome::Cancelled));
    assert!(client.requests.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn run_checkpoint_fires_once_keeps_the_tail_and_meters_the_summary() {
    use agent_event::check_pairing;
    // Round 1 is below the trigger (100 + tail), round 2 crosses it (1000 +
    // tail > 2000 * 0.3): the checkpoint summarizes round 1 and keeps
    // round 2 verbatim.
    let queue = vec![
        write_round(
            vec![(
                "c1",
                "write",
                serde_json::json!({"path": "f1.txt", "content": "x\n"}),
            )],
            "write-f1",
            100,
        ),
        write_round(
            vec![(
                "c2",
                "write",
                serde_json::json!({"path": "f2.txt", "content": "y\n"}),
            )],
            "write-f2",
            1_000,
        ),
        summary_resp("## Goal\nfinish the task", StopReason::Stop, 100),
        text_resp("all done"),
        // Held-declare round trip: the first done is held (unverified
        // writes), the second lands Done.
        text_resp("done again"),
    ];
    let cfg = RunConfig {
        compaction: compaction(0.3, 15),
        ..RunConfig::default()
    };
    let (outcome, requests, state, emitter) =
        run_script("compact-on", queue, cfg, 2_000, Vec::new(), "goal-1").await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    let reqs = requests.lock().unwrap();
    assert_eq!(
        reqs.len(),
        5,
        "two agent calls + summary + held + finishing call"
    );
    // The summary call happens exactly once: no tools, summarizer system
    // row, the older round inside the payload, the kept tail outside it.
    let summary_calls: Vec<&Request> = reqs.iter().filter(|r| r.tools.is_empty()).collect();
    assert_eq!(summary_calls.len(), 1);
    let sreq = summary_calls[0];
    assert_eq!(sreq.messages[0].content, context::SUMMARY_SYSTEM);
    let payload = &sreq.messages[1].content;
    assert!(
        payload.starts_with("<conversation>\n[user]: goal-1"),
        "{payload}"
    );
    assert!(payload.contains("write(") && payload.contains("f1.txt"));
    assert!(payload.contains("[tool]: wrote f1.txt"));
    assert!(
        !payload.contains("wrote f2.txt"),
        "kept tail is not summarized"
    );
    assert!(payload.ends_with(context::SUMMARY_PROMPT));
    // Post-checkpoint request: one summary row replaces the old prefix,
    // the newest assistant call + its result ride verbatim.
    let post = &reqs[3];
    assert!(post.messages[1].content.starts_with(CHECKPOINT_PREFIX));
    assert!(post.messages[1]
        .content
        .contains("## Goal\nfinish the task"));
    let wire = serde_json::to_string(post).unwrap();
    assert!(
        !wire.contains("goal-1"),
        "the summarized prefix was dropped"
    );
    assert!(!wire.contains("wrote f1.txt"), "replaced, not duplicated");
    assert_eq!(post.messages[2].role, "assistant");
    assert_eq!(post.messages[2].tool_calls[0].id, "c2");
    assert_eq!(post.messages[3].tool_call_id.as_deref(), Some("c2"));
    assert!(post.messages[3].content.starts_with("wrote f2.txt"));
    // Real spend, priced like any other request: run totals (and so every
    // TurnEnd frame) carry the summary call.
    let totals = last_totals(&emitter);
    assert_eq!(totals.input_tokens, 100 + 1_000 + 100 + 10 + 10);
    assert_eq!(totals.cost_usd, Some(0.01 + 0.01 + 0.02 + 0.01 + 0.01));
    assert!(state.checkpoint.is_some());
    assert_eq!(state.compacted_turn, Some(1));
    assert!(check_pairing(emitter.history()));
}

#[tokio::test]
async fn run_checkpoint_cut_never_splits_a_call_from_its_results() {
    // Two results in one batch, each 3 estimated tokens: with keep_tokens
    // 3 the crossing lands ON the newest tool result, so the cut has to
    // back up to the assistant call that produced the group.
    let queue = vec![
        write_round(
            vec![
                (
                    "c1",
                    "write",
                    serde_json::json!({"path": "f1.txt", "content": "x\n"}),
                ),
                (
                    "c2",
                    "write",
                    serde_json::json!({"path": "f2.txt", "content": "y\n"}),
                ),
            ],
            "batch",
            1_000,
        ),
        summary_resp("## Goal\nfinish the task", StopReason::Stop, 100),
        text_resp("all done"),
        // Held-declare round trip: the first done is held (unverified
        // writes), the second lands Done.
        text_resp("done again"),
    ];
    let cfg = RunConfig {
        compaction: compaction(0.5, 3),
        ..RunConfig::default()
    };
    let (outcome, requests, state, _emitter) =
        run_script("compact-cut", queue, cfg, 1_200, Vec::new(), "goal-1").await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    assert!(state.checkpoint.is_some());
    let reqs = requests.lock().unwrap();
    let post = &reqs[2];
    // [system, summary, assistant(c1,c2), tool c1, tool c2]
    assert_eq!(post.messages[2].role, "assistant");
    assert_eq!(post.messages[2].tool_calls.len(), 2);
    assert_eq!(post.messages[3].tool_call_id.as_deref(), Some("c1"));
    assert_eq!(post.messages[4].tool_call_id.as_deref(), Some("c2"));
    for (i, m) in post.messages.iter().enumerate() {
        if m.role == "tool" {
            let id = m.tool_call_id.as_deref().unwrap();
            assert!(
                post.messages[..i]
                    .iter()
                    .any(|p| p.tool_calls.iter().any(|c| c.id == id)),
                "tool result {id} kept without its call"
            );
        }
    }
}

#[tokio::test]
async fn run_checkpoint_refuses_a_length_stopped_summary_and_keeps_the_window() {
    use agent_event::check_pairing;
    let queue = vec![
        write_round(
            vec![(
                "c1",
                "write",
                serde_json::json!({"path": "f1.txt", "content": "x\n"}),
            )],
            "write-f1",
            1_000,
        ),
        summary_resp("## Goal\npartial", StopReason::MaxTokens, 200),
        text_resp("all done"),
        // Held-declare round trip: the first done is held (unverified
        // write), the second lands Done.
        text_resp("done again"),
    ];
    let cfg = RunConfig {
        compaction: compaction(0.2, 15),
        ..RunConfig::default()
    };
    let (outcome, requests, state, emitter) =
        run_script("compact-refuse", queue, cfg, 1_500, Vec::new(), "goal-1").await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    let reqs = requests.lock().unwrap();
    assert_eq!(reqs.len(), 4);
    assert_eq!(
        reqs.iter().filter(|r| r.tools.is_empty()).count(),
        1,
        "a refused summary is not retried every step"
    );
    // Window unchanged: the original prefix, no checkpoint row.
    let wire = serde_json::to_string(&reqs[2]).unwrap();
    assert!(wire.contains("goal-1"));
    assert!(!wire.contains("## Goal\npartial"));
    assert!(state.checkpoint.is_none());
    // Refused, but still billed: the spend is in the totals and the
    // refusal is visible in the event stream.
    assert_eq!(last_totals(&emitter).input_tokens, 1_000 + 200 + 10 + 10);
    assert!(emitter.history().iter().any(|e| matches!(
        e,
        AgentEvent::Error { error } if error.code == "compaction-refused"
    )));
    assert!(check_pairing(emitter.history()));
}

#[tokio::test]
async fn run_checkpoint_never_twice_without_a_new_turn() {
    // Round 1 triggers the checkpoint. Round 2's settle re-anchors the
    // estimate above the threshold again, still inside turn 1: the latch
    // is the only thing stopping a second summary call.
    let queue = vec![
        write_round(
            vec![(
                "c1",
                "write",
                serde_json::json!({"path": "f1.txt", "content": "x\n"}),
            )],
            "write-f1",
            1_000,
        ),
        summary_resp("## Goal\nfinish the task", StopReason::Stop, 100),
        write_round(
            vec![(
                "c2",
                "write",
                serde_json::json!({"path": "f2.txt", "content": "y\n"}),
            )],
            "write-f2",
            1_000,
        ),
        text_resp("all done"),
        // Held-declare round trip: the first done is held (unverified
        // writes), the second lands Done.
        text_resp("done again"),
    ];
    let cfg = RunConfig {
        compaction: compaction(0.2, 15),
        ..RunConfig::default()
    };
    let (outcome, requests, state, _emitter) =
        run_script("compact-latch", queue, cfg, 3_000, Vec::new(), "goal-1").await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    let reqs = requests.lock().unwrap();
    assert_eq!(
        reqs.len(),
        5,
        "two agent calls + summary + held + finishing call"
    );
    assert_eq!(
        reqs.iter().filter(|r| r.tools.is_empty()).count(),
        1,
        "one checkpoint per turn"
    );
    assert_eq!(state.compacted_turn, Some(1));
    let post = &reqs[3];
    assert!(post.messages[1].content.starts_with(CHECKPOINT_PREFIX));
    assert_eq!(
        serde_json::to_string(post)
            .unwrap()
            .matches(CHECKPOINT_PREFIX)
            .count(),
        1,
        "one checkpoint row, not a chain"
    );
}

#[tokio::test]
async fn run_checkpoint_composes_on_a_new_turn() {
    use agent_event::check_pairing;
    // Turn 1 checkpoints rounds 1-2 (keep_from 3). The followup opens turn
    // 2, where a second checkpoint absorbs the first summary plus round 3:
    // `keep_from` must map the folded cut back onto raw history.
    let mut turn_one_done = text_response("turn one done");
    turn_one_done.usage.input = 1_000; // arms turn 2's estimate
                                       // Held-declare round trip: turn one done is held (unverified
                                       // writes); the repeat lands Done. input 1000 re-arms turn 2's
                                       // checkpoint estimate exactly like the held response did; the short
                                       // text keeps the keep_tokens cut on the same row.
    let turn_one_done = Scripted::Respond(turn_one_done);
    let mut turn_one_again = text_response("done again");
    turn_one_again.usage.input = 1_000;
    let turn_one_again = Scripted::Respond(turn_one_again);
    let queue = vec![
        write_round(
            vec![(
                "c1",
                "write",
                serde_json::json!({"path": "f1.txt", "content": "x\n"}),
            )],
            "write-f1",
            100,
        ),
        write_round(
            vec![(
                "c2",
                "write",
                serde_json::json!({"path": "f2.txt", "content": "y\n"}),
            )],
            "write-f2",
            1_000,
        ),
        summary_resp("## Goal\ncheckpoint one", StopReason::Stop, 100),
        write_round(
            vec![(
                "c3",
                "write",
                serde_json::json!({"path": "f3.txt", "content": "z\n"}),
            )],
            "write-f3",
            1_000,
        ),
        turn_one_done,
        turn_one_again,
        summary_resp("## Goal\ncheckpoint two", StopReason::Stop, 100),
        text_resp("turn two done"),
    ];
    let cfg = RunConfig {
        compaction: compaction(0.2, 15),
        ..RunConfig::default()
    };
    let (outcome, requests, state, emitter) = run_script(
        "compact-turn2",
        queue,
        cfg,
        5_000,
        vec!["keep going"],
        "goal-1",
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    let reqs = requests.lock().unwrap();
    assert_eq!(
        reqs.len(),
        8,
        "two checkpoints + five agent calls + one finish"
    );
    assert_eq!(reqs.iter().filter(|r| r.tools.is_empty()).count(), 2);
    // The second summary is an update: the first summary is inside its
    // payload, not lost.
    let payload2 = &reqs[6].messages[1].content;
    assert!(payload2.contains("checkpoint one"), "{payload2}");
    assert!(payload2.contains("[tool]: wrote f2.txt"));
    // Final request: [system, summary2, round 3, turn-1 finishes, followup].
    let post = &reqs[7];
    assert_eq!(post.messages.len(), 7);
    assert!(post.messages[1].content.contains("checkpoint two"));
    assert_eq!(post.messages[2].role, "assistant");
    assert_eq!(post.messages[3].tool_call_id.as_deref(), Some("c3"));
    assert_eq!(post.messages[4].content, "turn one done");
    assert_eq!(post.messages[5].content, "done again");
    assert!(post.messages[6].content.starts_with("keep going"));
    let wire = serde_json::to_string(post).unwrap();
    assert!(!wire.contains("goal-1"));
    assert!(!wire.contains("wrote f1.txt") && !wire.contains("wrote f2.txt"));
    assert!(wire.contains("wrote f3.txt"), "round 3 stayed verbatim");
    assert!(
        !wire.contains("checkpoint one"),
        "absorbed by checkpoint two"
    );
    assert_eq!(state.checkpoint.as_ref().unwrap().keep_from, 5);
    assert_eq!(state.compacted_turn, Some(2));
    assert!(check_pairing(emitter.history()));
}

/// DeepSeek thinking mode: turn 2's request must echo turn 1's assistant
/// `thinking`, or the API 400s mid-run (measured, api.deepseek.com).
#[tokio::test]
async fn run_multi_turn_request_echoes_assistant_thinking() {
    let root = run_tmp("think");
    std::fs::write(root.join("a.txt"), "hello\n").unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut first = response(
        vec![(
            "c1",
            "write",
            serde_json::json!({"path": "a.txt", "content": "bye\n"}),
        )],
        StopReason::ToolUse,
    );
    first.message.thinking = Some("must edit a.txt".into());
    let first = Scripted::Respond(first);
    let client = FakeLlm {
        order: Arc::new(Mutex::new(Vec::new())),
        requests: requests.clone(),
        queue: Mutex::new(VecDeque::from([
            first,
            text_resp("done"),
            // Held-declare round trip: the first done is held (unverified
            // write), the second lands Done.
            text_resp("done"),
        ])),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("edit the note".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    // The stored assistant row keeps the thinking for replay.
    let stored = state
        .items
        .iter()
        .find_map(|i| match &i.kind {
            ItemKind::Assistant { message, .. } => Some(message),
            _ => None,
        })
        .expect("assistant row stored");
    assert_eq!(stored["thinking"], "must edit a.txt");
    let reqs = requests.lock().unwrap();
    assert_eq!(reqs.len(), 3);
    // Turn 1 has no assistant history: nothing to echo there.
    assert!(reqs[0].messages.iter().all(|m| m.thinking.is_none()));
    let echoed = reqs[1]
        .messages
        .iter()
        .find(|m| m.role == "assistant")
        .expect("assistant history in turn 2");
    assert_eq!(echoed.thinking.as_deref(), Some("must edit a.txt"));
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn run_provider_failure_emits_provider_failed_then_fails() {
    use agent_event::check_pairing;
    let root = run_tmp("provfail");
    // Empty script: every complete() call returns Err(Transport(...)).
    let client = FakeLlm {
        order: Arc::new(Mutex::new(Vec::new())),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::new()),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let cancel = CancellationToken::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("go".into())],
        &cancel,
    )
    .await;
    // Production outcome path: retries exhaust, the gate closes, the
    // fatal error surfaces as Outcome::Failed.
    match &outcome {
        Outcome::Failed { message: msg, .. } => assert!(msg.contains("script empty"), "got {msg}"),
        other => panic!("expected Failed, got {other:?}"),
    }
    let history = emitter.history();
    let errors = history
        .iter()
        .filter(|e| matches!(e, AgentEvent::Error { error } if error.code == "provider-failed"))
        .count();
    assert_eq!(errors, 3, "1 initial + 2 in-step retries: {history:?}");
    // Durable attempt trail: will_retry, will_retry, exhausted.
    let attempts: Vec<bool> = state
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Attempt { will_retry, .. } => Some(*will_retry),
            _ => None,
        })
        .collect();
    assert_eq!(attempts, vec![true, true, false]);
    assert!(check_pairing(history));
    match history.last().unwrap() {
        AgentEvent::RunEnd {
            outcome: agent_event::RunOutcome::Failed(msg),
            ..
        } => assert!(msg.contains("script empty"), "got {msg}"),
        other => panic!("expected failed RunEnd, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// First call fails with a metered truncation, then succeeds: F1b through
/// the real `run()` path (extraction + budget + retry).
fn metered_fail_then_ok(usage: Usage, exhausted: bool) -> FakeLlm {
    FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([
            Scripted::Fail(LlmError::Metered {
                source: Box::new(LlmError::Transport("output truncated at 64 tokens".into())),
                usage: Some(usage),
                exhausted,
            }),
            text_resp("done"),
        ])),
    }
}

#[tokio::test]
async fn run_meters_failed_attempt_usage_then_retries() {
    let root = run_tmp("meteredfail");
    let client = metered_fail_then_ok(
        Usage {
            input: 100,
            output: 20,
            cache_read: 0,
            reasoning: None,
            cost_usd: Some(0.02),
        },
        false,
    );
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    // Failed attempt (120) + settled attempt (15) both metered.
    assert_eq!(state.budget.counters().tokens, 135);
    assert_eq!(state.usage_totals.input_tokens, 110);
    assert_eq!(state.usage_totals.output_tokens, 25);
    assert_eq!(state.usage_totals.cost_usd, Some(0.03));
    let attempts: Vec<bool> = state
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Attempt { will_retry, .. } => Some(*will_retry),
            _ => None,
        })
        .collect();
    assert_eq!(attempts, vec![true], "one failed attempt, retried");
    let errors = emitter
        .history()
        .iter()
        .filter(|e| matches!(e, AgentEvent::Error { error } if error.code == "provider-failed"))
        .count();
    assert_eq!(errors, 1);
    let _ = std::fs::remove_dir_all(&root);
}

/// Worst case: an `exhausted` ladder must not be re-run in-step. One model
/// call, one non-retryable Attempt, one Error frame, then fatal.
#[tokio::test]
async fn run_exhausted_ladder_is_never_retried_in_step() {
    let root = run_tmp("exhausted");
    let order = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: order.clone(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([Scripted::Fail(LlmError::Metered {
            source: Box::new(LlmError::Transport("output truncated at 64 tokens".into())),
            usage: Some(Usage {
                input: 100,
                output: 20,
                cache_read: 0,
                reasoning: None,
                cost_usd: Some(0.02),
            }),
            exhausted: true,
        })])),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    // The billed attempt is still metered, but the ladder runs exactly once.
    assert_eq!(order.lock().unwrap().len(), 1, "exhausted ladder re-ran");
    assert_eq!(state.budget.counters().tokens, 120);
    let attempts: Vec<bool> = state
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Attempt { will_retry, .. } => Some(*will_retry),
            _ => None,
        })
        .collect();
    assert_eq!(attempts, vec![false], "exhausted must not retry");
    assert!(!state.call_model);
    match run_end_of(emitter.history()) {
        agent_event::RunOutcome::Failed(msg) => assert!(msg.contains("truncated"), "got {msg}"),
        other => panic!("expected failed RunEnd, got {other:?}"),
    }
    drop(outcome);
    let _ = std::fs::remove_dir_all(&root);
}

// --- shared-scenario drift guard: both drivers, one script, one ordering ---

/// Frame vocabulary in emission order (driver chrome filtered out).
fn frame_order(history: &[AgentEvent]) -> Vec<&'static str> {
    history
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TurnStart { .. } => Some("TurnStart"),
            AgentEvent::MessageStart { .. } => Some("MessageStart"),
            AgentEvent::MessageUpdate { .. } => Some("MessageUpdate"),
            AgentEvent::MessageEnd { .. } => Some("MessageEnd"),
            AgentEvent::ToolStart { .. } => Some("ToolStart"),
            AgentEvent::ToolEnd { .. } => Some("ToolEnd"),
            AgentEvent::TurnEnd { .. } => Some("TurnEnd"),
            _ => None,
        })
        .collect()
}

/// The frame order the durable rows demand: every terminal frame follows
/// the append of its fact.
fn project_durable(rows: &[&'static str]) -> Vec<&'static str> {
    rows.iter()
        .flat_map(|k| match *k {
            "TurnStart" => vec!["TurnStart"],
            "Assistant" => vec!["MessageStart", "MessageUpdate", "MessageEnd"],
            "ToolCall" => vec!["ToolStart"],
            "ToolResult" => vec!["ToolEnd"],
            "TurnEnd" => vec!["TurnEnd"],
            _ => vec![],
        })
        .collect()
}

#[tokio::test]
async fn run_agrees_on_durable_before_emit_order() {
    use agent_event::check_pairing;

    // The shared script: user turn, one write tool call, its result, final text.
    fn write_call(id: &str) -> (&str, &str, serde_json::Value) {
        (
            id,
            "write",
            serde_json::json!({"path": "w.txt", "content": "x\n"}),
        )
    }

    let run_root = run_tmp("shared-run");
    let run_client = FakeLlm {
        order: Arc::new(Mutex::new(Vec::new())),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([
            script_resp(vec![write_call("c1")], StopReason::ToolUse),
            text_resp("done"),
            // Held-declare round trip: the first done is held (unverified
            // write), the second lands Done.
            text_resp("done"),
        ])),
    };
    let registry = run_registry(&run_root);
    let mut run_state = LoopState::new();
    let mut run_emitter = Emitter::new();
    let cancel = CancellationToken::new();
    let outcome = run(
        &mut run_state,
        Run {
            provider: &run_client,
            registry: &registry,
            agent: "agent",
            workdir: &run_root,
            emitter: &mut run_emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("go".into())],
        &cancel,
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    let _ = std::fs::remove_dir_all(&run_root);

    let run_rows: Vec<&'static str> = run_kinds(&run_state.items)
        .into_iter()
        .filter(|k| *k != "Header")
        .collect();
    assert_eq!(
        run_rows,
        vec![
            "TurnStart",
            "Input",
            "Assistant",
            "ToolCall",
            "ToolResult",
            "Assistant",
            "Attempt",
            "Assistant",
            "TurnEnd"
        ]
    );
    let run_frames = frame_order(run_emitter.history());
    assert_eq!(
        project_durable(&run_rows),
        run_frames,
        "run(): frames must follow the durable rows"
    );
    assert!(check_pairing(run_emitter.history()));
}

/// Cancel during `provider.complete` aborts promptly: the step records a
/// `Failed { cancelled: true }` (budget refunded, no `Attempt` row) and
/// the run returns `Cancelled` in ~50ms instead of 30s. The per-turn
/// child token is cancelled when the race loses (stop_hard + aborting
/// gate propagate it to any tool children).
#[tokio::test]
async fn cancel_during_provider_complete_aborts_promptly_as_cancelled() {
    let root = run_tmp("cancel-race");
    // Hanging provider: without the parent-side `select!` the run would
    // wait out the full sleep.
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([Scripted::Hang])),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let cancel = CancellationToken::new();
    let fired = cancel.clone();
    let observed = client.requests.clone();
    tokio::spawn(async move {
        // Wait for provider admission, not a wall-clock guess that can fire
        // during the initial snapshot on a busy machine.
        while observed.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        fired.cancel();
    });
    let started = Instant::now();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("go".into())],
        &cancel,
    )
    .await;
    let elapsed = started.elapsed();
    assert!(
        matches!(outcome, Outcome::Cancelled),
        "cancel must abort as Cancelled, got {outcome:?}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "must not wait out the 30s provider, took {elapsed:?}"
    );
    // Step-level `Failed { cancelled: true }`: refunded, never retried.
    assert_eq!(
        state.budget.counters().steps,
        0,
        "cancelled refunds the step"
    );
    assert!(
        !state
            .items
            .iter()
            .any(|i| matches!(&i.kind, ItemKind::Attempt { .. })),
        "cancelled records no Attempt row"
    );
    assert!(state.stop_hard);
    assert!(emitter.history().iter().any(|e| matches!(
        e,
        AgentEvent::Error { error } if error.code == "provider-failed"
            && error.message.contains("cancelled")
    )));
    assert!(
        emitter.history().iter().any(|e| matches!(e,
            AgentEvent::Error { error } if error.code == "provider-usage-unknown"
        )),
        "cancelled in-flight call must mark usage unknown"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn recovered_response_with_unknown_prior_usage_emits_usage_unknown_error() {
    let root = run_tmp("resp-usage-unknown");
    let mut r = text_response("done");
    r.usage_unknown = true;
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([Scripted::Respond(r)])),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "{outcome:?}");
    assert!(state.usage_totals.cost_usd.is_none());
    assert!(emitter.history().iter().any(|e| matches!(
        e,
        AgentEvent::Error { error } if error.code == "provider-usage-unknown"
    )));
    let _ = std::fs::remove_dir_all(&root);
}

// --- S5 Step 0 characterization: event + log sequences pinned before refactor ---
//
// These pin the observable behavior (emitted event order, durable log order,
// terminal outcome) for six scenarios. They assert through the event
// vocabulary (`RunEnd`) and the log vocabulary (`ItemKind`), which the
// refactor preserves, so they pass unchanged before and after.

/// The terminal `RunEnd` outcome, cloned out for assertions that must survive
/// the `Outcome` shape refactor (events are the stable vocabulary).
fn run_end_of(history: &[AgentEvent]) -> agent_event::RunOutcome {
    history
        .iter()
        .rev()
        .find_map(|e| match e {
            AgentEvent::RunEnd { outcome, .. } => Some(outcome.clone()),
            _ => None,
        })
        .expect("run ends with RunEnd")
}

#[tokio::test]
async fn char_done_event_and_log_sequence() {
    use agent_event::check_pairing;
    let root = run_tmp("char-done");
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([text_resp("finished")])),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    assert_eq!(
        run_kinds(&state.items),
        vec!["Header", "TurnStart", "Input", "Assistant", "TurnEnd"]
    );
    assert_eq!(
        full_event_order(emitter.history()),
        vec![
            "RunStart",
            "TurnStart",
            "MessageStart",
            "MessageUpdate",
            "MessageEnd",
            "TurnEnd",
            "RunEnd",
        ]
    );
    assert!(matches!(
        run_end_of(emitter.history()),
        agent_event::RunOutcome::Passed
    ));
    assert!(check_pairing(emitter.history()));
    let _ = std::fs::remove_dir_all(&root);
}

/// Tool that never answers unless the cancel race drops it.
struct HangingTool;

#[async_trait::async_trait]
impl CoreTool for HangingTool {
    fn definition(&self) -> CoreToolDef {
        CoreToolDef {
            name: "hang".into(),
            description: "sleeps past any test deadline".into(),
            schema: serde_json::json!({}),
        }
    }
    fn prepare(&self, call: &CoreToolCall) -> CoreCallStatus {
        CoreCallStatus::Dispatch(CoreInvocation {
            call_id: call.call_id.clone(),
            name: call.name.clone(),
            args: call.args.clone(),
        })
    }
    async fn execute(
        &self,
        _inv: CoreInvocation,
        _cancel: CancellationToken,
    ) -> Result<CoreToolOutcome, CoreToolError> {
        tokio::time::sleep(Duration::from_secs(30)).await;
        Ok(CoreToolOutcome {
            content: "never".into(),
            truncated: false,
            success: true,
        })
    }
}

#[tokio::test]
async fn char_mid_tool_cancel_aborts_as_cancelled() {
    let root = run_tmp("char-toolcancel");
    std::fs::write(root.join("a.rs"), "v1\n").unwrap();
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([script_resp(
            vec![("c1", "hang", serde_json::json!({}))],
            StopReason::ToolUse,
        )])),
    };
    let mut registry = CoreRegistry::new(Arc::new(GrantGate::new(
        [("agent".to_string(), vec!["hang".to_string()])].into(),
    )));
    registry.register(Arc::new(HangingTool));
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let cancel = CancellationToken::new();
    let fired = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        fired.cancel();
    });
    let started = Instant::now();
    // Bounded drain: the cancelled tool refunds to Cancelled at the deadline.
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                drain_timeout: Duration::from_millis(100),
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &cancel,
    )
    .await;
    let elapsed = started.elapsed();
    assert!(matches!(outcome, Outcome::Cancelled), "got {outcome:?}");
    assert!(
        elapsed < Duration::from_secs(5),
        "must not wait out the 30s tool, took {elapsed:?}"
    );
    // The cancelled call is a durable error result; zero files changed, so no
    // rollback notice is recorded before the terminal TurnEnd.
    assert_eq!(
        run_kinds(&state.items),
        vec![
            "Header",
            "TurnStart",
            "Input",
            "Assistant",
            "ToolCall",
            "ToolResult",
            "TurnEnd",
        ]
    );
    assert_eq!(
        full_event_order(emitter.history()),
        vec![
            "RunStart",
            "TurnStart",
            "MessageStart",
            "MessageUpdate",
            "MessageEnd",
            "ToolStart",
            "ToolEnd",
            "TurnEnd",
            "RunEnd",
        ]
    );
    assert!(matches!(
        run_end_of(emitter.history()),
        agent_event::RunOutcome::Aborted
    ));
    let _ = std::fs::remove_dir_all(&root);
}

/// A log that opens but never persists: every append fails closed.
#[cfg(unix)]
#[tokio::test]
async fn char_log_append_failure_fails_closed() {
    let root = run_tmp("char-logfail");
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([text_resp("finished")])),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let _outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                log_path: Some(std::path::PathBuf::from("/dev/full")),
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    // Asserted through the stable event vocabulary (see `run_end_of`).
    match run_end_of(emitter.history()) {
        agent_event::RunOutcome::Failed(msg) => assert!(msg.contains("log append"), "got {msg}"),
        other => panic!("expected failed RunEnd, got {other:?}"),
    }
    // The failure lands before any model call: no Message frames, but the
    // terminal TurnEnd + RunEnd still emit so live sees a close.
    assert_eq!(
        full_event_order(emitter.history()),
        vec!["RunStart", "TurnEnd", "RunEnd"]
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn char_provider_failure_event_and_log_sequence() {
    use agent_event::check_pairing;
    let root = run_tmp("char-provfail");
    // Empty script: every complete() call returns Err(Transport(...)).
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::new()),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    match run_end_of(emitter.history()) {
        agent_event::RunOutcome::Failed(msg) => assert!(msg.contains("script empty"), "got {msg}"),
        other => panic!("expected failed RunEnd, got {other:?}"),
    }
    drop(outcome);
    // Three provider-failed Errors (1 initial + 2 in-step retries), then close.
    assert_eq!(
        full_event_order(emitter.history()),
        vec![
            "RunStart",
            "TurnStart",
            "Error",
            "Error",
            "Error",
            "TurnEnd",
            "RunEnd"
        ]
    );
    // Durable attempt trail: will_retry, will_retry, exhausted.
    let attempts: Vec<bool> = state
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Attempt { will_retry, .. } => Some(*will_retry),
            _ => None,
        })
        .collect();
    assert_eq!(attempts, vec![true, true, false]);
    assert!(check_pairing(emitter.history()));
    let _ = std::fs::remove_dir_all(&root);
}

/// `FailureKind` pins: each run failure site reports its kind, so callers
/// react without parsing message text.
#[cfg(unix)]
#[tokio::test]
async fn failure_kinds_pin_log_open_and_no_input_sites() {
    // Log-open failure: the parent dir does not exist.
    let root = run_tmp("char-kindlog");
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([text_resp("finished")])),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                log_path: Some(root.join("no-such-dir").join("run.jsonl")),
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    match outcome {
        Outcome::Failed { kind, message } => {
            assert_eq!(kind, FailureKind::Log);
            assert!(message.contains("log open"), "got {message}");
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&root);
    // No input seeds no turn.
    let root = run_tmp("char-kindinput");
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::new()),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        Vec::new(),
        &CancellationToken::new(),
    )
    .await;
    match outcome {
        Outcome::Failed { kind, message } => {
            assert_eq!(kind, FailureKind::Input);
            assert!(message.contains("at least one input"), "got {message}");
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[tokio::test]
async fn failure_kinds_pin_snapshot_ensure_site() {
    // Read-only workdir: `git init` fails, so `ensure` fails Snapshot.
    let root = run_tmp("char-kindensure");
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::new()),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let mut perms = std::fs::metadata(&root).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&root, perms).unwrap();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig::default(),
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
    match outcome {
        Outcome::Failed { kind, message } => {
            assert_eq!(kind, FailureKind::Snapshot);
            assert!(message.contains("snapshot ensure"), "got {message}");
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn wallclock_deadline_interrupts_inflight_provider() {
    let root = run_tmp("wallclock-provider");
    std::fs::write(root.join("seed"), "seed").unwrap();
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([Scripted::Hang])),
    };
    let registry = run_registry(&root);
    let mut state = LoopState::new();
    let mut config = agent_budget::config_for(agent_budget::Capability::UnattendedBatch);
    config.max_wallclock = Duration::from_millis(100);
    state.budget = agent_budget::BudgetGuard::new(config, Instant::now());
    let started = Instant::now();
    let outcome = tokio::time::timeout(
        Duration::from_secs(2),
        run(
            &mut state,
            Run {
                provider: &client,
                registry: &registry,
                agent: "agent",
                workdir: &root,
                emitter: &mut Emitter::new(),
                bets: &NoBets,
                cfg: RunConfig::default(),
            },
            vec![Input::User("go".into())],
            &CancellationToken::new(),
        ),
    )
    .await
    .expect("provider exceeded deadline");
    assert!(
        matches!(outcome, Outcome::Halted(ref s) if s == "wallclock"),
        "{outcome:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn wallclock_deadline_interrupts_inflight_tool() {
    let root = run_tmp("wallclock-tool");
    std::fs::write(root.join("seed"), "seed").unwrap();
    let client = FakeLlm {
        order: Default::default(),
        requests: Default::default(),
        queue: Mutex::new(VecDeque::from([script_resp(
            vec![("one", "hang", serde_json::json!({}))],
            StopReason::ToolUse,
        )])),
    };
    let mut registry = CoreRegistry::new(Arc::new(GrantGate::new(
        [("agent".to_string(), vec!["hang".to_string()])].into(),
    )));
    registry.register(Arc::new(HangingTool));
    let mut state = LoopState::new();
    let mut config = agent_budget::config_for(agent_budget::Capability::UnattendedBatch);
    config.max_wallclock = Duration::from_millis(100);
    state.budget = agent_budget::BudgetGuard::new(config, Instant::now());
    let result = tokio::time::timeout(
        Duration::from_secs(2),
        run(
            &mut state,
            Run {
                provider: &client,
                registry: &registry,
                agent: "agent",
                workdir: &root,
                emitter: &mut Emitter::new(),
                bets: &NoBets,
                cfg: RunConfig::default(),
            },
            vec![Input::User("go".into())],
            &CancellationToken::new(),
        ),
    )
    .await
    .expect("tool exceeded deadline");
    assert!(
        matches!(result, Outcome::Halted(ref s) if s == "wallclock"),
        "{result:?}"
    );
    let _ = std::fs::remove_dir_all(root);
}

/// 15 one-view steps then "done"; returns (attempt texts, last request's message texts).
async fn deliverable_run(
    deliverables: &[&str],
    steer: bool,
    create: bool,
) -> (Vec<String>, Vec<String>) {
    let root = run_tmp("deliverable");
    if create {
        std::fs::write(root.join("out.txt"), "x").unwrap();
    }
    let mut registry = CoreRegistry::new(Arc::new(GrantGate::new(
        [("agent".to_owned(), vec!["view".to_owned()])].into(),
    )));
    registry.register(Arc::new(StreakView));
    let mut queue: Vec<Scripted> = (0..15)
        .map(|n| {
            let id = format!("c{n}");
            script_resp(
                vec![(id.as_str(), "view", serde_json::json!({"n": n}))],
                StopReason::ToolUse,
            )
        })
        .collect();
    queue.push(text_resp("done"));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: Arc::new(Mutex::new(Vec::new())),
        queue: Mutex::new(VecDeque::from(queue)),
        requests: requests.clone(),
    };
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                deliverables: deliverables.iter().map(Into::into).collect(),
                deliverable_steer: steer,
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done));
    let attempts = state
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Attempt { error, .. } => Some(error.clone()),
            _ => None,
        })
        .collect();
    let last = requests
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .messages
        .iter()
        .map(|m| m.content.clone())
        .collect();
    let _ = std::fs::remove_dir_all(root);
    (attempts, last)
}

fn count(v: &[String], needle: &str) -> usize {
    v.iter().filter(|s| s.contains(needle)).count()
}

#[tokio::test]
async fn deliverable_missing_shadow_logs_without_directive() {
    let (a, m) = deliverable_run(&["out.txt"], false, false).await;
    assert_eq!(count(&a, "deliverable-missing step=15 paths=out.txt"), 1);
    assert_eq!(count(&m, "The required output"), 0);
}

#[tokio::test]
async fn deliverable_missing_steer_delivers_exactly_once() {
    let (a, m) = deliverable_run(&["out.txt"], true, false).await;
    assert_eq!(count(&a, "deliverable-missing"), 1);
    assert_eq!(
        count(
            &m,
            "The required output out.txt does not exist yet. Create it now, then refine it."
        ),
        1
    );
}

#[tokio::test]
async fn deliverable_present_or_unlisted_records_nothing() {
    let (a, m) = deliverable_run(&["out.txt"], true, true).await;
    assert_eq!(count(&a, "deliverable-missing"), 0);
    assert_eq!(count(&m, "The required output"), 0);
    let (a, m) = deliverable_run(&[], true, false).await;
    assert_eq!(count(&a, "deliverable-missing"), 0);
    assert_eq!(count(&m, "The required output"), 0);
}

struct PassTest;
#[async_trait::async_trait]
impl CoreTool for PassTest {
    fn definition(&self) -> CoreToolDef {
        CoreToolDef {
            name: "test".into(),
            description: "passing test tool".into(),
            schema: serde_json::json!({"type": "object"}),
        }
    }
    fn prepare(&self, call: &CoreToolCall) -> CoreCallStatus {
        CoreCallStatus::Dispatch(CoreInvocation {
            call_id: call.call_id.clone(),
            name: call.name.clone(),
            args: call.args.clone(),
        })
    }
    async fn execute(
        &self,
        _inv: CoreInvocation,
        _: CancellationToken,
    ) -> Result<CoreToolOutcome, CoreToolError> {
        Ok(CoreToolOutcome {
            content: "1 passed".into(),
            truncated: false,
            success: true,
        })
    }
}

struct AbortBets;
impl BetsHook for AbortBets {
    fn on_post_batch(
        &self,
        _claim: &bets::Claim,
        _hunks: &[(String, bool)],
    ) -> bets::CommitVerdict {
        bets::CommitVerdict::Aborted {
            reason: "test abort".into(),
        }
    }
}

fn post_edit_registry(root: &std::path::Path) -> CoreRegistry {
    let mut r = CoreRegistry::new(Arc::new(GrantGate::new(
        [(
            "agent".to_string(),
            vec![
                "write".to_string(),
                "test".to_string(),
                "boom".to_string(),
                "read".to_string(),
            ],
        )]
        .into(),
    )));
    r.register(Arc::new(WriteFile {
        root: root.to_path_buf(),
    }));
    r.register(Arc::new(PassTest));
    r.register(Arc::new(super::Boom));
    r.register(Arc::new(super::FakeRead));
    r
}

#[tokio::test]
async fn post_edit_check_fires_on_first_edit_and_clears_on_passing_verification() {
    // 1) First edit batch arms post_edit_pending; next request delivers it and
    // records post-edit-check-delivered; passing test clears it cleanly.
    let root = run_tmp("post-edit-fire-clear");
    std::fs::write(root.join("seed.txt"), "0\n").unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: Default::default(),
        requests: requests.clone(),
        queue: Mutex::new(VecDeque::from([
            script_resp(
                vec![(
                    "w1",
                    "write",
                    serde_json::json!({"path": "a.txt", "content": "v1\n"}),
                )],
                StopReason::ToolUse,
            ),
            script_resp(
                vec![("t1", "test", serde_json::json!({"cmd": "pytest"}))],
                StopReason::ToolUse,
            ),
            text_resp("done"),
        ])),
    };
    let registry = post_edit_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                post_edit_check: true,
                steer: false,
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    {
        let reqs = requests.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[0]
            .messages
            .iter()
            .all(|m| m.content != crate::request::POST_EDIT_CHECK_DIRECTIVE));
        assert_eq!(
            reqs[1].messages.last().unwrap().content,
            crate::request::POST_EDIT_CHECK_DIRECTIVE
        );
        assert_eq!(reqs[1].messages.last().unwrap().role, "user");
        assert!(reqs[2]
            .messages
            .iter()
            .all(|m| m.content != crate::request::POST_EDIT_CHECK_DIRECTIVE));
    }
    assert!(!state.experiment.post_edit_pending);
    assert_eq!(state.experiment.post_edit_fires, 1);
    assert_eq!(state.experiment.post_edit_last_edits, 1);
    assert!(state.items.iter().any(|i| matches!(
        &i.kind,
        ItemKind::Attempt { error, will_retry: false }
            if error == "post-edit-check-delivered count=1 edits=1 step=2"
    )));
    let _ = std::fs::remove_dir_all(&root);

    // 2) Same-batch [write, test] sets verified_since_write=true, so post_edit_pending stays false.
    let root = run_tmp("post-edit-same-batch-verify");
    std::fs::write(root.join("seed.txt"), "0\n").unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: Default::default(),
        requests: requests.clone(),
        queue: Mutex::new(VecDeque::from([
            script_resp(
                vec![
                    (
                        "w1",
                        "write",
                        serde_json::json!({"path": "a.txt", "content": "v1\n"}),
                    ),
                    ("t1", "test", serde_json::json!({"cmd": "pytest"})),
                ],
                StopReason::ToolUse,
            ),
            text_resp("done"),
        ])),
    };
    let registry = post_edit_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                post_edit_check: true,
                steer: false,
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    {
        let reqs = requests.lock().unwrap();
        assert!(reqs.iter().all(|r| r
            .messages
            .iter()
            .all(|m| m.content != crate::request::POST_EDIT_CHECK_DIRECTIVE)));
    }
    assert_eq!(state.experiment.post_edit_fires, 0);
    assert!(!state.experiment.post_edit_pending);
    let _ = std::fs::remove_dir_all(&root);

    // 3) If post_edit_pending is armed while a hold exists, a passing check batch
    // clears post_edit_pending instead of firing later.
    let root = run_tmp("post-edit-hold-then-verify");
    std::fs::write(root.join("seed.txt"), "0\n").unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: Default::default(),
        requests: requests.clone(),
        queue: Mutex::new(VecDeque::from([
            script_resp(
                vec![("t1", "test", serde_json::json!({"cmd": "pytest"}))],
                StopReason::ToolUse,
            ),
            text_resp("done"),
        ])),
    };
    let registry = post_edit_registry(&root);
    let mut state = LoopState::new();
    state.experiment.post_edit_pending = true;
    state.verify.hold = Some(crate::verify::VERIFY_NUDGE.into());
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                post_edit_check: true,
                steer: false,
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    let reqs = requests.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        reqs[0].messages.last().unwrap().content,
        crate::verify::VERIFY_NUDGE
    );
    assert!(reqs.iter().all(|r| r
        .messages
        .iter()
        .all(|m| m.content != crate::request::POST_EDIT_CHECK_DIRECTIVE)));
    assert!(!state.experiment.post_edit_pending);
    assert_eq!(state.experiment.post_edit_fires, 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn post_edit_check_enforces_stride_3_and_cap_4() {
    let root = run_tmp("post-edit-stride-cap");
    std::fs::write(root.join("seed.txt"), "0\n").unwrap();
    let mut queue: VecDeque<Scripted> = (1..=12)
        .map(|i| {
            script_resp(
                vec![(
                    "w",
                    "write",
                    serde_json::json!({"path": "a.txt", "content": format!("v{i}\n")}),
                )],
                StopReason::ToolUse,
            )
        })
        .collect();
    queue.push_back(text_resp("done"));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: Default::default(),
        requests: requests.clone(),
        queue: Mutex::new(queue),
    };
    let registry = post_edit_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                post_edit_check: true,
                steer: false,
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    let reqs = requests.lock().unwrap();
    let fired_steps: Vec<usize> = reqs
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            r.messages
                .iter()
                .any(|m| m.content == crate::request::POST_EDIT_CHECK_DIRECTIVE)
        })
        .map(|(idx, _)| idx)
        .collect();
    assert_eq!(fired_steps, vec![1, 4, 7, 10]);
    drop(reqs);
    assert_eq!(state.edits, 12);
    assert_eq!(state.experiment.post_edit_fires, 4);
    assert_eq!(state.experiment.post_edit_last_edits, 10);
    assert!(!state.experiment.post_edit_pending);
    let delivered: Vec<String> = state
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Attempt { error, .. } if error.starts_with("post-edit-check-delivered") => {
                Some(error.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        delivered,
        vec![
            "post-edit-check-delivered count=1 edits=1 step=2",
            "post-edit-check-delivered count=2 edits=4 step=5",
            "post-edit-check-delivered count=3 edits=7 step=8",
            "post-edit-check-delivered count=4 edits=10 step=11",
        ]
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn post_edit_check_does_not_fire_when_edit_batch_rolls_back() {
    // 1) Tool error triggers rollback_tree + refund_batch.
    let root = run_tmp("post-edit-tool-rollback");
    std::fs::write(root.join("a.txt"), "orig\n").unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: Default::default(),
        requests: requests.clone(),
        queue: Mutex::new(VecDeque::from([
            script_resp(
                vec![
                    (
                        "w1",
                        "write",
                        serde_json::json!({"path": "a.txt", "content": "dirty\n"}),
                    ),
                    ("b1", "boom", serde_json::json!({})),
                ],
                StopReason::ToolUse,
            ),
            text_resp("done"),
        ])),
    };
    let registry = post_edit_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &NoBets,
            cfg: RunConfig {
                post_edit_check: true,
                steer: false,
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "orig\n"
    );
    assert_eq!(state.edits, 0);
    assert!(!state.experiment.post_edit_pending);
    assert_eq!(state.experiment.post_edit_fires, 0);
    assert!(requests.lock().unwrap().iter().all(|r| r
        .messages
        .iter()
        .all(|m| m.content != crate::request::POST_EDIT_CHECK_DIRECTIVE)));
    let _ = std::fs::remove_dir_all(&root);

    // 2) BetsHook::on_post_batch Aborted triggers rollback_tree + refund_batch.
    let root = run_tmp("post-edit-bets-abort");
    std::fs::write(root.join("a.txt"), "orig\n").unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let client = FakeLlm {
        order: Default::default(),
        requests: requests.clone(),
        queue: Mutex::new(VecDeque::from([
            script_resp(
                vec![(
                    "w1",
                    "write",
                    serde_json::json!({"path": "a.txt", "content": "dirty\n"}),
                )],
                StopReason::ToolUse,
            ),
            text_resp("done"),
        ])),
    };
    let registry = post_edit_registry(&root);
    let mut state = LoopState::new();
    let mut emitter = Emitter::new();
    let outcome = run(
        &mut state,
        Run {
            provider: &client,
            registry: &registry,
            agent: "agent",
            workdir: &root,
            emitter: &mut emitter,
            bets: &AbortBets,
            cfg: RunConfig {
                post_edit_check: true,
                steer: false,
                ..RunConfig::default()
            },
        },
        vec![Input::User("go".into())],
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(outcome, Outcome::Done), "got {outcome:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "orig\n"
    );
    assert_eq!(state.edits, 0);
    assert!(!state.experiment.post_edit_pending);
    assert_eq!(state.experiment.post_edit_fires, 0);
    assert!(requests.lock().unwrap().iter().all(|r| r
        .messages
        .iter()
        .all(|m| m.content != crate::request::POST_EDIT_CHECK_DIRECTIVE)));
    let _ = std::fs::remove_dir_all(&root);
}
