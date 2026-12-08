import { Loader2 } from "lucide-react";

interface ScanningSkeletonProps {
  label: string;
  sublabel?: string;
}

export function ScanningSkeleton({ label, sublabel }: ScanningSkeletonProps) {
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2.5 overflow-hidden">
      {/* KPI Island Skeletons */}
      <div className="grid shrink-0 grid-cols-2 gap-2.5 lg:grid-cols-4">
        {[0, 1, 2, 3].map((i) => (
          <div key={i} className="island px-4 py-3">
            <div className="flex items-center justify-between">
              <div className="skeleton-bar h-3 w-24" />
              <div className="skeleton-bar h-4 w-4 rounded-md" />
            </div>
            <div className="skeleton-bar mt-2.5 h-6 w-28" />
            <div className="skeleton-bar mt-2 h-3 w-36" />
          </div>
        ))}
      </div>

      {/* Tabs Strip Skeleton */}
      <div className="island flex shrink-0 items-center justify-between px-3 py-2">
        <div className="flex items-center gap-2">
          <div className="skeleton-bar h-7 w-28 rounded-lg" />
          <div className="skeleton-bar h-7 w-24 rounded-lg" />
          <div className="skeleton-bar h-7 w-24 rounded-lg" />
        </div>
        <div className="flex items-center gap-2 text-xs" style={{ color: "var(--fg-muted)" }}>
          <Loader2 className="h-3.5 w-3.5 animate-spin" style={{ color: "var(--accent-blue)" }} />
          <span>{label}</span>
          {sublabel && (
            <span className="hidden max-w-[260px] truncate font-mono text-[11px] sm:inline">
              · {sublabel}
            </span>
          )}
        </div>
      </div>

      {/* Main 3-Column Islands Workspace Skeleton */}
      <div className="flex min-h-0 flex-1 gap-2.5 overflow-hidden">
        {/* Column 1: Session Tree Skeleton */}
        <section className="island flex w-[31%] min-w-[280px] max-w-[390px] flex-col overflow-hidden">
          <div
            className="shrink-0 space-y-2.5 p-3"
            style={{ borderBottom: "1px solid var(--border-subtle)" }}
          >
            <div className="skeleton-bar h-8 w-full rounded-lg" />
            <div className="flex items-center justify-between gap-2">
              <div className="flex gap-1.5">
                <div className="skeleton-bar h-6 w-12 rounded-md" />
                <div className="skeleton-bar h-6 w-14 rounded-md" />
                <div className="skeleton-bar h-6 w-14 rounded-md" />
              </div>
              <div className="skeleton-bar h-6 w-16 rounded-md" />
            </div>
          </div>
          <div className="flex-1 space-y-0 overflow-hidden">
            {[78, 62, 85, 54, 72, 66, 80, 58].map((w, idx) => (
              <div
                key={idx}
                className="space-y-2 px-3 py-3"
                style={{ borderBottom: "1px solid var(--border-subtle)" }}
              >
                <div className="flex items-center justify-between gap-3">
                  <div className="skeleton-bar h-3.5" style={{ width: `${w}%` }} />
                  <div className="skeleton-bar h-3.5 w-14 shrink-0" />
                </div>
                <div className="flex items-center justify-between gap-2">
                  <div className="skeleton-bar h-2.5 w-24" />
                  <div className="skeleton-bar h-2.5 w-20" />
                </div>
                <div className="skeleton-bar h-1.5 w-full rounded-full" />
              </div>
            ))}
          </div>
        </section>

        {/* Columns 2 & 3: Detail Summary/Categories + Full-height Files Skeleton */}
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-1 gap-2.5 overflow-hidden lg:grid-cols-[minmax(300px,380px)_minmax(0,1fr)]">
          {/* Block 1 + Block 2 */}
          <div className="flex min-h-0 flex-col gap-2.5 overflow-hidden">
            <section className="island shrink-0 space-y-3 p-4">
              <div className="skeleton-bar h-4 w-3/4" />
              <div className="skeleton-bar h-3 w-1/2" />
              <div className="island-sub flex items-center justify-between px-3 py-2.5">
                <div className="skeleton-bar h-3 w-20" />
                <div className="skeleton-bar h-3.5 w-16" />
              </div>
              <div className="island-sub flex items-center justify-between px-3 py-2.5">
                <div className="skeleton-bar h-3 w-24" />
                <div className="skeleton-bar h-3.5 w-16" />
              </div>
            </section>

            <section className="island flex flex-1 flex-col space-y-2.5 overflow-hidden p-4">
              <div className="flex items-center justify-between">
                <div className="skeleton-bar h-3.5 w-28" />
                <div className="skeleton-bar h-3 w-20" />
              </div>
              {[0, 1, 2, 3].map((idx) => (
                <div
                  key={idx}
                  className="island-sub flex items-center justify-between px-3 py-2.5"
                >
                  <div className="space-y-1.5">
                    <div className="skeleton-bar h-3 w-32" />
                    <div className="skeleton-bar h-2.5 w-16" />
                  </div>
                  <div className="skeleton-bar h-3.5 w-14" />
                </div>
              ))}
            </section>
          </div>

          {/* Block 3: Attachment Files List Skeleton */}
          <section className="island flex min-h-0 flex-col overflow-hidden">
            <div
              className="flex shrink-0 items-center justify-between px-4 py-3"
              style={{ borderBottom: "1px solid var(--border-subtle)" }}
            >
              <div className="skeleton-bar h-3.5 w-32" />
              <div className="skeleton-bar h-3 w-24" />
            </div>
            <div className="flex-1 overflow-hidden">
              {[52, 68, 44, 74, 60, 56, 70, 48, 64, 58].map((w, idx) => (
                <div
                  key={idx}
                  className="flex items-center justify-between gap-3 px-4 py-2.5"
                  style={{ borderBottom: "1px solid var(--border-subtle)" }}
                >
                  <div className="flex min-w-0 flex-1 items-center gap-2.5">
                    <div className="skeleton-bar h-3.5 w-3.5 shrink-0 rounded" />
                    <div className="min-w-0 flex-1 space-y-1.5">
                      <div
                        className="skeleton-bar h-3"
                        style={{ width: `${w}%` }}
                      />
                      <div
                        className="skeleton-bar h-2.5"
                        style={{ width: `${Math.min(90, w + 18)}%` }}
                      />
                    </div>
                  </div>
                  <div className="skeleton-bar h-3.5 w-14 shrink-0" />
                </div>
              ))}
            </div>
          </section>
        </div>
      </div>

      {/* Bottom Action Bar Skeleton */}
      <div className="island flex shrink-0 items-center justify-between px-4 py-3">
        <div className="skeleton-bar h-8 w-56 rounded-xl" />
        <div className="flex items-center gap-3">
          <div className="skeleton-bar h-7 w-24" />
          <div className="skeleton-bar h-9 w-28 rounded-lg" />
        </div>
      </div>
    </div>
  );
}
