// Wire types mirroring crates/xunland-core (serde camelCase).

export type DockMode =
  | "floating-top"
  | "docked-top"
  | "docked-left"
  | "docked-right"
  | "floating-left"
  | "floating-right";

export const DOCK_MODES: DockMode[] = [
  "floating-top",
  "docked-top",
  "docked-left",
  "docked-right",
  "floating-left",
  "floating-right",
];

export const DOCK_LABELS: Record<DockMode, string> = {
  "floating-top": "Парящий сверху",
  "docked-top": "Чёлка сверху",
  "docked-left": "Слева",
  "docked-right": "Справа",
  "floating-left": "Парящий слева",
  "floating-right": "Парящий справа",
};

export interface DockConfig {
  mode: DockMode;
  canvasWidth: number;
  canvasHeight: number;
  idleWidth: number;
  idleHeight: number;
  compactWidth: number;
  compactHeight: number;
  expandedWidth: number;
  expandedHeight: number;
  sideCompactWidth: number;
  sideCompactHeight: number;
  sideExpandedWidth: number;
  sideExpandedHeight: number;
  hoverExpandMs: number;
  hoverCollapseMs: number;
}

export interface MediaConfig {
  preferredPlayer: string;
  artworkSize: number;
  accentFallback: string;
  positionPollMs: number;
}

export interface SystemConfig {
  pollMs: number;
  quickToggles: boolean;
  compositorHints: boolean;
}

export interface AppConfig {
  dock: DockConfig;
  media: MediaConfig;
  system: SystemConfig;
}

export type PlaybackStatus = "playing" | "paused" | "stopped";

export interface TrackInfo {
  player: string;
  identity: string;
  title: string;
  artist: string;
  album: string;
  status: PlaybackStatus;
  positionUs: number;
  lengthUs: number;
  canNext: boolean;
  canPrev: boolean;
  canSeek: boolean;
  artDataUrl: string;
  accentRgb: [number, number, number];
}

export interface MediaState {
  track: TrackInfo | null;
  hasPlayer: boolean;
}

export type UiEvent =
  | { kind: "media"; track: TrackInfo | null; hasPlayer: boolean }
  | { kind: "accent"; rgb: [number, number, number] }
  | { kind: "dock"; mode: DockMode }
  | { kind: "volume"; volume: number; muted: boolean; sink: string }
  | { kind: "toggles"; wifi: boolean; bluetooth: boolean; dnd: boolean; volume: number; muted: boolean }
  | { kind: "interactive"; enabled: boolean };

export interface Bootstrap {
  config: AppConfig;
  mode: DockMode;
  interactive: boolean;
}
