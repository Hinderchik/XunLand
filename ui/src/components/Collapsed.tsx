import type { IslandApi } from "../state";
import { IconMusic } from "../icons";
import { Equalizer } from "./Equalizer";

function pad2(n: number): string {
  return n < 10 ? `0${n}` : `${n}`;
}

/** Top modes: Idle 200x34 — clock + status dot. */
export function TopIdle({ api }: { api: IslandApi }) {
  const d = new Date(api.nowMs);
  return (
    <div className="collapsed top-idle">
      <span className="idle-clock tnum">
        {pad2(d.getHours())}:{pad2(d.getMinutes())}
      </span>
      <span className="idle-dot" />
    </div>
  );
}

/** Top modes: Compact activity 310x38 — mini art (24px) + title/artist + eq. */
export function TopCompact({ api }: { api: IslandApi }) {
  const t = api.track;
  const paused = t?.status !== "playing";
  if (!t) return null;
  return (
    <div className="collapsed top-compact">
      {t.artDataUrl ? (
        <img className="mini-art" src={t.artDataUrl} alt="" draggable={false} />
      ) : (
        <span className="mini-art placeholder">
          <IconMusic size={13} />
        </span>
      )}
      <div className="mini-meta">
        <span className="mini-title">{t.title || "Без названия"}</span>
        <span className="mini-artist">{t.artist || t.identity || "—"}</span>
      </div>
      <Equalizer paused={paused} />
    </div>
  );
}

/** Side modes: vertical capsule 42x136 — art, clock stacked, eq. */
export function SideCompact({ api }: { api: IslandApi }) {
  const d = new Date(api.nowMs);
  const t = api.track;
  const paused = !t || t.status !== "playing";
  return (
    <div className="collapsed side-compact">
      {t?.artDataUrl ? (
        <img className="mini-art" src={t.artDataUrl} alt="" draggable={false} />
      ) : (
        <span className="mini-art placeholder">
          <IconMusic size={13} />
        </span>
      )}
      <div className="vclock tnum">
        <span className="vclock-hours">{pad2(d.getHours())}</span>
        <span className="vclock-minutes">{pad2(d.getMinutes())}</span>
      </div>
      <Equalizer paused={paused} />
    </div>
  );
}
