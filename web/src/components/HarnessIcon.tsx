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
    // WorkBuddy stylized rounded badge with vivid cyan-emerald gradient & W wave
    const gradId = active ? "wb-grad-active" : "wb-grad-brand";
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
              x1="3"
              y1="3"
              x2="21"
              y2="21"
              gradientUnits="userSpaceOnUse"
            >
              <stop offset="0%" stopColor="#00C2FF" />
              <stop offset="100%" stopColor="#00D48A" />
            </linearGradient>
          </defs>
        )}
        <rect
          x="2.5"
          y="2.5"
          width="19"
          height="19"
          rx="5.5"
          stroke={active ? "#ffffff" : `url(#${gradId})`}
          strokeWidth="2.1"
        />
        <path
          d="M6.8 8.8L9.1 15.4L12 10.2L14.9 15.4L17.2 8.8"
          stroke={active ? "#ffffff" : `url(#${gradId})`}
          strokeWidth="2.1"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
    );
  }

  return null;
}
