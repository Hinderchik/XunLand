import { useEffect, useMemo, useRef, useState } from "react";
import type { IslandApi } from "../state";
import { DOCK_LABELS, DOCK_MODES, type DockMode } from "../types";
import {
  IconBluetooth,
  IconDock,
  IconMonitorSpeaker,
  IconMoon,
  IconMusic,
  IconNext,
  IconPause,
  IconPlay,
  IconPrev,
  IconVolume,
  IconVolumeX,
  IconWifi,
} from "../icons";

function fmtTime(us: number): string {
  const total = Math.max(0, Math.floor(us / 1_000_000));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${s < 10 ? "0" : ""}${s}`;
}

/** Live playback position interpolated between Rust snapshots. */
export function usePositionUs(api: IslandApi): number {
  const { clock, nowMs } = api;
  return useMemo(() => {
    if (clock.status === "playing") {
      const elapsedMs = Math.max(0, nowMs - clock.baseAtMs);
      return clock.basePositionUs + elapsedMs * 1000;
    }
    return clock.basePositionUs;
  }, [clock, nowMs]);
}

export function Expanded({ api }: { api: IslandApi }) {
  const t = api.track;
  const positionUs = usePositionUs(api);
  const lengthUs = t?.lengthUs ?? 0;
  const pct = lengthUs > 0 ? Math.min(1, Math.max(0, positionUs / lengthUs)) : 0;

  const [modeOpen, setModeOpen] = useState(false);
  const barRef = useRef<HTMLDivElement | null>(null);
  const draggingRef = useRef(false);

  // Seeking by click or drag on the progress bar.
  const seekFromClientX = (clientX: number) => {
    const el = barRef.current;
    if (!el || lengthUs <= 0) return;
    const rect = el.getBoundingClientRect();
    const ratio = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
    api.seekTo(ratio * lengthUs);
  };

  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      if (draggingRef.current) seekFromClientX(e.clientX);
    };
    const onUp = () => {
      draggingRef.current = false;
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
  });

  const isPlaying = t?.status === "playing";
  const title = t?.title || "Ничего не играет";
  const artist = t?.artist || t?.identity || (api.hasPlayer ? "Пауза" : "Запустите плеер");

  return (
    <>
      {/* Top block: cover, title, artist, dock-mode button */}
      <div className="exp-top reveal">
        {t?.artDataUrl ? (
          <img className="cover" src={t.artDataUrl} alt="" draggable={false} />
        ) : (
          <span className="cover placeholder">
            <IconMusic size={22} />
          </span>
        )}
        <div className="exp-text">
          <div className="exp-title">{title}</div>
          <div className="exp-artist">{artist}</div>
        </div>
        <div className="exp-actions">
          <button
            className="icon-btn small"
            title="Сменить аудиовыход / плеер"
            onClick={() => api.cyclePlayer()}
          >
            <IconMonitorSpeaker size={16} />
          </button>
          <button
            className={`icon-btn small ${modeOpen ? "active" : ""}`}
            title="Режим крепления острова"
            onClick={() => setModeOpen((v) => !v)}
          >
            <IconDock size={16} />
          </button>
        </div>
      </div>

      {/* Middle block: progress bar with hover thickening and timecodes */}
      <div className="exp-mid reveal">
        <div
          className="progress-wrap"
          ref={barRef}
          onPointerDown={(e) => {
            draggingRef.current = true;
            seekFromClientX(e.clientX);
          }}
        >
          <div className="progress-track">
            <div className="progress-fill" style={{ width: `${pct * 100}%` }} />
            <div className="progress-knob" style={{ left: `${pct * 100}%` }} />
          </div>
        </div>
        <div className="progress-times tnum">
          <span>{fmtTime(Math.min(positionUs, lengthUs || positionUs))}</span>
          <span>{lengthUs > 0 ? fmtTime(lengthUs) : "0:00"}</span>
        </div>
      </div>

      {/* Bottom block: transport + system toggles */}
      <div className="exp-bottom reveal">
        <div className="transport">
          <button
            className="icon-btn"
            title="Предыдущий трек"
            onClick={() => api.prev()}
            disabled={t ? !t.canPrev && false : false}
          >
            <IconPrev size={18} fill />
          </button>
          <button className="icon-btn primary" title="Воспроизведение / пауза" onClick={() => api.playPause()}>
            {isPlaying ? <IconPause size={18} fill /> : <IconPlay size={18} fill />}
          </button>
          <button className="icon-btn" title="Следующий трек" onClick={() => api.next()}>
            <IconNext size={18} fill />
          </button>
          <span className="divider" />
          <button
            className={`icon-btn small ${api.muted ? "active" : ""}`}
            title={api.muted ? "Включить звук" : "Выключить звук"}
            onClick={() => api.changeMute()}
          >
            {api.muted ? <IconVolumeX size={16} /> : <IconVolume size={16} />}
          </button>
          <div
            className="vol-slider"
            title={`Громкость ${Math.round(api.volume * 100)}%`}
            onPointerDown={(e) => {
              const rect = e.currentTarget.getBoundingClientRect();
              const ratio = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
              api.changeVolume(ratio);
            }}
          >
            <div
              className="vol-slider-fill"
              style={{ width: `${Math.min(100, Math.max(0, (api.muted ? 0 : api.volume) * 100))}%` }}
            />
          </div>
        </div>
        <div className="quick-toggles">
          <button
            className={`icon-btn small ${api.toggles.wifi ? "active" : ""}`}
            title="Wi-Fi"
            onClick={() => api.changeToggle("wifi", !api.toggles.wifi)}
          >
            <IconWifi size={16} />
          </button>
          <button
            className={`icon-btn small ${api.toggles.bluetooth ? "active" : ""}`}
            title="Bluetooth"
            onClick={() => api.changeToggle("bluetooth", !api.toggles.bluetooth)}
          >
            <IconBluetooth size={16} />
          </button>
          <button
            className={`icon-btn small ${api.toggles.dnd ? "active" : ""}`}
            title="Не беспокоить"
            onClick={() => api.changeToggle("dnd", !api.toggles.dnd)}
          >
            <IconMoon size={16} />
          </button>
        </div>
      </div>

      {modeOpen && <ModePopover api={api} onPick={() => setModeOpen(false)} />}
    </>
  );
}

function ModePopover({ api, onPick }: { api: IslandApi; onPick: () => void }) {
  return (
    <div className="mode-popover" role="menu">
      {DOCK_MODES.map((m) => (
        <button
          key={m}
          role="menuitem"
          className={`mode-item ${api.dockMode === m ? "active" : ""}`}
          onClick={async () => {
            await api.changeDockMode(m as DockMode);
            onPick();
          }}
        >
          <DockGlyph mode={m} />
          {DOCK_LABELS[m]}
        </button>
      ))}
    </div>
  );
}

/** Tiny placement hint icon for the mode list. */
function DockGlyph({ mode }: { mode: DockMode }) {
  const rect = { fill: "currentColor", rx: 1.2 };
  switch (mode) {
    case "floating-top":
      return (
        <svg width="14" height="14" viewBox="0 0 14 14">
          <rect x="3.5" y="2" width="7" height="3" {...rect} />
        </svg>
      );
    case "docked-top":
      return (
        <svg width="14" height="14" viewBox="0 0 14 14">
          <rect x="3.5" y="0" width="7" height="4" {...rect} />
        </svg>
      );
    case "docked-left":
      return (
        <svg width="14" height="14" viewBox="0 0 14 14">
          <rect x="0" y="4" width="4" height="6" {...rect} />
        </svg>
      );
    case "docked-right":
      return (
        <svg width="14" height="14" viewBox="0 0 14 14">
          <rect x="10" y="4" width="4" height="6" {...rect} />
        </svg>
      );
    case "floating-left":
      return (
        <svg width="14" height="14" viewBox="0 0 14 14">
          <rect x="2" y="4" width="3.2" height="6" {...rect} />
        </svg>
      );
    case "floating-right":
      return (
        <svg width="14" height="14" viewBox="0 0 14 14">
          <rect x="8.8" y="4" width="3.2" height="6" {...rect} />
        </svg>
      );
  }
}
