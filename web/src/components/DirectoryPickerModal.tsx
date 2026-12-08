import { ArrowUp, Folder, Home, X } from "lucide-react";
import { useEffect, useState } from "react";
import type { Dict } from "../i18n";
import { browseDirectory, type BrowseResponse } from "../lib/api";

interface DirectoryPickerModalProps {
  open: boolean;
  initialPath: string;
  onClose: () => void;
  onSelect: (path: string) => void;
  t: Dict;
}

export function DirectoryPickerModal({
  open,
  initialPath,
  onClose,
  onSelect,
  t,
}: DirectoryPickerModalProps) {
  const [inputPath, setInputPath] = useState(initialPath);
  const [data, setData] = useState<BrowseResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadDir = async (target?: string) => {
    setLoading(true);
    setError(null);
    try {
      const res = await browseDirectory(target);
      setData(res);
      setInputPath(res.currentPath);
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (open) {
      loadDir(initialPath);
    }
  }, [open, initialPath]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4 backdrop-blur-sm"
      style={{ backgroundColor: "var(--modal-backdrop)" }}
      onClick={onClose}
    >
      <div
        className="island flex max-h-[82vh] w-full max-w-2xl flex-col overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div
          className="flex items-center justify-between px-5 py-3.5"
          style={{ borderBottom: "1px solid var(--border-subtle)" }}
        >
          <h2 className="text-sm font-semibold">{t.dirPickerTitle}</h2>
          <button
            onClick={onClose}
            className="row-hover rounded-lg p-1.5"
            style={{ color: "var(--fg-muted)" }}
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-3 p-4">
          <form
            className="flex items-center gap-2"
            onSubmit={(e) => {
              e.preventDefault();
              loadDir(inputPath);
            }}
          >
            <input
              type="text"
              value={inputPath}
              onChange={(e) => setInputPath(e.target.value)}
              placeholder={t.dirPickerPlaceholder}
              className="island-input flex-1 px-3 py-1.5 font-mono text-xs"
            />
            <button
              type="submit"
              className="island-sub row-hover px-3 py-1.5 text-xs font-medium"
            >
              {t.dirPickerGo}
            </button>
          </form>

          <div className="flex items-center gap-2 text-xs">
            <button
              disabled={!data?.parentPath || loading}
              onClick={() => data?.parentPath && loadDir(data.parentPath)}
              className="island-sub row-hover flex items-center gap-1 px-2.5 py-1 disabled:opacity-40"
            >
              <ArrowUp className="h-3.5 w-3.5" />
              <span>{t.dirPickerUp}</span>
            </button>
            {data?.homePath && (
              <button
                disabled={loading}
                onClick={() => loadDir(data.homePath!)}
                className="island-sub row-hover flex items-center gap-1 px-2.5 py-1"
              >
                <Home className="h-3.5 w-3.5" />
                <span>{t.dirPickerHome}</span>
              </button>
            )}
          </div>

          {error && (
            <div
              className="rounded-lg px-3 py-2 text-xs"
              style={{
                backgroundColor: "var(--accent-red-soft)",
                color: "var(--accent-red)",
              }}
            >
              {error}
            </div>
          )}

          <div
            className="island-sub max-h-72 overflow-y-auto"
            style={{ borderColor: "var(--border-subtle)" }}
          >
            {!data || data.directories.length === 0 ? (
              <div
                className="p-6 text-center text-xs"
                style={{ color: "var(--fg-muted)" }}
              >
                {t.dirPickerEmpty}
              </div>
            ) : (
              <div className="divide-y" style={{ borderColor: "var(--border-subtle)" }}>
                {data.directories.map((dir) => (
                  <button
                    key={dir.path}
                    onClick={() => loadDir(dir.path)}
                    className="row-hover flex w-full items-center gap-2.5 px-3.5 py-2 text-left text-xs transition"
                    style={{ borderColor: "var(--border-subtle)" }}
                  >
                    <Folder
                      className="h-4 w-4 shrink-0"
                      style={{ color: "var(--accent-blue)" }}
                    />
                    <span className="truncate font-medium">{dir.name}</span>
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>

        <div
          className="flex items-center justify-between gap-2 px-5 py-3.5"
          style={{ borderTop: "1px solid var(--border-subtle)" }}
        >
          <span
            className="truncate font-mono text-[11px]"
            style={{ color: "var(--fg-muted)" }}
          >
            {inputPath}
          </span>
          <div className="flex shrink-0 items-center gap-2">
            <button
              onClick={onClose}
              className="island-sub row-hover px-3.5 py-1.5 text-xs font-medium"
            >
              {t.confirmCancel}
            </button>
            <button
              onClick={() => {
                if (inputPath.trim()) {
                  onSelect(inputPath.trim());
                  onClose();
                }
              }}
              className="rounded-lg px-4 py-1.5 text-xs font-semibold text-white transition"
              style={{ backgroundColor: "var(--accent-blue)" }}
            >
              {t.dirPickerUseCurrent}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
