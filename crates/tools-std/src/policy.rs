use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::common::EXEC_TIMEOUT;

/// Command-allowlist policy for `exec`/`test`.
///
/// `Allowlist` (default) is the strict prefix list built from `--allow-cmd`.
/// `Any` skips the list entirely and is for callers that own a real process
/// boundary: in-container eval wraps every exec as `docker exec <container>`,
/// so the container is the isolation boundary and the list only removes
/// capability (measured: 83% of in-container rows hit a denial, including the
/// task's own toolchains). `FromStr` is the single spelling source, so the run
/// and eval flag tables cannot drift apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecPolicy {
    Allowlist,
    Any,
}

impl std::str::FromStr for ExecPolicy {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "allowlist" => Ok(Self::Allowlist),
            "any" => Ok(Self::Any),
            other => Err(format!(
                "--exec-policy needs allowlist or any, got {other:?}"
            )),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Policy {
    pub root: PathBuf,
    /// Additional roots the operator opened outside the workspace (an
    /// `/output` mount, a sibling checkout). An absolute path inside one is
    /// jailed and deny-globbed against THAT root; the longest match wins and
    /// `root` wins ties. Empty (the default) is the strict single-root rule.
    pub extra_roots: Vec<PathBuf>,
    pub allowed_prefixes: Vec<String>,
    /// Deny-globs matched against the root-relative path (e.g. `**/*.env`).
    pub denied_globs: Vec<String>,
    /// Extra env names forwarded to `exec`/`test` children on top of the
    /// fixed pass-through set. A provider key must never go here: names
    /// ending in `_API_KEY` (and malformed names) are dropped at spawn.
    pub pass_env: Vec<String>,
    /// Inherit the current process environment into `exec`/`test`/`shell`/`process`
    /// children, withholding `redacted_env` and `*_API_KEY` names (intended for
    /// in-container execution so image `ENV` vars survive). Default `false`.
    pub inherit_env: bool,
    /// Exact env var names always withheld from child processes.
    pub redacted_env: Vec<String>,
    /// Skip the command allowlist entirely (exec/test accept any argv).
    /// The caller is asserting the process boundary is elsewhere: the
    /// allowlist is hygiene, not isolation (it already admits `gcc`,
    /// `cargo`, `node`, `rm`), so where a real sandbox exists it only
    /// removes capability — measured in-container: 83% of rows hit a
    /// denial, including the task's own toolchains. Default `false`
    /// keeps the strict list byte-identical.
    pub allow_any_cmd: bool,
    /// Optional argv prefix prepended at spawn only (in-container eval:
    /// `"docker", "exec", <container>` so every exec/test tool call lands
    /// inside the container). The shell-op guard, the allowlist check, and
    /// the canonical join always see the UNWRAPPED argv; `None` (the
    /// default at every construction site) is zero behavior change.
    pub exec_wrap: Option<Vec<String>>,
    /// exec/test output shape (`--exec-output head-tail`): exit status on the
    /// first line, head+tail kept around an omission marker, and partial
    /// output returned on timeout. `false` keeps the legacy head cut.
    pub head_tail_output: bool,
    /// Append exact return-shape clauses to `exec`/`test`/`view`/`search`
    /// tool descriptions (`--tool-return-shapes`). `false` (default) keeps
    /// existing descriptions byte-identical.
    pub describe_returns: bool,
    /// Per-command execution timeout for `exec`/`test`/`shell`/`process` stdin writes.
    pub exec_timeout: Duration,
}

impl Policy {
    /// Strict defaults for one root: empty allowlist, no env pass-through,
    /// no wrap, legacy head cut. Callers add only what they need —
    /// `..Policy::for_root(root)`.
    pub fn for_root(root: PathBuf) -> Self {
        Self {
            root,
            extra_roots: Vec::new(),
            allowed_prefixes: Vec::new(),
            denied_globs: default_denied_globs(),
            pass_env: Vec::new(),
            inherit_env: false,
            redacted_env: Vec::new(),
            allow_any_cmd: false,
            exec_wrap: None,
            head_tail_output: false,
            describe_returns: false,
            exec_timeout: EXEC_TIMEOUT,
        }
    }

    pub fn resolve_path(&self, path: &str, write: bool) -> Result<PathBuf, ToolPathError> {
        self.resolve_path_with_root(path, write).map(|(p, _)| p)
    }

    /// Resolve `path` and name the root that owns it, so a caller can walk or
    /// create relative to that root instead of the workspace.
    pub fn resolve_path_with_root(
        &self,
        path: &str,
        write: bool,
    ) -> Result<(PathBuf, PathBuf), ToolPathError> {
        if !Path::new(path).is_absolute() {
            return resolve_under(&self.root, path, write, &self.denied_globs)
                .map(|p| (p, self.root.clone()));
        }
        let (root, rel) = self.match_root(path)?;
        resolve_strict(&root, &root.join(rel), write, &self.denied_globs).map(|p| (p, root))
    }

