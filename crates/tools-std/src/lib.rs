//! The 6 built-in tools + containment. Implements [`tool_core::Tool`].
//!
//! Schemas are hand-built `serde_json` values kept inside tool-core's strict
//! subset (`required`, `type`, `additionalProperties: false`); `maxLength` and
//! other limits are declared for the model but `validate_strict` ignores them,
//! so a tool enforces a limit only where its own code checks it. Each tool
//! also parses into a typed `Deserialize` args struct with
//! `deny_unknown_fields`, so schema and parser pin the same contract.
//! (ponytail: no `schemars` dep — five `json!` literals use the already-installed
//! `serde_json`.)
//!
//! ## Threat model (operator read-this)
//!
//! The path policy covers `view`/`edit`/`write` only: root-anchored,
//! symlink-safe, secrets-denied file access. `exec` and `test` run
//! allowlisted host commands with a cleared environment (MCP stdio servers
//! deliberately inherit the parent process environment), null stdin, and a
//! bounded pipe read — but allowlisting is not isolation. Permitting
//! `cargo test`, `sh`, or any test runner hands the agent arbitrary code
//! execution on the host: a hostile command can still reach the network,
//! IPC, or sibling processes, and no output bound or timeout changes that.
//! OS-level isolation (container/namespace, no network, read-only mounts)
//! is the operator's job; this crate builds no sandbox.

mod common;
mod condense;
mod edit;
mod exec;
mod experimental;
mod mcp;
mod policy;
mod runner;
mod search;
mod test_tool;
mod view;
mod write;

