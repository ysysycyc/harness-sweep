pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod deepseek;
pub mod workbuddy;

use crate::models::{
    CleanupRequest, CleanupResult, HarnessDescriptor, ProcessGuardStatus, ScanReport,
};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("Harness '{0}' is not implemented yet")]
    NotImplemented(String),
    #[error("Unknown harness '{0}'")]
    UnknownHarness(String),
    #[error("Data root does not exist or is not a directory: {0}")]
    InvalidDataRoot(String),
    #[error("Safety gate blocked operation: {0}")]
    SafetyBlocked(String),
    #[error("Database error: {0}")]
    Database(String),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

pub trait HarnessAdapter: Send + Sync {
    fn descriptor(&self) -> HarnessDescriptor;
    fn default_data_root(&self) -> Option<PathBuf>;
    fn check_process_guard(&self) -> ProcessGuardStatus;
    fn scan(&self, data_root: &Path) -> Result<ScanReport, AdapterError>;
    fn clean(&self, req: &CleanupRequest) -> Result<CleanupResult, AdapterError>;
}

pub struct AdapterRegistry {
    adapters: Vec<Box<dyn HarnessAdapter>>,
}

impl AdapterRegistry {
    pub fn new() -> Self {
        Self {
            adapters: vec![
                Box::new(antigravity::AntigravityAdapter::new()),
                Box::new(claude::ClaudeAdapter::new()),
                Box::new(codex::CodexAdapter::new()),
                Box::new(workbuddy::WorkBuddyAdapter::new()),
                Box::new(deepseek::DeepSeekAdapter::new()),
            ],
        }
    }

    pub fn list_descriptors(&self) -> Vec<HarnessDescriptor> {
        // Preserves registration order: Antigravity, Claude, Codex, WorkBuddy, DeepSeek
        self.adapters.iter().map(|a| a.descriptor()).collect()
    }

    pub fn get(&self, harness_id: &str) -> Result<&dyn HarnessAdapter, AdapterError> {
        let normalized = if harness_id.eq_ignore_ascii_case("claude") {
            "claude-code"
        } else if harness_id.eq_ignore_ascii_case("dsh")
            || harness_id.eq_ignore_ascii_case("deepseek-harness")
        {
            "deepseek"
        } else {
            harness_id
        };
        for adapter in &self.adapters {
            if adapter.descriptor().id == normalized {
                return Ok(adapter.as_ref());
            }
        }
        Err(AdapterError::UnknownHarness(harness_id.to_string()))
    }
}
