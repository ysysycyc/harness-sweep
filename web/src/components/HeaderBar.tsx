import {
  FolderOpen,
  Globe,
  Monitor,
  Moon,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  Sun,
} from "lucide-react";
import type { Dict, Locale } from "../i18n";
import type { ThemeMode } from "../lib/theme";
import type { HarnessDescriptor, ProcessGuardStatus } from "../types/sweep";
import { HarnessIcon } from "./HarnessIcon";

interface HeaderBarProps {
  harnesses: HarnessDescriptor[];
  activeHarnessId: string;
  onSelectHarness: (id: string) => void;
  onlyInstalled: boolean;
  onToggleOnlyInstalled: (checked: boolean) => void;
  dataRoot: string;
  isCustomRoot: boolean;
  onPickDirectory: () => void;
  onResetDefaultDir: () => void;
  processGuard: ProcessGuardStatus | null;
  onRecheckProcess: () => void;
  scanning: boolean;
  onRescan: () => void;
  locale: Locale;
  onToggleLocale: () => void;
  themeMode: ThemeMode;
  onThemeModeChange: (mode: ThemeMode) => void;
  t: Dict;
}

export function HeaderBar({
  harnesses,
  activeHarnessId,
  onSelectHarness,
  onlyInstalled,
  onToggleOnlyInstalled,
  dataRoot,
  isCustomRoot,
  onPickDirectory,
  onResetDefaultDir,
  processGuard,
  onRecheckProcess,
  scanning,
  onRescan,
  locale,
  onToggleLocale,
  themeMode,
  onThemeModeChange,
  t,
}: HeaderBarProps) {
  const isRunning = processGuard?.isRunning ?? false;
  const activeHarnessName =
    harnesses.find((h) => h.id === activeHarnessId)?.name ?? activeHarnessId;
  const visibleHarnesses = onlyInstalled
    ? harnesses.filter((h) => h.detected)
    : harnesses;

  const themeOptions: {
    id: ThemeMode;
    icon: typeof Monitor;
    label: string;
  }[] = [
    { id: "system", icon: Monitor, label: t.themeSystem },
    { id: "light", icon: Sun, label: t.themeLight },
    { id: "dark", icon: Moon, label: t.themeDark },
  ];

  return (
    <header className="island shrink-0 px-4 py-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        {/* Brand + Harness Selector */}
        <div className="flex flex-wrap items-center gap-3">
          <img
            src="/favicon.svg"
            alt={t.appName}
            className="h-9 w-9 shrink-0 rounded-xl shadow-sm"
          />
          <div>
            <div className="flex items-center gap-2">
              <h1 className="text-sm font-semibold tracking-tight">
                {t.appName}
              </h1>
              <span
                className="rounded-md px-1.5 py-0.5 text-[10px] font-medium"
                style={{
                  backgroundColor: "var(--island-elevated)",
                  color: "var(--fg-muted)",
                }}
              >
                v0.2
              </span>
            </div>
            <p className="text-xs" style={{ color: "var(--fg-muted)" }}>
              {t.subtitle}
            </p>
          </div>

          <div className="island-sub ml-1 flex items-center gap-1 p-1">
            {visibleHarnesses.length === 0 ? (
              <span
                className="px-2.5 py-1 text-xs"
                style={{ color: "var(--fg-muted)" }}
              >
                {t.noInstalledHarnesses}
              </span>
            ) : (
              visibleHarnesses.map((h) => {
                const active = h.id === activeHarnessId;
                const notFound = h.implemented && !h.detected;
                return (
                  <button
                    key={h.id}
                    disabled={!h.implemented}
                    onClick={() => h.implemented && onSelectHarness(h.id)}
                    title={h.description}
                    className="flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition disabled:cursor-not-allowed"
                    style={
                      active
                        ? {
                            backgroundColor: "var(--accent-blue)",
                            color: "#ffffff",
                          }
                        : {
                            color: h.implemented
                              ? notFound
                                ? "var(--fg-muted)"
                                : "var(--fg-secondary)"
                              : "var(--fg-muted)",
                            opacity: h.implemented ? (notFound ? 0.8 : 1) : 0.65,
                          }
                    }
                  >
                    <HarnessIcon
                      id={h.id}
                      active={active}
                      className="h-3.5 w-3.5 shrink-0"
                    />
                    <span>{h.name}</span>
                    {!h.implemented && (
                      <span
                        className="rounded px-1 py-0.5 text-[9px]"
                        style={{
                          backgroundColor: "var(--island)",
                          color: "var(--fg-muted)",
                        }}
                      >
                        {t.comingSoon}
                      </span>
                    )}
                    {notFound && !active && (
                      <span
                        className="rounded px-1 py-0.5 text-[9px]"
                        style={{
                          backgroundColor: "var(--island)",
                          color: "var(--fg-muted)",
                        }}
                      >
                        {t.notDetectedBadge}
                      </span>
                    )}
                  </button>
                );
              })
            )}
          </div>

          <label
            className="island-sub row-hover flex items-center gap-1.5 px-2.5 py-1.5 text-[11px] font-medium transition select-none"
            style={{
              color: onlyInstalled
                ? "var(--accent-blue)"
                : "var(--fg-secondary)",
              borderColor: onlyInstalled
                ? "var(--accent-blue)"
                : "var(--border-subtle)",
              backgroundColor: onlyInstalled
                ? "var(--accent-blue-soft)"
                : "var(--island-elevated)",
            }}
          >
            <input
              type="checkbox"
              checked={onlyInstalled}
              onChange={(e) => onToggleOnlyInstalled(e.target.checked)}
              className="h-3.5 w-3.5"
              style={{ accentColor: "var(--accent-blue)" }}
            />
            <span>{t.onlyInstalled}</span>
          </label>
        </div>

        {/* Right Controls */}
        <div className="flex flex-wrap items-center gap-2">
          {/* Process Guard Pill */}
          {processGuard && (
            <button
              onClick={onRecheckProcess}
              title={
                isRunning
                  ? `${t.processOnlineHint}\nPIDs: ${processGuard.blockingProcesses
                      .map((p) => `${p.name}(${p.pid})`)
                      .join(", ")}`
                  : t.processOfflineHint
              }
              className="flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition"
              style={
                isRunning
                  ? {
                      borderColor: "var(--accent-yellow)",
                      backgroundColor: "var(--accent-yellow-soft)",
                      color: "var(--accent-yellow)",
                    }
                  : {
                      borderColor: "var(--accent-green)",
                      backgroundColor: "var(--accent-green-soft)",
                      color: "var(--accent-green)",
                    }
              }
            >
              {isRunning ? (
                <ShieldAlert className="h-3.5 w-3.5" />
              ) : (
                <ShieldCheck className="h-3.5 w-3.5" />
              )}
              <span>
                {activeHarnessName}{" "}
                {isRunning ? t.processOnline : t.processOffline}
              </span>
            </button>
          )}

          {/* Theme Switcher (System / Light / Dark) */}
          <div className="island-sub flex items-center gap-0.5 p-0.5">
            {themeOptions.map((opt) => {
              const Icon = opt.icon;
              const active = themeMode === opt.id;
              return (
                <button
                  key={opt.id}
                  onClick={() => onThemeModeChange(opt.id)}
                  title={opt.label}
                  className="rounded-md p-1.5 transition"
                  style={
                    active
                      ? {
                          backgroundColor: "var(--island)",
                          color: "var(--accent-blue)",
                          boxShadow: "0 1px 2px rgba(0,0,0,0.12)",
                        }
                      : { color: "var(--fg-muted)" }
                  }
                >
                  <Icon className="h-3.5 w-3.5" />
                </button>
              );
            })}
          </div>

          {/* Language Switch */}
          <button
            onClick={onToggleLocale}
            className="island-sub row-hover flex items-center gap-1.5 px-2.5 py-1.5 text-xs font-medium transition"
            style={{ color: "var(--fg-secondary)" }}
          >
            <Globe className="h-3.5 w-3.5" style={{ color: "var(--fg-muted)" }} />
            <span>{locale === "zh" ? "中文 / EN" : "EN / 中文"}</span>
          </button>

          {/* Rescan */}
          <button
            onClick={onRescan}
            disabled={scanning}
            className="flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium text-white transition disabled:opacity-50"
            style={{ backgroundColor: "var(--accent-blue)" }}
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${scanning ? "animate-spin" : ""}`}
            />
            <span>{scanning ? t.scanning : t.rescan}</span>
          </button>
        </div>
      </div>

      {/* Data Root Row */}
      <div className="island-sub mt-2.5 flex items-center justify-between gap-2 px-3 py-1.5 text-xs">
        <div className="flex min-w-0 items-center gap-2">
          <FolderOpen
            className="h-3.5 w-3.5 shrink-0"
            style={{ color: "var(--accent-blue)" }}
          />
          <span
            className="truncate font-mono text-[11px]"
            style={{ color: "var(--fg-secondary)" }}
            title={dataRoot}
          >
            {dataRoot || "—"}
          </span>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          {isCustomRoot && (
            <button
              onClick={onResetDefaultDir}
              className="row-hover flex items-center gap-1 rounded-md px-2 py-0.5 text-[11px] transition"
              style={{ color: "var(--fg-muted)" }}
            >
              <RotateCcw className="h-3 w-3" />
              <span>{t.resetDefault}</span>
            </button>
          )}
          <button
            onClick={onPickDirectory}
            className="row-hover rounded-md border px-2.5 py-0.5 text-[11px] font-medium transition"
            style={{
              backgroundColor: "var(--island)",
              borderColor: "var(--border)",
              color: "var(--fg)",
            }}
          >
            {t.chooseDir}
          </button>
        </div>
      </div>
    </header>
  );
}
