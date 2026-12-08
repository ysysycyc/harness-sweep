import {
  Database,
  ExternalLink,
  FileCode2,
  FolderX,
  Globe,
  Image as ImageIcon,
  ScrollText,
  Sparkles,
} from "lucide-react";
import { useMemo, useState } from "react";
import type { Dict } from "../i18n";
import { formatBytes, revealInFileManager } from "../lib/api";
import { flattenSessions, type SelectionState } from "../lib/selection";
import type {
  AttachmentCategory,
  AttachmentFile,
  ScanReport,
} from "../types/sweep";

interface AuditCategoryViewProps {
  report: ScanReport;
  selection: SelectionState;
  onToggleFilesBatch: (paths: string[], checked: boolean) => void;
  onToggleOrphansBatch: (paths: string[], checked: boolean) => void;
  onToggleOrphan: (path: string) => void;
  onToggleVacuumBatch: (sessionIds: string[], checked: boolean) => void;
  onToggleVacuum: (sessionId: string) => void;
  onPreviewFile: (file: AttachmentFile) => void;
  t: Dict;
}

const ATTACHMENT_KEYS: AttachmentCategory[] = [
  "systemLogs",
  "sessionScratch",
  "media",
  "artifactsAndData",
  "browserSandbox",
];

export function AuditCategoryView({
  report,
  selection,
  onToggleFilesBatch,
  onToggleOrphansBatch,
  onToggleOrphan,
  onToggleVacuumBatch,
  onToggleVacuum,
  onPreviewFile,
  t,
}: AuditCategoryViewProps) {
  const [activeKey, setActiveKey] = useState<string>("systemLogs");

  const allSessions = useMemo(
    () => flattenSessions(report.sessions),
    [report.sessions]
  );

  const filesByCategory = useMemo(() => {
    const map: Record<AttachmentCategory, AttachmentFile[]> = {
      systemLogs: [],
      sessionScratch: [],
      media: [],
      artifactsAndData: [],
      browserSandbox: [],
    };
    for (const s of allSessions) {
      if (s.isRunning) continue;
      for (const f of s.files) {
        map[f.category].push(f);
      }
    }
    for (const key of ATTACHMENT_KEYS) {
      map[key].sort((a, b) => b.size - a.size);
    }
    return map;
  }, [allSessions]);

  const vacuumCandidates = useMemo(
    () =>
      allSessions
        .filter((s) => !s.isRunning && s.dbReclaimableEstimate > 0)
        .sort((a, b) => b.dbReclaimableEstimate - a.dbReclaimableEstimate),
    [allSessions]
  );

  const metaForKey = (key: string) => {
    switch (key) {
      case "systemLogs":
        return {
          title: t.catSystemLogs,
          desc: t.catSystemLogsDesc,
          icon: ScrollText,
          color: "var(--accent-yellow)",
        };
      case "sessionScratch":
        return {
          title: t.catSessionScratch,
          desc: t.catSessionScratchDesc,
          icon: FileCode2,
          color: "var(--accent-cyan)",
        };
      case "media":
        return {
          title: t.catMedia,
          desc: t.catMediaDesc,
          icon: ImageIcon,
          color: "var(--accent-pink)",
        };
      case "artifactsAndData":
        return {
          title: t.catArtifactsAndData,
          desc: t.catArtifactsAndDataDesc,
          icon: Sparkles,
          color: "var(--accent-purple)",
        };
      case "browserSandbox":
        return {
          title: t.catBrowserSandbox,
          desc: t.catBrowserSandboxDesc,
          icon: Globe,
          color: "var(--accent-green)",
        };
      case "orphans":
        return {
          title: t.catOrphans,
          desc: t.catOrphansDesc,
          icon: FolderX,
          color: "var(--accent-red)",
        };
      default:
        return {
          title: t.catDbFragmentation,
          desc: t.catDbFragmentationDesc,
          icon: Database,
          color: "var(--accent-green)",
        };
    }
  };

  const isCategoryAllSelected = (key: string): boolean => {
    if (key === "orphans") {
      return (
        report.orphans.length > 0 &&
        report.orphans.every((o) => selection.orphanPaths.has(o.path))
      );
    }
    if (key === "dbFragmentation") {
      return (
        vacuumCandidates.length > 0 &&
        vacuumCandidates.every((s) => selection.vacuumSessionIds.has(s.id))
      );
    }
    const list = filesByCategory[key as AttachmentCategory] ?? [];
    return (
      list.length > 0 &&
      list.every((f) => selection.attachmentPaths.has(f.path))
    );
  };

  const toggleCategory = (key: string) => {
    const next = !isCategoryAllSelected(key);
    if (key === "orphans") {
      onToggleOrphansBatch(
        report.orphans.map((o) => o.path),
        next
      );
      return;
    }
    if (key === "dbFragmentation") {
      onToggleVacuumBatch(
        vacuumCandidates.map((s) => s.id),
        next
      );
      return;
    }
    const list = filesByCategory[key as AttachmentCategory] ?? [];
    onToggleFilesBatch(
      list.map((f) => f.path),
      next
    );
  };

  const activeMeta = metaForKey(activeKey);

  return (
    <div className="flex min-h-0 flex-1 gap-2.5 overflow-hidden">
      {/* Left Island: Audit Category Cards */}
      <section className="island w-[42%] min-w-[330px] max-w-[480px] space-y-2 overflow-y-auto p-3">
        {report.auditCategories.map((cat) => {
          const meta = metaForKey(cat.key);
          const Icon = meta.icon;
          const allSelected = isCategoryAllSelected(cat.key);
          const isActive = activeKey === cat.key;

          return (
            <div
              key={cat.key}
              onClick={() => setActiveKey(cat.key)}
              className="row-hover cursor-pointer rounded-xl border p-3.5 transition"
              style={{
                backgroundColor: isActive
                  ? "var(--island-selected)"
                  : "var(--island-elevated)",
                borderColor: isActive
                  ? "var(--accent-blue)"
                  : "var(--border-subtle)",
              }}
            >
              <div className="flex items-start justify-between gap-2">
                <div className="flex min-w-0 items-start gap-2.5">
                  <input
                    type="checkbox"
                    checked={allSelected}
                    disabled={cat.itemCount === 0}
                    onClick={(e) => e.stopPropagation()}
                    onChange={() => toggleCategory(cat.key)}
                    className="mt-1 h-4 w-4 shrink-0 disabled:opacity-30"
                    style={{ accentColor: "var(--accent-blue)" }}
                  />
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <Icon
                        className="h-4 w-4 shrink-0"
                        style={{ color: meta.color }}
                      />
                      <span className="truncate text-xs font-semibold">
                        {meta.title}
                      </span>
                      {cat.requiresOffline && (
                        <span
                          className="rounded px-1.5 py-0.5 text-[10px]"
                          style={{
                            backgroundColor: "var(--accent-yellow-soft)",
                            color: "var(--accent-yellow)",
                          }}
                        >
                          {t.requiresOfflineTag}
                        </span>
                      )}
                    </div>
                    <p
                      className="mt-1 text-[11px] leading-relaxed"
                      style={{ color: "var(--fg-muted)" }}
                    >
                      {meta.desc}
                    </p>
                  </div>
                </div>

                <div className="shrink-0 text-right">
                  <div className="font-mono text-sm font-semibold">
                    {formatBytes(cat.size)}
                  </div>
                  <div
                    className="text-[10px]"
                    style={{ color: "var(--fg-muted)" }}
                  >
                    {cat.itemCount} {t.itemsUnit}
                  </div>
                </div>
              </div>
            </div>
          );
        })}
      </section>

      {/* Right Island: Category Breakdown Detail */}
      <section className="island flex min-w-0 flex-1 flex-col overflow-hidden p-4">
        <div className="mb-3 flex items-center justify-between gap-2">
          <div>
            <h2 className="text-sm font-semibold">{activeMeta.title}</h2>
            <p className="text-xs" style={{ color: "var(--fg-muted)" }}>
              {activeMeta.desc}
            </p>
          </div>
          <button
            onClick={() => toggleCategory(activeKey)}
            className="island-sub row-hover shrink-0 px-3 py-1.5 text-xs font-medium"
          >
            {isCategoryAllSelected(activeKey)
              ? t.unselectCategory
              : t.selectEntireCategory}
          </button>
        </div>

        <div className="island-sub flex-1 overflow-y-auto">
          {activeKey === "orphans" ? (
            report.orphans.length === 0 ? (
              <div
                className="p-8 text-center text-xs"
                style={{ color: "var(--fg-muted)" }}
              >
                {t.noItemsInCategory}
              </div>
            ) : (
              <div>
                {report.orphans.map((o) => (
                  <div
                    key={o.path}
                    className="row-hover flex items-center gap-3 px-4 py-2.5 text-xs"
                    style={{ borderBottom: "1px solid var(--border-subtle)" }}
                  >
                    <input
                      type="checkbox"
                      checked={selection.orphanPaths.has(o.path)}
                      onChange={() => onToggleOrphan(o.path)}
                      className="h-3.5 w-3.5"
                      style={{ accentColor: "var(--accent-blue)" }}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="truncate font-medium">{o.name}</div>
                      <div
                        className="truncate font-mono text-[10px]"
                        style={{ color: "var(--fg-muted)" }}
                      >
                        {o.path} · {o.fileCount} {t.filesUnit}
                      </div>
                    </div>
                    <span className="shrink-0 font-mono">
                      {formatBytes(o.size)}
                    </span>
                    <button
                      onClick={() =>
                        revealInFileManager(o.path).catch(() => {})
                      }
                      className="row-hover rounded p-1"
                      style={{ color: "var(--fg-muted)" }}
                    >
                      <ExternalLink className="h-3.5 w-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            )
          ) : activeKey === "dbFragmentation" ? (
            vacuumCandidates.length === 0 ? (
              <div
                className="p-8 text-center text-xs"
                style={{ color: "var(--fg-muted)" }}
              >
                {t.noItemsInCategory}
              </div>
            ) : (
              <div>
                {vacuumCandidates.map((s) => (
                  <div
                    key={s.id}
                    className="row-hover flex items-center gap-3 px-4 py-2.5 text-xs"
                    style={{ borderBottom: "1px solid var(--border-subtle)" }}
                  >
                    <input
                      type="checkbox"
                      checked={selection.vacuumSessionIds.has(s.id)}
                      onChange={() => onToggleVacuum(s.id)}
                      className="h-3.5 w-3.5"
                      style={{ accentColor: "var(--accent-green)" }}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="truncate font-medium">{s.title}</div>
                      <div
                        className="truncate font-mono text-[10px]"
                        style={{ color: "var(--fg-muted)" }}
                      >
                        {s.id}.db · {formatBytes(s.dbSize)} →{" "}
                        {formatBytes(
                          Math.max(0, s.dbSize - s.dbReclaimableEstimate)
                        )}
                      </div>
                    </div>
                    <span
                      className="shrink-0 font-mono font-semibold"
                      style={{ color: "var(--accent-green)" }}
                    >
                      -{formatBytes(s.dbReclaimableEstimate)}
                    </span>
                  </div>
                ))}
              </div>
            )
          ) : (
            (() => {
              const files =
                filesByCategory[activeKey as AttachmentCategory] ?? [];
              if (files.length === 0) {
                return (
                  <div
                    className="p-8 text-center text-xs"
                    style={{ color: "var(--fg-muted)" }}
                  >
                    {t.noItemsInCategory}
                  </div>
                );
              }
              return (
                <div>
                  {files.slice(0, 250).map((file) => (
                    <div
                      key={file.path}
                      className="row-hover flex items-center gap-3 px-4 py-2 text-xs"
                      style={{ borderBottom: "1px solid var(--border-subtle)" }}
                    >
                      <input
                        type="checkbox"
                        checked={selection.attachmentPaths.has(file.path)}
                        onChange={() =>
                          onToggleFilesBatch(
                            [file.path],
                            !selection.attachmentPaths.has(file.path)
                          )
                        }
                        className="h-3.5 w-3.5"
                        style={{ accentColor: "var(--accent-blue)" }}
                      />
                      <div className="min-w-0 flex-1">
                        <div className="truncate">{file.name}</div>
                        <div
                          className="truncate text-[10px]"
                          style={{ color: "var(--fg-muted)" }}
                        >
                          {file.sessionTitle} · {file.relativePath}
                        </div>
                      </div>
                      <span
                        className="shrink-0 font-mono"
                        style={{ color: "var(--fg-secondary)" }}
                      >
                        {formatBytes(file.size)}
                      </span>
                      {file.isPreviewableImage && (
                        <button
                          onClick={() => onPreviewFile(file)}
                          className="row-hover rounded px-1.5 py-0.5 text-[11px]"
                          style={{ color: "var(--accent-pink)" }}
                        >
                          {t.previewImage}
                        </button>
                      )}
                      <button
                        onClick={() =>
                          revealInFileManager(file.path).catch(() => {})
                        }
                        className="row-hover rounded p-1"
                        style={{ color: "var(--fg-muted)" }}
                      >
                        <ExternalLink className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  ))}
                </div>
              );
            })()
          )}
        </div>
      </section>
    </div>
  );
}