    /// `(matched_root, path relative to it)`; relative paths match `root`.
    pub(crate) fn match_root(&self, path: &str) -> Result<(PathBuf, PathBuf), ToolPathError> {
        let p = Path::new(path);
        if !p.is_absolute() {
            return Ok((self.root.clone(), p.to_path_buf()));
        }
        let abs = normalize(p);
        let comps = |q: &Path| normalize(q).components().count();
        let mut best: Option<PathBuf> = None;
        for cand in std::iter::once(&self.root).chain(self.extra_roots.iter()) {
            // `root` comes first, so an equal-depth tie keeps it.
            if under(cand, &abs) && best.as_ref().is_none_or(|b| comps(cand) > comps(b)) {
                best = Some(cand.clone());
            }
        }
        if let Some(root) = best {
            let rel = abs
                .strip_prefix(normalize(&root))
                .map(Path::to_path_buf)
                .unwrap_or_default();
            return Ok((root, rel));
        }
        if path.starts_with("/app/") {
            return Ok((self.root.clone(), PathBuf::from(strip_app_alias(path))));
        }
        Err(ToolPathError::Denied("path escapes tool root".to_string()))
    }
}

/// The stock secrets deny-glob. Callers constructing `Policy` literally
/// should start here.
pub fn default_denied_globs() -> Vec<String> {
    vec![
        "**/.env".to_string(),
        "**/.env.*".to_string(),
        "**/*.pem".to_string(),
        "**/*.key".to_string(),
        "**/id_rsa*".to_string(),
        "**/.npmrc".to_string(),
        "**/.netrc".to_string(),
        "**/.aws".to_string(),
        "**/.aws/**".to_string(),
        "**/.ssh".to_string(),
        "**/.ssh/**".to_string(),
    ]
}

/// `.env.example` (and `.sample`/`.template`) are shareable templates, not
/// secrets: they bypass the `**/.env*` denials but nothing else.
fn is_env_template(rel: &str) -> bool {
    matches!(
        rel.rsplit('/').next().unwrap_or(""),
        ".env.example" | ".env.sample" | ".env.template"
    )
}

/// Hand-rolled glob: `*` matches any run without `/`, `**` any run with
/// `/`, and a leading `**/` also matches zero dirs (so `**/*.env` hits
/// root-level `.env` but never `.env.example`).
// ponytail: no glob crate for one pattern; add `glob` if patterns grow.
pub fn glob_match(pat: &str, path: &str) -> bool {
    fn go(p: &[u8], s: &[u8]) -> bool {
        if p.is_empty() {
            return s.is_empty();
        }
        if p.len() >= 3 && p[0] == b'*' && p[1] == b'*' && p[2] == b'/' {
            if go(&p[3..], s) {
                return true;
            }
            let mut i = 0;
            while i < s.len() {
                while i < s.len() && s[i] != b'/' {
                    i += 1;
                }
                if i >= s.len() {
                    break;
                }
                i += 1;
                if go(&p[3..], &s[i..]) {
                    return true;
                }
            }
            return false;
        }
        if p[0] == b'*' {
            let mut q = 1;
            while q < p.len() && p[q] == b'*' {
                q += 1;
            }
            let rest = &p[q..];
            if rest.is_empty() {
                // `**` matches all; single `*` stops at `/`.
                return q >= 2 || !s.contains(&b'/');
            }
            let mut i = 0;
            loop {
                if go(rest, &s[i..]) {
                    return true;
                }
                if i >= s.len() || s[i] == b'/' {
                    return false;
                }
                i += 1;
            }
        }
        if s.is_empty() || p[0] != s[0] {
            return false;
        }
        go(&p[1..], &s[1..])
    }
    go(pat.as_bytes(), path.as_bytes())
}

#[derive(Debug, Clone)]
pub enum ToolPathError {
    Denied(String),
    MissingParent(String),
}

fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push("/"),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(s) => out.push(s),
        }
    }
    out
}

/// First deny-glob hit for a root-relative path, `.env` templates excepted.
fn denied(globs: &[String], rel: &str) -> Option<String> {
    for g in globs {
        if g.starts_with("**/.env") && is_env_template(rel) {
            continue;
        }
        if glob_match(g, rel) {
            return Some(format!("path matches denied glob: {rel}"));
        }
    }
    None
}

fn under(root: &Path, cand: &Path) -> bool {
    normalize(cand).starts_with(normalize(root))
}

/// Strip the in-container `/app/` workspace prefix so host-side and container
/// callers resolve `/app/...` consistently.
pub(crate) fn strip_app_alias(path: &str) -> &str {
    path.strip_prefix("/app/").unwrap_or(path)
}

