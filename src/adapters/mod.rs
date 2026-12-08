pub mod antigravity;
pub mod codex;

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
                Box::new(codex::CodexAdapter::new()),
            ],
        }
    }

    pub fn list_descriptors(&self) -> Vec<HarnessDescriptor> {
        let mut by_id: std::collections::HashMap<String, HarnessDescriptor> = self
            .adapters
            .iter()
            .map(|a| {
                let d = a.descriptor();
                (d.id.clone(), d)
            })
            .collect();

        // Keep clean display order: Antigravity, Claude, Codex
        let mut list = Vec::new();
        if let Some(agy) = by_id.remove("antigravity") {
            list.push(agy);
        }
        list.push(HarnessDescriptor {
            id: "claude-code".to_string(),
            name: "Claude".to_string(),
            description: "Coming soon: ~/.claude sessions, paste-cache & tool outputs".to_string(),
            default_path: dirs::home_dir().map(|h| h.join(".claude").to_string_lossy().to_string()),
            detected: dirs::home_dir()
                .map(|h| h.join(".claude").is_dir())
                .unwrap_or(false),
            implemented: false,
        });
        if let Some(cdx) = by_id.remove("codex") {
            list.push(cdx);
        }

        list
    }

    pub fn get(&self, harness_id: &str) -> Result<&dyn HarnessAdapter, AdapterError> {
        for adapter in &self.adapters {
            if adapter.descriptor().id == harness_id {
                return Ok(adapter.as_ref());
            }
        }
        if harness_id == "claude-code" {
            return Err(AdapterError::NotImplemented(harness_id.to_string()));
        }
        Err(AdapterError::UnknownHarness(harness_id.to_string()))
    }
}
