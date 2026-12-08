import { ExternalLink, Eye, FileText, Image as ImageIcon } from "lucide-react";
import { useMemo, useState } from "react";
import { categoryDotStyle, categoryLabel, type Dict } from "../i18n";
import { formatBytes, formatShortDate, revealInFileManager } from "../lib/api";
import type { SelectionState } from "../lib/selection";
import type { AttachmentCategory, AttachmentFile } from "../types/sweep";

interface LargeFilesViewProps {
  files: AttachmentFile[];
  runningSessionIds: Set<string>;
  selection: SelectionState;
  onToggleFile: (path: string) => void;
  onToggleFilesBatch: (paths: string[], checked: boolean) => void;
  onPreviewFile: (file: AttachmentFile) => void;
  t: Dict;
}

const CATEGORIES: AttachmentCategory[] = [
  "systemLogs",
  "sessionScratch",
  "media",
  "artifactsAndData",
  "browserSandbox",
];

export function LargeFilesView({
  files,
  runningSessionIds,
  selection,
  onToggleFile,
  onToggleFilesBatch,
  onPreviewFile,
  t,
}: LargeFilesViewProps) {
  const [catFilter, setCatFilter] = useState<"all" | AttachmentCategory>("all");

  const filtered = useMemo(
    () =>
      catFilter === "all"
        ? files
        : files.filter((f) => f.category === catFilter),
    [files, catFilter]
  );

  const eligiblePaths = filtered
    .filter((f) => !runningSessionIds.has(f.sessionId))
    .map((f) => f.path);
  const allChecked =
    eligiblePaths.length > 0 &&
    eligiblePaths.every((p) => selection.attachmentPaths.has(p));

  return (
    <section className="island flex min-h-0 flex-1 flex-col overflow-hidden p-4">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5">
          <button
            onClick={() => setCatFilter("all")}
            className="rounded-lg px-2.5 py-1 text-xs font-medium transition"
            style={
              catFilter === "all"
                ? {
                    backgroundColor: "var(--accent-blue)",
                    color: "#ffffff",
                  }
                : {
                    backgroundColor: "var(--island-elevated)",
                    color: "var(--fg-secondary)",
                  }
            }
          >
            {t.largeFilesFilterAll} ({files.length})
          </button>
          {CATEGORIES.map((c) => (
            <button
              key={c}
              onClick={() => setCatFilter(c)}
              className="flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition"
              style={
                catFilter === c
                  ? {
                      backgroundColor: "var(--accent-blue-soft)",
                      color: "var(--accent-blue)",
                    }
                  : {
                      backgroundColor: "var(--island-elevated)",
                      color: "var(--fg-secondary)",
                    }
              }
            >
              <span
                className="h-2 w-2 rounded-full"
                style={{ backgroundColor: categoryDotStyle(c) }}
              />
              <span>{categoryLabel(c, t)}</span>
            </button>
          ))}
        </div>

        <label
          className="flex cursor-pointer items-center gap-1.5 text-xs"
          style={{ color: "var(--fg-secondary)" }}
        >
          <input
            type="checkbox"
            checked={allChecked}
            onChange={(e) =>
              onToggleFilesBatch(eligiblePaths, e.target.checked)
            }
            className="h-3.5 w-3.5"
            style={{ accentColor: "var(--accent-blue)" }}
          />
          <span>
            {t.selectAllVisible} ({eligiblePaths.length})
          </span>
        </label>
      </div>

      <div className="island-sub flex-1 overflow-y-auto">
        {filtered.length === 0 ? (
          <div
            className="p-8 text-center text-xs"
            style={{ color: "var(--fg-muted)" }}
          >
            {t.largeFilesEmpty}
          </div>
        ) : (
          <div>
            {filtered.map((file) => {
              const isRunning = runningSessionIds.has(file.sessionId);
              const checked = selection.attachmentPaths.has(file.path);
              return (
                <div
                  key={file.path}
                  className="row-hover flex items-center gap-3 px-4 py-2.5 text-xs"
                  style={{ borderBottom: "1px solid var(--border-subtle)" }}
                >
                  <input
                    type="checkbox"
                    disabled={isRunning}
                    checked={checked}
                    onChange={() => onToggleFile(file.path)}
                    className="h-3.5 w-3.5 shrink-0 disabled:opacity-30"
                    style={{ accentColor: "var(--accent-blue)" }}
                  />
                  {file.isPreviewableImage ? (
                    <ImageIcon
                      className="h-4 w-4 shrink-0"
                      style={{ color: "var(--accent-pink)" }}
                    />
                  ) : (
                    <FileText
                      className="h-4 w-4 shrink-0"
                      style={{ color: "var(--fg-muted)" }}
                    />
                  )}
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="truncate font-medium">{file.name}</span>
                      <span
                        className="h-2 w-2 shrink-0 rounded-full"
                        style={{
                          backgroundColor: categoryDotStyle(file.category),
                        }}
                      />
                    </div>
                    <div
                      className="truncate text-[11px]"
                      style={{ color: "var(--fg-muted)" }}
                    >
                      {file.sessionTitle} ·{" "}
                      <span className="font-mono">{file.relativePath}</span>
                    </div>
                  </div>
                  <span
                    className="hidden shrink-0 text-[11px] md:inline"
                    style={{ color: "var(--fg-muted)" }}
                  >
                    {formatShortDate(file.modifiedAt)}
                  </span>
                  <span className="w-20 shrink-0 text-right font-mono font-semibold">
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
      </div>
    </section>
  );
}