pub fn resolve_under(
    root: &Path,
    path: &str,
    write: bool,
    denied_globs: &[String],
) -> Result<PathBuf, ToolPathError> {
    // `/app/...` is the workspace, spelled the way the task statements and the
    // harness's own goal text spell it (the in-container bind mount; the goal
    // maps "/app" to the workdir root). Host-side these paths used to be
    // denied as "escapes tool root" - measured: it was the single largest
    // denial class across 96 in-container rows (`view:/app/Dockerfile` x16,
    // `write:/app/make_summary.py`, ...), i.e. agents addressing the files
    // they were told to edit. Stripping the prefix is strictly additive:
    // absolute `/app/...` paths were always refused, so no working call
    // changes, and `under()` still catches `..` traversal out of the root.
    let path = strip_app_alias(path);
    resolve_strict(root, &root.join(path), write, denied_globs)
}

/// Containment: lexical check, secrets deny-glob, `.git` denied on writes
/// (reads may traverse it, still root-anchored + symlink-safe), then
/// canonical parent + symlinked-final check. A missing parent is
/// `MissingParent` (recoverable: "create it first, re-issue"), never a denial.
/// Same-inode hardlinks with a clean spelling are not detectable by path
/// checks; the write TOCTOU note in `write.rs` applies here too.
/// `p` must already be jailed under `root`; the check below still refuses a
/// escape so no caller can skip it.
fn resolve_strict(
    root: &Path,
    p: &Path,
    write: bool,
    denied_globs: &[String],
) -> Result<PathBuf, ToolPathError> {
    if !under(root, p) {
        return Err(ToolPathError::Denied("path escapes tool root".to_string()));
    }
    let rel = normalize(p)
        .strip_prefix(normalize(root))
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let rel = rel.trim_start_matches('/');
    if let Some(reason) = denied(denied_globs, rel) {
        return Err(ToolPathError::Denied(reason));
    }
    if write && p.components().any(|c| c.as_os_str() == ".git") {
        return Err(ToolPathError::Denied(
            "path is the git substrate (.git): harness-only".to_string(),
        ));
    }
    symlink_safe(root, p, write)?;
    // Check the resolved spelling too, including symlinked parent directories.
    let resolved = std::fs::canonicalize(p).ok().or_else(|| {
        Some(
            std::fs::canonicalize(p.parent()?)
                .ok()?
                .join(p.file_name()?),
        )
    });
    if let (Some(real), Ok(canon_root)) = (resolved, std::fs::canonicalize(root)) {
        if let Ok(rel) = real.strip_prefix(canon_root) {
            let rel = rel.to_string_lossy().replace('\\', "/");
            if let Some(reason) = denied(denied_globs, &rel) {
                return Err(ToolPathError::Denied(reason));
            }
        }
    }
    Ok(p.to_path_buf())
}

fn git_component_hit(canon_root: &Path, canon: &Path) -> bool {
    canon
        .strip_prefix(canon_root)
        .map(|rel| rel.components().any(|c| c.as_os_str() == ".git"))
        .unwrap_or(false)
}

pub(crate) fn symlink_safe(root: &Path, target: &Path, write: bool) -> Result<(), ToolPathError> {
    let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if normalize(target) == normalize(root) {
        return Ok(());
    }
    let parent = target.parent().unwrap_or(root);
    let canon = match std::fs::canonicalize(parent) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ToolPathError::MissingParent(format!(
                "parent directory does not exist: create {} first, then re-issue",
                parent.display()
            )));
        }
        Err(e) => {
            return Err(ToolPathError::Denied(format!(
                "path is not resolvable: {e}"
            )));
        }
    };
    if !canon.starts_with(&canon_root) {
        return Err(ToolPathError::Denied(
            "symlink escapes the tool root".to_string(),
        ));
    }
    if write && git_component_hit(&canon_root, &canon) {
        // The lexical `.git` check above is blind to symlinks: a link to
        // the git substrate anywhere in the resolved parent is the same
        // substrate, denied on writes all the same.
        return Err(ToolPathError::Denied(
            "path is the git substrate (.git): harness-only".to_string(),
        ));
    }
    if std::fs::symlink_metadata(target)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        let link = std::fs::read_link(target)
            .map_err(|e| ToolPathError::Denied(format!("unreadable symlink: {e}")))?;
        let resolved = if link.is_absolute() {
            link
        } else {
            canon.join(link)
        };
        let real = std::fs::canonicalize(&resolved).unwrap_or(resolved);
        if !under(&canon_root, &real) {
            return Err(ToolPathError::Denied(
                "symlink escapes the tool root".to_string(),
            ));
        }
        if write && git_component_hit(&canon_root, &real) {
            // A final-component link into the substrate (e.g. `evil` ->
            // `.git/HEAD`): the parent check above sees the link's dir,
            // not its target, so check the resolved target too.
            return Err(ToolPathError::Denied(
                "path is the git substrate (.git): harness-only".to_string(),
            ));
        }
    }
    Ok(())
}
