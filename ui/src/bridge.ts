// Tauri IPC wrappers and event subscriptions for the island window.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AppConfig,
  Bootstrap,
  DockMode,
  UiEvent,
} from "./types";

export const EVENT_UI = "island://ui";
export const EVENT_CONFIG = "island://config";

export async function getBootstrap(): Promise<Bootstrap> {
  return invoke<Bootstrap>("get_bootstrap");
}

export async function getState(): Promise<AppConfig> {
  return invoke<AppConfig>("get_state");
}

export async function setDockMode(mode: DockMode): Promise<string> {
  return invoke<string>("set_dock_mode", { mode });
}

export async function setInteractive(enabled: boolean): Promise<void> {
  await invoke("set_interactive", { enabled });
}

export async function mediaCommand(command: string, value?: number): Promise<void> {
  await invoke("media_command", { command, value: value ?? null });
}

export async function setVolume(volume: number): Promise<void> {
  await invoke("set_volume", { volume });
}

export async function toggleMute(): Promise<void> {
  await invoke("toggle_mute");
}

export async function setToggle(kind: "wifi" | "bluetooth" | "dnd", on: boolean): Promise<void> {
  await invoke("set_toggle", { kind, on });
}

export async function setPreferCompact(compact: boolean): Promise<void> {
  await invoke("set_prefer_compact", { compact });
}

export async function onUiEvent(handler: (ev: UiEvent) => void): Promise<UnlistenFn> {
  return listen<UiEvent>(EVENT_UI, (e) => handler(e.payload));
}

export async function onConfig(handler: (cfg: AppConfig) => void): Promise<UnlistenFn> {
  return listen<AppConfig>(EVENT_CONFIG, (e) => handler(e.payload));
}

/** Window scale factor helpers (for pointer coordinates in the 460x240 canvas). */
export function currentWindow() {
  return getCurrentWindow();
}
