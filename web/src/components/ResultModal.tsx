import { AlertCircle, CheckCircle2 } from "lucide-react";
import type { Dict } from "../i18n";
import { formatBytes } from "../lib/api";
import type { CleanupResult } from "../types/sweep";

interface ResultModalProps {
  result: CleanupResult | null;
  onCloseAndRescan: () => void;
  t: Dict;
}

export function ResultModal({
  result,
  onCloseAndRescan,
  t,
}: ResultModalProps) {
  if (!result) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4 backdrop-blur-sm"
      style={{ backgroundColor: "var(--modal-backdrop)" }}
    >
      <div className="island flex max-h-[82vh] w-full max-w-xl flex-col overflow-hidden">
        <div
          className="flex items-center gap-2 px-5 py-3.5"
          style={{ borderBottom: "1px solid var(--border-subtle)" }}
        >
          <CheckCircle2
            className="h-4 w-4"
            style={{ color: "var(--accent-green)" }}
          />
          <h2 className="text-sm font-semibold">{t.resultTitle}</h2>
        </div>

        <div className="flex-1 space-y-4 overflow-y-auto p-5">
          <div
            className="rounded-xl border p-4 text-center"
            style={{
              borderColor: "var(--accent-green)",
              backgroundColor: "var(--accent-green-soft)",
            }}
          >
            <div className="text-xs" style={{ color: "var(--accent-green)" }}>
              {t.resultFreed}
            </div>
            <div
              className="mt-1 text-2xl font-bold"
              style={{ color: "var(--accent-green)" }}
            >
              {formatBytes(result.freedBytes)}
            </div>
          </div>

          <div className="grid grid-cols-2 gap-2 text-xs sm:grid-cols-4">
            <div className="island-sub p-2.5 text-center">
              <div className="text-[10px]" style={{ color: "var(--fg-muted)" }}>
                {t.resultDeletedSessions}
              </div>
              <div className="mt-0.5 font-mono text-sm font-semibold">
                {result.deletedSessions}
              </div>
            </div>
            <div className="island-sub p-2.5 text-center">
              <div className="text-[10px]" style={{ color: "var(--fg-muted)" }}>
                {t.resultDeletedFiles}
              </div>
              <div className="mt-0.5 font-mono text-sm font-semibold">
                {result.deletedFiles}
              </div>
            </div>
            <div className="island-sub p-2.5 text-center">
              <div className="text-[10px]" style={{ color: "var(--fg-muted)" }}>
                {t.resultDeletedOrphans}
              </div>
              <div className="mt-0.5 font-mono text-sm font-semibold">
                {result.deletedOrphans}
              </div>
            </div>
            <div className="island-sub p-2.5 text-center">
              <div className="text-[10px]" style={{ color: "var(--fg-muted)" }}>
                {t.resultVacuumed}
              </div>
              <div className="mt-0.5 font-mono text-sm font-semibold">
                {result.vacuumedDbs}
              </div>
            </div>
          </div>

          {result.skipped.length > 0 && (
            <div className="space-y-1.5">
              <div
                className="flex items-center gap-1.5 text-xs font-medium"
                style={{ color: "var(--accent-yellow)" }}
              >
                <AlertCircle className="h-3.5 w-3.5" />
                <span>
                  {t.resultSkipped} ({result.skipped.length})
                </span>
              </div>
              <div className="island-sub max-h-36 overflow-y-auto text-[11px]">
                {result.skipped.map((s, idx) => (
                  <div
                    key={idx}
                    className="px-3 py-1.5"
                    style={{ borderBottom: "1px solid var(--border-subtle)" }}
                  >
                    <div className="truncate font-mono">{s.target}</div>
                    <div style={{ color: "var(--accent-yellow)" }}>
                      {s.reason}
                    </div>
                  </div>
                ))}
              </div>
            </div>
          )}

          {result.errors.length > 0 && (
            <div className="space-y-1.5">
              <div
                className="text-xs font-medium"
                style={{ color: "var(--accent-red)" }}
              >
                {t.resultErrors} ({result.errors.length})
              </div>
              <div
                className="rounded-lg border p-3 text-xs"
                style={{
                  borderColor: "var(--accent-red)",
                  backgroundColor: "var(--accent-red-soft)",
                  color: "var(--accent-red)",
                }}
              >
                {result.errors.map((err, i) => (
                  <div key={i}>{err}</div>
                ))}
              </div>
            </div>
          )}
        </div>

        <div
          className="flex justify-end px-5 py-3.5"
          style={{ borderTop: "1px solid var(--border-subtle)" }}
        >
          <button
            onClick={onCloseAndRescan}
            className="rounded-lg px-4 py-2 text-xs font-semibold text-white transition"
            style={{ backgroundColor: "var(--accent-blue)" }}
          >
            {t.resultDone}
          </button>
        </div>
      </div>
    </div>
  );
}