pub use common::{apply_hunk, prefix_allowed};
pub use edit::{edit_tool, EditTool};
pub use exec::{exec_tool, ExecTool};
pub use experimental::{experimental_tools, ExperimentalToolsConfig};
pub use mcp::{register_mcp_stdio, McpTool};
pub use policy::{
    default_denied_globs, glob_match, resolve_under, ExecPolicy, Policy, ToolPathError,
};
pub use search::{search_tool, SearchTool};
pub use test_tool::{test_tool, TestTool};
pub use view::{view_tool, ViewTool};
pub use write::{write_tool, WriteTool};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::{
        EDIT_FILE_CAP, EDIT_REPLACE_CAP, EXEC_TIMEOUT, OUT_CAP, READ_FILE_CAP, VIEW_CAP,
    };
    use crate::runner::{run_allowed, spawn_argv, split_cmd};
    use crate::view::{view_page, view_read_cap};
    use serde_json::{json, Value};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio_util::sync::CancellationToken;
    use tool_core::{CallStatus, GrantGate, Registry, ToolCall, ToolOutcome};

    static N: AtomicUsize = AtomicUsize::new(0);

    fn tmp_root() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "tools-std-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn policy(root: &Path) -> Arc<Policy> {
        Arc::new(Policy {
            allowed_prefixes: vec![
                "true".to_string(),
                "false".to_string(),
                "echo".to_string(),
                "cargo test".to_string(),
            ],
            ..Policy::for_root(root.to_path_buf())
        })
    }

    fn reg(p: Arc<Policy>) -> Registry {
        let mut r = Registry::new(Arc::new(GrantGate::new(
            [(
                "agent".to_string(),
                vec!["view", "search", "edit", "write", "exec", "test"]
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
            )]
            .into_iter()
            .collect::<HashMap<_, _>>(),
        )));
        r.register(Arc::new(view_tool(p.clone())));
        r.register(Arc::new(search_tool(p.clone())));
        r.register(Arc::new(edit_tool(p.clone())));
        r.register(Arc::new(write_tool(p.clone())));
        r.register(Arc::new(exec_tool(p.clone())));
        r.register(Arc::new(test_tool(p)));
        r
    }

    fn call(id: &str, name: &str, args: Value) -> ToolCall {
        ToolCall {
            call_id: id.into(),
            name: name.into(),
            args,
        }
    }

    async fn run(r: &Registry, name: &str, args: Value) -> Result<ToolOutcome, String> {
        let status = r.prepare("agent", call("c1", name, args));
        let inv = match status {
            CallStatus::Dispatch(inv) => inv,
            CallStatus::Result(res) => return Err(res.content),
        };
        let tool = r.resolve(name).unwrap();
        tool.execute(inv, CancellationToken::new())
            .await
            .map_err(|e| e.to_string())
    }

    // --- containment matrix ---

    #[test]
    fn app_prefixed_paths_resolve_to_the_root_and_traversal_still_denied() {
        let root = tmp_root();
        std::fs::write(root.join("hello.txt"), "hi").unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("sub").join("x.py"), "x").unwrap();
        // `/app/...` is the workspace spelled as the task statements spell it.
        assert_eq!(
            resolve_under(&root, "/app/hello.txt", false, &[]).unwrap(),
            root.join("hello.txt")
        );
        assert_eq!(
            resolve_under(&root, "/app/sub/x.py", true, &[]).unwrap(),
            root.join("sub").join("x.py")
        );
        // Traversal out of the root is still refused, and so is any other
        // absolute path: the strip only ever removes a leading `/app/`.
        for bad in ["/app/../escape", "/etc/passwd", "/tests/test.sh"] {
            match resolve_under(&root, bad, false, &[]) {
                Err(ToolPathError::Denied(_)) => {}
                other => panic!("{bad} must be denied, got {other:?}"),
            }
        }
        // Secrets and the git substrate stay denied through the alias too.
        std::fs::write(root.join(".env"), "SECRET=1").unwrap();
        assert!(matches!(
            resolve_under(&root, "/app/.env", false, &default_denied_globs()),
            Err(ToolPathError::Denied(_))
        ));
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git").join("HEAD"), "ref").unwrap();
        assert!(matches!(
            resolve_under(&root, "/app/.git/HEAD", true, &[]),
            Err(ToolPathError::Denied(_))
        ));
        // Relative spellings are untouched.
        assert_eq!(
            resolve_under(&root, "hello.txt", false, &[]).unwrap(),
            root.join("hello.txt")
        );
    }

    #[test]
    fn git_write_denied_read_allowed() {
        let root = tmp_root();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        for rel in [".git/config", "a/.git/x", "a/.git", ".git"] {
            match resolve_under(&root, rel, true, &[]) {
                Err(ToolPathError::Denied(_)) => {}
                other => panic!("{rel} write must be denied, got {other:?}"),
            }
        }
        // Reads may traverse .git (still root-anchored + symlink-safe).
        assert!(resolve_under(&root, ".git/HEAD", false, &[]).is_ok());
    }

    #[test]
    fn git_symlink_alias_write_denied_read_allowed() {
        let root = tmp_root();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/config"), "x\n").unwrap();
        // A symlinked dir pointing at the substrate must not launder writes.
        std::os::unix::fs::symlink(root.join(".git"), root.join("evil")).unwrap();
        for rel in ["evil/config", "evil/new", "evil"] {
            match resolve_under(&root, rel, true, &[]) {
                Err(ToolPathError::Denied(_)) => {}
                other => panic!("{rel} write must be denied, got {other:?}"),
            }
        }
        // Reads through the alias stay allowed (same rule as plain `.git`).
        assert!(resolve_under(&root, "evil/config", false, &[]).is_ok());
        // A final-component link straight at a substrate file is denied too.
        std::os::unix::fs::symlink(root.join(".git/config"), root.join("head-link")).unwrap();
        match resolve_under(&root, "head-link", true, &[]) {
            Err(ToolPathError::Denied(_)) => {}
            other => panic!("head-link write must be denied, got {other:?}"),
        }
    }

    #[test]
    fn secrets_globs_cover_keys_and_cloud_dirs() {
        for (pat, hit, miss) in [
            ("**/.env", ".env", ".env.example"),
            ("**/.env", "a/.env", "a/.envx"),
            ("**/.env.*", ".env.local", ".env"),
            ("**/.env.*", "a/.env.local", "a/env.local"),
            ("**/*.pem", "k.pem", "k.pemx"),
            ("**/*.pem", "a/b/k.pem", "a/b/pem"),
            ("**/*.key", "a/tls.key", "a/key"),
            ("**/id_rsa*", "id_rsa", "x_id_rsa"),
            ("**/id_rsa*", "a/id_rsa.pub", "a/id_rsa_pub/x"),
            ("**/.npmrc", ".npmrc", "npmrc"),
            ("**/.npmrc", "a/.npmrc", "a/.npmrcx"),
            ("**/.netrc", "sub/.netrc", "sub/netrc"),
            ("**/.aws", ".aws", ".awsx"),
            ("**/.aws", "a/.aws", "a/aws"),
            ("**/.aws/**", "a/.aws/config", "a/aws/config"),
            ("**/.ssh", "a/.ssh", "a/ssh"),
            ("**/.ssh/**", ".ssh/id_rsa", ".sshx/id_rsa"),
        ] {
            assert!(glob_match(pat, hit), "{pat} must match {hit}");
            assert!(!glob_match(pat, miss), "{pat} must not match {miss}");
        }
    }

    #[test]
    fn env_template_allowed_but_local_and_keys_denied() {
        let root = tmp_root();
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        let globs = default_denied_globs();
        for rel in [
            ".env",
            ".env.local",
            "a/.env",
            "a/.env.production",
            "k.pem",
            "a/tls.key",
            "id_rsa",
            "a/id_rsa.pub",
            ".npmrc",
            "sub/.netrc",
            ".aws/config",
            "a/.aws/credentials",
            ".ssh/id_rsa",
        ] {
            for write in [true, false] {
                match resolve_under(&root, rel, write, &globs) {
                    Err(ToolPathError::Denied(_)) => {}
                    other => panic!("{rel} must be denied, got {other:?}"),
                }
            }
        }
        // Templates stay usable on both reads and writes.
        for rel in [".env.example", ".env.sample", "a/.env.template"] {
            assert!(
                resolve_under(&root, rel, false, &globs).is_ok(),
                "{rel} readable"
            );
            assert!(
                resolve_under(&root, rel, true, &globs).is_ok(),
                "{rel} writable"
            );
        }
    }

    #[test]
    fn escape_denied() {
        let root = tmp_root();
        for rel in ["../evil", "/etc/passwd", "a/../../evil"] {
            for write in [true, false] {
                assert!(
                    matches!(
                        resolve_under(&root, rel, write, &[]),
                        Err(ToolPathError::Denied(_))
                    ),
                    "{rel} must be denied"
                );
            }
        }
    }

    #[test]
    fn symlink_escape_denied() {
        let root = tmp_root();
        let outside = tmp_root();
        std::fs::write(outside.join("secret"), "x").unwrap();
        std::os::unix::fs::symlink(outside.join("secret"), root.join("link")).unwrap();
        assert!(matches!(
            resolve_under(&root, "link", true, &[]),
            Err(ToolPathError::Denied(_))
        ));
        std::os::unix::fs::symlink(&outside, root.join("dirlink")).unwrap();
        std::fs::create_dir_all(root.join("real")).unwrap();
        assert!(matches!(
            resolve_under(&root, "dirlink/secret", true, &[]),
            Err(ToolPathError::Denied(_))
        ));
    }

    #[test]
    fn missing_parent_is_recoverable_never_denial() {
        let root = tmp_root();
        match resolve_under(&root, "no/such/file.txt", true, &[]) {
            Err(ToolPathError::MissingParent(m)) => assert!(m.contains("create"), "{m}"),
            other => panic!("must be MissingParent, got {other:?}"),
        }
    }

    // --- patch ---

    #[test]
    fn hunk_exact_once() {
        assert_eq!(
            apply_hunk("a\nfoo\nb\n", "foo\n", "bar\n").unwrap(),
            "a\nbar\nb\n"
        );
    }

    #[test]
    fn hunk_whitespace_tolerant() {
        assert_eq!(
            apply_hunk("fn f() {\n    x  =  1;\n}\n", "x = 1;", "x = 2;").unwrap(),
            "fn f() {\n    x = 2;\n}\n"
        );
    }

    #[test]
    fn hunk_ambiguous_fails() {
        assert!(apply_hunk("foo\nfoo\n", "foo\n", "bar\n").is_err());
        assert!(apply_hunk("a  b\nc\na   b\n", "a b", "z").is_err());
        assert!(apply_hunk("x\n", "nope", "z").is_err());
        assert!(apply_hunk("x\n", "", "z").is_err());
    }

    #[tokio::test]
    async fn edit_roundtrip_via_registry() {
        let root = tmp_root();
        std::fs::write(root.join("f.txt"), "hello\n").unwrap();
        let r = reg(policy(&root));
        let out = run(
            &r,
            "edit",
            json!({"path": "f.txt", "search": "hello", "replace": "bye"}),
        )
        .await
        .unwrap();
        assert!(out.content.contains("patched"));
        assert_eq!(
            std::fs::read_to_string(root.join("f.txt")).unwrap(),
            "bye\n"
        );
        assert!(
            run(&r, "view", json!({"path": "f.txt"}))
                .await
                .unwrap()
                .content
                == "bye\n"
        );
    }

    #[tokio::test]
    async fn edit_cap_check_precedes_the_read() {
        // 600KB of NUL (sparse, invalid UTF-8) is over the 512KB cap AND
        // unparseable: the metadata check must fire before read_to_string
        // ever runs — the old order failed first on the UTF-8 error.
        let root = tmp_root();
        let big = root.join("big.bin");
        std::fs::File::create(&big)
            .unwrap()
            .set_len(600 * 1024)
            .unwrap();
        let r = reg(policy(&root));
        let err = run(
            &r,
            "edit",
            json!({"path": "big.bin", "search": "x", "replace": "y"}),
        )
        .await
        .unwrap_err();
        assert!(err.contains("512KB cap"), "{err}");
        assert!(!err.to_lowercase().contains("utf-8"), "{err}");
    }

    // --- write ---

    #[tokio::test]
    async fn write_creates_new_with_parents_then_overwrites() {
        let root = tmp_root();
        let r = reg(policy(&root));
        let out = run(
            &r,
            "write",
            json!({"path": "a/b/new.txt", "content": "first\n"}),
        )
        .await
        .unwrap();
        assert!(out.content.contains("wrote a/b/new.txt"), "{}", out.content);
        assert_eq!(
            std::fs::read_to_string(root.join("a/b/new.txt")).unwrap(),
            "first\n"
        );
        // Overwrite is the whole point: no search hunk, no read-modify-write.
        run(
            &r,
            "write",
            json!({"path": "a/b/new.txt", "content": "second\n"}),
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("a/b/new.txt")).unwrap(),
            "second\n"
        );
    }

    /// Stand-in for a root-owned file created inside the task container: the
    /// host-side tool cannot open it for writing but owns the directory.
    #[cfg(unix)]
    #[tokio::test]
    async fn write_and_edit_replace_a_file_they_cannot_open_for_writing() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tmp_root();
        let r = reg(policy(&root));
        for (tool, args, want) in [
            (
                "write",
                json!({"path": "out.txt", "content": "new\n"}),
                "new\n",
            ),
            (
                "edit",
                json!({"path": "out.txt", "search": "old", "replace": "fixed"}),
                "fixed\n",
            ),
        ] {
            let p = root.join("out.txt");
            let _ = std::fs::remove_file(&p);
            std::fs::write(&p, "old\n").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o444)).unwrap();
            run(&r, tool, args).await.unwrap();
            assert_eq!(std::fs::read_to_string(&p).unwrap(), want, "{tool}");
        }
    }

    #[tokio::test]
    async fn write_jail_escape_and_glob_denied() {
        let root = tmp_root();
        let outside = tmp_root();
        let r = reg(policy(&root));
        for rel in ["../evil.txt", "/etc/passwd"] {
            let err = run(&r, "write", json!({"path": rel, "content": "x"}))
                .await
                .unwrap_err();
            assert!(err.contains("denied"), "{rel}: {err}");
        }
        let err = run(&r, "write", json!({"path": ".env", "content": "SECRET=1"}))
            .await
            .unwrap_err();
        assert!(err.contains("denied"), "{err}");
        assert!(!outside.join("evil.txt").exists());
        assert!(!root.join(".env").exists());
        // A symlinked dir must not be used as a mkdir tunnel out of the root.
        std::os::unix::fs::symlink(&outside, root.join("out")).unwrap();
        let err = run(
            &r,
            "write",
            json!({"path": "out/tunneled.txt", "content": "x"}),
        )
        .await
        .unwrap_err();
        assert!(err.contains("denied"), "{err}");
        assert!(!outside.join("tunneled.txt").exists());
    }

    #[tokio::test]
    async fn write_refuses_directory() {
        let root = tmp_root();
        std::fs::create_dir_all(root.join("d")).unwrap();
        let r = reg(policy(&root));
        let err = run(&r, "write", json!({"path": "d", "content": "x"}))
            .await
            .unwrap_err();
        assert!(err.contains("directory"), "{err}");
    }

    #[tokio::test]
    async fn write_caps_enforced() {
        let root = tmp_root();
        let r = reg(policy(&root));
        let big = "x".repeat(EDIT_REPLACE_CAP + 1);
        let err = run(&r, "write", json!({"path": "big.txt", "content": big}))
            .await
            .unwrap_err();
        assert!(err.contains("256KB cap"), "{err}");
        assert!(!root.join("big.txt").exists());

        std::fs::write(root.join("huge.txt"), "y".repeat(EDIT_FILE_CAP + 1)).unwrap();
        let err = run(
            &r,
            "write",
            json!({"path": "huge.txt", "content": "small\n"}),
        )
        .await
        .unwrap_err();
        assert!(err.contains("512KB cap"), "{err}");
        assert_eq!(
            std::fs::read_to_string(root.join("huge.txt"))
                .unwrap()
                .len(),
            EDIT_FILE_CAP + 1
        );
    }

    // --- exec ---

    #[test]
    fn denied_glob_blocks_env_allows_example() {
        assert!(glob_match("**/*.env", ".env"));
        assert!(glob_match("**/*.env", "a/.env"));
        assert!(!glob_match("**/*.env", ".env.example"));
        assert!(!glob_match("**/*.env", "a/.env.example"));
        let root = tmp_root();
        let globs = default_denied_globs();
        for rel in [".env", "a/.env"] {
            match resolve_under(&root, rel, false, &globs) {
                Err(ToolPathError::Denied(_)) => {}
                other => panic!("{rel} must be denied, got {other:?}"),
            }
            match resolve_under(&root, rel, true, &globs) {
                Err(ToolPathError::Denied(_)) => {}
                other => panic!("{rel} write must be denied, got {other:?}"),
            }
        }
        assert!(resolve_under(&root, ".env.example", false, &globs).is_ok());
    }

    #[tokio::test]
    async fn git_view_allowed_write_denied_via_registry() {
        let root = tmp_root();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(root.join("f.txt"), "hello\n").unwrap();
        let r = reg(policy(&root));
        let out = run(&r, "view", json!({"path": ".git/HEAD"})).await.unwrap();
        assert!(out.content.contains("ref:"), "{}", out.content);
        let err = run(
            &r,
            "edit",
            json!({"path": ".git/HEAD", "search": "ref:", "replace": "x"}),
        )
        .await
        .unwrap_err();
        assert!(err.contains("denied"), "{err}");
    }

    #[tokio::test]
    async fn view_max_bytes_beyond_view_cap_still_truncates() {
        let root = tmp_root();
        std::fs::write(root.join("big.txt"), "a".repeat(VIEW_CAP + 100)).unwrap();
        let r = reg(policy(&root));
        let out = run(
            &r,
            "view",
            json!({"path": "big.txt", "max_bytes": 10_000_000u64}),
        )
        .await
        .unwrap();
        assert!(out.truncated);
        assert!(out.content.chars().count() <= OUT_CAP);
        // Honesty bound: max_bytes narrows the read, never widens it.
        assert_eq!(view_read_cap(None), VIEW_CAP);
        assert_eq!(view_read_cap(Some(u64::MAX)), VIEW_CAP);
        assert_eq!(view_read_cap(Some(VIEW_CAP as u64 + 1)), VIEW_CAP);
        assert_eq!(view_read_cap(Some(42)), 42);
    }

    #[tokio::test]
    async fn view_no_offset_path_unchanged() {
        let root = tmp_root();
        std::fs::write(root.join("f.txt"), "alpha\nbeta\n").unwrap();
        std::fs::write(root.join("big.txt"), "a".repeat(VIEW_CAP + 100)).unwrap();
        let r = reg(policy(&root));
        // Small file: exact bytes, no notice, not truncated.
        let whole = run(&r, "view", json!({"path": "f.txt"})).await.unwrap();
        assert_eq!(whole.content, "alpha\nbeta\n");
        assert!(!whole.truncated);
        // max_bytes is still a pure byte narrowing.
        let capped = run(&r, "view", json!({"path": "f.txt", "max_bytes": 3}))
            .await
            .unwrap();
        assert_eq!(capped.content, "alp");
        assert!(capped.truncated);
        // Over-cap file: first OUT_CAP chars, still no notice.
        let big = run(&r, "view", json!({"path": "big.txt"})).await.unwrap();
        assert_eq!(big.content, "a".repeat(OUT_CAP));
        assert!(big.truncated);
    }

    #[tokio::test]
    async fn view_refuses_file_over_read_cap() {
        let root = tmp_root();
        // Sparse fixture: the metadata length is what is checked, so no 64MB
        // of bytes are ever written.
        let f = std::fs::File::create(root.join("huge.bin")).unwrap();
        f.set_len(READ_FILE_CAP + 1).unwrap();
        let r = reg(policy(&root));
        let err = run(&r, "view", json!({"path": "huge.bin"}))
            .await
            .unwrap_err();
        assert!(
            err.contains("over the 64MB read cap") && err.contains("trim or split"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn view_offset_pages_and_names_next_offset() {
        let root = tmp_root();
        let text: String = (1..=100).map(|i| format!("line {i:03}\n")).collect();
        std::fs::write(root.join("f.txt"), &text).unwrap();
        let many: String = (1..=4000).map(|i| format!("line {i:04}\n")).collect();
        std::fs::write(root.join("many.txt"), &many).unwrap();
        let r = reg(policy(&root));
        // max_bytes 40 = four 9-byte lines; the fifth does not fit.
        let p1 = run(
            &r,
            "view",
            json!({"path": "f.txt", "offset": 1, "max_bytes": 40}),
        )
        .await
        .unwrap();
        assert_eq!(
            p1.content,
            "line 001\nline 002\nline 003\nline 004\n[Showing lines 1-4 of 100. Use offset=5 to continue.]"
        );
        assert!(p1.truncated);
        // The named offset resumes exactly where the previous page stopped.
        let p2 = run(
            &r,
            "view",
            json!({"path": "f.txt", "offset": 5, "max_bytes": 40}),
        )
        .await
        .unwrap();
        assert_eq!(
            p2.content,
            "line 005\nline 006\nline 007\nline 008\n[Showing lines 5-8 of 100. Use offset=9 to continue.]"
        );
        // OUT_CAP chars is the other half of the page bound (no max_bytes):
        // 31999 chars = 3200 nine-char rows plus separators, and the notice
        // counts from there.
        let many_page = run(&r, "view", json!({"path": "many.txt", "offset": 1}))
            .await
            .unwrap();
        assert!(
            many_page
                .content
                .contains("[Showing lines 1-3200 of 4000. Use offset=3201 to continue.]"),
            "{}",
            &many_page.content[many_page.content.len().saturating_sub(120)..]
        );
        assert!(many_page.content.chars().count() <= OUT_CAP + 80);
        // Tail page: everything from the offset fits, no notice.
        let tail = run(&r, "view", json!({"path": "f.txt", "offset": 99}))
            .await
            .unwrap();
        assert_eq!(tail.content, "line 099\nline 100");
        assert!(!tail.truncated);
        // Out-of-range offset fails loudly and names the line count.
        let err = run(&r, "view", json!({"path": "f.txt", "offset": 101}))
            .await
            .unwrap_err();
        assert!(err.contains("beyond end of file"), "{err}");
        // Optional with a default: absent dispatches (checked above), and the
        // argument is never coerced from a string.
        assert!(run(&r, "view", json!({"path": "f.txt", "offset": "5"}))
            .await
            .is_err());
        assert!(run(&r, "view", json!({"path": "f.txt", "offset": -1}))
            .await
            .is_err());
    }

    #[test]
    fn view_page_cut_first_line_flags_truncation() {
        let long = "x".repeat(VIEW_CAP);
        let all = vec![long.as_str(), "b"];
        let (content, truncated) = view_page(&all, 1, VIEW_CAP).unwrap();
        assert!(content.starts_with(&"x".repeat(OUT_CAP)), "{content}");
        assert!(
            content.contains("exceeds the read cap and was truncated. Use offset=2 to continue."),
            "{content}"
        );
        assert!(truncated);
    }

    #[test]
    fn prefix_boundary() {
        let p = ["cargo test".to_string()];
        assert!(prefix_allowed(&p, "cargo test"));
        assert!(prefix_allowed(&p, "cargo test foo"));
        assert!(!prefix_allowed(&p, "cargo test-evil"));
        assert!(!prefix_allowed(&p, "cargo testx"));
        assert!(!prefix_allowed(&p, ""));
        assert!(!prefix_allowed(&[" ".to_string()], "cargo test"));
    }

    #[tokio::test]
    async fn exec_deny_unlisted() {
        let root = tmp_root();
        let r = reg(policy(&root));
        let err = run(&r, "exec", json!({"cmd": "rm -rf /"}))
            .await
            .unwrap_err();
        assert!(err.contains("denied"), "{err}");
        let err = run(&r, "exec", json!({"cmd": "cargo test-evil"}))
            .await
            .unwrap_err();
        assert!(err.contains("denied"), "{err}");
    }

    #[tokio::test]
    async fn exec_no_shell_proof() {
        // Under a shell `echo hello; echo PWNED error` prints two lines; with
        // argv exec the `;` is a literal argument to echo. The `error` word
        // keeps the echoed line in the condensed tool output.
        let root = tmp_root();
        let r = reg(policy(&root));
        let out = run(&r, "exec", json!({"cmd": "echo hello; echo PWNED error"}))
            .await
            .unwrap();
        assert_eq!(out.content.trim_end(), "hello; echo PWNED error");
    }

    #[tokio::test]
    async fn exec_over_cap_output_marks_truncated() {
        // Raw stdout above OUT_CAP chars: cap_chars really cuts bytes, so the
        // outcome must flag it (agent-loop renders the `[truncated]` marker).
        let root = tmp_root();
        let mut pol = (*policy(&root)).clone();
        pol.allowed_prefixes.push("cat".to_string());
        let r = reg(Arc::new(pol));
        let line = format!("error: {} x\n", "a".repeat(120));
        std::fs::write(root.join("big.txt"), line.repeat(300)).unwrap();
        let out = run(&r, "exec", json!({"cmd": "cat big.txt"}))
            .await
            .unwrap();
        assert!(out.truncated, "cap-cut exec must be flagged");
        assert_eq!(out.content.chars().count(), OUT_CAP);
    }

    #[tokio::test]
    async fn exec_raw_output_under_cap_not_truncated() {
        // Output within the cap remains intact, even with many error lines.
        let root = tmp_root();
        let mut pol = (*policy(&root)).clone();
        pol.allowed_prefixes.push("cat".to_string());
        let r = reg(Arc::new(pol));
        let line = format!("error: {}\n", "a".repeat(48));
        std::fs::write(root.join("many.txt"), line.repeat(100)).unwrap();
        let out = run(&r, "exec", json!({"cmd": "cat many.txt"}))
            .await
            .unwrap();
        assert!(out.content.lines().count() == 100, "{}", out.content);
        assert!(!out.truncated, "output below cap is not truncated");
    }

    #[tokio::test]
    async fn exec_timeout_kills_child() {
        // Child would touch the marker at t=1s; the 100ms timeout must kill
        // it first (kill_on_drop) or the timed-out exec keeps mutating root.
        let root = tmp_root();
        let pol = Policy {
            allowed_prefixes: vec!["sh".to_string()],
            ..Policy::for_root(root.clone())
        };
        let err = run_allowed(
            &pol,
            "sh -c 'sleep 1; touch late-marker'",
            Duration::from_millis(100),
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("timeout"), "{err}");
        std::thread::sleep(Duration::from_millis(1100));
        assert!(
            !root.join("late-marker").exists(),
            "child survived the timeout"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn exec_children_run_niced() {
        // Batch courtesy: agent-spawned host children take nice 19 at
        // spawn (and descendants inherit), measured via the child's own
        // view of its niceness.
        let root = tmp_root();
        let pol = Policy {
            allowed_prefixes: vec!["python3".to_string()],
            ..Policy::for_root(root.clone())
        };
        let (ok, out, _) = run_allowed(
            &pol,
            "python3 -c \"import os; print(os.nice(0))\"",
            EXEC_TIMEOUT,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(ok, "{out}");
        assert!(out.contains("19"), "child runs niced: {out}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[tokio::test]
    async fn exec_timeout_kills_grandchild() {
        // Middle `sh` backgrounds a grandchild `sh` and waits: killing only
        // the direct child would orphan the grandchild, which touches the
        // marker a second later. The process-group kill must take both.
        let root = tmp_root();
        let pol = Policy {
            allowed_prefixes: vec!["sh".to_string()],
            ..Policy::for_root(root.clone())
        };
        let err = run_allowed(
            &pol,
            "sh -c 'sh -c \"sleep 1; touch grandchild-marker\" & wait'",
            Duration::from_millis(200),
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("timeout"), "{err}");
        std::thread::sleep(Duration::from_millis(1500));
        assert!(
            !root.join("grandchild-marker").exists(),
            "grandchild survived the timeout"
        );
    }

    #[tokio::test]
    async fn exec_cancel_kills_group_promptly() {
        let root = tmp_root();
        let pol = Policy {
            allowed_prefixes: vec!["sh".to_string()],
            ..Policy::for_root(root.clone())
        };
        let cancel = CancellationToken::new();
        let killer = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            killer.cancel();
        });
        let start = std::time::Instant::now();
        let err = run_allowed(
            &pol,
            "sh -c 'sh -c \"sleep 1; touch cancel-marker\" & wait'",
            Duration::from_secs(60),
            &cancel,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("cancel"), "{err}");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "cancel must return promptly"
        );
        std::thread::sleep(Duration::from_millis(1500));
        assert!(
            !root.join("cancel-marker").exists(),
            "grandchild survived the cancel"
        );
    }

    #[tokio::test]
    async fn exec_output_flood_stays_bounded() {
        // 20MB of NUL bytes: retained pipes stay at 128KB per stream while
        // the verdict, condensing, and outer cap behave as before.
        let root = tmp_root();
        let pol = Policy {
            allowed_prefixes: vec!["head".to_string(), "cat".to_string()],
            ..Policy::for_root(root.clone())
        };
        let start = std::time::Instant::now();
        let (ok, content, truncated) = run_allowed(
            &pol,
            "head -c 20000000 /dev/zero",
            Duration::from_secs(60),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(ok);
        assert!(truncated, "a 20MB flood must flag truncation");
        assert!(content.chars().count() <= OUT_CAP);
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "flood must return promptly"
        );
        // Null stdin: `cat` with no args sees EOF and exits at once instead
        // of blocking on an inherited terminal.
        let (ok, _, truncated) = run_allowed(
            &pol,
            "cat",
            Duration::from_secs(10),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(ok);
        assert!(!truncated);
    }

    #[tokio::test]
    async fn exec_rejects_whole_token_shell_operators() {
        // A heredoc under null stdin is a silent exit-0 no-op: whole-token
        // shell operators fail before the allowlist with the file fix.
        let root = tmp_root();
        let pol = Policy {
            allowed_prefixes: vec!["python3".to_string(), "echo".to_string()],
            ..Policy::for_root(root.clone())
        };
        for cmd in [
            "python3 - <<'EOF'\nprint(1)\nEOF",
            "python3 - <<EOF",
            "echo hi | cat",
            "echo hi > out.txt",
            "echo a && echo b",
            "true ; true",
            "cat < in.txt",
            "echo hi >> out.txt",
            "cat <<< x",
            "echo a & echo b",
            "echo hi 2> err.txt",
            "echo hi 1> out.txt",
            "echo hi 2>&1",
            "echo hi 1>&2",
            "echo hi &> all.txt",
            "python3 gen.py >result.json",
            "python3 gen.py 2>>err.log",
            "cat <in.txt",
            "python3 script.py <input.json",
        ] {
            let err = run_allowed(&pol, cmd, EXEC_TIMEOUT, &CancellationToken::new())
                .await
                .unwrap_err();
            let msg = err.to_string();
            assert!(
                msg.contains("no shell") && msg.contains("write the script to a file"),
                "{cmd:?}: {msg}"
            );
        }
        // Guard runs BEFORE the allowlist: a shell-op command that is NOT
        // allowlisted gets the teaching error, never "not allowlisted".
        let mut strict = pol;
        strict.allowed_prefixes = vec!["python3".to_string()];
        let err = run_allowed(
            &strict,
            "cat x | wc",
            EXEC_TIMEOUT,
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("no shell") && !msg.contains("allowlisted"),
            "teaching error wins over the allowlist denial: {msg}"
        );
    }

    #[tokio::test]
    async fn exec_quoted_metacharacters_still_run() {
        // Metacharacters INSIDE one quoted argument are legal argv: only
        // whole tokens are rejected by the shell-op guard.
        let root = tmp_root();
        let pol = Policy {
            allowed_prefixes: vec!["python3".to_string(), "sh".to_string()],
            ..Policy::for_root(root.clone())
        };
        let (ok, out, _) = run_allowed(
            &pol,
            "python3 -c \"import os; print('semi in quotes')\"",
            EXEC_TIMEOUT,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(ok, "{out}");
        assert!(out.contains("semi in quotes"), "{out}");
        let (ok, out, _) = run_allowed(
            &pol,
            "sh -c 'true | true; true'",
            EXEC_TIMEOUT,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(ok, "{out}");
    }

    #[tokio::test]
    async fn exec_plain_allowlisted_command_still_runs() {
        // Regression: the shell-op guard must not disturb ordinary
        // allowlisted commands.
        let root = tmp_root();
        let pol = Policy {
            allowed_prefixes: vec!["echo".to_string()],
            ..Policy::for_root(root.clone())
        };
        let (ok, out, _) = run_allowed(
            &pol,
            "echo plain-ok",
            EXEC_TIMEOUT,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(ok, "{out}");
        assert!(out.contains("plain-ok"), "{out}");
    }

    #[tokio::test]
    async fn exec_wrap_check_sees_unwrapped_spawn_runs_wrapped() {
        // The shell-op guard and the allowlist check see the UNWRAPPED argv:
        // `echo hi` passes the `echo` prefix, then spawn runs the WRAPPED
        // argv (a missing binary fails at spawn — never an allowlist
        // denial; a wrap leaked into the check would say "not allowlisted").
        let root = tmp_root();
        let pol = Policy {
            allowed_prefixes: vec!["echo".to_string()],
            exec_wrap: Some(vec!["/nonexistent-rof-wrap/bin".to_string()]),
            ..Policy::for_root(root.clone())
        };
        let err = run_allowed(&pol, "echo hi", EXEC_TIMEOUT, &CancellationToken::new())
            .await
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            !msg.contains("not allowlisted") && !msg.contains("no shell"),
            "check saw the unwrapped argv, spawn ran the wrap: {msg}"
        );
        // The wrap does not launder a non-allowlisted command: the denial
        // message still names the UNWRAPPED argv.
        let err = run_allowed(&pol, "rm -rf /", EXEC_TIMEOUT, &CancellationToken::new())
            .await
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("command not allowlisted: rm -rf /")
                && !msg.contains("/nonexistent-rof-wrap/bin"),
            "canonical join sees the unwrapped argv: {msg}"
        );
        // The final spawn argv is the wrapped one (pure helper, no docker).
        assert_eq!(
            spawn_argv(&pol, &["echo".to_string(), "hi".to_string()]),
            vec![
                "/nonexistent-rof-wrap/bin".to_string(),
                "echo".to_string(),
                "hi".to_string()
            ]
        );
        // None is zero behavior change.
        let mut plain = pol.clone();
        plain.exec_wrap = None;
        assert_eq!(
            spawn_argv(&plain, &["echo".to_string(), "hi".to_string()]),
            vec!["echo".to_string(), "hi".to_string()]
        );
    }

    #[tokio::test]
    async fn exec_policy_any_skips_the_allowlist_and_nothing_else() {
        // In-container eval owns a real process boundary (every exec is
        // wrapped through the task container), so `Any` must let a command
        // run that the strict list denies.
        let root = tmp_root();
        let strict = (*policy(&root)).clone();
        let err = run(
            &reg(Arc::new(strict.clone())),
            "exec",
            json!({"cmd": "ls ."}),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("not allowlisted"), "{err}");

        let mut any = strict.clone();
        any.allow_any_cmd = true;
        let out = run(&reg(Arc::new(any.clone())), "exec", json!({"cmd": "ls ."}))
            .await
            .unwrap();
        assert!(out.success, "any-cmd runs ls: {}", out.content);

        // The shell-op guard is a correctness teaching error, not an
        // allowlist rule: it still fires under `Any`.
        let err = run(&reg(Arc::new(any)), "exec", json!({"cmd": "ls | wc -l"}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("no shell"), "{}", err);
    }

    #[tokio::test]
    async fn exec_env_hides_provider_key_forwards_pass_env() {
        std::env::set_var("TOOLS_STD_TEST_PING", "pong");
        std::env::set_var("OPENAI_API_KEY", "secret-should-not-leak");
        let root = tmp_root();
        let mut pol = (*policy(&root)).clone();
        pol.allowed_prefixes.push("printenv".to_string());
        pol.pass_env = vec![
            "TOOLS_STD_TEST_PING".to_string(),
            "OPENAI_API_KEY".to_string(),
        ];
        let r = reg(Arc::new(pol));
        let out = run(&r, "exec", json!({"cmd": "printenv TOOLS_STD_TEST_PING"}))
            .await
            .unwrap();
        assert!(out.content.contains("pong"), "{}", out.content);
        // Listed in pass_env but key-shaped: still withheld, exit nonzero.
        let out = run(&r, "exec", json!({"cmd": "printenv OPENAI_API_KEY"}))
            .await
            .unwrap();
        assert!(!out.success);
        assert!(
            !out.content.contains("secret-should-not-leak"),
            "{}",
            out.content
        );
        std::env::remove_var("TOOLS_STD_TEST_PING");
        std::env::remove_var("OPENAI_API_KEY");
    }

    #[tokio::test]
    async fn exec_inherit_env_forwards_container_vars_and_withholds_keys() {
        std::env::set_var("TOOLS_STD_TEST_INHERIT", "yes");
        std::env::set_var("TOOLS_STD_TEST_API_KEY", "secret-a");
        std::env::set_var("TOOLS_STD_TEST_CUSTOM_KEY", "secret-b");
        let root = tmp_root();
        let mut pol = (*policy(&root)).clone();
        pol.allowed_prefixes.push("printenv".to_string());
        let strict_r = reg(Arc::new(pol.clone()));
        let missing = run(
            &strict_r,
            "exec",
            json!({"cmd": "printenv TOOLS_STD_TEST_INHERIT"}),
        )
        .await
        .unwrap();
        assert!(
            !missing.success,
            "inherit_env=false keeps cleared environment"
        );

        pol.inherit_env = true;
        pol.redacted_env = vec!["TOOLS_STD_TEST_CUSTOM_KEY".to_string()];
        let r = reg(Arc::new(pol));
        let ok = run(
            &r,
            "exec",
            json!({"cmd": "printenv TOOLS_STD_TEST_INHERIT"}),
        )
        .await
        .unwrap();
        assert!(ok.success && ok.content.contains("yes"), "{}", ok.content);
        for secret in ["TOOLS_STD_TEST_API_KEY", "TOOLS_STD_TEST_CUSTOM_KEY"] {
            let denied = run(&r, "exec", json!({"cmd": format!("printenv {secret}")}))
                .await
                .unwrap();
            assert!(!denied.success, "{secret} must remain withheld");
            assert!(
                !denied.content.contains("secret-"),
                "{secret} leaked: {}",
                denied.content
            );
        }
        std::env::remove_var("TOOLS_STD_TEST_INHERIT");
        std::env::remove_var("TOOLS_STD_TEST_API_KEY");
        std::env::remove_var("TOOLS_STD_TEST_CUSTOM_KEY");
    }

    #[tokio::test]
    async fn exec_respects_policy_exec_timeout() {
        let root = tmp_root();
        let pol = Policy {
            allow_any_cmd: true,
            exec_timeout: Duration::from_millis(100),
            ..Policy::for_root(root)
        };
        let err = run(&reg(Arc::new(pol)), "exec", json!({"cmd": "sleep 2"}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("timeout"), "{err}");
    }

    #[test]
    fn split_cmd_honors_quotes() {
        assert_eq!(split_cmd("ls -la"), vec!["ls", "-la"]);
        assert_eq!(
            split_cmd("python3 -c \"print(open('f').read())\""),
            vec!["python3", "-c", "print(open('f').read())"]
        );
        assert_eq!(split_cmd("echo 'a b' c"), vec!["echo", "a b", "c"]);
        assert!(split_cmd("").is_empty());
        // POSIX: inside double quotes a backslash is literal unless it
        // escapes one of $ ` " \ (grep "a\|b" lost its alternation).
        assert_eq!(
            split_cmd(r#"grep "a\|b\.c" f"#),
            vec!["grep", r"a\|b\.c", "f"]
        );
        assert_eq!(split_cmd(r#"echo "a\"b\\c""#), vec!["echo", r#"a"b\c"#]);
    }

    #[tokio::test]
    async fn exec_reports_nonzero_exit_when_output_is_empty() {
        // `grep` with no match and `which missing` print nothing: without
        // the status the model cannot tell "no match" from an empty success.
        let root = tmp_root();
        let r = reg(policy(&root));
        let out = run(&r, "exec", json!({"cmd": "false"})).await.unwrap();
        assert_eq!(out.content, "[exit 1]");
        let ok = run(&r, "exec", json!({"cmd": "true"})).await.unwrap();
        assert_eq!(ok.content, "");
    }

    fn head_tail_any(root: &Path) -> Arc<Policy> {
        let mut p = (*policy(root)).clone();
        p.allow_any_cmd = true;
        p.head_tail_output = true;
        Arc::new(p)
    }

    #[tokio::test]
    async fn head_tail_output_puts_status_first_and_keeps_the_tail() {
        let root = tmp_root();
        let r = reg(head_tail_any(&root));
        let cmd = r#"python3 -c "import sys; print('H'*35000); print('END'); sys.exit(3)""#;
        let out = run(&r, "exec", json!({ "cmd": cmd })).await.unwrap();
        assert!(
            out.content.starts_with("[exit 3]\nHHH"),
            "{}",
            &out.content[..40]
        );
        assert!(out.content.contains("...[omitted]..."));
        assert!(out.content.trim_end().ends_with("END"), "tail kept");
        assert!(out.content.chars().count() <= OUT_CAP && out.truncated);
        // Legacy shape is unchanged: head kept, marker lost past the cut.
        let legacy = run(&reg(policy(&root)), "exec", json!({ "cmd": "false" }))
            .await
            .unwrap();
        assert_eq!(legacy.content, "[exit 1]");
    }

    #[tokio::test]
    async fn head_tail_output_returns_partial_output_on_timeout() {
        let root = tmp_root();
        let p = head_tail_any(&root);
        let cmd = r#"python3 -c "import time; print('early', flush=True); time.sleep(30)""#;
        let err = crate::runner::run_allowed_raw(
            &p,
            cmd,
            std::time::Duration::from_secs(1),
            &CancellationToken::new(),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("timeout after 1s; partial output:\nearly"),
            "{err}"
        );
    }

    #[test]
    fn exec_and_test_descriptions_follow_the_policy() {
        use tool_core::Tool;
        let root = tmp_root();
        let strict = policy(&root);
        let any = head_tail_any(&root);
        assert!(exec_tool(strict.clone())
            .definition()
            .description
            .contains("allowlisted"));
        assert!(test_tool(strict)
            .definition()
            .description
            .contains("allowlisted"));
        let e = exec_tool(any.clone()).definition().description;
        let t = test_tool(any).definition().description;
        assert!(e.starts_with("run one command, parsed") && !e.contains("allowlisted"));
        assert!(t.starts_with("run a check, parsed") && !t.contains("allowlisted"));
    }

    #[test]
    fn describe_returns_false_keeps_baseline_descriptions_byte_identical() {
        use tool_core::Tool;
        let root = tmp_root();
        let base_exec_strict = "run one allowlisted command, parsed into argv without a shell. Pipes, redirection and command chaining do not work; stdin is closed. Quote arguments containing spaces. For scripts, write a file under the tool root, then execute it.";
        let base_exec_any = "run one command, parsed into argv without a shell. Pipes, redirection and command chaining do not work; stdin is closed. Quote arguments containing spaces. For scripts, write a file under the tool root, then execute it.";
        let base_test_strict = "run an allowlisted check, parsed into argv without a shell. Pipes, redirection and command chaining do not work; stdin is closed. Quote arguments containing spaces. Report a PASS/FAIL verdict.";
        let base_test_any = "run a check, parsed into argv without a shell. Pipes, redirection and command chaining do not work; stdin is closed. Quote arguments containing spaces. Report a PASS/FAIL verdict.";
        let base_view =
            "read a file under the tool root, byte-capped; optional 1-indexed offset pages by line";
        let base_search = "literal substring search over files under the tool root";

        let strict = policy(&root);
        assert!(!strict.describe_returns);
        assert_eq!(
            exec_tool(strict.clone()).definition().description,
            base_exec_strict
        );
        assert_eq!(
            test_tool(strict.clone()).definition().description,
            base_test_strict
        );
        assert_eq!(
            view_tool(strict.clone()).definition().description,
            base_view
        );
        assert_eq!(search_tool(strict).definition().description, base_search);

        let any_ht = head_tail_any(&root);
        assert!(!any_ht.describe_returns);
        assert_eq!(
            exec_tool(any_ht.clone()).definition().description,
            base_exec_any
        );
        assert_eq!(
            test_tool(any_ht.clone()).definition().description,
            base_test_any
        );
        assert_eq!(
            view_tool(any_ht.clone()).definition().description,
            base_view
        );
        assert_eq!(search_tool(any_ht).definition().description, base_search);
    }

    #[test]
    fn describe_returns_true_appends_exact_return_shapes() {
        use tool_core::Tool;
        let root = tmp_root();
        let exec_legacy_clause = " Returns stdout, plus stderr under a [stderr] header when non-empty. Non-zero exit appends [exit N] (or [killed by signal]) and still returns command output. Output over 32k chars is cut and ends with [truncated] — never assume truncated output passed.";
        let exec_ht_clause = " Returns stdout, plus stderr under a [stderr] header when non-empty. Non-zero exit starts with [exit N] (or [killed by signal]) and still returns command output; timeouts return partial output. Output over 32k chars keeps head and tail with an omission marker and ends with [truncated] — never assume truncated output passed.";
        let test_clause = " Returns 'PASS: <cmd>' or 'FAIL: <cmd>' followed by condensed stdout/stderr; output over 32k chars ends with [truncated] — never assume truncated output passed.";
        let view_clause = " Returns file text capped at 32k chars; oversized reads end with [truncated] (or a [Showing lines X-Y of N. Use offset=Z to continue.] notice when offset is set).";
        let search_clause = " Returns 'path:line: text' matches (default up to 50, max 200); skipped >64MB files append a count note; output over 32k chars ends with [truncated].";

        let strict_legacy = Arc::new(Policy {
            describe_returns: true,
            ..Policy::for_root(root.clone())
        });
        assert_eq!(
            exec_tool(strict_legacy.clone()).definition().description,
            format!("run one allowlisted command, parsed into argv without a shell. Pipes, redirection and command chaining do not work; stdin is closed. Quote arguments containing spaces. For scripts, write a file under the tool root, then execute it.{exec_legacy_clause}")
        );
        assert_eq!(
            test_tool(strict_legacy.clone()).definition().description,
            format!("run an allowlisted check, parsed into argv without a shell. Pipes, redirection and command chaining do not work; stdin is closed. Quote arguments containing spaces. Report a PASS/FAIL verdict.{test_clause}")
        );
        assert_eq!(
            view_tool(strict_legacy.clone()).definition().description,
            format!("read a file under the tool root, byte-capped; optional 1-indexed offset pages by line{view_clause}")
        );
        assert_eq!(
            search_tool(strict_legacy).definition().description,
            format!("literal substring search over files under the tool root{search_clause}")
        );

        let any_ht = Arc::new(Policy {
            allow_any_cmd: true,
            head_tail_output: true,
            describe_returns: true,
            ..Policy::for_root(root)
        });
        assert_eq!(
            exec_tool(any_ht.clone()).definition().description,
            format!("run one command, parsed into argv without a shell. Pipes, redirection and command chaining do not work; stdin is closed. Quote arguments containing spaces. For scripts, write a file under the tool root, then execute it.{exec_ht_clause}")
        );
        assert_eq!(
            test_tool(any_ht).definition().description,
            format!("run a check, parsed into argv without a shell. Pipes, redirection and command chaining do not work; stdin is closed. Quote arguments containing spaces. Report a PASS/FAIL verdict.{test_clause}")
        );
    }

    // --- test tool verdict ---

    #[tokio::test]
    async fn test_verdict_shape() {
        let root = tmp_root();
        let r = reg(policy(&root));
        let pass = run(&r, "test", json!({"cmd": "true"})).await.unwrap();
        assert!(pass.content.starts_with("PASS: true"), "{}", pass.content);
        assert!(pass.success);
        let fail = run(&r, "test", json!({"cmd": "false"})).await.unwrap();
        assert!(fail.content.starts_with("FAIL: false"), "{}", fail.content);
        assert!(!fail.success);
    }

    #[tokio::test]
    async fn exec_and_test_exit_status_shapes() {
        // Exit status propagates into `ToolOutcome.success`: zero exit is
        // success, nonzero exit is still an Ok outcome with success false.
        let root = tmp_root();
        let r = reg(policy(&root));
        let ok = run(&r, "exec", json!({"cmd": "true"})).await.unwrap();
        assert!(ok.success);
        assert!(!ok.truncated);
        let err_exit = run(&r, "exec", json!({"cmd": "false"})).await.unwrap();
        assert!(!err_exit.success);
        assert!(!err_exit.truncated);
    }

    #[tokio::test]
    async fn test_noisy_output_condensed_verdict_still_pass() {
        // Early PASS marker + noise storm: the marker survives condensing,
        // filler does not, the verdict (exit status, decided on raw output)
        // stays PASS, and the evidence stays within the output bound.
        let root = tmp_root();
        let mut noisy = String::from("test result: ok. 1 passed; 0 failed\n");
        for i in 0..20_000 {
            noisy.push_str(&format!("Compiling noise v0.1.0\nfiller line {i}\n"));
        }
        assert!(noisy.len() > OUT_CAP);
        std::fs::write(root.join("noisy.txt"), &noisy).unwrap();
        let pol = Arc::new(Policy {
            allowed_prefixes: vec!["cat".to_string()],
            ..Policy::for_root(root.clone())
        });
        let out = run(&reg(pol), "test", json!({"cmd": "cat noisy.txt"}))
            .await
            .unwrap();
        assert!(
            out.content.starts_with("PASS: cat noisy.txt"),
            "{}",
            out.content
        );
        assert!(
            out.content.contains("test result: ok. 1 passed; 0 failed"),
            "{}",
            out.content
        );
        assert!(!out.content.contains("filler line"), "{}", out.content);
        assert!(
            out.content.chars().count() <= OUT_CAP,
            "{}",
            out.content.chars().count()
        );
    }

    // --- search ---

    #[tokio::test]
    async fn search_finds_lines_skips_git() {
        let root = tmp_root();
        std::fs::write(root.join("a.txt"), "needle here\nplain\n").unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/needle.txt"), "needle hidden\n").unwrap();
        let r = reg(policy(&root));
        let out = run(&r, "search", json!({"pattern": "needle"}))
            .await
            .unwrap();
        assert!(out.content.contains("a.txt:1:"), "{}", out.content);
        assert!(!out.content.contains(".git"), "{}", out.content);
    }

    #[tokio::test]
    async fn search_single_file_not_starved_by_sibling_limit() {
        let root = tmp_root();
        // a.txt sorts first and alone exceeds the limit, so a sibling scan
        // would cut z.txt's lines; the direct file search must still find them.
        std::fs::write(root.join("a.txt"), "needle sibling\n".repeat(60)).unwrap();
        std::fs::write(root.join("z.txt"), "needle target\n").unwrap();
        let r = reg(policy(&root));
        let out = run(&r, "search", json!({"path": "z.txt", "pattern": "needle"}))
            .await
            .unwrap();
        assert!(
            out.content.contains("z.txt:1: needle target"),
            "{}",
            out.content
        );
        assert!(!out.content.contains("a.txt"), "{}", out.content);
    }

    #[tokio::test]
    async fn search_skips_oversized_files_with_note() {
        let root = tmp_root();
        std::fs::write(root.join("a.txt"), "needle here\n").unwrap();
        // Sparse fixture over the read cap (metadata length, no real bytes).
        let f = std::fs::File::create(root.join("big.bin")).unwrap();
        f.set_len(READ_FILE_CAP + 1).unwrap();
        let r = reg(policy(&root));
        let out = run(&r, "search", json!({"pattern": "needle"}))
            .await
            .unwrap();
        assert!(out.content.contains("a.txt:1:"), "{}", out.content);
        assert!(
            out.content.contains("[1 file(s) over 64MB skipped]"),
            "{}",
            out.content
        );
    }

    // --- schema strictness incl no-coercion ---

    #[test]
    fn schemas_strict_no_coercion() {
        let root = tmp_root();
        let r = reg(policy(&root));
        for (name, valid) in [
            ("view", json!({"path": "f"})),
            ("search", json!({"pattern": "x"})),
            ("edit", json!({"path": "f", "search": "a", "replace": "b"})),
            ("write", json!({"path": "f", "content": "b"})),
            ("exec", json!({"cmd": "true"})),
            ("test", json!({"cmd": "true"})),
        ] {
            assert!(
                matches!(
                    r.prepare("agent", call("v", name, valid)),
                    CallStatus::Dispatch(_)
                ),
                "{name} valid args must dispatch"
            );
        }
        // Extra property rejected on every tool.
        for name in ["view", "search", "edit", "write", "exec", "test"] {
            let args = match name {
                "view" => json!({"path": "f", "zzz": 1}),
                "search" => json!({"pattern": "x", "zzz": 1}),
                "edit" => json!({"path": "f", "search": "a", "replace": "b", "zzz": 1}),
                "write" => json!({"path": "f", "content": "b", "zzz": 1}),
                _ => json!({"cmd": "true", "zzz": 1}),
            };
            match r.prepare("agent", call("x", name, args)) {
                CallStatus::Result(res) => assert!(res.is_error, "{name} extra prop"),
                CallStatus::Dispatch(_) => panic!("{name} must reject extra property"),
            }
        }
        // No coercion: string "42" is not an integer; missing required fails.
        match r.prepare(
            "agent",
            call("n", "view", json!({"path": "f", "max_bytes": "42"})),
        ) {
            CallStatus::Result(res) => assert!(res.is_error),
            CallStatus::Dispatch(_) => panic!("view must reject string-for-integer"),
        }
        match r.prepare("agent", call("m", "view", json!({}))) {
            CallStatus::Result(res) => assert!(res.is_error),
            CallStatus::Dispatch(_) => panic!("view must reject missing required"),
        }
        match r.prepare("agent", call("w", "exec", json!({"cmd": 42}))) {
            CallStatus::Result(res) => assert!(res.is_error),
            CallStatus::Dispatch(_) => panic!("exec must reject wrong type"),
        }
    }

    #[test]
    fn definitions_pinned() {
        let root = tmp_root();
        let r = reg(policy(&root));
        let defs: Vec<String> = r.definitions().iter().map(|d| d.name.clone()).collect();
        assert_eq!(
            defs,
            vec!["edit", "exec", "search", "test", "view", "write"]
        );
        for d in r.definitions() {
            assert_eq!(
                d.schema.get("additionalProperties"),
                Some(&Value::Bool(false)),
                "{} must be closed",
                d.name
            );
            assert!(
                d.schema.get("required").is_some(),
                "{} needs required",
                d.name
            );
        }
    }

    #[tokio::test]
    async fn search_and_alias_cannot_read_denied_files() {
        let root = tmp_root();
        std::fs::write(root.join(".env"), "secret needle").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(".env", root.join("alias")).unwrap();
        let r = reg(policy(&root));
        assert!(!run(&r, "search", json!({"pattern":"needle"}))
            .await
            .unwrap()
            .content
            .contains("needle"));
        #[cfg(unix)]
        assert!(run(&r, "view", json!({"path":"alias"})).await.is_err());
    }

    #[test]
    fn single_quotes_preserve_backslashes() {
        assert_eq!(
            split_cmd(r#"python3 -c 'print(r"\n")'"#)[2],
            r#"print(r"\n")"#
        );
    }

    #[tokio::test]
    async fn exec_preserves_non_error_output() {
        let root = tmp_root();
        let mut p = (*policy(&root)).clone();
        p.allowed_prefixes.push("printf".into());
        let r = reg(Arc::new(p));
        let out = run(
            &r,
            "exec",
            json!({"cmd":"printf 'result=42\\nerror_count=0\\n'"}),
        )
        .await
        .unwrap();
        assert!(out.content.contains("result=42"), "{}", out.content);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cancellation_covers_pipe_drain_after_parent_exit() {
        let root = tmp_root();
        let mut p = (*policy(&root)).clone();
        p.allowed_prefixes.push("sh".into());
        let cancel = CancellationToken::new();
        let c = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            c.cancel();
        });
        let result = tokio::time::timeout(
            Duration::from_secs(1),
            run_allowed(&p, "sh -c 'sleep 2 &'", Duration::from_secs(5), &cancel),
        )
        .await;
        assert!(matches!(result, Ok(Err(_))));
    }

    #[tokio::test]
    async fn write_creates_missing_parent_under_app_alias() {
        let root = tmp_root();
        let r = reg(policy(&root));
        let out = run(
            &r,
            "write",
            json!({"path": "/app/sub/nested/out.txt", "content": "ok\n"}),
        )
        .await
        .unwrap();
        assert!(out.success, "{}", out.content);
        assert_eq!(
            std::fs::read_to_string(root.join("sub/nested/out.txt")).unwrap(),
            "ok\n"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn multi_edit_replaces_readonly_file_in_writable_dir() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp_root();
        let file = root.join("ro.txt");
        std::fs::write(&file, "before\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
        let p = policy(&root);
        let reg = multi_edit_reg(p);
        let out = run(
            &reg,
            "multi_edit",
            json!({"edits": [{"path": "ro.txt", "search": "before", "replace": "after"}]}),
        )
        .await
        .unwrap();
        assert!(out.success, "{}", out.content);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "after\n");
    }

    // --- extra roots: paths the operator opened outside the workspace ---

    /// Same strict policy, plus the operator's out-of-workspace roots.
    fn policy_with_extras(root: &Path, extra: &[&Path]) -> Arc<Policy> {
        let mut p = (*policy(root)).clone();
        p.extra_roots = extra.iter().map(|e| e.to_path_buf()).collect();
        Arc::new(p)
    }

    fn multi_edit_reg(p: Arc<Policy>) -> Registry {
        let mut reg = Registry::new(Arc::new(GrantGate::new(HashMap::from([(
            "agent".to_string(),
            vec!["multi_edit".to_string()],
        )]))));
        for t in experimental_tools(
            p,
            ExperimentalToolsConfig {
                multi_edit: true,
                ..Default::default()
            },
        )
        .unwrap()
        {
            reg.register(t);
        }
        reg
    }

    #[test]
    fn extra_root_beats_the_app_alias_on_the_longest_match() {
        let outer = tmp_root();
        let root = outer.join("workspace");
        let app = outer.join("app");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        let p = policy_with_extras(&root, &[&app]);
        let target = app.join("foo.txt").to_string_lossy().into_owned();
        // `<tmp>/app` is a real extra root, so the absolute path stays there
        // instead of being remapped onto the workspace by the `/app/` alias.
        assert_eq!(p.resolve_path(&target, false).unwrap(), app.join("foo.txt"));
        assert_eq!(
            p.match_root(&target).unwrap(),
            (app.clone(), "foo.txt".into())
        );
        // The bare `/app/...` alias still means the workspace.
        assert_eq!(
            p.resolve_path("/app/foo.txt", false).unwrap(),
            root.join("foo.txt")
        );
        // Relative paths stay in the workspace.
        assert_eq!(
            p.resolve_path("foo.txt", false).unwrap(),
            root.join("foo.txt")
        );
        // Unlisted, the very same absolute path is denied.
        assert!(matches!(
            policy(&root).resolve_path(&target, false),
            Err(ToolPathError::Denied(_))
        ));
    }

    #[test]
    fn extra_root_denies_escapes_secrets_and_git_writes() {
        let outer = tmp_root();
        let root = outer.join("workspace");
        let out = outer.join("output");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(out.join(".git")).unwrap();
        std::fs::create_dir_all(out.join("sub")).unwrap();
        std::fs::create_dir_all(outer.join("outside")).unwrap();
        std::fs::write(out.join(".git/HEAD"), "ref\n").unwrap();
        std::fs::write(out.join(".env"), "SECRET=1").unwrap();
        std::os::unix::fs::symlink(outer.join("outside"), out.join("link")).unwrap();
        let p = policy_with_extras(&root, &[&out]);
        for bad in [
            out.join("../evil.txt"),
            out.join("link/tunneled.txt"),
            out.join(".git/HEAD"),
            out.join(".env"),
            out.join("sub/.env"),
        ] {
            let bad = bad.to_string_lossy().into_owned();
            assert!(
                matches!(p.resolve_path(&bad, true), Err(ToolPathError::Denied(_))),
                "{bad} write must be denied"
            );
        }
        assert!(!outer.join("evil.txt").exists());
        // Reads keep the same rules: secrets denied, `.git` traversal allowed,
        // a symlink out of the extra root denied.
        for (p, allowed) in [
            (out.join(".env"), false),
            (out.join(".git/HEAD"), true),
            (out.join("link/x"), false),
        ] {
            let p = p.to_string_lossy().into_owned();
            assert_eq!(
                policy_with_extras(&root, &[&out])
                    .resolve_path(&p, false)
                    .is_ok(),
                allowed,
                "{p} read"
            );
        }
    }

    #[tokio::test]
    async fn extra_root_write_mints_the_missing_root_and_parents() {
        let outer = tmp_root();
        let root = outer.join("workspace");
        let out = outer.join("output");
        std::fs::create_dir_all(&root).unwrap();
        let r = reg(policy_with_extras(&root, &[&out]));
        let target = out
            .join("nested/deep/plan.json")
            .to_string_lossy()
            .into_owned();
        run(&r, "write", json!({"path": target, "content": "plan\n"}))
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(out.join("nested/deep/plan.json")).unwrap(),
            "plan\n"
        );
        assert!(!root.join("nested").exists(), "extra root leaked into root");
    }

    #[tokio::test]
    async fn extra_root_view_edit_search_and_multi_edit_work() {
        let outer = tmp_root();
        let root = outer.join("workspace");
        let out = outer.join("output");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let file = out.join("notes.txt");
        std::fs::write(&file, "needle old\n").unwrap();
        let target = file.to_string_lossy().into_owned();
        let r = reg(policy_with_extras(&root, &[&out]));
        let view = run(&r, "view", json!({"path": target})).await.unwrap();
        assert!(view.content.contains("needle old"), "{}", view.content);
        let edit = run(
            &r,
            "edit",
            json!({"path": target, "search": "old", "replace": "new"}),
        )
        .await
        .unwrap();
        assert!(edit.success, "{}", edit.content);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "needle new\n");
        // Search is anchored at the extra root: hits are relative to it and
        // the workspace is not walked.
        let base = out.to_string_lossy().into_owned();
        let found = run(&r, "search", json!({"path": base, "pattern": "needle"}))
            .await
            .unwrap();
        assert!(found.content.contains("notes.txt:1:"), "{}", found.content);
        let m = multi_edit_reg(policy_with_extras(&root, &[&out]));
        let patched = run(
            &m,
            "multi_edit",
            json!({"edits": [{"path": target, "search": "new", "replace": "done"}]}),
        )
        .await
        .unwrap();
        assert!(patched.success, "{}", patched.content);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "needle done\n");
    }

    #[tokio::test]
    async fn extra_root_paths_denied_when_not_listed() {
        let outer = tmp_root();
        let root = outer.join("workspace");
        let out = outer.join("output");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let file = out.join("notes.txt");
        std::fs::write(&file, "needle\n").unwrap();
        let target = file.to_string_lossy().into_owned();
        let base = out.to_string_lossy().into_owned();
        let r = reg(policy(&root));
        for (tool, args) in [
            ("view", json!({"path": target.clone()})),
            ("write", json!({"path": target.clone(), "content": "x"})),
            (
                "edit",
                json!({"path": target.clone(), "search": "needle", "replace": "x"}),
            ),
            ("search", json!({"path": base, "pattern": "needle"})),
        ] {
            let err = run(&r, tool, args).await.unwrap_err();
            assert!(err.contains("denied"), "{tool}: {err}");
        }
        let m = multi_edit_reg(policy(&root));
        let err = run(
            &m,
            "multi_edit",
            json!({"edits": [{"path": target, "search": "needle", "replace": "x"}]}),
        )
        .await
        .unwrap_err();
        assert!(err.contains("denied"), "multi_edit: {err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "needle\n");
    }
}
