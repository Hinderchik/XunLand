// Island state: dock mode, media, volume, toggles and derived UI phase.
import { useCallback, useEffect, useRef, useState } from "react";
import {
  getBootstrap,
  getState,
  mediaCommand,
  onConfig,
  onUiEvent,
  setDockMode as ipcSetDockMode,
  setInteractive,
  setPreferCompact,
  setToggle as ipcSetToggle,
  setVolume as ipcSetVolume,
  toggleMute as ipcToggleMute,
} from "./bridge";
import type {
  AppConfig,
  DockMode,
  MediaConfig,
  PlaybackStatus,
  SystemConfig,
  TrackInfo,
  UiEvent,
} from "./types";

export type IslandPhase = "idle" | "compact" | "expanded";

const DEFAULT_CONFIG: AppConfig = {
  dock: {
    mode: "floating-top",
    canvasWidth: 460,
    canvasHeight: 240,
    idleWidth: 200,
    idleHeight: 34,
    compactWidth: 310,
    compactHeight: 38,
    expandedWidth: 420,
    expandedHeight: 165,
    sideCompactWidth: 42,
    sideCompactHeight: 136,
    sideExpandedWidth: 380,
    sideExpandedHeight: 165,
    hoverExpandMs: 160,
    hoverCollapseMs: 220,
  },
  media: { preferredPlayer: "", artworkSize: 160, accentFallback: "#788CFF", positionPollMs: 1000 },
  system: { pollMs: 1500, quickToggles: true, compositorHints: true },
};

export interface ToggleState {
  wifi: boolean;
  bluetooth: boolean;
  dnd: boolean;
}

export interface IslandState {
  ready: boolean;
  config: AppConfig;
  dockMode: DockMode;
  track: TrackInfo | null;
  hasPlayer: boolean;
  accent: [number, number, number];
  volume: number;
  muted: boolean;
  sink: string;
  toggles: ToggleState;
  phase: IslandPhase;
  /** Position of the island inside the canvas, in CSS pixels. */
  interactivity: boolean;
}

/**
 * Convert the server "playing/paused/stopped" into a local clock for the
 * progress bar. The Rust side sends a position snapshot on each poll tick and
 * whenever playback changes; between ticks we interpolate while playing.
 */
export interface Clock {
  basePositionUs: number;
  baseAtMs: number;
  status: PlaybackStatus;
}

