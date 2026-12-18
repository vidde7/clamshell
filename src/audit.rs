use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::AppError;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditEntry {
    pub timestamp: DateTime<Utc>,
    pub actor: String,
    pub action: String,
    pub detail: String,
    pub ok: bool,
}

#[derive(Debug, Clone)]
pub struct AuditLog {
    path: PathBuf,
}

impl AuditLog {
    pub fn new(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
        }
    }

    pub fn append(&self, actor: &str, action: &str, detail: &str, ok: bool) -> Result<(), AppError> {
        use std::io::Write;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| AppError::Internal(format!("create audit dir: {e}")))?;
        }
        let entry = AuditEntry {
            timestamp: Utc::now(),
            actor: actor.to_string(),
            action: action.to_string(),
            detail: detail.to_string(),
            ok,
        };
        let line = serde_json::to_string(&entry)
            .map_err(|e| AppError::Internal(format!("serialize audit entry: {e}")))?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| AppError::Internal(format!("open audit log: {e}")))?;
        writeln!(file, "{line}")
            .map_err(|e| AppError::Internal(format!("write audit log: {e}")))?;
        Ok(())
    }

    pub fn tail(&self, limit: usize) -> Result<Vec<AuditEntry>, AppError> {
        if !self.path.exists() || limit == 0 {
            return Ok(vec![]);
        }
        let raw = std::fs::read_to_string(&self.path)
            .map_err(|e| AppError::Internal(format!("read audit log: {e}")))?;
        let mut entries: Vec<AuditEntry> = raw
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<AuditEntry>(l).ok())
            .collect();
        if entries.len() > limit {
            entries = entries.split_off(entries.len() - limit);
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_audit_append_and_tail() {
        let dir = TempDir::new().unwrap();
        let log = AuditLog::new(dir.path().join("audit.jsonl"));
        for i in 0..5 {
            log.append("cli", "test", &format!("item-{i}"), true).unwrap();
        }
        let entries = log.tail(3).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].detail, "item-2");
        assert_eq!(entries[1].detail, "item-3");
        assert_eq!(entries[2].detail, "item-4");
    }
}
