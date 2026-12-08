import { FolderSearch } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { ActionBar } from "./components/ActionBar";
import { AuditCategoryView } from "./components/AuditCategoryView";
import { ConfirmModal } from "./components/ConfirmModal";
import { DirectoryPickerModal } from "./components/DirectoryPickerModal";
import { HarnessIcon } from "./components/HarnessIcon";
import { HeaderBar } from "./components/HeaderBar";
import { LargeFilesView } from "./components/LargeFilesView";
import { MediaPreviewModal } from "./components/MediaPreviewModal";
import { ResultModal } from "./components/ResultModal";
import { ScanningSkeleton } from "./components/ScanningSkeleton";
import { SessionTreeView } from "./components/SessionTreeView";
import { SummaryStrip, type ActiveTab } from "./components/SummaryStrip";
import { detectInitialLocale, dict, type Locale } from "./i18n";
import {
  checkProcessGuard,
  executeCleanup,
  getAppConfig,
  listHarnesses,
  scanHarness,
} from "./lib/api";
import {
  buildCleanupPlanPreview,
  emptySelection,
  flattenSessions,
  type SelectionState,
} from "./lib/selection";
import {
  applyThemeMode,
  loadThemeMode,
  saveThemeMode,
  type ThemeMode,
} from "./lib/theme";
import type {
  AttachmentFile,
  CleanupMode,
  CleanupResult,
  HarnessDescriptor,
  ProcessGuardStatus,
  ScanReport,
  SessionNode,
} from "./types/sweep";

