use crate::adapters::AdapterRegistry;
use crate::models::CleanupRequest;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};
use url::Url;

const MAX_PREVIEW_BYTES: u64 = 25 * 1024 * 1024; // 25 MiB

include!(concat!(env!("OUT_DIR"), "/embedded_assets.rs"));

#[derive(Clone)]
pub struct ServerOptions {
    pub host: String,
    pub port: u16,
    pub initial_dir: Option<String>,
    pub initial_harness: Option<String>,
    pub open_browser: bool,
    pub auth_token: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppConfigResponse {
    version: String,
    initial_harness: Option<String>,
    initial_dir: Option<String>,
    platform: String,
    auth_required: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScanBody {
    harness_id: String,
    custom_data_root: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RevealBody {
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DirectoryEntry {
    name: String,
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BrowseResponse {
    current_path: String,
    parent_path: Option<String>,
    home_path: Option<String>,
    directories: Vec<DirectoryEntry>,
}

pub fn run_server(opts: ServerOptions) -> Result<(), Box<dyn std::error::Error>> {
    let bind_addr = format!("{}:{}", opts.host, opts.port);
    let server = Server::http(&bind_addr)
        .map_err(|e| format!("Failed to bind local server on {bind_addr}: {e}"))?;

    let actual_addr = server.server_addr().to_ip().unwrap_or_else(|| {
        format!("{}:{}", opts.host, opts.port)
            .parse()
            .expect("valid socket addr")
    });

    let base_url = format!("http://{actual_addr}");
    let launch_url = match &opts.auth_token {
        Some(tok) => format!("{base_url}/?token={tok}"),
        None => base_url.clone(),
    };

    println!();
    println!("  HarnessSweep v{}", env!("CARGO_PKG_VERSION"));
    println!("  Local Web UI: {launch_url}");
    if let Some(ref d) = opts.initial_dir {
        println!("  Data Root:    {d}");
    }
    println!("  Press Ctrl+C to stop.");
    println!();

    if opts.open_browser {
        if let Err(err) = open::that(&launch_url) {
            eprintln!("Note: Could not auto-open browser ({err}). Open the URL above manually.");
        }
    }

    let opts = Arc::new(opts);

    for request in server.incoming_requests() {
        let opts_clone = Arc::clone(&opts);
        std::thread::spawn(move || {
            handle_request(request, &opts_clone);
        });
    }

    Ok(())
}

fn handle_request(mut req: Request, opts: &ServerOptions) {
    let raw_url = req.url().to_string();
    let parsed = Url::parse(&format!("http://localhost{raw_url}")).ok();
    let path = parsed
        .as_ref()
        .map(|u| u.path().to_string())
        .unwrap_or_else(|| raw_url.clone());
    let query: HashMap<String, String> = parsed
        .as_ref()
        .map(|u| u.query_pairs().into_owned().collect())
        .unwrap_or_default();

    // Handle CORS preflight cleanly for local Vite dev workflow
    if *req.method() == Method::Options {
        let resp = Response::empty(204)
            .with_header(header("Access-Control-Allow-Origin", "*"))
            .with_header(header(
                "Access-Control-Allow-Headers",
                "Content-Type, X-HarnessSweep-Token",
            ))
            .with_header(header("Access-Control-Allow-Methods", "GET, POST, OPTIONS"));
        let _ = req.respond(resp);
        return;
    }

    if path.starts_with("/api/") {
        if !check_auth(&req, &query, opts.auth_token.as_deref()) {
            let _ = req.respond(json_error(401, "Unauthorized: invalid or missing session token"));
            return;
        }

        let response = match (req.method(), path.as_str()) {
            (Method::Get, "/api/config") => json_ok(&AppConfigResponse {
                version: env!("CARGO_PKG_VERSION").to_string(),
                initial_harness: opts.initial_harness.clone(),
                initial_dir: opts.initial_dir.clone(),
                platform: std::env::consts::OS.to_string(),
                auth_required: opts.auth_token.is_some(),
            }),
            (Method::Get, "/api/harnesses") => {
                let list = AdapterRegistry::new().list_descriptors();
                json_ok(&list)
            }
            (Method::Get, "/api/process-guard") => {
                let harness_id = query
                    .get("harnessId")
                    .cloned()
                    .unwrap_or_else(|| "antigravity".to_string());
                let registry = AdapterRegistry::new();
                match registry.get(&harness_id) {
                    Ok(adapter) => json_ok(&adapter.check_process_guard()),
                    Err(e) => json_error(400, &e.to_string()),
                }
            }
            (Method::Post, "/api/scan") => match read_json_body::<ScanBody>(&mut req) {
                Ok(body) => {
                    let registry = AdapterRegistry::new();
                    match registry.get(&body.harness_id) {
                        Ok(adapter) => {
                            let root = match body
                                .custom_data_root
                                .filter(|s| !s.trim().is_empty())
                            {
                                Some(p) => PathBuf::from(p),
                                None => match adapter.default_data_root() {
                                    Some(p) => p,
                                    None => {
                                        let _ = req.respond(json_error(
                                            400,
                                            "Unable to resolve default data directory",
                                        ));
                                        return;
                                    }
                                },
                            };
                            match adapter.scan(&root) {
                                Ok(report) => json_ok(&report),
                                Err(e) => json_error(400, &e.to_string()),
                            }
                        }
                        Err(e) => json_error(400, &e.to_string()),
                    }
                }
                Err(e) => json_error(400, &e),
            },
            (Method::Post, "/api/clean") => match read_json_body::<CleanupRequest>(&mut req) {
                Ok(body) => {
                    let registry = AdapterRegistry::new();
                    match registry.get(&body.harness_id) {
                        Ok(adapter) => match adapter.clean(&body) {
                            Ok(result) => json_ok(&result),
                            Err(e) => json_error(400, &e.to_string()),
                        },
                        Err(e) => json_error(400, &e.to_string()),
                    }
                }
                Err(e) => json_error(400, &e),
            },
            (Method::Get, "/api/preview") => handle_preview(&query),
            (Method::Post, "/api/reveal") => match read_json_body::<RevealBody>(&mut req) {
                Ok(body) => match reveal_in_file_manager(&body.path) {
                    Ok(()) => json_ok(&serde_json::json!({ "ok": true })),
                    Err(e) => json_error(400, &e),
                },
                Err(e) => json_error(400, &e),
            },
            (Method::Get, "/api/browse") => handle_browse(&query),
            _ => json_error(404, "API route not found"),
        };

        let _ = req.respond(response);
        return;
    }

    // Serve embedded frontend assets
    serve_static(req, &path);
}

fn check_auth(req: &Request, query: &HashMap<String, String>, expected: Option<&str>) -> bool {
    let Some(secret) = expected else {
        return true;
    };
    if let Some(qtok) = query.get("token") {
        if qtok == secret {
            return true;
        }
    }
    for h in req.headers() {
        if h.field
            .as_str()
            .as_str()
            .eq_ignore_ascii_case("x-harnesssweep-token")
            && h.value.as_str() == secret
        {
            return true;
        }
    }
    false
}

fn handle_preview(query: &HashMap<String, String>) -> Response<Cursor<Vec<u8>>> {
    let Some(file_path) = query.get("path") else {
        return json_error(400, "Missing 'path' parameter");
    };
    let Some(data_root) = query.get("dataRoot") else {
        return json_error(400, "Missing 'dataRoot' parameter");
    };

    let Ok(root) = fs::canonicalize(data_root) else {
        return json_error(400, "Invalid dataRoot");
    };
    let Ok(target) = fs::canonicalize(file_path) else {
        return json_error(404, "File not found");
    };
    if !target.starts_with(&root) || !target.is_file() {
        return json_error(403, "Preview path is outside active data root");
    }

    let Ok(meta) = fs::metadata(&target) else {
        return json_error(404, "Cannot read file metadata");
    };
    if meta.len() > MAX_PREVIEW_BYTES {
        return json_error(413, "Image exceeds 25 MB inline preview limit");
    }

    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        _ => return json_error(415, "Unsupported image format"),
    };

    match fs::read(&target) {
        Ok(bytes) => Response::from_data(bytes)
            .with_status_code(StatusCode(200))
            .with_header(header("Content-Type", mime))
            .with_header(header("Cache-Control", "private, max-age=300")),
        Err(e) => json_error(500, &format!("Failed to read image: {e}")),
    }
}

fn handle_browse(query: &HashMap<String, String>) -> Response<Cursor<Vec<u8>>> {
    let home = dirs::home_dir();
    let target = query
        .get("path")
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| home.clone())
        .unwrap_or_else(|| PathBuf::from("."));

    let resolved = if target.is_dir() {
        target
    } else if let Some(parent) = target.parent() {
        if parent.is_dir() {
            parent.to_path_buf()
        } else {
            home.clone().unwrap_or_else(|| PathBuf::from("."))
        }
    } else {
        home.clone().unwrap_or_else(|| PathBuf::from("."))
    };

    let current = fs::canonicalize(&resolved).unwrap_or(resolved);
    let parent_path = current
        .parent()
        .map(|p| p.to_string_lossy().to_string());

    let mut directories = Vec::new();
    if let Ok(entries) = fs::read_dir(&current) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let name = entry.file_name().to_string_lossy().to_string();
                directories.push(DirectoryEntry {
                    name,
                    path: p.to_string_lossy().to_string(),
                });
            }
        }
    }

