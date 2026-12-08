import {
  Archive,
  ChevronDown,
  ChevronRight,
  Database,
  ExternalLink,
  Eye,
  FileText,
  GitBranch,
  Image as ImageIcon,
  Lock,
  Pin,
  Search,
  Star,
} from "lucide-react";
import { useMemo, useState } from "react";
import { categoryDotStyle, categoryLabel, type Dict } from "../i18n";
import { formatBytes, formatShortDate, revealInFileManager } from "../lib/api";
import { collectSubtreeFiles, type SelectionState } from "../lib/selection";
import type {
  AttachmentCategory,
  AttachmentFile,
  CleanupMode,
  SessionNode,
} from "../types/sweep";

interface SessionTreeViewProps {
  sessions: SessionNode[];
  selection: SelectionState;
  mode: CleanupMode;
  isOffline: boolean;
  onToggleSession: (session: SessionNode) => void;
  onToggleFile: (path: string) => void;
  onToggleFilesBatch: (paths: string[], checked: boolean) => void;
  onToggleVacuum: (sessionId: string) => void;
  onSelectVisibleSessions: (sessions: SessionNode[], checked: boolean) => void;
  onPreviewFile: (file: AttachmentFile) => void;
  t: Dict;
}

type FilterType = "all" | "archived" | "active" | "fragmented";
type SortType = "size" | "attachments" | "time";

