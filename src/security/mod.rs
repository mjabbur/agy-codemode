use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessMode {
    Read,
    Write,
}

#[derive(Debug, Clone)]
pub struct SecurityError {
    pub message: String,
}

impl SecurityError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
        }
    }
}

impl fmt::Display for SecurityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecurityError: {}", self.message)
    }
}

impl std::error::Error for SecurityError {}

#[derive(Debug, Clone)]
pub struct PathPolicy {
    workspace_root: PathBuf,
}

impl PathPolicy {
    pub fn new(workspace_root: impl AsRef<Path>) -> Result<Self, SecurityError> {
        let raw = workspace_root.as_ref();
        let abs = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|e| SecurityError::new(format!("failed to read cwd: {e}")))?
                .join(raw)
        };
        let canonical = fs::canonicalize(&abs).unwrap_or_else(|_| normalize_lexical(&abs));
        Ok(Self {
            workspace_root: canonical,
        })
    }

    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    /// Converts an absolute path inside the workspace into a normalized POSIX-style relative path.
    pub fn relative_posix(&self, abs_path: &Path) -> String {
        let rel = abs_path
            .strip_prefix(&self.workspace_root)
            .unwrap_or(abs_path);
        rel.to_string_lossy().replace('\\', "/")
    }

    /// Validates and resolves `input` strictly within the workspace root.
    pub fn resolve_path(&self, input: &str, mode: AccessMode) -> Result<PathBuf, SecurityError> {
        if input.is_empty() {
            return Err(SecurityError::new("path must not be empty"));
        }
        if input.contains('\0') {
            return Err(SecurityError::new("path contains forbidden null byte"));
        }

        // Reject UNC and Win32 device prefixes on all platforms
        if input.starts_with("\\\\") || input.starts_with("//") || input.starts_with("\\??\\") {
            return Err(SecurityError::new(format!(
                "UNC or device path is forbidden: \"{input}\""
            )));
        }

        #[cfg(windows)]
        validate_windows_path(input)?;

        let candidate = {
            let p = Path::new(input);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                self.workspace_root.join(p)
            }
        };

        let lexical = normalize_lexical(&candidate);
        let canonical = resolve_canonical_with_nonexistent_tail(&lexical)?;

        if !self.is_within_workspace(&canonical) {
            return Err(SecurityError::new(format!(
                "access denied: \"{input}\" resolves outside workspace"
            )));
        }

        self.check_sensitive_rules(&canonical, mode)?;

        Ok(canonical)
    }

    fn is_within_workspace(&self, canonical: &Path) -> bool {
        #[cfg(windows)]
        {
            let root_s = self.workspace_root.to_string_lossy().to_lowercase();
            let cand_s = canonical.to_string_lossy().to_lowercase();
            if cand_s == root_s {
                return true;
            }
            let prefix = if root_s.ends_with('\\') || root_s.ends_with('/') {
                root_s
            } else {
                format!("{root_s}{}", std::path::MAIN_SEPARATOR)
            };
            cand_s.starts_with(&prefix)
        }
        #[cfg(not(windows))]
        {
            canonical.starts_with(&self.workspace_root)
        }
    }

    fn check_sensitive_rules(&self, canonical: &Path, mode: AccessMode) -> Result<(), SecurityError> {
        let rel = canonical
            .strip_prefix(&self.workspace_root)
            .unwrap_or(canonical);

        for comp in rel.components() {
            if let Component::Normal(os_name) = comp {
                let name = os_name.to_string_lossy();
                let lower = name.to_ascii_lowercase();
                if lower == ".git" {
                    return Err(SecurityError::new(
                        "access denied: .git directory is protected",
                    ));
                }
                if lower == ".ssh" || lower == ".aws" {
                    return Err(SecurityError::new(format!(
                        "access denied: sensitive directory \"{name}\" is protected"
                    )));
                }
            }
        }

        if let Some(file_name) = rel.file_name().and_then(|s| s.to_str()) {
            let lower = file_name.to_ascii_lowercase();

            if mode == AccessMode::Write && (lower == ".gitignore" || lower == ".gitattributes") {
                return Err(SecurityError::new(format!(
                    "write denied: \"{file_name}\" is protected"
                )));
            }

            if is_secret_filename(&lower) {
                return Err(SecurityError::new(format!(
                    "access denied: secret file \"{file_name}\" is protected"
                )));
            }
        }

        Ok(())
    }
}

fn is_secret_filename(lower: &str) -> bool {
    lower == ".env"
        || lower.starts_with(".env.")
        || lower.starts_with("id_rsa")
        || lower.starts_with("id_ed25519")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(s) => out.push(s),
        }
    }
    out
}

