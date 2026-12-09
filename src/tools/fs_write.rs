use crate::security::{AccessMode, PathPolicy};
use crate::tools::{opt_str_arg, CodemodeTool, ToolContext};
use serde_json::{json, Value};
use similar::{ChangeTag, TextDiff};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tempfile::NamedTempFile;

#[derive(Debug, Clone)]
pub struct StagedFile {
    pub path: PathBuf,
    pub original_content: Option<String>,
    pub new_content: String,
}

#[derive(Clone)]
pub struct StagingStore {
    policy: Arc<PathPolicy>,
    entries: Arc<Mutex<BTreeMap<String, StagedFile>>>,
}

impl StagingStore {
    pub fn new(policy: Arc<PathPolicy>) -> Self {
        Self {
            policy,
            entries: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    fn canonical_key(path: &Path) -> String {
        #[cfg(windows)]
        {
            path.to_string_lossy().to_lowercase()
        }
        #[cfg(not(windows))]
        {
            path.to_string_lossy().into_owned()
        }
    }

    pub fn stage_write(&self, input_path: &str, content: String) -> Result<String, String> {
        let resolved = self
            .policy
            .resolve_path(input_path, AccessMode::Write)
            .map_err(|e| e.to_string())?;
        let key = Self::canonical_key(&resolved);

        let mut map = self.entries.lock().map_err(|_| "staging lock poisoned".to_string())?;
        if let Some(existing) = map.get_mut(&key) {
            existing.new_content = content;
        } else {
            let original = read_optional_existing(&resolved)?;
            map.insert(
                key,
                StagedFile {
                    path: resolved.clone(),
                    original_content: original,
                    new_content: content,
                },
            );
        }
        Ok(self.policy.relative_posix(&resolved))
    }

    pub fn stage_edit(
        &self,
        input_path: &str,
        old_text: &str,
        new_text: &str,
    ) -> Result<String, String> {
        if old_text.is_empty() {
            return Err("parameter 'oldText' must not be empty".to_string());
        }
        let resolved = self
            .policy
            .resolve_path(input_path, AccessMode::Write)
            .map_err(|e| e.to_string())?;
        let key = Self::canonical_key(&resolved);

        let mut map = self.entries.lock().map_err(|_| "staging lock poisoned".to_string())?;

        let (original, current) = if let Some(entry) = map.get(&key) {
            (entry.original_content.clone(), entry.new_content.clone())
        } else {
            let disk = read_optional_existing(&resolved)?
                .ok_or_else(|| format!("cannot edit \"{input_path}\": file does not exist"))?;
            (Some(disk.clone()), disk)
        };

        let count = current.matches(old_text).count();
        if count == 0 {
            return Err(format!(
                "editFile failed for \"{input_path}\": oldText was not found"
            ));
        }
        if count > 1 {
            return Err(format!(
                "editFile failed for \"{input_path}\": oldText matched {count} times; exact unique match is required"
            ));
        }

        let updated = current.replacen(old_text, new_text, 1);
        map.insert(
            key,
            StagedFile {
                path: resolved.clone(),
                original_content: original,
                new_content: updated,
            },
        );
        Ok(self.policy.relative_posix(&resolved))
    }

    pub fn get_diff(&self) -> Result<String, String> {
        let map = self.entries.lock().map_err(|_| "staging lock poisoned".to_string())?;
        if map.is_empty() {
            return Ok(String::new());
        }

        let mut out = String::new();
        for entry in map.values() {
            let rel = self.policy.relative_posix(&entry.path);
            let old = entry.original_content.as_deref().unwrap_or("");
            if old == entry.new_content && entry.original_content.is_some() {
                continue;
            }
            let old_header = if entry.original_content.is_some() {
                format!("a/{rel}")
            } else {
                "/dev/null".to_string()
            };
            let new_header = format!("b/{rel}");
            let diff = TextDiff::from_lines(old, &entry.new_content);
            let unified = diff
                .unified_diff()
                .context_radius(3)
                .header(&old_header, &new_header)
                .to_string();
            out.push_str(&unified);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        Ok(out)
    }

    pub fn get_stat(&self) -> Result<String, String> {
        let map = self.entries.lock().map_err(|_| "staging lock poisoned".to_string())?;
        if map.is_empty() {
            return Ok(String::new());
        }

        let mut lines = Vec::new();
        for entry in map.values() {
            let rel = self.policy.relative_posix(&entry.path);
            let old = entry.original_content.as_deref().unwrap_or("");
            if old == entry.new_content && entry.original_content.is_some() {
                continue;
            }
            let diff = TextDiff::from_lines(old, &entry.new_content);
            let mut added = 0usize;
            let mut removed = 0usize;
            for change in diff.iter_all_changes() {
                match change.tag() {
                    ChangeTag::Insert => added += 1,
                    ChangeTag::Delete => removed += 1,
                    ChangeTag::Equal => {}
                }
            }
            if entry.original_content.is_some() {
                lines.push(format!("  M {rel} (+{added}/-{removed})"));
            } else {
                lines.push(format!("  A {rel} (+{added})"));
            }
        }
        Ok(lines.join("\n"))
    }

    pub fn apply(&self) -> Result<Vec<String>, String> {
        let entries: Vec<StagedFile> = {
            let map = self.entries.lock().map_err(|_| "staging lock poisoned".to_string())?;
            if map.is_empty() {
                return Ok(Vec::new());
            }
            map.values().cloned().collect()
        };

        struct Backup {
            path: PathBuf,
            existed: bool,
            bytes: Vec<u8>,
            perms: Option<fs::Permissions>,
        }

        let mut backups: Vec<Backup> = Vec::with_capacity(entries.len());
        let mut applied: Vec<String> = Vec::with_capacity(entries.len());

        for entry in &entries {
            let existed = entry.path.exists();
            let (orig_bytes, orig_perms) = if existed {
                let meta = fs::metadata(&entry.path)
                    .map_err(|e| format!("failed to stat {}: {e}", entry.path.display()))?;
                let bytes = fs::read(&entry.path)
                    .map_err(|e| format!("failed to read backup {}: {e}", entry.path.display()))?;
                (bytes, Some(meta.permissions()))
            } else {
                (Vec::new(), None)
            };

            if let Some(parent) = entry.path.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    rollback_backups(&backups);
                    return Err(format!("failed to create parent directory: {e}"));
                }
            }

            let write_res = atomic_write(&entry.path, entry.new_content.as_bytes(), orig_perms.as_ref());
            if let Err(e) = write_res {
                rollback_backups(&backups);
                return Err(format!(
                    "failed to write {} (rolled back {} file(s)): {e}",
                    self.policy.relative_posix(&entry.path),
                    backups.len()
                ));
            }

            backups.push(Backup {
                path: entry.path.clone(),
                existed,
                bytes: orig_bytes,
                perms: orig_perms,
            });
            applied.push(self.policy.relative_posix(&entry.path));
        }

        fn rollback_backups(backups: &[Backup]) {
            for b in backups.iter().rev() {
                if b.existed {
                    let _ = atomic_write(&b.path, &b.bytes, b.perms.as_ref());
                } else {
                    let _ = fs::remove_file(&b.path);
                }
            }
        }

        let mut map = self.entries.lock().map_err(|_| "staging lock poisoned".to_string())?;
        map.clear();
        Ok(applied)
    }

    pub fn discard(&self) -> Result<(), String> {
        let mut map = self.entries.lock().map_err(|_| "staging lock poisoned".to_string())?;
        map.clear();
        Ok(())
    }
}

fn read_optional_existing(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("failed to read {}: {e}", path.display())),
    }
}