export function SessionTreeView({
  sessions,
  selection,
  mode,
  isOffline,
  onToggleSession,
  onToggleFile,
  onToggleFilesBatch,
  onToggleVacuum,
  onSelectVisibleSessions,
  onPreviewFile,
  t,
}: SessionTreeViewProps) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<FilterType>("all");
  const [sortBy, setSortBy] = useState<SortType>("size");
  const [expandedIds, setExpandedIds] = useState<Set<string>>(new Set());
  const [activeSessionId, setActiveSessionId] = useState<string | null>(
    sessions[0]?.id ?? null
  );

  const filteredSessions = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = sessions.filter((s) => {
      if (filter === "archived" && !s.archived) return false;
      if (filter === "active" && s.archived) return false;
      if (filter === "fragmented" && s.treeDbReclaimableEstimate <= 0)
        return false;
      if (!q) return true;
      return (
        s.title.toLowerCase().includes(q) ||
        s.id.toLowerCase().includes(q) ||
        s.projectLabel.toLowerCase().includes(q) ||
        s.children.some(
          (c) =>
            c.title.toLowerCase().includes(q) || c.id.toLowerCase().includes(q)
        )
      );
    });

    const sorted = [...list];
    sorted.sort((a, b) => {
      if (sortBy === "attachments") {
        return b.treeAttachmentsSize - a.treeAttachmentsSize;
      }
      if (sortBy === "time") {
        const ta = a.lastModifiedAt ? Date.parse(a.lastModifiedAt) : 0;
        const tb = b.lastModifiedAt ? Date.parse(b.lastModifiedAt) : 0;
        return tb - ta;
      }
      return b.treeTotalSize - a.treeTotalSize;
    });
    return sorted;
  }, [sessions, query, filter, sortBy]);

  const activeSession = useMemo(() => {
    const find = (nodes: SessionNode[]): SessionNode | null => {
      for (const n of nodes) {
        if (n.id === activeSessionId) return n;
        const hit = find(n.children);
        if (hit) return hit;
      }
      return null;
    };
    return find(sessions) ?? filteredSessions[0] ?? null;
  }, [sessions, filteredSessions, activeSessionId]);

  const toggleExpand = (id: string) => {
    setExpandedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const eligibleVisible = filteredSessions.filter((s) => !s.isRunning);
  const allVisibleSelected =
    eligibleVisible.length > 0 &&
    eligibleVisible.every((s) => selection.sessionIds.has(s.id));

  const renderSessionRow = (node: SessionNode, depth: number) => {
    const isSelected = selection.sessionIds.has(node.id);
    const isActive = activeSession?.id === node.id;
    const isExpanded = expandedIds.has(node.id);
    const hasChildren = node.children.length > 0;

    const sizeTotal = depth === 0 ? node.treeTotalSize : node.totalSize;
    const dbPart = depth === 0 ? node.treeDbSize : node.dbSize;
    const attPart =
      depth === 0 ? node.treeAttachmentsSize : node.attachmentsSize;
    const dbPct = sizeTotal > 0 ? Math.min(100, (dbPart / sizeTotal) * 100) : 0;
    const attPct =
      sizeTotal > 0 ? Math.min(100 - dbPct, (attPart / sizeTotal) * 100) : 0;

    return (
      <div key={node.id}>
        <div
          onClick={() => setActiveSessionId(node.id)}
          className="row-hover flex cursor-pointer items-start gap-2 px-3 py-2.5 transition"
          style={{
            paddingLeft: `${12 + depth * 18}px`,
            borderBottom: "1px solid var(--border-subtle)",
            backgroundColor: isActive ? "var(--island-selected)" : undefined,
          }}
        >
          {/* Expand Chevron */}
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              if (hasChildren) toggleExpand(node.id);
            }}
            className={`mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded ${
              hasChildren ? "visible" : "invisible"
            }`}
            style={{ color: "var(--fg-muted)" }}
          >
            {isExpanded ? (
              <ChevronDown className="h-3.5 w-3.5" />
            ) : (
              <ChevronRight className="h-3.5 w-3.5" />
            )}
          </button>

          {/* Checkbox */}
          <input
            type="checkbox"
            checked={isSelected}
            disabled={node.isRunning}
            onClick={(e) => e.stopPropagation()}
            onChange={() => onToggleSession(node)}
            className="mt-0.5 h-3.5 w-3.5 shrink-0 disabled:cursor-not-allowed disabled:opacity-40"
            style={{ accentColor: "var(--accent-blue)" }}
          />

          {/* Main Metadata */}
          <div className="min-w-0 flex-1">
            <div className="flex items-center justify-between gap-2">
              <div className="flex min-w-0 items-center gap-1.5">
                {depth > 0 && (
                  <GitBranch
                    className="h-3 w-3 shrink-0"
                    style={{ color: "var(--fg-muted)" }}
                  />
                )}
                <span className="truncate text-xs font-medium">
                  {node.title}
                </span>
              </div>
              <span className="shrink-0 font-mono text-xs font-semibold">
                {formatBytes(sizeTotal)}
              </span>
            </div>

            <div
              className="mt-1 flex flex-wrap items-center gap-1 text-[10px]"
              style={{ color: "var(--fg-muted)" }}
            >
              {node.isRunning && (
                <span
                  className="inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 font-medium"
                  style={{
                    backgroundColor: "var(--accent-yellow-soft)",
                    color: "var(--accent-yellow)",
                  }}
                >
                  <Lock className="h-2.5 w-2.5" />
                  {t.runningBadge}
                </span>
              )}
              {node.archived && (
                <span
                  className="inline-flex items-center gap-0.5 rounded px-1.5 py-0.5"
                  style={{
                    backgroundColor: "var(--island-elevated)",
                    color: "var(--fg-secondary)",
                  }}
                >
                  <Archive className="h-2.5 w-2.5" />
                  {t.archivedBadge}
                </span>
              )}
              {node.pinned && (
                <span
                  className="inline-flex items-center gap-0.5 rounded px-1.5 py-0.5"
                  style={{
                    backgroundColor: "var(--accent-blue-soft)",
                    color: "var(--accent-blue)",
                  }}
                >
                  <Pin className="h-2.5 w-2.5" />
                  {t.pinnedBadge}
                </span>
              )}
              {node.starred && (
                <span
                  className="inline-flex items-center gap-0.5 rounded px-1.5 py-0.5"
                  style={{
                    backgroundColor: "var(--accent-yellow-soft)",
                    color: "var(--accent-yellow)",
                  }}
                >
                  <Star className="h-2.5 w-2.5" />
                  {t.starredBadge}
                </span>
              )}
              {node.projectLabel && (
                <span
                  className="max-w-[110px] truncate rounded px-1.5 py-0.5"
                  style={{
                    backgroundColor: "var(--island-elevated)",
                    color: "var(--fg-secondary)",
                  }}
                >
                  {node.projectLabel}
                </span>
              )}
              {hasChildren && (
                <span
                  className="rounded px-1.5 py-0.5"
                  style={{
                    backgroundColor: "var(--accent-purple-soft)",
                    color: "var(--accent-purple)",
                  }}
                >
                  +{node.children.length} {t.subagentsBadge}
                </span>
              )}
              <span className="ml-auto">
                {formatShortDate(node.lastModifiedAt)}
              </span>
            </div>

            {/* Storage Proportion Bar */}
            <div
              className="mt-1.5 flex h-1.5 w-full overflow-hidden rounded-full"
              style={{ backgroundColor: "var(--island-elevated)" }}
            >
              <div
                style={{
                  width: `${dbPct}%`,
                  backgroundColor: "var(--accent-green)",
                }}
                title={`DB: ${formatBytes(dbPart)}`}
              />
              <div
                style={{
                  width: `${attPct}%`,
                  backgroundColor: "var(--accent-pink)",
                }}
                title={`Attachments: ${formatBytes(attPart)}`}
              />
            </div>
          </div>
        </div>

        {hasChildren && isExpanded && (
          <div>
            {node.children.map((child) => renderSessionRow(child, depth + 1))}
          </div>
        )}
      </div>
    );
  };

  const activeSubtreeFiles = activeSession
    ? collectSubtreeFiles(activeSession)
    : [];

  return (
    <div className="flex min-h-0 flex-1 gap-2.5 overflow-hidden">
      {/* Column 1: Session Tree List Island */}
      <section className="island flex w-[31%] min-w-[280px] max-w-[390px] flex-col overflow-hidden">
        {/* Search & Filter Toolbar */}
        <div
          className="shrink-0 space-y-2 p-3"
          style={{ borderBottom: "1px solid var(--border-subtle)" }}
        >
          <div className="relative">
            <Search
              className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5"
              style={{ color: "var(--fg-muted)" }}
            />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t.searchPlaceholder}
              className="island-input w-full py-1.5 pl-8 pr-3 text-xs"
            />
          </div>

          <div className="flex flex-wrap items-center justify-between gap-1.5">
            <div className="flex items-center gap-0.5">
              {(
                [
                  ["all", t.filterAll],
                  ["archived", t.filterArchived],
                  ["active", t.filterActive],
                  ["fragmented", t.filterHasFrag],
                ] as [FilterType, string][]
              ).map(([k, label]) => (
                <button
                  key={k}
                  onClick={() => setFilter(k)}
                  className="rounded-md px-1.5 py-1 text-[11px] font-medium transition"
                  style={
                    filter === k
                      ? {
                          backgroundColor: "var(--accent-blue-soft)",
                          color: "var(--accent-blue)",
                        }
                      : { color: "var(--fg-muted)" }
                  }
                >
                  {label}
                </button>
              ))}
            </div>

            <select
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as SortType)}
              className="island-input px-2 py-1 text-[11px]"
            >
              <option value="size">{t.sortBySize}</option>
              <option value="attachments">{t.sortByAttachments}</option>
              <option value="time">{t.sortByTime}</option>
            </select>
          </div>

          <div
            className="flex items-center justify-between text-[11px]"
            style={{ color: "var(--fg-muted)" }}
          >
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                checked={allVisibleSelected}
                onChange={(e) =>
                  onSelectVisibleSessions(eligibleVisible, e.target.checked)
                }
                className="h-3.5 w-3.5"
                style={{ accentColor: "var(--accent-blue)" }}
              />
              <span>
                {t.selectAllVisible} ({eligibleVisible.length})
              </span>
            </label>
            <span
              className="rounded px-1.5 py-0.5 text-[10px] font-medium"
              style={
                mode === "deleteEntireSession"
                  ? {
                      backgroundColor: "var(--accent-red-soft)",
                      color: "var(--accent-red)",
                    }
                  : {
                      backgroundColor: "var(--accent-blue-soft)",
                      color: "var(--accent-blue)",
                    }
              }
            >
              {mode === "slimKeepSession" ? "Slim" : "Delete"}
            </span>
          </div>
        </div>

        {/* Scrollable Tree */}
        <div className="flex-1 overflow-y-auto">
          {filteredSessions.map((node) => renderSessionRow(node, 0))}
        </div>
      </section>

      {/* Right Detail Workspace: (1 & 2 stacked on left) + (3 full-height on right) */}
      {!activeSession ? (
        <section
          className="island flex min-w-0 flex-1 items-center justify-center p-4 text-xs"
          style={{ color: "var(--fg-muted)" }}
        >
          {t.selectSessionPrompt}
        </section>
      ) : (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-1 gap-2.5 overflow-hidden lg:grid-cols-[minmax(300px,380px)_minmax(0,1fr)]">
          {/* Left Side of Detail: Block 1 (Summary/DB) + Block 2 (Categories & Subagents) stacked */}
          <div className="flex min-h-0 flex-col gap-2.5 overflow-y-auto">
            {/* Block 1: Session Info + DB / VACUUM */}
            <section className="island shrink-0 p-4">
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <h2 className="truncate text-sm font-semibold">
                      {activeSession.title}
                    </h2>
                    {activeSession.isRunning && (
                      <span
                        className="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[10px] font-medium"
                        style={{
                          backgroundColor: "var(--accent-yellow-soft)",
                          color: "var(--accent-yellow)",
                        }}
                      >
                        <Lock className="h-3 w-3" />
                        {t.runningBadge}
                      </span>
                    )}
                  </div>
                  <div
                    className="mt-1 flex flex-wrap items-center gap-1.5 font-mono text-[11px]"
                    style={{ color: "var(--fg-muted)" }}
                  >
                    <span className="truncate">{activeSession.id}</span>
                    {activeSession.projectLabel && (
                      <span
                        className="rounded px-1.5 py-0.5 font-sans"
                        style={{
                          backgroundColor: "var(--island-elevated)",
                          color: "var(--fg-secondary)",
                        }}
                      >
                        {activeSession.projectLabel}
                      </span>
                    )}
                  </div>
                </div>

                {activeSession.brainPath && (
                  <button
                    onClick={() =>
                      revealInFileManager(activeSession.brainPath!).catch(
                        () => {}
                      )
                    }
                    title={t.revealInFinder}
                    className="island-sub row-hover shrink-0 p-1.5"
                    style={{ color: "var(--fg-secondary)" }}
                  >
                    <ExternalLink className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>

              {/* DB + VACUUM Cards */}
              <div className="mt-3 space-y-2">
                <div className="island-sub flex items-center justify-between px-3 py-2">
                  <span
                    className="text-[11px]"
                    style={{ color: "var(--fg-muted)" }}
                  >
                    {t.dbSizeLabel}
                  </span>
                  <div
                    className="flex items-center gap-1.5 font-mono text-xs font-semibold"
                    style={{ color: "var(--accent-green)" }}
                  >
                    <Database className="h-3.5 w-3.5" />
                    <span>{formatBytes(activeSession.dbSize)}</span>
                  </div>
                </div>

                <div className="island-sub px-3 py-2">
                  <div className="flex items-center justify-between">
                    <span
                      className="text-[11px]"
                      style={{ color: "var(--fg-muted)" }}
                    >
                      {t.dbFragLabel}
                    </span>
                    <span
                      className="font-mono text-xs font-semibold"
                      style={{ color: "var(--accent-yellow)" }}
                    >
                      {formatBytes(activeSession.dbReclaimableEstimate)}
                    </span>
                  </div>
                  {activeSession.dbReclaimableEstimate > 0 &&
                    !activeSession.isRunning && (
                      <label
                        className="mt-2 flex cursor-pointer items-center justify-between rounded-lg border px-2.5 py-1.5 text-[11px]"
                        style={{
                          backgroundColor: "var(--island)",
                          borderColor: "var(--border-subtle)",
                          color: "var(--fg-secondary)",
                        }}
                      >
                        <span className="flex items-center gap-1.5">
                          <input
                            type="checkbox"
                            checked={selection.vacuumSessionIds.has(
                              activeSession.id
                            )}
                            onChange={() => onToggleVacuum(activeSession.id)}
                            className="h-3.5 w-3.5"
                            style={{ accentColor: "var(--accent-yellow)" }}
                          />
                          <span>{t.vacuumThisDb}</span>
                        </span>
                        {!isOffline && (
                          <span
                            className="rounded px-1 py-0.5 text-[9px]"
                            style={{
                              backgroundColor: "var(--accent-yellow-soft)",
                              color: "var(--accent-yellow)",
                            }}
                          >
                            {t.requiresOfflineTag}
                          </span>
                        )}
                      </label>
                    )}
                </div>
              </div>
            </section>

            {/* Block 2: Category Quick-Toggle & Subagent Children */}
            <section className="island flex flex-1 flex-col p-4">
              <div className="flex items-center justify-between gap-2">
                <h3 className="text-xs font-semibold">
                  {t.attachmentsByCategory}
                </h3>
                {activeSubtreeFiles.length > 0 && !activeSession.isRunning && (
                  <button
                    onClick={() => {
                      const paths = activeSession.files.map((f) => f.path);
                      const allChecked =
                        paths.length > 0 &&
                        paths.every((p) => selection.attachmentPaths.has(p));
                      onToggleFilesBatch(paths, !allChecked);
                    }}
                    className="text-[11px] font-medium"
                    style={{ color: "var(--accent-blue)" }}
                  >
                    {t.selectAllAttachments}
                  </button>
                )}
              </div>

              {activeSession.categoryBreakdown.length === 0 ? (
                <div
                  className="mt-2.5 text-xs"
                  style={{ color: "var(--fg-muted)" }}
                >
                  {t.noAttachments}
                </div>
              ) : (
                <div className="mt-3 space-y-2">
                  {activeSession.categoryBreakdown.map((cb) => {
                    const catFiles = activeSession.files.filter(
                      (f) => f.category === cb.category
                    );
                    const catPaths = catFiles.map((f) => f.path);
                    const checkedCount = catPaths.filter((p) =>
                      selection.attachmentPaths.has(p)
                    ).length;
                    const allChecked =
                      catPaths.length > 0 && checkedCount === catPaths.length;

                    return (
                      <label
                        key={cb.category}
                        className={`flex cursor-pointer items-center justify-between rounded-xl border px-3 py-2 transition ${
                          activeSession.isRunning
                            ? "cursor-not-allowed opacity-50"
                            : ""
                        }`}
                        style={{
                          backgroundColor: allChecked
                            ? "var(--island-selected)"
                            : "var(--island-elevated)",
                          borderColor: allChecked
                            ? "var(--accent-blue)"
                            : "var(--border-subtle)",
                        }}
                      >
                        <div className="flex min-w-0 items-center gap-2">
                          <input
                            type="checkbox"
                            disabled={activeSession.isRunning}
                            checked={allChecked}
                            onChange={(e) =>
                              onToggleFilesBatch(catPaths, e.target.checked)
                            }
                            className="h-3.5 w-3.5 shrink-0"
                            style={{ accentColor: "var(--accent-blue)" }}
                          />
                          <span
                            className="h-2.5 w-2.5 shrink-0 rounded-full"
                            style={{
                              backgroundColor: categoryDotStyle(
                                cb.category as AttachmentCategory
                              ),
                            }}
                          />
                          <div className="min-w-0">
                            <div className="truncate text-xs font-medium">
                              {categoryLabel(cb.category, t)}
                            </div>
                            <div
                              className="text-[10px]"
                              style={{ color: "var(--fg-muted)" }}
                            >
                              {checkedCount}/{cb.fileCount} {t.filesUnit}
                            </div>
                          </div>
                        </div>
                        <span
                          className="shrink-0 font-mono text-xs"
                          style={{ color: "var(--fg-secondary)" }}
                        >
                          {formatBytes(cb.size)}
                        </span>
                      </label>
                    );
                  })}
                </div>
              )}

              {/* Subagent Children */}
              {activeSession.children.length > 0 && (
                <div
                  className="mt-4 pt-3"
                  style={{ borderTop: "1px solid var(--border-subtle)" }}
                >
                  <h3 className="text-xs font-semibold">
                    {t.subagentChildren} ({activeSession.children.length})
                  </h3>
                  <div className="mt-2 space-y-1.5">
                    {activeSession.children.map((child) => (
                      <div
                        key={child.id}
                        onClick={() => setActiveSessionId(child.id)}
                        className="row-hover flex cursor-pointer items-center justify-between rounded-lg border px-2.5 py-2 text-xs"
                        style={{
                          backgroundColor: "var(--island-elevated)",
                          borderColor: "var(--border-subtle)",
                        }}
                      >
                        <div className="flex min-w-0 items-center gap-1.5">
                          <GitBranch
                            className="h-3.5 w-3.5 shrink-0"
                            style={{ color: "var(--accent-purple)" }}
                          />
                          <span className="truncate">{child.title}</span>
                        </div>
                        <span
                          className="shrink-0 font-mono text-[11px]"
                          style={{ color: "var(--fg-secondary)" }}
                        >
                          {formatBytes(child.treeTotalSize)}
                        </span>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </section>
          </div>

          {/* Right Side of Detail: Block 3 (Full-height Attachment File List Island) */}
          <section className="island flex min-h-0 flex-col overflow-hidden">
            <div
              className="flex shrink-0 items-center justify-between gap-2 px-4 py-3"
              style={{ borderBottom: "1px solid var(--border-subtle)" }}
            >
              <div className="flex items-center gap-2">
                <h3 className="text-xs font-semibold">
                  {t.fileList} ({activeSession.files.length})
                </h3>
                <span
                  className="font-mono text-[11px]"
                  style={{ color: "var(--fg-muted)" }}
                >
                  {formatBytes(activeSession.attachmentsSize)}
                </span>
              </div>
              {activeSession.files.length > 0 && !activeSession.isRunning && (
                <button
                  onClick={() => {
                    const paths = activeSession.files.map((f) => f.path);
                    const allChecked =
                      paths.length > 0 &&
                      paths.every((p) => selection.attachmentPaths.has(p));
                    onToggleFilesBatch(paths, !allChecked);
                  }}
                  className="text-[11px] font-medium"
                  style={{ color: "var(--accent-blue)" }}
                >
                  {t.selectAllAttachments}
                </button>
              )}
            </div>

            {activeSession.files.length === 0 ? (
              <div
                className="flex flex-1 items-center justify-center p-8 text-xs"
                style={{ color: "var(--fg-muted)" }}
              >
                {t.noAttachments}
              </div>
            ) : (
              <div className="flex-1 overflow-y-auto">
                {activeSession.files.map((file) => {
                  const checked = selection.attachmentPaths.has(file.path);
                  return (
                    <div
                      key={file.path}
                      className="row-hover flex items-center gap-2.5 px-4 py-2 text-xs"
                      style={{
                        borderBottom: "1px solid var(--border-subtle)",
                      }}
                    >
                      <input
                        type="checkbox"
                        disabled={activeSession.isRunning}
                        checked={checked}
                        onChange={() => onToggleFile(file.path)}
                        className="h-3.5 w-3.5 shrink-0 disabled:opacity-40"
                        style={{ accentColor: "var(--accent-blue)" }}
                      />
                      <span
                        className="h-2 w-2 shrink-0 rounded-full"
                        style={{
                          backgroundColor: categoryDotStyle(file.category),
                        }}
                      />
                      {file.isPreviewableImage ? (
                        <ImageIcon
                          className="h-3.5 w-3.5 shrink-0"
                          style={{ color: "var(--accent-pink)" }}
                        />
                      ) : (
                        <FileText
                          className="h-3.5 w-3.5 shrink-0"
                          style={{ color: "var(--fg-muted)" }}
                        />
                      )}
                      <div className="min-w-0 flex-1">
                        <div className="truncate font-medium">{file.name}</div>
                        <div
                          className="truncate font-mono text-[10px]"
                          style={{ color: "var(--fg-muted)" }}
                        >
                          {file.relativePath}
                        </div>
                      </div>
                      <span
                        className="shrink-0 font-mono text-[11px]"
                        style={{ color: "var(--fg-secondary)" }}
                      >
                        {formatBytes(file.size)}
                      </span>
                      {file.isPreviewableImage && (
                        <button
                          onClick={() => onPreviewFile(file)}
                          title={t.previewImage}
                          className="row-hover rounded p-1"
                          style={{ color: "var(--accent-pink)" }}
                        >
                          <Eye className="h-3.5 w-3.5" />
                        </button>
                      )}
                      <button
                        onClick={() =>
                          revealInFileManager(file.path).catch(() => {})
                        }
                        title={t.revealInFinder}
                        className="row-hover rounded p-1"
                        style={{ color: "var(--fg-muted)" }}
                      >
                        <ExternalLink className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  );
                })}
              </div>
            )}
          </section>
        </div>
      )}
    </div>
  );
}
