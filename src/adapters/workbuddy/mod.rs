pub mod cleaner;
pub mod scanner;
pub mod sqlite;

use crate::adapters::{AdapterError, HarnessAdapter};
use crate::models::{
    CleanupRequest, CleanupResult, HarnessDescriptor, ProcessGuardStatus, ScanReport,
};
use crate::process_guard::inspect_workbuddy_processes;
use std::path::{Path, PathBuf};

pub struct WorkBuddyAdapter;

impl WorkBuddyAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl HarnessAdapter for WorkBuddyAdapter {
    fn descriptor(&self) -> HarnessDescriptor {
        let default_root = self.default_data_root();
        let detected = default_root.as_ref().map(|p| p.is_dir()).unwrap_or(false);
        HarnessDescriptor {
            id: "workbuddy".to_string(),
            name: "WorkBuddy".to_string(),
            description: "Sessions, tool-results, file-history, logs, traces & clipboard screenshots"
                .to_string(),
            default_path: default_root.map(|p| p.to_string_lossy().to_string()),
            detected,
            implemented: true,
        }
    }

    fn default_data_root(&self) -> Option<PathBuf> {
        // Consistent across macOS (~/.workbuddy) & Windows (%USERPROFILE%\.workbuddy)
        dirs::home_dir().map(|home| home.join(".workbuddy"))
    }

    fn check_process_guard(&self) -> ProcessGuardStatus {
        inspect_workbuddy_processes()
    }

    fn scan(&self, data_root: &Path) -> Result<ScanReport, AdapterError> {
        let guard = self.check_process_guard();
        scanner::scan_workbuddy(data_root, guard)
    }

    fn clean(&self, req: &CleanupRequest) -> Result<CleanupResult, AdapterError> {
        let guard = self.check_process_guard();
        cleaner::execute_workbuddy_cleanup(req, &guard)
    }
}