fn atomic_write(
    target: &Path,
    bytes: &[u8],
    preserve_perms: Option<&fs::Permissions>,
) -> Result<(), String> {
    let parent = target
        .parent()
        .ok_or_else(|| "target path has no parent directory".to_string())?;
    let mut tmp = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    tmp.write_all(bytes).map_err(|e| e.to_string())?;
    tmp.flush().map_err(|e| e.to_string())?;

    if let Some(perms) = preserve_perms {
        tmp.as_file()
            .set_permissions(perms.clone())
            .map_err(|e| e.to_string())?;
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = tmp
                .as_file()
                .set_permissions(fs::Permissions::from_mode(0o644));
        }
    }

    tmp.persist(target).map_err(|e| e.error.to_string())?;
    Ok(())
}

pub fn create_fs_write_tools(store: StagingStore) -> Vec<Arc<dyn CodemodeTool>> {
    vec![
        Arc::new(WriteFileTool {
            store: store.clone(),
        }),
        Arc::new(EditFileTool {
            store: store.clone(),
        }),
        Arc::new(GetStagedDiffTool {
            store: store.clone(),
        }),
        Arc::new(DiscardStagedTool { store }),
    ]
}

struct WriteFileTool {
    store: StagingStore,
}

impl CodemodeTool for WriteFileTool {
    fn name(&self) -> &str {
        "writeFile"
    }

