use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tool_core::{Invocation, Tool, ToolDefinition, ToolError, ToolOutcome, TOOL_WRITE};

use crate::common::{parse_args, path_err, EDIT_FILE_CAP, EDIT_REPLACE_CAP};
use crate::policy::{symlink_safe, Policy, ToolPathError};

pub struct WriteTool {
    policy: Arc<Policy>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteArgs {
    path: String,
    content: String,
}

fn write_schema() -> Value {
    json!({
        "type": "object",
        "required": ["path", "content"],
        "additionalProperties": false,
        "properties": {
            "path": {"type": "string", "maxLength": 4096},
            "content": {"type": "string", "maxLength": 262144}
        }
    })
}

/// Create missing parents one level at a time, re-jailing each level before
/// descending: `create_dir_all` would happily mkdir through a symlink that
/// points out of the root. An `extra_root` may not exist yet (`/output`
/// before its first write): it is host-selected, not path text, so it is
/// created wholesale.
fn create_parent_dirs(policy: &Policy, matched_root: &Path, rel: &Path) -> Result<(), ToolError> {
    if matched_root != policy.root && matched_root.symlink_metadata().is_err() {
        std::fs::create_dir_all(matched_root).map_err(|e| {
            ToolError::Failed(format!("cannot create {}: {e}", matched_root.display()))
        })?;
    }
    let mut cur = matched_root.to_path_buf();
    for c in rel.parent().unwrap_or(Path::new("")).components() {
        cur.push(c);
        if cur.symlink_metadata().is_err() {
            std::fs::create_dir(&cur)
                .map_err(|e| ToolError::Failed(format!("cannot create {}: {e}", cur.display())))?;
        }
        symlink_safe(matched_root, &cur, true).map_err(path_err)?;
    }
    Ok(())
}

fn resolve_for_write(policy: &Policy, path: &str) -> Result<PathBuf, ToolError> {
    match policy.resolve_path(path, true) {
        Err(ToolPathError::MissingParent(_)) => {
            let (matched_root, rel) = policy.match_root(path).map_err(path_err)?;
            create_parent_dirs(policy, &matched_root, &rel)?;
            policy.resolve_path(path, true).map_err(path_err)
        }
        other => other.map_err(path_err),
    }
}

#[async_trait]
impl Tool for WriteTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: TOOL_WRITE.to_string(),
            description: "create or overwrite a whole file under the tool root".to_string(),
            schema: write_schema(),
        }
    }
    async fn execute(
        &self,
        inv: Invocation,
        _cancel: CancellationToken,
    ) -> Result<ToolOutcome, ToolError> {
        let args: WriteArgs = parse_args(&inv.args)?;
        if args.content.len() > EDIT_REPLACE_CAP {
            return Err(ToolError::Failed("content over 256KB cap".to_string()));
        }
        let p = resolve_for_write(&self.policy, &args.path)?;
        if p.is_dir() {
            return Err(ToolError::Failed(
                "refusing to write a directory".to_string(),
            ));
        }
        // Same guard as edit: never clobber a big file with a small stub.
        if std::fs::metadata(&p)
            .map(|m| m.len() > EDIT_FILE_CAP as u64)
            .unwrap_or(false)
        {
            return Err(ToolError::Failed("file over 512KB cap".to_string()));
        }
        // New files are created with `create_new`: the create is atomic, so
        // a file that appears between the checks above and the open fails
        // instead of being truncated. An existing path keeps the plain
        // overwrite (TOCTOU remains: a symlink swapped in after `resolve`
        // is still followed; closing that needs O_NOFOLLOW/dirfd handling
        // the std portables do not offer).
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
        {
            Ok(mut f) => {
                use std::io::Write as _;
                f.write_all(args.content.as_bytes())
                    .map_err(|e| ToolError::Failed(e.to_string()))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                crate::common::overwrite(&p, args.content.as_bytes())
                    .map_err(|e| ToolError::Failed(e.to_string()))?;
            }
            Err(e) => return Err(ToolError::Failed(e.to_string())),
        }
        Ok(ToolOutcome {
            content: format!("wrote {}", args.path),
            truncated: false,
            success: true,
        })
    }
}

pub fn write_tool(policy: Arc<Policy>) -> WriteTool {
    WriteTool { policy }
}
