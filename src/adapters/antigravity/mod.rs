pub mod cleaner;
pub mod pbtxt;
pub mod scanner;
pub mod sqlite;

use crate::adapters::{AdapterError, HarnessAdapter};
use crate::models::{
    CleanupRequest, CleanupResult, HarnessDescriptor, ProcessGuardStatus, ScanReport,
};
use crate::process_guard::inspect_antigravity_processes;
use std::path::{Path, PathBuf};

pub struct AntigravityAdapter;

impl AntigravityAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl HarnessAdapter for AntigravityAdapter {
    fn descriptor(&self) -> HarnessDescriptor {
        let default_root = self.default_data_root();
        let detected = default_root.as_ref().map(|p| p.is_dir()).unwrap_or(false);
        HarnessDescriptor {
            id: "antigravity".to_string(),
            name: "Antigravity".to_string(),
            description: "Sessions, subagents, brain attachments, logs & SQLite fragmentation"
                .to_string(),
            default_path: default_root.map(|p| p.to_string_lossy().to_string()),
            detected,
            implemented: true,
        }
    }

    fn default_data_root(&self) -> Option<PathBuf> {
        // Works consistently across macOS (~/.gemini/antigravity) & Windows (%USERPROFILE%\.gemini\antigravity)
        dirs::home_dir().map(|home| home.join(".gemini").join("antigravity"))
    }

    fn check_process_guard(&self) -> ProcessGuardStatus {
        inspect_antigravity_processes()
    }

    fn scan(&self, data_root: &Path) -> Result<ScanReport, AdapterError> {
        let guard = self.check_process_guard();
        scanner::scan_antigravity(data_root, guard)
    }

    fn clean(&self, req: &CleanupRequest) -> Result<CleanupResult, AdapterError> {
        let guard = self.check_process_guard();
        cleaner::execute_antigravity_cleanup(req, &guard)
    }
}