    fn description(&self) -> &str {
        "Stages creating or overwriting a file in memory (not written until apply)."
    }

    fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value, String> {
        if ctx.is_cancelled() {
            return Err("cancelled".to_string());
        }
        let path = opt_str_arg(&args, &["path", "file", "filePath", "file_path"])
            .ok_or_else(|| "parameter 'path' is required and must be a string".to_string())?;
        let content = opt_str_arg(&args, &["content", "text", "body"])
            .ok_or_else(|| "parameter 'content' is required and must be a string".to_string())?;
        let rel = self.store.stage_write(path, content.to_string())?;
        Ok(json!({ "staged": rel }))
    }
}

struct EditFileTool {
    store: StagingStore,
}

impl CodemodeTool for EditFileTool {
    fn name(&self) -> &str {
        "editFile"
    }

    fn description(&self) -> &str {
        "Stages an exact single-occurrence text replacement in memory."
    }

    fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value, String> {
        if ctx.is_cancelled() {
            return Err("cancelled".to_string());
        }
        let path = opt_str_arg(&args, &["path", "file", "filePath", "file_path"])
            .ok_or_else(|| "parameter 'path' is required and must be a string".to_string())?;
        let old_text = opt_str_arg(
            &args,
            &["oldText", "old_text", "target", "oldString", "old_string", "find"],
        )
        .ok_or_else(|| "parameter 'oldText' is required and must be a string".to_string())?;
        let new_text = opt_str_arg(
            &args,
            &["newText", "new_text", "replacement", "newString", "new_string", "replace"],
        )
        .ok_or_else(|| "parameter 'newText' is required and must be a string".to_string())?;
        let rel = self.store.stage_edit(path, old_text, new_text)?;
        Ok(json!({ "staged": rel }))
    }
}

struct GetStagedDiffTool {
    store: StagingStore,
}

impl CodemodeTool for GetStagedDiffTool {
    fn name(&self) -> &str {
        "getStagedDiff"
    }

    fn description(&self) -> &str {
        "Returns the unified diff of all staged changes."
    }

    fn execute(&self, _args: Value, _ctx: &ToolContext) -> Result<Value, String> {
        Ok(Value::String(self.store.get_diff()?))
    }
}

struct DiscardStagedTool {
    store: StagingStore,
}

impl CodemodeTool for DiscardStagedTool {
    fn name(&self) -> &str {
        "discardStaged"
    }

    fn description(&self) -> &str {
        "Clears all staged changes without touching disk."
    }

    fn execute(&self, _args: Value, _ctx: &ToolContext) -> Result<Value, String> {
        self.store.discard()?;
        Ok(json!({ "discarded": true }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn staging_write_edit_diff_apply_and_discard() {
        let dir = TempDir::new().unwrap();
        let policy = Arc::new(PathPolicy::new(dir.path()).unwrap());
        let store = StagingStore::new(policy);

        store.stage_write("hello.txt", "line1\nline2\n".into()).unwrap();
        assert!(!dir.path().join("hello.txt").exists());

        store.stage_edit("hello.txt", "line2", "line2-edited").unwrap();
        let diff = store.get_diff().unwrap();
        assert!(diff.contains("+line2-edited"));

        let applied = store.apply().unwrap();
        assert_eq!(applied, vec!["hello.txt"]);
        assert_eq!(
            fs::read_to_string(dir.path().join("hello.txt")).unwrap(),
            "line1\nline2-edited\n"
        );

        // Duplicate match must fail
        store.stage_write("dup.txt", "a\na\n".into()).unwrap();
        assert!(store.stage_edit("dup.txt", "a", "b").is_err());

        // Discard must leave disk clean
        store.discard().unwrap();
        assert!(!dir.path().join("dup.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn preserves_executable_bit_and_case_sensitivity() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let script = dir.path().join("run.sh");
        fs::write(&script, "#!/bin/sh\necho hi\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let policy = Arc::new(PathPolicy::new(dir.path()).unwrap());
        let store = StagingStore::new(policy);

        store.stage_edit("run.sh", "echo hi", "echo bye").unwrap();
        store.stage_write("Foo.txt", "upper".into()).unwrap();
        store.stage_write("foo.txt", "lower".into()).unwrap();
        let applied = store.apply().unwrap();
        assert_eq!(applied.len(), 3);

        let mode = fs::metadata(&script).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
        assert_eq!(fs::read_to_string(dir.path().join("Foo.txt")).unwrap(), "upper");
        assert_eq!(fs::read_to_string(dir.path().join("foo.txt")).unwrap(), "lower");
    }
}
