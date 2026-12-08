import { ExternalLink, X } from "lucide-react";
import { useState } from "react";
import type { Dict } from "../i18n";
import {
  buildImagePreviewUrl,
  formatBytes,
  revealInFileManager,
} from "../lib/api";
import type { AttachmentFile } from "../types/sweep";

interface MediaPreviewModalProps {
  file: AttachmentFile | null;
  dataRoot: string;
  onClose: () => void;
  t: Dict;
}

export function MediaPreviewModal({
  file,
  dataRoot,
  onClose,
  t,
}: MediaPreviewModalProps) {
  const [failed, setFailed] = useState(false);

  if (!file) return null;

  const imgUrl = buildImagePreviewUrl(file.path, dataRoot);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-6 backdrop-blur-sm"
      style={{ backgroundColor: "var(--modal-backdrop)" }}
      onClick={onClose}
    >
      <div
        className="island flex max-h-[88vh] w-full max-w-4xl flex-col overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div
          className="flex items-center justify-between px-4 py-3"
          style={{ borderBottom: "1px solid var(--border-subtle)" }}
        >
          <div className="min-w-0">
            <div className="truncate text-sm font-semibold">{file.name}</div>
            <div
              className="truncate text-xs"
              style={{ color: "var(--fg-muted)" }}
            >
              {file.sessionTitle} · {file.relativePath} · {formatBytes(file.size)}
            </div>
          </div>
          <div className="flex items-center gap-2">
            <button
              onClick={() => revealInFileManager(file.path).catch(() => {})}
              className="island-sub row-hover flex items-center gap-1 px-2.5 py-1 text-xs"
            >
              <ExternalLink className="h-3.5 w-3.5" />
              <span>{t.revealInFinder}</span>
            </button>
            <button
              onClick={onClose}
              className="row-hover rounded-lg p-1.5"
              style={{ color: "var(--fg-muted)" }}
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        <div
          className="flex flex-1 items-center justify-center overflow-auto p-6"
          style={{ backgroundColor: "var(--canvas)" }}
        >
          {failed ? (
            <div
              className="rounded-lg px-4 py-3 text-xs"
              style={{
                backgroundColor: "var(--accent-red-soft)",
                color: "var(--accent-red)",
              }}
            >
              Preview unavailable for this file.
            </div>
          ) : (
            <img
              key={imgUrl}
              src={imgUrl}
              alt={file.name}
              onError={() => setFailed(true)}
              className="max-h-[68vh] max-w-full rounded-xl object-contain shadow-md"
              style={{ border: "1px solid var(--border)" }}
            />
          )}
        </div>
      </div>
    </div>
  );
}
