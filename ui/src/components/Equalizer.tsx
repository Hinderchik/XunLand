import type { CSSProperties } from "react";

/** 4-bar animated equalizer; freezes to a minimal point when paused. */
export function Equalizer({ paused }: { paused: boolean }) {
  return (
    <div className={`eq ${paused ? "is-paused" : ""}`} aria-hidden="true">
      <span />
      <span />
      <span />
      <span />
    </div>
  );
}
