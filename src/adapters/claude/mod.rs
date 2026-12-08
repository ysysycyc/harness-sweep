pub mod cleaner;
pub mod scanner;

use crate::adapters::{AdapterError, HarnessAdapter};
use crate::models::{
    CleanupRequest, CleanupResult, HarnessDescriptor, ProcessGuardStatus, ScanReport,
};
use crate::process_guard::inspect_claude_processes;
use std::path::{Path, PathBuf};

pub struct ClaudeAdapter;

impl ClaudeAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl HarnessAdapter for ClaudeAdapter {
    fn descriptor(&self) -> HarnessDescriptor {
        let default_root = self.default_data_root();
        let detected = default_root.as_ref().map(|p| p.is_dir()).unwrap_or(false);
        HarnessDescriptor {
            id: "claude-code".to_string(),
            name: "Claude".to_string(),
            description: "Sessions JSONL, subagents, file-history, paste-cache & debug logs"
                .to_string(),
            default_path: default_root.map(|p| p.to_string_lossy().to_string()),
            detected,
            implemented: true,
        }
    }

    fn default_data_root(&self) -> Option<PathBuf> {
        dirs::home_dir().map(|home| home.join(".claude"))
    }

    fn check_process_guard(&self) -> ProcessGuardStatus {
        inspect_claude_processes()
    }

    fn scan(&self, data_root: &Path) -> Result<ScanReport, AdapterError> {
        let guard = self.check_process_guard();
        scanner::scan_claude(data_root, guard)
    }

    fn clean(&self, req: &CleanupRequest) -> Result<CleanupResult, AdapterError> {
        let guard = self.check_process_guard();
        cleaner::execute_claude_cleanup(req, &guard)
    }
}
