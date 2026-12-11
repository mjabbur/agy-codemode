pub mod fs_read;
pub mod fs_write;
pub mod git;
pub mod ripwire;

use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone)]
pub struct ToolContext {
    pub cancelled: Arc<AtomicBool>,
    pub deadline: Option<Instant>,
}

impl ToolContext {
    pub fn new(cancelled: Arc<AtomicBool>, deadline: Option<Instant>) -> Self {
        Self {
            cancelled,
            deadline,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        if self.cancelled.load(Ordering::Relaxed) {
            return true;
        }
        if let Some(dl) = self.deadline {
            if Instant::now() >= dl {
                return true;
            }
        }
        false
    }
}

pub trait CodemodeTool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value, String>;
}

/// Extracts a string argument from either a positional JSON string or the first matching key alias.
pub(crate) fn str_arg<'a>(args: &'a Value, keys: &[&str]) -> Option<&'a str> {
    if let Some(s) = args.as_str() {
        return Some(s);
    }
    for key in keys {
        if let Some(s) = args.get(*key).and_then(Value::as_str) {
            return Some(s);
        }
    }
    None
}

/// Extracts an optional string argument from an object by key aliases (ignores positional string).
pub(crate) fn opt_str_arg<'a>(args: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(s) = args.get(*key).and_then(Value::as_str) {
            return Some(s);
        }
    }
    None
}

pub(crate) fn u64_arg(args: &Value, keys: &[&str]) -> Option<u64> {
    for key in keys {
        if let Some(v) = args.get(*key).and_then(Value::as_u64) {
            return Some(v);
        }
    }
    None
}

pub(crate) fn bool_arg(args: &Value, keys: &[&str]) -> Option<bool> {
    for key in keys {
        if let Some(v) = args.get(*key).and_then(Value::as_bool) {
            return Some(v);
        }
    }
    None
}
