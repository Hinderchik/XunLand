// Inline stroke/fill icons derived from Lucide (ISC license) geometry.
// Keeping them inline avoids a runtime dependency and lets fill/stroke switch
// instantly for active states (play/pause, enabled toggles).
import type { CSSProperties, ReactNode } from "react";

type IconProps = {
  size?: number;
  className?: string;
  style?: CSSProperties;
  strokeWidth?: number;
  fill?: boolean;
};

function make(children: ReactNode) {
  return function Icon({ size = 18, className, style, strokeWidth = 2, fill = false }: IconProps) {
    return (
      <svg
        width={size}
        height={size}
        viewBox="0 0 24 24"
        fill={fill ? "currentColor" : "none"}
        stroke="currentColor"
        strokeWidth={strokeWidth}
        strokeLinecap="round"
        strokeLinejoin="round"
        className={className}
        style={style}
        aria-hidden="true"
      >
        {children}
      </svg>
    );
  };
}

// Filled variants are used for active Play/Pause and enabled toggles.
export const IconPlay = make(<path d="M6 4.5v15a1 1 0 0 0 1.53.85l12-7.5a1 1 0 0 0 0-1.7l-12-7.5A1 1 0 0 0 6 4.5z" />);
export const IconPause = make(
  <>
    <rect x="14" y="4" width="4.5" height="16" rx="1.2" />
    <rect x="5.5" y="4" width="4.5" height="16" rx="1.2" />
  </>,
);
export const IconPrev = make(
  <>
    <path d="M19 4.5v15a1 1 0 0 1-1.55.83l-9.5-7.5a1 1 0 0 1 0-1.66l9.5-7.5A1 1 0 0 1 19 4.5z" />
    <path d="M5 5v14" />
  </>,
);
export const IconNext = make(
  <>
    <path d="M5 4.5v15a1 1 0 0 0 1.55.83l9.5-7.5a1 1 0 0 0 0-1.66l-9.5-7.5A1 1 0 0 0 5 4.5z" />
    <path d="M19 5v14" />
  </>,
);
export const IconVolume = make(
  <>
    <path d="M11 4.7a.7.7 0 0 0-1.2-.5L6.4 7.6A1.4 1.4 0 0 1 5.4 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.4a1.4 1.4 0 0 1 1 .4l3.4 3.4a.7.7 0 0 0 1.2-.5z" />
    <path d="M16 9a5 5 0 0 1 0 6" />
    <path d="M19.4 18.4a9 9 0 0 0 0-12.8" />
  </>,
);
export const IconVolumeX = make(
  <>
    <path d="M11 4.7a.7.7 0 0 0-1.2-.5L6.4 7.6A1.4 1.4 0 0 1 5.4 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.4a1.4 1.4 0 0 1 1 .4l3.4 3.4a.7.7 0 0 0 1.2-.5z" />
    <path d="m16.5 14.5 5-5" />
    <path d="m16.5 9.5 5 5" />
  </>,
);
export const IconWifi = make(
  <>
    <path d="M12 20h.01" />
    <path d="M2 8.82a15 15 0 0 1 20 0" />
    <path d="M5 12.86a10 10 0 0 1 14 0" />
    <path d="M8.5 16.43a5 5 0 0 1 7 0" />
  </>,
);
export const IconBluetooth = make(<path d="m7 7 10 10-5 5V2l5 5L7 17" />);
export const IconMoon = make(
  <path d="M20.98 12.49a9 9 0 1 1-9.47-9.47c.4-.02.62.46.4.8a6 6 0 0 0 8.27 8.27c.34-.22.82 0 .8.4" />,
);
export const IconDock = make(
  <>
    <path d="M2 8h20" />
    <rect width="20" height="16" x="2" y="4" rx="2" />
    <path d="M6 16h12" />
  </>,
);
export const IconChevron = make(<path d="m6 9 6 6 6-6" />);
export const IconAudioLines = make(
  <>
    <path d="M4 10v4" />
    <path d="M8 6v12" />
    <path d="M12 3v18" />
    <path d="M16 8v8" />
    <path d="M20 10v4" />
  </>,
);
export const IconSpeaker = make(
  <>
    <rect width="16" height="20" x="4" y="2" rx="2" />
    <path d="M12 6h.01" />
    <circle cx="12" cy="14" r="4" />
    <path d="M12 14h.01" />
  </>,
);
export const IconMonitorSpeaker = make(
  <>
    <path d="M5.5 20H8" />
    <path d="M17 9h.01" />
    <rect width="10" height="16" x="12" y="4" rx="2" />
    <path d="M8 6H4a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2h4" />
    <circle cx="17" cy="15" r="1" />
  </>,
);
export const IconMusic = make(
  <>
    <path d="M21 16V3a1 1 0 0 0-1.28-.96l-10 2.917a1 1 0 0 0-.72.96V19" />
    <circle cx="18" cy="16" r="3" />
    <circle cx="6" cy="19" r="3" />
  </>,
);
