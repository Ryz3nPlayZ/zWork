/** The Dock (Mac) or taskbar (Windows) icon choice. "system" leaves the bundle icon. */
import { useState } from "react";
import { IS_TAURI, isMacOS, isWindows } from "./platform";

/** Where the choice does something: the Mac's Dock and the Windows taskbar. */
export function appIconSupported(): boolean {
  return IS_TAURI && (isMacOS() || isWindows());
}

export type AppIconPref = "system" | "light" | "dark";
const KEY = "zwork.appIcon";

export function loadAppIconPref(): AppIconPref {
  try {
    const v = localStorage.getItem(KEY);
    if (v === "light" || v === "dark") return v;
  } catch {}
  return "system";
}

export function applyAppIcon(variant: AppIconPref): void {
  if (!appIconSupported()) return;
  void import("@tauri-apps/api/core")
    .then(({ invoke }) => invoke("set_app_icon", { variant }))
    .catch((err) => console.warn("[appIcon] set_app_icon failed:", err));
}

export function useAppIconPref(): [AppIconPref, (v: AppIconPref) => void] {
  const [pref, setPref] = useState(loadAppIconPref);
  const set = (v: AppIconPref) => {
    try {
      localStorage.setItem(KEY, v);
    } catch {}
    setPref(v);
    applyAppIcon(v);
  };
  return [pref, set];
}
