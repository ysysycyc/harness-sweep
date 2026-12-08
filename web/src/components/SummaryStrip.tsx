import {
  Database,
  FileStack,
  FolderTree,
  HardDrive,
  Info,
  Layers,
  Sparkles,
  Trash2,
} from "lucide-react";
import type { Dict } from "../i18n";
import { formatBytes } from "../lib/api";
import type { ScanReport } from "../types/sweep";

export type ActiveTab = "sessions" | "audit" | "largeFiles";

interface SummaryStripProps {
  report: ScanReport;
  activeTab: ActiveTab;
  onTabChange: (tab: ActiveTab) => void;
  t: Dict;
}

export function SummaryStrip({
  report,
  activeTab,
  onTabChange,
  t,
}: SummaryStripProps) {
  const { totals } = report;

  const cards = [
    {
      label: t.totalUsed,
      value: formatBytes(totals.totalSize),
      sub: `${totals.topLevelSessions} / ${totals.subagentSessions} ${t.sessionsCount}`,
      icon: HardDrive,
      color: "var(--accent-blue)",
    },
    {
      label: t.attachmentsTotal,
      value: formatBytes(totals.brainAttachmentsSize),
      sub: `${totals.totalAttachmentFiles} ${t.filesUnit}`,
      icon: Layers,
      color: "var(--accent-pink)",
    },
    {
      label: t.conversationDbs,
      value: formatBytes(totals.conversationsDbSize),
      sub: `${t.reclaimableFrag}: ${formatBytes(totals.dbReclaimableEstimate)}`,
      icon: Database,
      color: "var(--accent-green)",
    },
    {
      label: t.orphansTotal,
      value: formatBytes(totals.orphansSize),
      sub: `${report.orphans.length} ${t.itemsUnit}`,
      icon: Trash2,
      color: "var(--accent-yellow)",
    },
  ];

  const tabs: {
    id: ActiveTab;
    label: string;
    icon: typeof FolderTree;
    count?: number;
  }[] = [
    {
      id: "sessions",
      label: t.tabSessions,
      icon: FolderTree,
      count: totals.topLevelSessions,
    },
    {
      id: "audit",
      label: t.tabAudit,
      icon: Sparkles,
      count: report.auditCategories.filter(
        (c) => c.size > 0 || c.itemCount > 0
      ).length,
    },
    {
      id: "largeFiles",
      label: t.tabLargeFiles,
      icon: FileStack,
      count: report.largeFiles.length,
    },
  ];

  return (
    <div className="shrink-0 space-y-2.5">
      {/* KPI Island Cards */}
      <div className="grid grid-cols-2 gap-2.5 lg:grid-cols-4">
        {cards.map((card) => {
          const Icon = card.icon;
          return (
            <div key={card.label} className="island px-4 py-3">
              <div className="flex items-center justify-between">
                <span
                  className="text-[11px] font-medium"
                  style={{ color: "var(--fg-muted)" }}
                >
                  {card.label}
                </span>
                <Icon className="h-4 w-4" style={{ color: card.color }} />
              </div>
              <div className="mt-1 text-lg font-semibold tracking-tight">
                {card.value}
              </div>
              <div
                className="mt-0.5 truncate text-[11px]"
                style={{ color: "var(--fg-muted)" }}
              >
                {card.sub}
              </div>
            </div>
          );
        })}
      </div>

      {/* Navigation Tabs + Exclusion Banner Island */}
      <div className="island flex flex-wrap items-center justify-between gap-2 px-3 py-1.5">
        <div className="flex items-center gap-1">
          {tabs.map((tab) => {
            const Icon = tab.icon;
            const isActive = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                onClick={() => onTabChange(tab.id)}
                className="flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition"
                style={
                  isActive
                    ? {
                        backgroundColor: "var(--accent-blue-soft)",
                        color: "var(--accent-blue)",
                      }
                    : { color: "var(--fg-secondary)" }
                }
              >
                <Icon className="h-3.5 w-3.5" />
                <span>{tab.label}</span>
                {typeof tab.count === "number" && (
                  <span
                    className="rounded-full px-1.5 py-0.2 text-[10px]"
                    style={
                      isActive
                        ? {
                            backgroundColor: "var(--accent-blue)",
                            color: "#ffffff",
                          }
                        : {
                            backgroundColor: "var(--island-elevated)",
                            color: "var(--fg-muted)",
                          }
                    }
                  >
                    {tab.count}
                  </span>
                )}
              </button>
            );
          })}
        </div>

        <div
          className="hidden items-center gap-1.5 pr-1 text-[11px] xl:flex"
          style={{ color: "var(--fg-muted)" }}
        >
          <Info className="h-3.5 w-3.5 shrink-0" />
          <span>
            {report.harnessId === "codex"
              ? t.codexProtectedExcluded
              : report.harnessId === "claude-code"
              ? t.claudeProtectedExcluded
              : report.harnessId === "workbuddy"
              ? t.workbuddyProtectedExcluded
              : report.harnessId === "deepseek"
              ? t.deepseekProtectedExcluded
              : t.topScratchExcluded}
          </span>
        </div>
      </div>
    </div>
  );
}
