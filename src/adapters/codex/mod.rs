pub mod cleaner;
pub mod scanner;
pub mod sqlite;

use crate::adapters::{AdapterError, HarnessAdapter};
use crate::models::{
    CleanupRequest, CleanupResult, HarnessDescriptor, ProcessGuardStatus, ScanReport,
};
use crate::process_guard::inspect_codex_processes;
use std::path::{Path, PathBuf};

pub struct CodexAdapter;

impl CodexAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl HarnessAdapter for CodexAdapter {
    fn descriptor(&self) -> HarnessDescriptor {
        let default_root = self.default_data_root();
        let detected = default_root.as_ref().map(|p| p.is_dir()).unwrap_or(false);
        HarnessDescriptor {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            description: "Sessions, rollout archives, .tmp cache, logs & shared SQLite DBs"
                .to_string(),
            default_path: default_root.map(|p| p.to_string_lossy().to_string()),
            detected,
            implemented: true,
        }
    }

    fn default_data_root(&self) -> Option<PathBuf> {
        // Consistent across macOS (~/.codex) and Windows (%USERPROFILE%\.codex)
        dirs::home_dir().map(|home| home.join(".codex"))
    }

    fn check_process_guard(&self) -> ProcessGuardStatus {
        inspect_codex_processes()
    }

    fn scan(&self, data_root: &Path) -> Result<ScanReport, AdapterError> {
        let guard = self.check_process_guard();
        scanner::scan_codex(data_root, guard)
    }

    fn clean(&self, req: &CleanupRequest) -> Result<CleanupResult, AdapterError> {
        let guard = self.check_process_guard();
        cleaner::execute_codex_cleanup(req, &guard)
    }
}
