import { AlertTriangle, Loader2, X } from "lucide-react";
import type { Dict } from "../i18n";
import { formatBytes } from "../lib/api";
import type { CleanupPlanPreview } from "../lib/selection";
import type { CleanupMode } from "../types/sweep";

interface ConfirmModalProps {
  open: boolean;
  mode: CleanupMode;
  plan: CleanupPlanPreview;
  executing: boolean;
  onCancel: () => void;
  onConfirm: () => void;
  t: Dict;
}

export function ConfirmModal({
  open,
  mode,
  plan,
  executing,
  onCancel,
  onConfirm,
  t,
}: ConfirmModalProps) {
  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4 backdrop-blur-sm"
      style={{ backgroundColor: "var(--modal-backdrop)" }}
    >
      <div className="island flex max-h-[84vh] w-full max-w-2xl flex-col overflow-hidden">
        <div
          className="flex items-center justify-between px-5 py-3.5"
          style={{ borderBottom: "1px solid var(--border-subtle)" }}
        >
          <div className="flex items-center gap-2">
            <AlertTriangle
              className="h-4 w-4"
              style={{ color: "var(--accent-red)" }}
            />
            <h2 className="text-sm font-semibold">{t.confirmTitle}</h2>
          </div>
          <button
            disabled={executing}
            onClick={onCancel}
            className="row-hover rounded-lg p-1 disabled:opacity-40"
            style={{ color: "var(--fg-muted)" }}
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex-1 space-y-4 overflow-y-auto p-5">
          <div
            className="rounded-xl border p-3 text-xs leading-relaxed"
            style={{
              borderColor: "var(--accent-red)",
              backgroundColor: "var(--accent-red-soft)",
              color: "var(--accent-red)",
            }}
          >
            {t.confirmWarning}
          </div>

          <div className="grid grid-cols-2 gap-2.5 text-xs">
            <div className="island-sub p-3">
              <div style={{ color: "var(--fg-muted)" }}>{t.confirmModeTag}</div>
              <div className="mt-1 font-semibold">
                {mode === "deleteEntireSession" ? t.modeDelete : t.modeSlim}
              </div>
            </div>
            <div className="island-sub p-3">
              <div style={{ color: "var(--fg-muted)" }}>
                {t.confirmEstimatedFree}
              </div>
              <div
                className="mt-1 text-base font-bold"
                style={{ color: "var(--accent-green)" }}
              >
                {formatBytes(plan.estimatedFreedBytes)}
              </div>
            </div>
          </div>

          <div className="grid grid-cols-2 gap-2 text-xs sm:grid-cols-4">
            <div className="island-sub px-3 py-2">
              <div className="text-[10px]" style={{ color: "var(--fg-muted)" }}>
                {t.confirmSessionsCount}
              </div>
              <div className="mt-0.5 font-mono font-semibold">
                {plan.effectiveSessionIdsToDelete.length}
              </div>
            </div>
            <div className="island-sub px-3 py-2">
              <div className="text-[10px]" style={{ color: "var(--fg-muted)" }}>
                {t.confirmFilesCount}
              </div>
              <div className="mt-0.5 font-mono font-semibold">
                {plan.effectiveAttachmentPaths.length}
              </div>
            </div>
            <div className="island-sub px-3 py-2">
              <div className="text-[10px]" style={{ color: "var(--fg-muted)" }}>
                {t.confirmOrphansCount}
              </div>
              <div className="mt-0.5 font-mono font-semibold">
                {plan.effectiveOrphanPaths.length}
              </div>
            </div>
            <div className="island-sub px-3 py-2">
              <div className="text-[10px]" style={{ color: "var(--fg-muted)" }}>
                {t.confirmVacuumCount}
              </div>
              <div className="mt-0.5 font-mono font-semibold">
                {plan.effectiveVacuumSessionIds.length}
              </div>
            </div>
          </div>

          <div className="island-sub max-h-56 overflow-y-auto">
            {plan.previewLines.slice(0, 120).map((line, i) => (
              <div
                key={`${line.kind}-${i}`}
                className="flex items-center justify-between gap-3 px-3 py-2 text-xs"
                style={{
                  borderBottom: "1px solid var(--border-subtle)",
                }}
              >
                <div className="min-w-0">
                  <div className="truncate font-medium">{line.label}</div>
                  <div
                    className="truncate font-mono text-[10px]"
                    style={{ color: "var(--fg-muted)" }}
                  >
                    {line.detail}
                  </div>
                </div>
                <span
                  className="shrink-0 font-mono"
                  style={{ color: "var(--fg-secondary)" }}
                >
                  {formatBytes(line.bytes)}
                </span>
              </div>
            ))}
          </div>
        </div>

        <div
          className="flex items-center justify-end gap-2 px-5 py-3.5"
          style={{ borderTop: "1px solid var(--border-subtle)" }}
        >
          <button
            disabled={executing}
            onClick={onCancel}
            className="island-sub row-hover px-3.5 py-2 text-xs font-medium disabled:opacity-40"
          >
            {t.confirmCancel}
          </button>
          <button
            disabled={executing}
            onClick={onConfirm}
            className="flex items-center gap-1.5 rounded-lg px-4 py-2 text-xs font-semibold text-white transition disabled:opacity-50"
            style={{ backgroundColor: "var(--accent-red)" }}
          >
            {executing && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            <span>{executing ? t.cleaning : t.confirmExecute}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