    directories.sort_by(|a, b| {
        let a_dot = a.name.starts_with('.');
        let b_dot = b.name.starts_with('.');
        a_dot
            .cmp(&b_dot)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    json_ok(&BrowseResponse {
        current_path: current.to_string_lossy().to_string(),
        parent_path,
        home_path: home.map(|h| h.to_string_lossy().to_string()),
        directories,
    })
}

fn serve_static(req: Request, path: &str) {
    let trimmed = path.trim_start_matches('/');
    let asset_path = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };

    let file = get_embedded_asset(asset_path).or_else(|| get_embedded_asset("index.html"));
    match file {
        Some(bytes) => {
            let mime = mime_for_path(asset_path);
            let resp = Response::from_data(bytes.to_vec())
                .with_status_code(StatusCode(200))
                .with_header(header("Content-Type", mime));
            let _ = req.respond(resp);
        }
        None => {
            let _ = req.respond(
                Response::from_string(
                    "Frontend assets not embedded. Run `pnpm build` in web/ before building.",
                )
                .with_status_code(StatusCode(404)),
            );
        }
    }
}

fn mime_for_path(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "json" => "application/json; charset=utf-8",
        "woff2" => "font/woff2",
        _ => "text/html; charset=utf-8",
    }
}

fn read_json_body<T: for<'de> Deserialize<'de>>(req: &mut Request) -> Result<T, String> {
    let mut body = String::new();
    req.as_reader()
        .read_to_string(&mut body)
        .map_err(|e| format!("Failed reading request body: {e}"))?;
    serde_json::from_str(&body).map_err(|e| format!("Invalid JSON body: {e}"))
}

