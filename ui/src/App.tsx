import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { TopCompact, TopIdle, SideCompact } from "./components/Collapsed";
import { Expanded } from "./components/Expanded";
import { useIsland, type IslandApi } from "./state";
import type { DockMode } from "./types";

/** Geometry for the island in CSS pixels for the current dock mode + phase. */
function islandSize(api: IslandApi): { w: number; h: number } {
  const d = api.config.dock;
  const mode = api.dockMode;
  const vertical = isVertical(mode);
  if (api.phase === "expanded") {
    return vertical ? { w: d.sideExpandedWidth, h: d.sideExpandedHeight } : { w: d.expandedWidth, h: d.expandedHeight };
  }
  if (api.phase === "compact") {
    return vertical ? { w: d.sideCompactWidth, h: d.sideCompactHeight } : { w: d.compactWidth, h: d.compactHeight };
  }
  return vertical ? { w: d.sideCompactWidth, h: d.sideCompactHeight } : { w: d.idleWidth, h: d.idleHeight };
}

function isVertical(mode: DockMode): boolean {
  return mode === "docked-left" || mode === "docked-right" || mode === "floating-left" || mode === "floating-right";
}

export default function App() {
  const api = useIsland();
  const size = islandSize(api);
  const vertical = isVertical(api.dockMode);
  const [collapsing, setCollapsing] = useState(false);
  const wasExpanded = useRef(false);
  const hoverTimer = useRef<number | null>(null);
  const leaveTimer = useRef<number | null>(null);

  // Track the closing curve so collapse uses the softer ease-out bezier.
  useEffect(() => {
    if (wasExpanded.current && !api.expanded) {
      setCollapsing(true);
      const id = window.setTimeout(() => setCollapsing(false), 340);
      wasExpanded.current = api.expanded;
      return () => window.clearTimeout(id);
    }
    wasExpanded.current = api.expanded;
    setCollapsing(false);
  }, [api.expanded]);

  // Accent colour as CSS variable (rgb triplet, 0..255).
  const accent = api.accent;
  const accentStyle = useMemo(
    () => ({ ["--accent-rgb" as string]: `${accent[0]}, ${accent[1]}, ${accent[2]}` }),
    [accent],
  );

  const clearHoverTimers = useCallback(() => {
    if (hoverTimer.current !== null) {
      window.clearTimeout(hoverTimer.current);
      hoverTimer.current = null;
    }
    if (leaveTimer.current !== null) {
      window.clearTimeout(leaveTimer.current);
      leaveTimer.current = null;
    }
  }, []);

  // Hover-to-expand with a delay (160 ms default) and collapse after leaving.
  const onMouseEnter = useCallback(() => {
    clearHoverTimers();
    hoverTimer.current = window.setTimeout(() => {
      api.expand();
    }, api.config.dock.hoverExpandMs);
  }, [api.config.dock.hoverExpandMs, api.expand, clearHoverTimers]);

  const onMouseLeave = useCallback(() => {
    clearHoverTimers();
    leaveTimer.current = window.setTimeout(() => {
      api.collapse();
    }, api.config.dock.hoverCollapseMs);
  }, [api.config.dock.hoverCollapseMs, api.collapse, clearHoverTimers]);

  useEffect(() => clearHoverTimers, [clearHoverTimers]);

  // Click toggles; expanded cards stay open while the pointer is inside.
  const onClickIsland = useCallback(() => {
    if (!api.expanded) {
      clearHoverTimers();
      api.expand();
    }
  }, [api.expanded, api.expand, clearHoverTimers]);

  // Escape collapses from anywhere inside the webview.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") api.collapse();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [api.collapse]);

  const renderCollapsed = () => {
    if (vertical) return <SideCompact api={api} />;
    if (api.phase === "compact") return <TopCompact api={api} />;
    return <TopIdle api={api} />;
  };

  return (
    <div className="canvas" data-dock={api.dockMode} style={accentStyle}>
      <div
        className={`island ${api.expanded ? "is-expanded" : ""} ${collapsing ? "is-collapsing" : ""}`}
        data-dock={api.dockMode}
        style={{ width: size.w, height: size.h }}
        onMouseEnter={onMouseEnter}
        onMouseLeave={onMouseLeave}
        onClick={onClickIsland}
      >
        {/* Concave ears: only visible for edge-attached modes via CSS. */}
        <span className="ear ear-tl" />
        <span className="ear ear-tr" />
        <span className="ear ear-bl" />
        <span className="ear ear-br" />

        {api.expanded ? <Expanded api={api} /> : renderCollapsed()}
      </div>
    </div>
  );
}
