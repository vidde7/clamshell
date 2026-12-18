use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use sysinfo::Disks;

use crate::error::AppError;

#[derive(Debug, Clone, Serialize)]
pub struct VolumeInfo {
    pub name: String,
    pub mount_point: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
}

pub fn storage_overview() -> Result<Vec<VolumeInfo>, AppError> {
    let disks = Disks::new_with_refreshed_list();
    Ok(disks
        .iter()
        .map(|d| VolumeInfo {
            name: d.name().to_string_lossy().to_string(),
            mount_point: d.mount_point().to_string_lossy().to_string(),
            file_system: d.file_system().to_string_lossy().to_string(),
            total_bytes: d.total_space(),
            available_bytes: d.available_space(),
        })
        .collect())
}

pub fn resolve_sandboxed_path(allowed_roots: &[PathBuf], requested: &Path) -> Result<PathBuf, AppError> {
    if allowed_roots.is_empty() {
        return Err(AppError::Forbidden("No allowed_roots configured".into()));
    }
    let resolved = if requested.exists() {
        std::fs::canonicalize(requested)
            .map_err(|e| AppError::Forbidden(format!("Invalid path: {e}")))?
    } else {
        let mut ancestor = requested.to_path_buf();
        let mut tail = Vec::new();
        while !ancestor.exists() {
            let name = ancestor
                .file_name()
                .ok_or_else(|| AppError::Forbidden("Invalid target path".into()))?
                .to_os_string();
            tail.push(name);
            if !ancestor.pop() {
                return Err(AppError::Forbidden("Path has no existing ancestor".into()));
            }
        }
        let mut base = std::fs::canonicalize(&ancestor)
            .map_err(|e| AppError::Forbidden(format!("Invalid ancestor: {e}")))?;
        for seg in tail.into_iter().rev() {
            for comp in Path::new(&seg).components() {
                match comp {
                    Component::Normal(c) => base.push(c),
                    _ => return Err(AppError::Forbidden("Path traversal not allowed".into())),
                }
            }
        }
        base
    };

    for root in allowed_roots {
        if let Ok(canon_root) = std::fs::canonicalize(root) {
            if resolved.starts_with(&canon_root) {
                return Ok(resolved);
            }
        }
    }
    Err(AppError::Forbidden(format!(
        "Path '{}' is outside configured allowed_roots",
        requested.display()
    )))
}

pub fn list_dir(allowed_roots: &[PathBuf], dir: &Path) -> Result<Vec<FileEntry>, AppError> {
    let canon = resolve_sandboxed_path(allowed_roots, dir)?;
    if !canon.is_dir() {
        return Err(AppError::BadRequest("Target is not a directory".into()));
    }
    let mut entries = Vec::new();
    let rd = std::fs::read_dir(&canon)
        .map_err(|e| AppError::Internal(format!("read_dir failed: {e}")))?;
    for entry in rd.flatten() {
        let path = entry.path();
        let meta = entry.metadata().ok();
        entries.push(FileEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            path: path.to_string_lossy().to_string(),
            is_dir: meta.as_ref().map(|m| m.is_dir()).unwrap_or(false),
            size_bytes: meta.as_ref().map(|m| m.len()).unwrap_or(0),
        });
    }
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
    Ok(entries)
}

pub fn read_file_text(allowed_roots: &[PathBuf], path: &Path) -> Result<String, AppError> {
    let canon = resolve_sandboxed_path(allowed_roots, path)?;
    let meta = std::fs::metadata(&canon)
        .map_err(|e| AppError::NotFound(format!("stat failed: {e}")))?;
    if meta.len() > 2 * 1024 * 1024 {
        return Err(AppError::BadRequest("File exceeds 2 MiB text preview limit".into()));
    }
    std::fs::read_to_string(&canon)
        .map_err(|e| AppError::BadRequest(format!("Cannot read UTF-8 text: {e}")))
}

pub fn write_file_text(allowed_roots: &[PathBuf], path: &Path, content: &str) -> Result<(), AppError> {
    let canon = resolve_sandboxed_path(allowed_roots, path)?;
    std::fs::write(&canon, content)
        .map_err(|e| AppError::Internal(format!("write file failed: {e}")))
}

pub fn delete_path(allowed_roots: &[PathBuf], path: &Path) -> Result<(), AppError> {
    let canon = resolve_sandboxed_path(allowed_roots, path)?;
    if canon.is_dir() {
        std::fs::remove_dir_all(&canon)
            .map_err(|e| AppError::Internal(format!("remove_dir_all failed: {e}")))
    } else {
        std::fs::remove_file(&canon)
            .map_err(|e| AppError::Internal(format!("remove_file failed: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_resolve_sandboxed_path_rejects_traversal_and_outside_roots() {
        let root = TempDir::new().unwrap();
        let outside = TempDir::new().unwrap();
        let allowed = vec![root.path().to_path_buf()];

        let escape_1 = root.path().join("..").join(outside.path().file_name().unwrap());
        assert!(matches!(
            resolve_sandboxed_path(&allowed, &escape_1),
            Err(AppError::Forbidden(_))
        ));

        let escape_2 = PathBuf::from(r"C:\Windows\System32");
        assert!(matches!(
            resolve_sandboxed_path(&allowed, &escape_2),
            Err(AppError::Forbidden(_))
        ));

        let inside = root.path().join("hello.txt");
        std::fs::write(&inside, "hi").unwrap();
        assert!(resolve_sandboxed_path(&allowed, &inside).is_ok());
    }
}