/// Resolves symlinks on the deepest existing ancestor and appends any nonexistent tail components.
fn resolve_canonical_with_nonexistent_tail(path: &Path) -> Result<PathBuf, SecurityError> {
    if path.exists() || path.symlink_metadata().is_ok() {
        return fs::canonicalize(path)
            .map_err(|e| SecurityError::new(format!("failed to canonicalize path: {e}")));
    }

    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut current = path.to_path_buf();

    loop {
        if current.exists() {
            let mut base = fs::canonicalize(&current)
                .map_err(|e| SecurityError::new(format!("failed to canonicalize ancestor: {e}")))?;
            for part in tail.into_iter().rev() {
                base.push(part);
            }
            return Ok(base);
        }
        match current.file_name() {
            Some(name) => {
                tail.push(name.to_os_string());
                if !current.pop() {
                    return Ok(path.to_path_buf());
                }
            }
            None => return Ok(path.to_path_buf()),
        }
    }
}

#[cfg(windows)]
fn validate_windows_path(input: &str) -> Result<(), SecurityError> {
    const DOS_RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];

    // Check ADS (colon after optional drive letter)
    let after_drive = if input.len() >= 2
        && input.as_bytes()[0].is_ascii_alphabetic()
        && input.as_bytes()[1] == b':'
    {
        &input[2..]
    } else {
        input
    };
    if after_drive.contains(':') {
        return Err(SecurityError::new(format!(
            "alternate data stream syntax is forbidden: \"{input}\""
        )));
    }

    for seg in after_drive.split(['\\', '/']) {
        if seg.is_empty() {
            continue;
        }
        if seg.ends_with('.') || seg.ends_with(' ') {
            return Err(SecurityError::new(format!(
                "trailing dot or space is forbidden on Windows: \"{seg}\""
            )));
        }
        // 8.3 short names (e.g. PROGRA~1)
        if let Some(pos) = seg.find('~') {
            let rest = &seg[pos + 1..];
            if !rest.is_empty() && rest.chars().take_while(|c| c.is_ascii_digit()).count() > 0 {
                return Err(SecurityError::new(format!(
                    "8.3 short filename is forbidden: \"{seg}\""
                )));
            }
        }
        let stem = seg.split('.').next().unwrap_or(seg).to_ascii_uppercase();
        if DOS_RESERVED.contains(&stem.as_str()) {
            return Err(SecurityError::new(format!(
                "DOS reserved device name is forbidden: \"{seg}\""
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn blocks_path_traversal() {
        let dir = TempDir::new().unwrap();
        let policy = PathPolicy::new(dir.path()).unwrap();
        assert!(policy.resolve_path("../../etc/passwd", AccessMode::Read).is_err());
    }

    #[test]
    fn blocks_unc_paths() {
        let dir = TempDir::new().unwrap();
        let policy = PathPolicy::new(dir.path()).unwrap();
        assert!(policy.resolve_path("\\\\server\\share\\file.txt", AccessMode::Read).is_err());
        assert!(policy.resolve_path("//server/share/file.txt", AccessMode::Read).is_err());
    }

    #[test]
    fn blocks_secrets_and_git_writes() {
        let dir = TempDir::new().unwrap();
        let policy = PathPolicy::new(dir.path()).unwrap();
        assert!(policy.resolve_path(".env", AccessMode::Read).is_err());
        assert!(policy.resolve_path(".env.local", AccessMode::Write).is_err());
        assert!(policy.resolve_path("keys/server.pem", AccessMode::Read).is_err());
        assert!(policy.resolve_path("id_rsa", AccessMode::Read).is_err());
        assert!(policy.resolve_path(".git/config", AccessMode::Read).is_err());
        assert!(policy.resolve_path(".gitignore", AccessMode::Write).is_err());
        assert!(policy.resolve_path(".gitignore", AccessMode::Read).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn enforces_case_sensitive_containment_on_linux() {
        let parent = TempDir::new().unwrap();
        let ws = parent.path().join("Project");
        let sibling = parent.path().join("project");
        fs::create_dir(&ws).unwrap();
        fs::create_dir(&sibling).unwrap();
        let leak = sibling.join("leak.txt");
        fs::write(&leak, "secret").unwrap();

        let policy = PathPolicy::new(&ws).unwrap();
        assert!(policy
            .resolve_path(&leak.to_string_lossy(), AccessMode::Read)
            .is_err());
    }

    #[cfg(unix)]
    #[test]
    fn blocks_symlink_escape() {
        use std::os::unix::fs::symlink;
        let outside = TempDir::new().unwrap();
        let secret = outside.path().join("secret.txt");
        fs::write(&secret, "top-secret").unwrap();

        let ws = TempDir::new().unwrap();
        let link = ws.path().join("escape.txt");
        symlink(&secret, &link).unwrap();

        let policy = PathPolicy::new(ws.path()).unwrap();
        assert!(policy.resolve_path("escape.txt", AccessMode::Read).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn allows_posix_names_like_aux_and_colon() {
        let ws = TempDir::new().unwrap();
        let policy = PathPolicy::new(ws.path()).unwrap();
        assert!(policy.resolve_path("aux.c", AccessMode::Write).is_ok());
        assert!(policy.resolve_path("foo:bar.txt", AccessMode::Write).is_ok());
    }
}