export default function App() {
  const [locale, setLocale] = useState<Locale>(() => detectInitialLocale());
  const t = dict[locale];

  const [themeMode, setThemeMode] = useState<ThemeMode>(() => loadThemeMode());

  const [harnesses, setHarnesses] = useState<HarnessDescriptor[]>([]);
  const [activeHarnessId, setActiveHarnessId] = useState<string>("antigravity");
  const [onlyInstalled, setOnlyInstalled] = useState<boolean>(false);
  const [customDataRoot, setCustomDataRoot] = useState<string | null>(null);
  const [dirPickerOpen, setDirPickerOpen] = useState<boolean>(false);

  const [report, setReport] = useState<ScanReport | null>(null);
  const [processGuard, setProcessGuard] = useState<ProcessGuardStatus | null>(
    null
  );
  const [scanning, setScanning] = useState<boolean>(false);
  const [scanError, setScanError] = useState<string | null>(null);
  const [missingDataRoot, setMissingDataRoot] = useState<boolean>(false);

  const [activeTab, setActiveTab] = useState<ActiveTab>("sessions");
  const [mode, setMode] = useState<CleanupMode>("slimKeepSession");
  const [selection, setSelection] = useState<SelectionState>(() =>
    emptySelection()
  );

  const [previewFile, setPreviewFile] = useState<AttachmentFile | null>(null);
  const [confirmOpen, setConfirmOpen] = useState<boolean>(false);
  const [executing, setExecuting] = useState<boolean>(false);
  const [cleanupResult, setCleanupResult] = useState<CleanupResult | null>(
    null
  );

  // Sync browser tab title with active locale
  useEffect(() => {
    document.title = t.appName;
  }, [t.appName]);

  // Sync theme with system preference + manual override
  useEffect(() => {
    applyThemeMode(themeMode);
    saveThemeMode(themeMode);
    if (themeMode !== "system" || !window.matchMedia) return;

    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const listener = () => applyThemeMode("system");
    mq.addEventListener("change", listener);
    return () => mq.removeEventListener("change", listener);
  }, [themeMode]);

  const activeHarness = useMemo(
    () => harnesses.find((h) => h.id === activeHarnessId) ?? null,
    [harnesses, activeHarnessId]
  );

  const effectiveDataRoot =
    customDataRoot ?? report?.dataRoot ?? activeHarness?.defaultPath ?? "";

  const runScan = useCallback(
    async (harnessId: string, overrideRoot: string | null) => {
      setScanning(true);
      setScanError(null);
      setMissingDataRoot(false);
      setSelection(emptySelection());
      try {
        const res = await scanHarness(harnessId, overrideRoot);
        setReport(res);
        setProcessGuard(res.processGuard);
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        setReport(null);
        if (msg.toLowerCase().includes("data root does not exist")) {
          setMissingDataRoot(true);
        } else {
          setScanError(msg);
        }
        try {
          const guard = await checkProcessGuard(harnessId);
          setProcessGuard(guard);
        } catch {
          // ignore secondary error
        }
      } finally {
        setScanning(false);
      }
    },
    []
  );

  useEffect(() => {
    Promise.all([getAppConfig(), listHarnesses()])
      .then(([cfg, list]) => {
        setHarnesses(list);
        const initDir = cfg.initialDir || null;
        const explicitTarget = cfg.initialHarness
          ? list.find((h) => h.id === cfg.initialHarness && h.implemented)?.id
          : undefined;
        // If user did not explicitly specify a harness/dir, prefer the first detected installed harness
        const autoTarget = initDir
          ? list.find((h) => h.implemented)?.id
          : list.find((h) => h.implemented && h.detected)?.id ??
            list.find((h) => h.implemented)?.id;
        const targetHarness = explicitTarget ?? autoTarget ?? "antigravity";

        setActiveHarnessId(targetHarness);
        setCustomDataRoot(initDir);
        runScan(targetHarness, initDir);
      })
      .catch((err) =>
        setScanError(err instanceof Error ? err.message : String(err))
      );
  }, [runScan]);

  const handleSelectHarness = useCallback(
    (id: string) => {
      setActiveHarnessId(id);
      setCustomDataRoot(null);
      setReport(null);
      setProcessGuard(null);
      runScan(id, null);
    },
    [runScan]
  );

  const handleToggleOnlyInstalled = (checked: boolean) => {
    setOnlyInstalled(checked);
    if (checked) {
      const current = harnesses.find((h) => h.id === activeHarnessId);
      if (current && !current.detected) {
        const firstDetected = harnesses.find((h) => h.implemented && h.detected);
        if (firstDetected) {
          handleSelectHarness(firstDetected.id);
        }
      }
    }
  };

  const handleToggleLocale = () => {
    setLocale((prev) => {
      const next: Locale = prev === "zh" ? "en" : "zh";
      try {
        localStorage.setItem("harness-sweep-locale", next);
      } catch {
        // ignore
      }
      return next;
    });
  };

  const handleSelectDirectory = (picked: string) => {
    setCustomDataRoot(picked);
    runScan(activeHarnessId, picked);
  };

  const handleResetDefaultDir = () => {
    setCustomDataRoot(null);
    runScan(activeHarnessId, null);
  };

  const handleRecheckProcess = async () => {
    try {
      const guard = await checkProcessGuard(activeHarnessId);
      setProcessGuard(guard);
      setReport((prev) => (prev ? { ...prev, processGuard: guard } : prev));
    } catch {
      // ignore
    }
  };

  const handleToggleSession = (node: SessionNode) => {
    if (node.isRunning) return;
    setSelection((prev) => {
      const nextSessions = new Set(prev.sessionIds);
      if (nextSessions.has(node.id)) nextSessions.delete(node.id);
      else nextSessions.add(node.id);
      return { ...prev, sessionIds: nextSessions };
    });
  };

  const handleSelectVisibleSessions = (
    nodes: SessionNode[],
    checked: boolean
  ) => {
    setSelection((prev) => {
      const nextSessions = new Set(prev.sessionIds);
      for (const n of nodes) {
        if (n.isRunning) continue;
        if (checked) nextSessions.add(n.id);
        else nextSessions.delete(n.id);
      }
      return { ...prev, sessionIds: nextSessions };
    });
  };

  const handleToggleFile = (path: string) => {
    setSelection((prev) => {
      const next = new Set(prev.attachmentPaths);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return { ...prev, attachmentPaths: next };
    });
  };

  const handleToggleFilesBatch = (paths: string[], checked: boolean) => {
    setSelection((prev) => {
      const next = new Set(prev.attachmentPaths);
      for (const p of paths) {
        if (checked) next.add(p);
        else next.delete(p);
      }
      return { ...prev, attachmentPaths: next };
    });
  };

  const handleToggleOrphan = (path: string) => {
    setSelection((prev) => {
      const next = new Set(prev.orphanPaths);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return { ...prev, orphanPaths: next };
    });
  };

  const handleToggleOrphansBatch = (paths: string[], checked: boolean) => {
    setSelection((prev) => {
      const next = new Set(prev.orphanPaths);
      for (const p of paths) {
        if (checked) next.add(p);
        else next.delete(p);
      }
      return { ...prev, orphanPaths: next };
    });
  };

  const handleToggleVacuum = (sessionId: string) => {
    setSelection((prev) => {
      const next = new Set(prev.vacuumSessionIds);
      if (next.has(sessionId)) next.delete(sessionId);
      else next.add(sessionId);
      return { ...prev, vacuumSessionIds: next };
    });
  };

  const handleToggleVacuumBatch = (sessionIds: string[], checked: boolean) => {
    setSelection((prev) => {
      const next = new Set(prev.vacuumSessionIds);
      for (const id of sessionIds) {
        if (checked) next.add(id);
        else next.delete(id);
      }
      return { ...prev, vacuumSessionIds: next };
    });
  };

  const plan = useMemo(
    () => buildCleanupPlanPreview(report, selection, mode),
    [report, selection, mode]
  );

  const runningSessionIds = useMemo(() => {
    if (!report) return new Set<string>();
    return new Set(
      flattenSessions(report.sessions)
        .filter((s) => s.isRunning)
        .map((s) => s.id)
    );
  }, [report]);

  const handleConfirmCleanup = async () => {
    if (!report) return;
    setExecuting(true);
    try {
      const result = await executeCleanup({
        harnessId: report.harnessId,
        dataRoot: report.dataRoot,
        mode,
        sessionIdsToDelete: plan.effectiveSessionIdsToDelete,
        attachmentPaths: plan.effectiveAttachmentPaths,
        orphanPaths: plan.effectiveOrphanPaths,
        sessionIdsToVacuum: plan.effectiveVacuumSessionIds,
      });
      setConfirmOpen(false);
      setCleanupResult(result);
    } catch (err) {
      setConfirmOpen(false);
      setScanError(err instanceof Error ? err.message : String(err));
      await handleRecheckProcess();
    } finally {
      setExecuting(false);
    }
  };

  const handleResultDone = () => {
    setCleanupResult(null);
    runScan(activeHarnessId, customDataRoot);
  };

  return (
    <div
      className="flex h-screen flex-col gap-2.5 p-2.5"
      style={{ backgroundColor: "var(--canvas)", color: "var(--fg)" }}
    >
      <HeaderBar
        harnesses={harnesses}
        activeHarnessId={activeHarnessId}
        onSelectHarness={handleSelectHarness}
        onlyInstalled={onlyInstalled}
        onToggleOnlyInstalled={handleToggleOnlyInstalled}
        dataRoot={effectiveDataRoot}
        isCustomRoot={customDataRoot !== null}
        onPickDirectory={() => setDirPickerOpen(true)}
        onResetDefaultDir={handleResetDefaultDir}
        processGuard={processGuard}
        onRecheckProcess={handleRecheckProcess}
        scanning={scanning}
        onRescan={() => runScan(activeHarnessId, customDataRoot)}
        locale={locale}
        onToggleLocale={handleToggleLocale}
        themeMode={themeMode}
        onThemeModeChange={setThemeMode}
        t={t}
      />

      {scanError && (
        <div
          className="shrink-0 rounded-xl border px-4 py-2 text-xs"
          style={{
            borderColor: "var(--accent-red)",
            backgroundColor: "var(--accent-red-soft)",
            color: "var(--accent-red)",
          }}
        >
          {scanError}
        </div>
      )}

      {scanning ? (
        <ScanningSkeleton label={t.scanning} sublabel={effectiveDataRoot} />
      ) : report ? (
        <>
          <SummaryStrip
            report={report}
            activeTab={activeTab}
            onTabChange={setActiveTab}
            t={t}
          />

          <main className="flex min-h-0 flex-1 flex-col overflow-hidden">
            {activeTab === "sessions" && (
              <SessionTreeView
                sessions={report.sessions}
                selection={selection}
                mode={mode}
                isOffline={!(processGuard?.isRunning ?? false)}
                onToggleSession={handleToggleSession}
                onToggleFile={handleToggleFile}
                onToggleFilesBatch={handleToggleFilesBatch}
                onToggleVacuum={handleToggleVacuum}
                onSelectVisibleSessions={handleSelectVisibleSessions}
                onPreviewFile={setPreviewFile}
                t={t}
              />
            )}

            {activeTab === "audit" && (
              <AuditCategoryView
                report={report}
                selection={selection}
                onToggleFilesBatch={handleToggleFilesBatch}
                onToggleOrphansBatch={handleToggleOrphansBatch}
                onToggleOrphan={handleToggleOrphan}
                onToggleVacuumBatch={handleToggleVacuumBatch}
                onToggleVacuum={handleToggleVacuum}
                onPreviewFile={setPreviewFile}
                t={t}
              />
            )}

            {activeTab === "largeFiles" && (
              <LargeFilesView
                files={report.largeFiles}
                runningSessionIds={runningSessionIds}
                selection={selection}
                onToggleFile={handleToggleFile}
                onToggleFilesBatch={handleToggleFilesBatch}
                onPreviewFile={setPreviewFile}
                t={t}
              />
            )}
          </main>

          <ActionBar
            mode={mode}
            onModeChange={setMode}
            plan={plan}
            processGuard={processGuard}
            onClearSelection={() => setSelection(emptySelection())}
            onOpenConfirm={() => setConfirmOpen(true)}
            t={t}
          />
        </>
      ) : (
        <div className="island flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center">
          <FolderSearch
            className="h-10 w-10"
            style={{ color: "var(--fg-muted)" }}
          />
          <h2 className="text-sm font-semibold">
            {activeHarness
              ? `${activeHarness.name} · ${t.noDataRootTitle}`
              : t.noDataRootTitle}
          </h2>
          {missingDataRoot && effectiveDataRoot && (
            <div
              className="island-sub max-w-lg truncate px-3 py-1.5 font-mono text-[11px]"
              style={{ color: "var(--fg-muted)" }}
            >
              {effectiveDataRoot}
            </div>
          )}
          <p
            className="max-w-md text-xs"
            style={{ color: "var(--fg-muted)" }}
          >
            {t.noDataRootDesc}
          </p>
          <div className="mt-2 flex flex-wrap items-center justify-center gap-2">
            <button
              onClick={() => setDirPickerOpen(true)}
              className="rounded-lg px-4 py-2 text-xs font-medium text-white"
              style={{ backgroundColor: "var(--accent-blue)" }}
            >
              {t.chooseDir}
            </button>
            {harnesses
              .filter(
                (h) => h.implemented && h.detected && h.id !== activeHarnessId
              )
              .map((h) => (
                <button
                  key={h.id}
                  onClick={() => handleSelectHarness(h.id)}
                  className="island-sub row-hover flex items-center gap-1.5 px-3.5 py-2 text-xs font-medium"
                  style={{ color: "var(--fg)" }}
                >
                  <span style={{ color: "var(--fg-muted)" }}>
                    {t.switchToInstalled}
                  </span>
                  <HarnessIcon id={h.id} className="h-3.5 w-3.5" />
                  <span>{h.name}</span>
                </button>
              ))}
          </div>
        </div>
      )}

      <DirectoryPickerModal
        open={dirPickerOpen}
        initialPath={effectiveDataRoot}
        onClose={() => setDirPickerOpen(false)}
        onSelect={handleSelectDirectory}
        t={t}
      />

      <MediaPreviewModal
        file={previewFile}
        dataRoot={effectiveDataRoot}
        onClose={() => setPreviewFile(null)}
        t={t}
      />

      <ConfirmModal
        open={confirmOpen}
        mode={mode}
        plan={plan}
        executing={executing}
        onCancel={() => setConfirmOpen(false)}
        onConfirm={handleConfirmCleanup}
        t={t}
      />

      <ResultModal
        result={cleanupResult}
        onCloseAndRescan={handleResultDone}
        t={t}
      />
    </div>
  );
}