fn json_ok<T: Serialize>(data: &T) -> Response<Cursor<Vec<u8>>> {
    let bytes = serde_json::to_vec(data).unwrap_or_else(|_| b"{}".to_vec());
    Response::from_data(bytes)
        .with_status_code(StatusCode(200))
        .with_header(header("Content-Type", "application/json; charset=utf-8"))
        .with_header(header("Access-Control-Allow-Origin", "*"))
}

fn json_error(code: u16, message: &str) -> Response<Cursor<Vec<u8>>> {
    let bytes = serde_json::to_vec(&serde_json::json!({ "error": message }))
        .unwrap_or_else(|_| b"{\"error\":\"unknown\"}".to_vec());
    Response::from_data(bytes)
        .with_status_code(StatusCode(code))
        .with_header(header("Content-Type", "application/json; charset=utf-8"))
        .with_header(header("Access-Control-Allow-Origin", "*"))
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid HTTP header")
}

pub fn reveal_in_file_manager(path: &str) -> Result<(), String> {
    let target = PathBuf::from(path);
    if !target.exists() {
        return Err(format!("Path does not exist: {path}"));
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-R", path])
            .spawn()
            .map_err(|e| format!("Failed to open Finder: {e}"))?;
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(format!("/select,{}", path))
            .spawn()
            .map_err(|e| format!("Failed to open Explorer: {e}"))?;
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let dir = if target.is_dir() {
            target
        } else {
            target.parent().map(|p| p.to_path_buf()).unwrap_or(target)
        };
        Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("Failed to open file manager: {e}"))?;
    }

    Ok(())
}
