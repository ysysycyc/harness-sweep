use crate::models::{ProcessGuardStatus, ProcessInfo};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Checks if Antigravity host or language_server processes are running.
/// Used to enforce tiered safety gating across macOS and Windows.
pub fn inspect_antigravity_processes() -> ProcessGuardStatus {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );

    let self_pid = std::process::id();
    let mut blockers = Vec::new();

    for (pid, proc_info) in sys.processes() {
        let pid_u32 = pid.as_u32();
        if pid_u32 == self_pid {
            continue;
        }

        let name = proc_info.name().to_string_lossy().to_string();
        let name_lower = name.to_ascii_lowercase();
        let exe_str = proc_info
            .exe()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let cmd_joined = proc_info
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        let cmd_lower = cmd_joined.to_ascii_lowercase();

        // Ignore our own app if another instance or dev runner exists
        if name_lower.contains("harness-sweep") || name_lower.contains("harnesssweep") {
            continue;
        }

        let is_antigravity_app = name_lower == "antigravity"
            || name_lower == "antigravity.exe"
            || name_lower.starts_with("antigravity helper")
            || exe_str.contains("antigravity.app")
            || exe_str.ends_with("antigravity.exe");

        let is_antigravity_ls = (name_lower.contains("language_server")
            || name_lower.contains("antigravity_ls"))
            && (exe_str.contains("antigravity")
                || cmd_lower.contains("antigravity")
                || cmd_lower.contains(".gemini/antigravity")
                || cmd_lower.contains(".gemini\\antigravity"));

        if is_antigravity_app || is_antigravity_ls {
            let preview = if cmd_joined.len() > 120 {
                format!("{}...", &cmd_joined[..120])
            } else {
                cmd_joined
            };
            blockers.push(ProcessInfo {
                pid: pid_u32,
                name,
                cmdline_preview: preview,
            });
        }
    }

    blockers.sort_by_key(|p| p.pid);
    let is_running = !blockers.is_empty();

    ProcessGuardStatus {
        is_running,
        blocking_processes: blockers,
        can_delete_sessions: !is_running,
        can_vacuum_db: !is_running,
        can_clean_inactive_attachments: true,
    }
}

/// Checks if OpenAI Codex CLI, Desktop app, or app-server processes are running.
pub fn inspect_codex_processes() -> ProcessGuardStatus {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );

    let self_pid = std::process::id();
    let mut blockers = Vec::new();

    for (pid, proc_info) in sys.processes() {
        let pid_u32 = pid.as_u32();
        if pid_u32 == self_pid {
            continue;
        }

        let name = proc_info.name().to_string_lossy().to_string();
        let name_lower = name.to_ascii_lowercase();
        let exe_str = proc_info
            .exe()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let cmd_joined = proc_info
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        let cmd_lower = cmd_joined.to_ascii_lowercase();

        if name_lower.contains("harness-sweep") || name_lower.contains("harnesssweep") {
            continue;
        }

        let is_codex_app = name_lower == "codex"
            || name_lower == "codex.exe"
            || name_lower.starts_with("codex helper")
            || name_lower.starts_with("codex-app-server")
            || exe_str.contains("codex.app")
            || exe_str.ends_with("/codex")
            || exe_str.ends_with("\\codex.exe");

        let is_codex_cli = (name_lower == "node" || name_lower == "node.exe")
            && (cmd_lower.contains("@openai/codex") || cmd_lower.contains("/bin/codex"));

        if is_codex_app || is_codex_cli {
            let preview = if cmd_joined.len() > 120 {
                format!("{}...", &cmd_joined[..120])
            } else {
                cmd_joined
            };
            blockers.push(ProcessInfo {
                pid: pid_u32,
                name,
                cmdline_preview: preview,
            });
        }
    }

    blockers.sort_by_key(|p| p.pid);
    let is_running = !blockers.is_empty();

    ProcessGuardStatus {
        is_running,
        blocking_processes: blockers,
        can_delete_sessions: !is_running,
        can_vacuum_db: !is_running,
        can_clean_inactive_attachments: true,
    }
}

