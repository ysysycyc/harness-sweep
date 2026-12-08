pub mod cleaner;
pub mod scanner;

use crate::adapters::{AdapterError, HarnessAdapter};
use crate::models::{
    CleanupRequest, CleanupResult, HarnessDescriptor, ProcessGuardStatus, ScanReport,
};
use crate::process_guard::inspect_deepseek_processes;
use std::path::{Path, PathBuf};

pub struct DeepSeekAdapter;

impl DeepSeekAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl HarnessAdapter for DeepSeekAdapter {
    fn descriptor(&self) -> HarnessDescriptor {
        let default_root = self.default_data_root();
        let detected = default_root.as_ref().map(|p| p.is_dir()).unwrap_or(false);
        HarnessDescriptor {
            id: "deepseek".to_string(),
            name: "DeepSeek".to_string(),
            description: "DeepSeek Harness (~/.dsh) sessions, projection caches & workspace index"
                .to_string(),
            default_path: default_root.map(|p| p.to_string_lossy().to_string()),
            detected,
            implemented: true,
        }
    }

    fn default_data_root(&self) -> Option<PathBuf> {
        // Consistent across macOS/Linux (~/.dsh) & Windows (%USERPROFILE%\.dsh)
        dirs::home_dir().map(|home| home.join(".dsh"))
    }

    fn check_process_guard(&self) -> ProcessGuardStatus {
        inspect_deepseek_processes()
    }

    fn scan(&self, data_root: &Path) -> Result<ScanReport, AdapterError> {
        let guard = self.check_process_guard();
        scanner::scan_deepseek(data_root, guard)
    }

    fn clean(&self, req: &CleanupRequest) -> Result<CleanupResult, AdapterError> {
        let guard = self.check_process_guard();
        cleaner::execute_deepseek_cleanup(req, &guard)
    }
}
