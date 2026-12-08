import type {
  AttachmentCategory,
  AttachmentFile,
  CleanupMode,
  ScanReport,
  SessionNode,
} from "../types/sweep";

export interface SelectionState {
  sessionIds: Set<string>;
  attachmentPaths: Set<string>;
  orphanPaths: Set<string>;
  vacuumSessionIds: Set<string>;
}

export function emptySelection(): SelectionState {
  return {
    sessionIds: new Set(),
    attachmentPaths: new Set(),
    orphanPaths: new Set(),
    vacuumSessionIds: new Set(),
  };
}

export function flattenSessions(nodes: SessionNode[]): SessionNode[] {
  const out: SessionNode[] = [];
  const walk = (list: SessionNode[]) => {
    for (const n of list) {
      out.push(n);
      if (n.children.length > 0) walk(n.children);
    }
  };
  walk(nodes);
  return out;
}

export function collectSubtreeSessionIds(node: SessionNode): string[] {
  const ids: string[] = [node.id];
  for (const child of node.children) {
    ids.push(...collectSubtreeSessionIds(child));
  }
  return ids;
}

export function collectSubtreeFiles(
  node: SessionNode,
  category?: AttachmentCategory
): AttachmentFile[] {
  const out: AttachmentFile[] = [];
  const walk = (n: SessionNode) => {
    if (!n.isRunning) {
      for (const f of n.files) {
        if (!category || f.category === category) {
          out.push(f);
        }
      }
    }
    for (const c of n.children) walk(c);
  };
  walk(node);
  return out;
}

export interface CleanupPlanPreview {
  effectiveSessionIdsToDelete: string[];
  effectiveAttachmentPaths: string[];
  effectiveOrphanPaths: string[];
  effectiveVacuumSessionIds: string[];
  estimatedFreedBytes: number;
  requiresOffline: boolean;
  previewLines: { label: string; detail: string; bytes: number; kind: string }[];
  totalOperations: number;
}

export function buildCleanupPlanPreview(
  report: ScanReport | null,
  sel: SelectionState,
  mode: CleanupMode
): CleanupPlanPreview {
  if (!report) {
    return {
      effectiveSessionIdsToDelete: [],
      effectiveAttachmentPaths: [],
      effectiveOrphanPaths: [],
      effectiveVacuumSessionIds: [],
      estimatedFreedBytes: 0,
      requiresOffline: false,
      previewLines: [],
      totalOperations: 0,
    };
  }

  const allSessions = flattenSessions(report.sessions);
  const byId = new Map<string, SessionNode>();
  const fileByPath = new Map<string, AttachmentFile>();
  for (const s of allSessions) {
    byId.set(s.id, s);
    for (const f of s.files) {
      fileByPath.set(f.path, f);
    }
  }
  const orphanByPath = new Map(report.orphans.map((o) => [o.path, o]));

  const expandedDeleted = new Set<string>();
  const previewLines: {
    label: string;
    detail: string;
    bytes: number;
    kind: string;
  }[] = [];
  let estimatedFreedBytes = 0;

  // 1. Entire sessions (only in DeleteEntireSession mode; skip synthetic __codex_db__: entries)
  if (mode === "deleteEntireSession") {
    for (const id of sel.sessionIds) {
      if (id.startsWith("__codex_db__:")) continue;
      const node = byId.get(id);
      if (!node || node.isRunning) continue;
      for (const subId of collectSubtreeSessionIds(node)) {
        if (subId.startsWith("__codex_db__:")) continue;
        const subNode = byId.get(subId);
        if (subNode && !subNode.isRunning) {
          expandedDeleted.add(subId);
        }
      }
    }

    for (const id of expandedDeleted) {
      const node = byId.get(id);
      if (!node) continue;
      estimatedFreedBytes += node.totalSize;
      previewLines.push({
        label: node.title,
        detail: `${node.id} (.db + brain + index)`,
        bytes: node.totalSize,
        kind: "session",
      });
    }
  }

  // 2. Selected attachment files (exclude ones belonging to already-deleted or running sessions)
  const effectiveAttachmentPaths: string[] = [];
  const filePathSet = new Set<string>(sel.attachmentPaths);

  // In SlimKeepSession mode, if user checked whole sessions in the left tree, also include their attachments & reclaimable DBs
  const extraVacuumFromSessions = new Set<string>();
  if (mode === "slimKeepSession") {
    for (const id of sel.sessionIds) {
      const node = byId.get(id);
      if (!node || node.isRunning) continue;
      for (const f of collectSubtreeFiles(node)) {
        filePathSet.add(f.path);
      }
      for (const subId of collectSubtreeSessionIds(node)) {
        const subNode = byId.get(subId);
        if (subNode && !subNode.isRunning && subNode.dbReclaimableEstimate > 0) {
          extraVacuumFromSessions.add(subId);
        }
      }
    }
  }

  for (const path of filePathSet) {
    const f = fileByPath.get(path);
    if (!f) continue;
    if (expandedDeleted.has(f.sessionId)) continue;
    const owner = byId.get(f.sessionId);
    if (owner?.isRunning) continue;
    effectiveAttachmentPaths.push(path);
    estimatedFreedBytes += f.size;
    previewLines.push({
      label: f.name,
      detail: `${f.sessionTitle} / ${f.relativePath}`,
      bytes: f.size,
      kind: "attachment",
    });
  }

  // 3. Orphans
  const effectiveOrphanPaths: string[] = [];
  for (const path of sel.orphanPaths) {
    const o = orphanByPath.get(path);
    if (!o) continue;
    effectiveOrphanPaths.push(path);
    estimatedFreedBytes += o.size;
    previewLines.push({
      label: o.name,
      detail: o.path,
      bytes: o.size,
      kind: "orphan",
    });
  }

  // 4. VACUUM sessions (only if not deleted and not running)
  const effectiveVacuumSet = new Set<string>(sel.vacuumSessionIds);
  for (const id of extraVacuumFromSessions) {
    // Only auto-add VACUUM when offline so slim mode stays usable online!
    if (!report.processGuard.isRunning) {
      effectiveVacuumSet.add(id);
    }
  }

  const effectiveVacuumSessionIds: string[] = [];
  for (const id of effectiveVacuumSet) {
    if (expandedDeleted.has(id)) continue;
    const node = byId.get(id);
    if (!node || node.isRunning || !node.dbPath) continue;
    effectiveVacuumSessionIds.push(id);
    estimatedFreedBytes += node.dbReclaimableEstimate;
    previewLines.push({
      label: `VACUUM: ${node.title}`,
      detail: `${node.id}.db`,
      bytes: node.dbReclaimableEstimate,
      kind: "vacuum",
    });
  }

  previewLines.sort((a, b) => b.bytes - a.bytes);

  const hasSqliteOrphan = effectiveOrphanPaths.some((p) =>
    p.toLowerCase().endsWith(".sqlite")
  );
  const effectiveSessionIdsToDelete = Array.from(expandedDeleted);
  const requiresOffline =
    effectiveSessionIdsToDelete.length > 0 ||
    effectiveVacuumSessionIds.length > 0 ||
    hasSqliteOrphan;

  const totalOperations =
    effectiveSessionIdsToDelete.length +
    effectiveAttachmentPaths.length +
    effectiveOrphanPaths.length +
    effectiveVacuumSessionIds.length;

  return {
    effectiveSessionIdsToDelete,
    effectiveAttachmentPaths,
    effectiveOrphanPaths,
    effectiveVacuumSessionIds,
    estimatedFreedBytes,
    requiresOffline,
    previewLines,
    totalOperations,
  };
}