export function useIsland() {
  const [ready, setReady] = useState(false);
  const [config, setConfig] = useState<AppConfig>(DEFAULT_CONFIG);
  const [dockMode, setDockMode] = useState<DockMode>("floating-top");
  const [track, setTrack] = useState<TrackInfo | null>(null);
  const [hasPlayer, setHasPlayer] = useState(false);
  const [accent, setAccent] = useState<[number, number, number]>([120, 140, 255]);
  const [volume, setVolume] = useState(0.5);
  const [muted, setMuted] = useState(false);
  const [sink, setSink] = useState("");
  const [toggles, setToggles] = useState<ToggleState>({ wifi: false, bluetooth: false, dnd: false });
  const [phase, setPhase] = useState<IslandPhase>("idle");
  const [clock, setClock] = useState<Clock>({ basePositionUs: 0, baseAtMs: 0, status: "stopped" });
  const [nowMs, setNowMs] = useState(() => Date.now());

  // Keep the latest config in a ref for event handlers.
  const configRef = useRef(config);
  configRef.current = config;

  // ---- bootstrap & subscriptions -----------------------------------------
  useEffect(() => {
    let disposed = false;
    const unsubs: Array<() => void> = [];

    (async () => {
      try {
        const boot = await getBootstrap();
        if (disposed) return;
        setConfig(boot.config);
        setDockMode(boot.mode);
        setReady(true);
      } catch (e) {
        console.warn("bootstrap failed", e);
        setReady(true);
      }

      const offUi = await onUiEvent((ev: UiEvent) => {
        if (disposed) return;
        switch (ev.kind) {
          case "media": {
            setHasPlayer(ev.hasPlayer);
            setTrack(ev.track);
            if (ev.track) {
              setClock({
                basePositionUs: ev.track.positionUs,
                baseAtMs: Date.now(),
                status: ev.track.status,
              });
            }
            break;
          }
          case "accent":
            setAccent(ev.rgb);
            break;
          case "dock":
            setDockMode(ev.mode);
            break;
          case "volume":
            setVolume(ev.volume);
            setMuted(ev.muted);
            setSink(ev.sink);
            break;
          case "toggles":
            setToggles((t) => ({ ...t, wifi: ev.wifi, bluetooth: ev.bluetooth, dnd: ev.dnd }));
            setVolume(ev.volume);
            setMuted(ev.muted);
            break;
          case "interactive":
            break;
        }
      });
      unsubs.push(offUi);

      const offCfg = await onConfig((cfg: AppConfig) => {
        if (disposed) return;
        setConfig(cfg);
        setDockMode(cfg.dock.mode);
      });
      unsubs.push(offCfg);
    })();

    return () => {
      disposed = true;
      unsubs.forEach((u) => u());
    };
  }, []);

  // ---- 1s tick for clocks and progress -----------------------------------
  useEffect(() => {
    const id = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, []);

  // ---- derive phase from media + expansion flag --------------------------
  const [expanded, setExpanded] = useState(false);
  const hasTrack = track !== null && track.title.length > 0;
  const activeStatus = track?.status ?? "stopped";
  const hasActivity = hasTrack && activeStatus !== "stopped";

  useEffect(() => {
    if (expanded) {
      setPhase("expanded");
    } else if (hasActivity) {
      setPhase("compact");
    } else {
      setPhase("idle");
    }
  }, [expanded, hasActivity]);

  useEffect(() => {
    setPreferCompact(hasActivity).catch(() => {});
  }, [hasActivity]);

  // ---- actions ------------------------------------------------------------
  const expand = useCallback(() => setExpanded(true), []);
  const collapse = useCallback(() => setExpanded(false), []);
  const toggleExpanded = useCallback(() => setExpanded((v) => !v), []);

  const changeDockMode = useCallback(async (mode: DockMode) => {
    setDockMode(mode);
    try {
      await ipcSetDockMode(mode);
    } catch (e) {
      console.warn("set_dock_mode failed", e);
    }
  }, []);

  const cycleDockMode = useCallback(async () => {
    const order: DockMode[] = [
      "floating-top",
      "docked-top",
      "docked-left",
      "docked-right",
      "floating-left",
      "floating-right",
    ];
    const idx = order.indexOf(dockMode);
    await changeDockMode(order[(idx + 1) % order.length]);
  }, [dockMode, changeDockMode]);

  const playPause = useCallback(async () => {
    if (track) {
      const nextStatus: PlaybackStatus = track.status === "playing" ? "paused" : "playing";
      setTrack({ ...track, status: nextStatus });
    }
    try {
      await mediaCommand("playPause");
    } catch {}
  }, [track]);

  const next = useCallback(() => mediaCommand("next").catch(() => {}), []);
  const prev = useCallback(() => mediaCommand("previous").catch(() => {}), []);
  const cyclePlayer = useCallback(() => mediaCommand("cyclePlayer").catch(() => {}), []);
  const seekTo = useCallback((us: number) => {
    setClock((c) => ({ ...c, basePositionUs: us, baseAtMs: Date.now() }));
    mediaCommand("seekTo", Math.round(us)).catch(() => {});
  }, []);

  const changeVolume = useCallback((v: number) => {
    setVolume(v);
    if (v > 0.001 && muted) setMuted(false);
    ipcSetVolume(v).catch(() => {});
  }, [muted]);

  const changeMute = useCallback(() => {
    setMuted((m) => !m);
    ipcToggleMute().catch(() => {});
  }, []);

  const changeToggle = useCallback((kind: "wifi" | "bluetooth" | "dnd", on: boolean) => {
    setToggles((t) => ({ ...t, [kind]: on }));
    ipcSetToggle(kind, on).catch(() => {});
  }, []);

  const setInteractiveMode = useCallback((on: boolean) => {
    setInteractive(on).catch(() => {});
  }, []);

  const refresh = useCallback(async () => {
    try {
      const cfg = await getState();
      setConfig(cfg);
      setDockMode(cfg.dock.mode);
    } catch {}
  }, []);

  return {
    ready,
    config,
    dockMode,
    track,
    hasPlayer,
    accent,
    volume,
    muted,
    sink,
    toggles,
    phase,
    clock,
    nowMs,
    expanded,
    expand,
    collapse,
    toggleExpanded,
    changeDockMode,
    cycleDockMode,
    playPause,
    next,
    prev,
    cyclePlayer,
    seekTo,
    changeVolume,
    changeMute,
    changeToggle,
    setInteractiveMode,
    refresh,
  };
}

export type IslandApi = ReturnType<typeof useIsland>;
