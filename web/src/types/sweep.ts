export type AttachmentCategory =
  | "systemLogs"
  | "sessionScratch"
  | "media"
  | "artifactsAndData"
  | "browserSandbox";

export type CleanupMode = "slimKeepSession" | "deleteEntireSession";

export type OrphanKind =
  | "brainDirectory"
  | "tempMediaStorage"
  | "annotationFile"
  | "presenceLock";

export interface HarnessDescriptor {
  id: string;
  name: string;
  description: string;
  defaultPath: string | null;
  detected: boolean;
  implemented: boolean;
}

export interface ProcessInfo {
  pid: number;
  name: string;
  cmdlinePreview: string;
}

export interface ProcessGuardStatus {
  isRunning: boolean;
  blockingProcesses: ProcessInfo[];
  canDeleteSessions: boolean;
  canVacuumDb: boolean;
  canCleanInactiveAttachments: boolean;
}

export interface AttachmentFile {
  path: string;
  relativePath: string;
  name: string;
  extension: string;
  size: number;
  modifiedAt: string | null;
  category: AttachmentCategory;
  isPreviewableImage: boolean;
  sessionId: string;
  sessionTitle: string;
}

export interface CategoryBreakdown {
  category: AttachmentCategory;
  size: number;
  fileCount: number;
}

export interface SessionNode {
  id: string;
  parentId: string | null;
  title: string;
  preview: string;
  workspaceUris: string[];
  projectLabel: string;
  status: string;
  isRunning: boolean;
  archived: boolean;
  pinned: boolean;
  starred: boolean;
  stepCount: number;
  lastModifiedAt: string | null;
  dbPath: string | null;
  dbSize: number;
  dbReclaimableEstimate: number;
  brainPath: string | null;
  attachmentsSize: number;
  totalSize: number;
  treeTotalSize: number;
  treeAttachmentsSize: number;
  treeDbSize: number;
  treeDbReclaimableEstimate: number;
  categoryBreakdown: CategoryBreakdown[];
  files: AttachmentFile[];
  children: SessionNode[];
}

export interface OrphanItem {
  id: string;
  path: string;
  name: string;
  kind: OrphanKind;
  size: number;
  fileCount: number;
  modifiedAt: string | null;
}

export interface AuditCategorySummary {
  key: string;
  size: number;
  itemCount: number;
  requiresOffline: boolean;
}

export interface ScanTotals {
  totalSize: number;
  conversationsDbSize: number;
  dbReclaimableEstimate: number;
  brainAttachmentsSize: number;
  orphansSize: number;
  summariesDbSize: number;
  topLevelSessions: number;
  subagentSessions: number;
  runningSessions: number;
  totalAttachmentFiles: number;
  excludedProjectScratchSize: number;
}

export interface ScanReport {
  harnessId: string;
  dataRoot: string;
  scannedAt: string;
  scanDurationMs: number;
  processGuard: ProcessGuardStatus;
  totals: ScanTotals;
  sessions: SessionNode[];
  orphans: OrphanItem[];
  largeFiles: AttachmentFile[];
  categoryTotals: Partial<Record<AttachmentCategory, number>>;
  auditCategories: AuditCategorySummary[];
  warnings: string[];
}

export interface CleanupRequest {
  harnessId: string;
  dataRoot: string;
  mode: CleanupMode;
  sessionIdsToDelete: string[];
  attachmentPaths: string[];
  orphanPaths: string[];
  sessionIdsToVacuum: string[];
}

export interface CleanupActionEntry {
  target: string;
  action: string;
  freedBytes: number;
}

export interface CleanupSkippedEntry {
  target: string;
  reason: string;
}

export interface CleanupResult {
  mode: CleanupMode;
  freedBytes: number;
  deletedSessions: number;
  deletedFiles: number;
  deletedOrphans: number;
  vacuumedDbs: number;
  succeeded: CleanupActionEntry[];
  skipped: CleanupSkippedEntry[];
  errors: string[];
}
