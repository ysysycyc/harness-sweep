import {
  AlertTriangle,
  Check,
  ChevronsUpDown,
  Eraser,
  Layers,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Dict } from "../i18n";
import { formatBytes } from "../lib/api";
import type { CleanupPlanPreview } from "../lib/selection";
import type { CleanupMode, ProcessGuardStatus } from "../types/sweep";

interface ActionBarProps {
  mode: CleanupMode;
  onModeChange: (mode: CleanupMode) => void;
  plan: CleanupPlanPreview;
  processGuard: ProcessGuardStatus | null;
  onClearSelection: () => void;
  onOpenConfirm: () => void;
  t: Dict;
}

export function ActionBar({
  mode,
  onModeChange,
  plan,
  processGuard,
  onClearSelection,
  onOpenConfirm,
  t,
}: ActionBarProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const dropdownRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menuOpen) return;
    const handleClickOutside = (e: MouseEvent) => {
      if (
        dropdownRef.current &&
        !dropdownRef.current.contains(e.target as Node)
      ) {
        setMenuOpen(false);
      }
    };
    const handleKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setMenuOpen(false);
    };
    document.addEventListener("mousedown", handleClickOutside);
    document.addEventListener("keydown", handleKey);
    return () => {
      document.removeEventListener("mousedown", handleClickOutside);
      document.removeEventListener("keydown", handleKey);
    };
  }, [menuOpen]);

  const blockedByOnline =
    (processGuard?.isRunning ?? false) && plan.requiresOffline;
  const canExecute = plan.totalOperations > 0 && !blockedByOnline;

  const isDeleteMode = mode === "deleteEntireSession";

  const modeOptions: {
    id: CleanupMode;
    label: string;
    desc: string;
    icon: typeof Layers;
    accent: string;
    soft: string;
  }[] = [
    {
      id: "slimKeepSession",
      label: t.modeSlim,
      desc: t.modeSlimDesc,
      icon: Layers,
      accent: "var(--accent-blue)",
      soft: "var(--accent-blue-soft)",
    },
    {
      id: "deleteEntireSession",
      label: t.modeDelete,
      desc: t.modeDeleteDesc,
      icon: Trash2,
      accent: "var(--accent-red)",
      soft: "var(--accent-red-soft)",
    },
  ];

  const activeOpt =
    modeOptions.find((o) => o.id === mode) ?? modeOptions[0];
  const ActiveIcon = activeOpt.icon;

  return (
    <footer className="island shrink-0 px-4 py-2.5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        {/* Click-to-Select Cleanup Mode Switcher */}
        <div className="flex flex-wrap items-center gap-3">
          <div className="relative" ref={dropdownRef}>
            <button
              type="button"
              onClick={() => setMenuOpen((o) => !o)}
              className="row-hover flex items-center gap-2 rounded-xl border px-3 py-2 text-xs font-medium transition"
              style={{
                backgroundColor: activeOpt.soft,
                borderColor: activeOpt.accent,
                color: activeOpt.accent,
              }}
            >
              <ActiveIcon className="h-3.5 w-3.5 shrink-0" />
              <span>{activeOpt.label}</span>
              <ChevronsUpDown className="ml-0.5 h-3.5 w-3.5 shrink-0 opacity-80" />
            </button>

            {menuOpen && (
              <div
                className="island absolute bottom-full left-0 z-40 mb-2 w-[360px] max-w-[90vw] p-1.5"
                style={{ boxShadow: "0 12px 32px rgba(0, 0, 0, 0.28)" }}
              >
                <div
                  className="px-2.5 py-1.5 text-[10px] font-semibold uppercase tracking-wider"
                  style={{ color: "var(--fg-muted)" }}
                >
                  {t.modeLabel}
                </div>
                <div className="space-y-1">
                  {modeOptions.map((opt) => {
                    const Icon = opt.icon;
                    const selected = opt.id === mode;
                    return (
                      <button
                        key={opt.id}
                        type="button"
                        onClick={() => {
                          onModeChange(opt.id);
                          setMenuOpen(false);
                        }}
                        className="row-hover flex w-full items-start gap-2.5 rounded-lg border px-2.5 py-2 text-left transition"
                        style={{
                          backgroundColor: selected ? opt.soft : "transparent",
                          borderColor: selected ? opt.accent : "transparent",
                        }}
                      >
                        <Icon
                          className="mt-0.5 h-4 w-4 shrink-0"
                          style={{ color: opt.accent }}
                        />
                        <div className="min-w-0 flex-1">
                          <div
                            className="text-xs font-semibold"
                            style={{
                              color: selected ? opt.accent : "var(--fg)",
                            }}
                          >
                            {opt.label}
                          </div>
                          <div
                            className="mt-0.5 text-[11px] leading-snug"
                            style={{ color: "var(--fg-muted)" }}
                          >
                            {opt.desc}
                          </div>
                        </div>
                        {selected && (
                          <Check
                            className="mt-0.5 h-4 w-4 shrink-0"
                            style={{ color: opt.accent }}
                          />
                        )}
                      </button>
                    );
                  })}
                </div>
              </div>
            )}
          </div>

          {blockedByOnline && (
            <div
              className="flex items-center gap-1.5 text-[11px]"
              style={{ color: "var(--accent-yellow)" }}
            >
              <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
              <span>{t.blockedOnlineNotice}</span>
            </div>
          )}
        </div>

        {/* Summary & Execute */}
        <div className="flex items-center gap-3">
          <div className="text-right">
            <div className="text-[11px]" style={{ color: "var(--fg-muted)" }}>
              {t.selectedSummary}
            </div>
            <div className="flex items-baseline justify-end gap-2">
              <span className="text-base font-semibold">
                {formatBytes(plan.estimatedFreedBytes)}
              </span>
              <span className="text-[11px]" style={{ color: "var(--fg-muted)" }}>
                ({plan.totalOperations} {t.itemsUnit})
              </span>
            </div>
          </div>

          {plan.totalOperations > 0 && (
            <button
              onClick={onClearSelection}
              className="island-sub row-hover flex items-center gap-1 px-2.5 py-2 text-xs transition"
              style={{ color: "var(--fg-secondary)" }}
            >
              <X className="h-3.5 w-3.5" />
              <span>{t.clearSelection}</span>
            </button>
          )}

          <button
            onClick={onOpenConfirm}
            disabled={!canExecute}
            className="flex items-center gap-1.5 rounded-lg px-4 py-2 text-xs font-semibold text-white transition disabled:cursor-not-allowed disabled:opacity-40"
            style={{
              backgroundColor: isDeleteMode
                ? "var(--accent-red)"
                : "var(--accent-blue)",
            }}
          >
            <Eraser className="h-3.5 w-3.5" />
            <span>{t.reviewAndClean}</span>
          </button>
        </div>
      </div>
    </footer>
  );
}
