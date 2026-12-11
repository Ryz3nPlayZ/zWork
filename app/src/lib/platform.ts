export const IS_TAURI = typeof window !== "undefined" && !!(window as any).__TAURI_INTERNALS__;

export function isMacOS(): boolean {
  if (typeof navigator === "undefined") return false;
  const platform = navigator.platform || "";
  const ua = navigator.userAgent || "";
  return /Mac|iPhone|iPad|iPod/i.test(platform) || /Mac OS X/i.test(ua);
}

export function isWindows(): boolean {
  if (typeof navigator === "undefined") return false;
  const platform = navigator.platform || "";
  const ua = navigator.userAgent || "";
  return /^Win/i.test(platform) || /Windows/i.test(ua);
}

/** A Cmd/Ctrl shortcut as this platform writes it: "⌘N" on macOS, "Ctrl+N"
 *  elsewhere. The key handlers accept either modifier (App.tsx). */
export function modShortcut(key: string): string {
  return isMacOS() ? `⌘${key}` : `Ctrl+${key}`;
}

/**
 * True on the Tauri desktop app running on Windows — the platform where the
 * main window ships without native decorations, so the app draws its own
 * caption buttons (components/TitleBar.tsx). macOS overlays its native
 * traffic lights instead, Linux keeps its native title bar, and the web build
 * has no window chrome at all — so none of them use it.
 */
export function usesIntegratedTitleBar(): boolean {
  return IS_TAURI && isWindows();
}

/** True when macOS traffic lights overlay the window's top-left corner (the
 *  desktop app on macOS). The sidebar's top row makes room for them; every
 *  other platform puts the logo there instead. */
export function hasTrafficLights(): boolean {
  return IS_TAURI && isMacOS();
}

let softwareRenderingCache: boolean | null = null;

/** Detect whether the browser is using a software (CPU) WebGL renderer.
 *  This is true on Linux when Tauri forces software rendering via
 *  WEBKIT_DISABLE_COMPOSITING_MODE + LIBGL_ALWAYS_SOFTWARE, and on Windows
 *  when WebView2 has no usable GPU driver (Remote Desktop, VMs, blocklisted
 *  drivers) and falls back to WARP, the "Microsoft Basic Render Driver".
 */
export function isSoftwareRendering(): boolean {
  if (softwareRenderingCache !== null) return softwareRenderingCache;

  if (typeof document === "undefined") {
    softwareRenderingCache = false;
    return false;
  }

  const canvas = document.createElement("canvas");
  const gl =
    canvas.getContext("webgl") ||
    canvas.getContext("experimental-webgl");

  if (!gl) {
    softwareRenderingCache = true;
    return true;
  }

  const debugInfo = (gl as WebGLRenderingContext).getExtension(
    "WEBGL_debug_renderer_info",
  );
  if (!debugInfo) {
    softwareRenderingCache = false;
    return false;
  }

  const renderer = (gl as WebGLRenderingContext).getParameter(
    debugInfo.UNMASKED_RENDERER_WEBGL,
  ) as string;

  softwareRenderingCache = /software|llvmpipe|swiftshader|softpipe|basic render|\bwarp\b/i.test(
    renderer,
  );
  return softwareRenderingCache;
}

/** True when the current platform is likely to struggle with GPU-heavy effects:
 *  any software (CPU) WebGL renderer, e.g. Linux AppImages that force CPU
 *  compositing or Windows falling back to the Basic Render Driver.
 */
export function needsLightweightRendering(): boolean {
  return isSoftwareRendering();
}
