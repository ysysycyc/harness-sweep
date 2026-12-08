interface HarnessIconProps {
  id: string;
  active?: boolean;
  className?: string;
}

/**
 * Official-style vector brand marks for supported and upcoming AI harnesses.
 */
export function HarnessIcon({
  id,
  active = false,
  className = "h-4 w-4 shrink-0",
}: HarnessIconProps) {
  if (id === "antigravity") {
    // Google Antigravity stylized arch/A mark with four-color gradient (or white on active pill)
    const gradId = active ? "agy-grad-active" : "agy-grad-brand";
    return (
      <svg
        viewBox="0 0 24 24"
        fill="none"
        className={className}
        aria-hidden="true"
      >
        {!active && (
          <defs>
            <linearGradient
              id={gradId}
              x1="4"
              y1="20"
              x2="20"
              y2="4"
              gradientUnits="userSpaceOnUse"
            >
              <stop offset="0%" stopColor="#4285F4" />
              <stop offset="40%" stopColor="#34A853" />
              <stop offset="72%" stopColor="#FBBC05" />
              <stop offset="100%" stopColor="#EA4335" />
            </linearGradient>
          </defs>
        )}
        <path
          d="M5.2 19.2C4.4 19.6 3.6 18.8 4 17.9L10.3 4.8C11 3.3 13 3.3 13.7 4.8L20 17.9C20.4 18.8 19.6 19.6 18.8 19.2L13.5 16.5C12.55 16 11.45 16 10.5 16.5L5.2 19.2Z"
          fill={active ? "#ffffff" : `url(#${gradId})`}
        />
      </svg>
    );
  }

  if (id === "claude-code") {
    // Anthropic Claude official starburst sparkle emblem (#D97757 terracotta)
    return (
      <svg
        viewBox="0 0 24 24"
        fill="none"
        className={className}
        aria-hidden="true"
      >
        <path
          d="M12 2.2l1.15 6.35 4.8-4.3-3.25 5.55 6.45-.55-5.7 3 5.7 3-6.45-.55 3.25 5.55-4.8-4.3L12 21.8l-1.15-6.35-4.8 4.3 3.25-5.55-6.45.55 5.7-3-5.7-3 6.45.55-3.25-5.55 4.8 4.3L12 2.2z"
          fill={active ? "#ffffff" : "#D97757"}
        />
      </svg>
    );
  }

  if (id === "codex") {
    // OpenAI / Codex official six-petal interwoven blossom emblem
    return (
      <svg
        viewBox="0 0 24 24"
        fill="currentColor"
        className={className}
        aria-hidden="true"
      >
        <path d="M22.282 9.821a5.985 5.985 0 0 0-.516-4.91 6.046 6.046 0 0 0-6.51-2.9A6.065 6.065 0 0 0 4.981 4.18a5.985 5.985 0 0 0-3.998 2.9 6.046 6.046 0 0 0 .743 7.097 5.98 5.98 0 0 0 .51 4.911 6.051 6.051 0 0 0 6.515 2.9A5.985 5.985 0 0 0 13.26 24a6.056 6.056 0 0 0 5.772-4.206 5.99 5.99 0 0 0 3.997-2.9 6.056 6.056 0 0 0-.747-7.073zM13.26 22.43a4.476 4.476 0 0 1-2.876-1.04l.141-.081 4.779-2.758a.795.795 0 0 0 .392-.681v-6.737l2.02 1.168a.071.071 0 0 1 .038.052v5.583a4.504 4.504 0 0 1-4.494 4.494zM3.6 18.304a4.47 4.47 0 0 1-.535-3.014l.142.085 4.783 2.759a.771.771 0 0 0 .78 0l5.843-3.369v2.332a.08.08 0 0 1-.033.062L9.74 19.95a4.5 4.5 0 0 1-6.14-1.646zM2.34 7.896a4.485 4.485 0 0 1 2.366-1.973V11.6a.766.766 0 0 0 .388.676l5.815 3.355-2.02 1.168a.076.076 0 0 1-.071 0l-4.83-2.786A4.504 4.504 0 0 1 2.34 7.872zm16.597 3.855l-5.833-3.387L15.119 7.2a.076.076 0 0 1 .071 0l4.83 2.791a4.494 4.494 0 0 1-.676 8.105v-5.678a.79.79 0 0 0-.407-.667zm2.01-3.023l-.141-.085-4.774-2.782a.776.776 0 0 0-.785 0L9.409 9.23V6.897a.066.066 0 0 1 .028-.061l4.83-2.787a4.5 4.5 0 0 1 6.68 4.66zm-12.64 4.135l-2.02-1.164a.08.08 0 0 1-.038-.057V6.075a4.5 4.5 0 0 1 7.375-3.453l-.142.08L8.704 5.46a.795.795 0 0 0-.393.681zm1.097-2.365l2.602-1.5 2.607 1.5v2.999l-2.597 1.5-2.607-1.5z" />
      </svg>
    );
  }

  if (id === "workbuddy") {
    // WorkBuddy official icon: mint-emerald rounded square with tilted white cat-ear bot & dual pill eyes
    const bgId = active ? "wb-bg-active" : "wb-bg-brand";
    const clipId = active ? "wb-clip-active" : "wb-clip-brand";
    return (
      <svg
        viewBox="0 0 24 24"
        fill="none"
        className={className}
        aria-hidden="true"
      >
        <defs>
          <linearGradient
            id={bgId}
            x1="2"
            y1="2"
            x2="22"
            y2="22"
            gradientUnits="userSpaceOnUse"
          >
            <stop offset="0%" stopColor="#00C9A7" />
            <stop offset="100%" stopColor="#32BE6A" />
          </linearGradient>
          <clipPath id={clipId}>
            <rect x="2" y="2" width="20" height="20" rx="5.5" />
          </clipPath>
        </defs>
        <g clipPath={`url(#${clipId})`}>
          <rect x="2" y="2" width="20" height="20" rx="5.5" fill={`url(#${bgId})`} />
          {/* Tilted white cat-ear helmet silhouette */}
          <path
            d="M4.2 22.8C3.2 20.4 4.1 18.6 5.0 17.6C4.0 15.6 2.9 13.0 2.7 11.4C2.6 10.7 3.2 10.3 4.0 10.4C5.4 10.5 7.0 10.8 7.9 11.1C9.4 9.5 11.4 8.3 13.6 7.7C14.3 6.1 15.1 4.2 15.9 3.4C16.4 2.9 17.1 3.1 17.6 3.7C18.6 4.9 19.5 6.4 20.1 7.6C21.2 8.2 22.1 8.9 22.8 9.8L22.8 22.8H4.2Z"
            fill="#F4FFFB"
          />
          {/* Inner emerald visor face tilted -30 deg */}
          <g transform="rotate(-30 14.2 16.2)">
            <rect
              x="7.6"
              y="10.8"
              width="13.8"
              height="10.8"
              rx="4.4"
              fill={`url(#${bgId})`}
            />
            {/* Two white pill eyes */}
            <rect x="11.2" y="14.2" width="2.3" height="4.4" rx="1.15" fill="#FFFFFF" />
            <rect x="16.4" y="14.2" width="2.3" height="4.4" rx="1.15" fill="#FFFFFF" />
          </g>
        </g>
      </svg>
    );
  }

  return null;
}