/// Checks if Claude Code CLI or Claude Desktop processes are running.
pub fn inspect_claude_processes() -> ProcessGuardStatus {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );

    let self_pid = std::process::id();
    let mut blockers = Vec::new();

    for (pid, proc_info) in sys.processes() {
        let pid_u32 = pid.as_u32();
        if pid_u32 == self_pid {
            continue;
        }

        let name = proc_info.name().to_string_lossy().to_string();
        let name_lower = name.to_ascii_lowercase();
        let exe_str = proc_info
            .exe()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let cmd_joined = proc_info
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        let cmd_lower = cmd_joined.to_ascii_lowercase();

        if name_lower.contains("harness-sweep") || name_lower.contains("harnesssweep") {
            continue;
        }

        let is_claude_bin = name_lower == "claude"
            || name_lower == "claude.exe"
            || exe_str.ends_with("/claude")
            || exe_str.ends_with("\\claude.exe");

        let is_claude_node = (name_lower == "node" || name_lower == "node.exe")
            && (cmd_lower.contains("@anthropic-ai/claude-code")
                || cmd_lower.contains("claude-code/cli"));

        if is_claude_bin || is_claude_node {
            let preview = if cmd_joined.len() > 120 {
                format!("{}...", &cmd_joined[..120])
            } else {
                cmd_joined
            };
            blockers.push(ProcessInfo {
                pid: pid_u32,
                name,
                cmdline_preview: preview,
            });
        }
    }

    blockers.sort_by_key(|p| p.pid);
    let is_running = !blockers.is_empty();

    ProcessGuardStatus {
        is_running,
        blocking_processes: blockers,
        can_delete_sessions: !is_running,
        can_vacuum_db: !is_running,
        can_clean_inactive_attachments: true,
    }
}

/// Checks if Tencent WorkBuddy desktop app or helper processes are running.
pub fn inspect_workbuddy_processes() -> ProcessGuardStatus {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );

    let self_pid = std::process::id();
    let mut blockers = Vec::new();

    for (pid, proc_info) in sys.processes() {
        let pid_u32 = pid.as_u32();
        if pid_u32 == self_pid {
            continue;
        }

        let name = proc_info.name().to_string_lossy().to_string();
        let name_lower = name.to_ascii_lowercase();
        let exe_str = proc_info
            .exe()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let cmd_joined = proc_info
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        let cmd_lower = cmd_joined.to_ascii_lowercase();

        if name_lower.contains("harness-sweep") || name_lower.contains("harnesssweep") {
            continue;
        }

        let is_workbuddy = name_lower == "workbuddy"
            || name_lower == "workbuddy.exe"
            || name_lower.starts_with("workbuddy helper")
            || exe_str.contains("workbuddy.app")
            || exe_str.contains(".workbuddy")
            || cmd_lower.contains(".workbuddy/binaries")
            || cmd_lower.contains(".workbuddy\\binaries");

        if is_workbuddy {
            let preview = if cmd_joined.len() > 120 {
                format!("{}...", &cmd_joined[..120])
            } else {
                cmd_joined
            };
            blockers.push(ProcessInfo {
                pid: pid_u32,
                name,
                cmdline_preview: preview,
            });
        }
    }

    blockers.sort_by_key(|p| p.pid);
    let is_running = !blockers.is_empty();

    ProcessGuardStatus {
        is_running,
        blocking_processes: blockers,
        can_delete_sessions: !is_running,
        can_vacuum_db: !is_running,
        can_clean_inactive_attachments: true,
    }
}

/// Checks if DeepSeek Harness desktop app or CLI (`dsh`) processes are running.
pub fn inspect_deepseek_processes() -> ProcessGuardStatus {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );

    let self_pid = std::process::id();
    let mut blockers = Vec::new();

    for (pid, proc_info) in sys.processes() {
        let pid_u32 = pid.as_u32();
        if pid_u32 == self_pid {
            continue;
        }

        let name = proc_info.name().to_string_lossy().to_string();
        let name_lower = name.to_ascii_lowercase();
        let exe_str = proc_info
            .exe()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let cmd_joined = proc_info
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        let cmd_lower = cmd_joined.to_ascii_lowercase();

        if name_lower.contains("harness-sweep") || name_lower.contains("harnesssweep") {
            continue;
        }

        let is_dsh = name_lower == "dsh"
            || name_lower == "dsh.exe"
            || name_lower.contains("deepseek harness")
            || name_lower.contains("dsh-desktop")
            || exe_str.contains("deepseek harness.app")
            || exe_str.ends_with("/dsh")
            || exe_str.ends_with("\\dsh.exe")
            || cmd_lower.contains("@deepseek-ai/dsh");

        if is_dsh {
            let preview = if cmd_joined.len() > 120 {
                format!("{}...", &cmd_joined[..120])
            } else {
                cmd_joined
            };
            blockers.push(ProcessInfo {
                pid: pid_u32,
                name,
                cmdline_preview: preview,
            });
        }
    }

    blockers.sort_by_key(|p| p.pid);
    let is_running = !blockers.is_empty();

    ProcessGuardStatus {
        is_running,
        blocking_processes: blockers,
        can_delete_sessions: !is_running,
        can_vacuum_db: !is_running,
        can_clean_inactive_attachments: true,
    }
}
