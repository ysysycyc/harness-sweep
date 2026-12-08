import type {
  CleanupRequest,
  CleanupResult,
  HarnessDescriptor,
  ProcessGuardStatus,
  ScanReport,
} from "../types/sweep";

export interface AppConfig {
  version: string;
  initialHarness: string | null;
  initialDir: string | null;
  platform: string;
  authRequired: boolean;
}

export interface DirectoryEntry {
  name: string;
  path: string;
}

export interface BrowseResponse {
  currentPath: string;
  parentPath: string | null;
  homePath: string | null;
  directories: DirectoryEntry[];
}

// Extract one-time session token from URL query and clean the address bar
function initSessionToken(): string | null {
  try {
    const params = new URLSearchParams(window.location.search);
    const fromUrl = params.get("token");
    if (fromUrl) {
      sessionStorage.setItem("harness-sweep-token", fromUrl);
      params.delete("token");
      const cleanQuery = params.toString();
      const nextUrl =
        window.location.pathname +
        (cleanQuery ? `?${cleanQuery}` : "") +
        window.location.hash;
      window.history.replaceState({}, "", nextUrl);
      return fromUrl;
    }
    return sessionStorage.getItem("harness-sweep-token");
  } catch {
    return null;
  }
}

const sessionToken = initSessionToken();

function authHeaders(extra?: Record<string, string>): Record<string, string> {
  const headers: Record<string, string> = { ...(extra ?? {}) };
  if (sessionToken) {
    headers["X-HarnessSweep-Token"] = sessionToken;
  }
  return headers;
}

async function apiRequest<T>(url: string, init?: RequestInit): Promise<T> {
  const resp = await fetch(url, {
    ...init,
    headers: authHeaders(
      init?.headers as Record<string, string> | undefined
    ),
  });

  if (!resp.ok) {
    let msg = `HTTP ${resp.status}`;
    try {
      const payload = (await resp.json()) as { error?: string };
      if (payload?.error) msg = payload.error;
    } catch {
      // ignore parse failure
    }
    throw new Error(msg);
  }

  return (await resp.json()) as T;
}

export async function getAppConfig(): Promise<AppConfig> {
  return apiRequest<AppConfig>("/api/config");
}

export async function listHarnesses(): Promise<HarnessDescriptor[]> {
  return apiRequest<HarnessDescriptor[]>("/api/harnesses");
}

export async function checkProcessGuard(
  harnessId: string
): Promise<ProcessGuardStatus> {
  const q = new URLSearchParams({ harnessId });
  return apiRequest<ProcessGuardStatus>(`/api/process-guard?${q.toString()}`);
}

export async function scanHarness(
  harnessId: string,
  customDataRoot?: string | null
): Promise<ScanReport> {
  return apiRequest<ScanReport>("/api/scan", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      harnessId,
      customDataRoot: customDataRoot || null,
    }),
  });
}

export async function executeCleanup(
  request: CleanupRequest
): Promise<CleanupResult> {
  return apiRequest<CleanupResult>("/api/clean", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(request),
  });
}

export function buildImagePreviewUrl(
  filePath: string,
  dataRoot: string
): string {
  const q = new URLSearchParams({
    path: filePath,
    dataRoot,
  });
  if (sessionToken) {
    q.set("token", sessionToken);
  }
  return `/api/preview?${q.toString()}`;
}

export async function revealInFileManager(path: string): Promise<void> {
  await apiRequest<{ ok: boolean }>("/api/reveal", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ path }),
  });
}

export async function browseDirectory(path?: string): Promise<BrowseResponse> {
  const q = new URLSearchParams();
  if (path && path.trim()) q.set("path", path.trim());
  const suffix = q.toString() ? `?${q.toString()}` : "";
  return apiRequest<BrowseResponse>(`/api/browse${suffix}`);
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  const decimals = idx === 0 ? 0 : val >= 100 ? 0 : val >= 10 ? 1 : 2;
  return `${val.toFixed(decimals)} ${units[idx]}`;
}

export function formatShortDate(iso: string | null): string {
  if (!iso) return "—";
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) {
    return iso.slice(0, 16);
  }
  const y = parsed.getFullYear();
  const m = String(parsed.getMonth() + 1).padStart(2, "0");
  const d = String(parsed.getDate()).padStart(2, "0");
  const hh = String(parsed.getHours()).padStart(2, "0");
  const mm = String(parsed.getMinutes()).padStart(2, "0");
  return `${y}-${m}-${d} ${hh}:${mm}`;
}
