# GPUI 0.3.0 + GPUI Kit / gpui-component 1.0.0 — Verified API Guide for a Native Windows Desktop App

> Research date: **2026-12-18**. Everything below was checked against the *actual crates.io sources* on disk, the official docs site, and live `cargo check` / `cargo build` / run attempts on this machine (Windows, `rustc 1.100.1`, `cargo 1.100.1`, `stable-x86_64-pc-windows-msvc`).
>
> **Verification legend**
> - ✅ **Verified (compiled)** — code in this guide was compiled by `cargo check`/`cargo build` in the probe projects described in §1.
> - ✅ **Verified (ran)** — the probe binary was launched and stayed alive with a real Win32 window.
> - 📖 **Verified (source)** — signature/behaviour read directly from crate source at the path/SHA cited.
> - 📄 **Official docs** — copied from `gpui.rs/docs` / `gpui-kit.com/docs` (repo `zed-industries/gpui`, `main` as fetched 2026-12-18).
> - ⚠️ **Unverified / inferred** — not compiled or not run here; treat as a lead, not a fact.
>
> Every section ends with a *"Verified against"* note naming the source path or probe file.

---

## 0. TL;DR — the facts that matter

1. **`gpui` 0.3.0 exists and builds on Windows out of the box.** It is published from the new standalone repo `github.com/zed-industries/gpui` (crate git sha `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`), released **2026-12-09**, edition 2024, Apache-2.0. Rendering on Windows is **Direct3D 11** (`gpui_renderer_d3d11`), windows are Win32 (`gpui_platform_windows`), text is DirectWrite, accessibility is AccessKit. `hello_world`-style app compiled and ran here: `cargo check` 3 m 20 s, `cargo build` 3 m 55 s, window created, process alive.
2. **`Application::new()` no longer exists in 0.3.0.** You must add **both** `gpui = "0.3"` and `gpui_platform = "0.3"` and start the app with `gpui_platform::application().run(|cx: &mut App| { ... })`. `gpui` alone has no platform attached (`Application::with_platform(Rc<dyn Platform>)` is the low-level constructor).
3. **Minimal `Cargo.toml` for a plain gpui 0.3 Windows app** (verified):
   ```toml
   [dependencies]
   gpui = "0.3"
   gpui_platform = "0.3"
   ```
   No extra features are needed on Windows (the docs say "Windows: None — uses Win32 and DirectWrite").
4. **`gpui-component` 1.0.0 is now part of "GPUI Kit"** (`github.com/longbridge/gpui-kit`, released 2026-12-14). It is usable with gpui 0.3.0 (it pins `gpui = "=0.3.0"`). The recommended one-dependency setup is **`gpui-kit = "1.0.0"`**, which re-exports gpui as `gpui_kit::*`, platform as `gpui_kit::platform`, components as `gpui_kit::component` (which is `gpui-component`) and bundled Lucide icons as `gpui_kit::assets::Assets`. Verified: `cargo check` 3 m 58 s, `cargo build` 3 m 15 s (after check), window opened, `InputState`/`Input` received real `InputEvent::Change` events.
5. **Text input:** core gpui has **no** text-input widget; you implement `EntityInputHandler` + a custom `Element` (the official `examples/input.rs` is ~840 lines). **Use gpui-component's `InputState` + `Input` (single line), `TextareaState` + `Textarea` (multi-line) or `EditorState` + `Editor` (code editor)** — that is the practical answer for this app.
6. **Assets:** implement `gpui::AssetSource` (`load` + `list`) and register it with `application().with_assets(Assets)`; `svg().path("icons/x.svg")` and `img("images/x.png")` then resolve through it. Embedding with `include_bytes!` or `rust-embed` (which gpui-kit-assets itself uses) both work. `img(PathBuf)` loads files directly from disk. **Remote `img("https://…")` needs `Application::with_http_client(...)`; the default is `NullHttpClient`.**
7. **No tray icon, no global hotkeys, no single-instance support** in gpui 0.3.0, gpui-base 1.0, gpui-component 1.0 or gpui-kit 1.0. There *is* native OS notification support (`cx.show_system_notification(SystemNotification { .. })`, Windows toast via WinRT) and `cx.open_url(&str)`.
8. **No tokio inside gpui** (`cargo tree -i tokio` → "nothing to print" for the Windows target). gpui has its own foreground executor (UI thread) and a worker-thread `BackgroundExecutor` (`smol`-style). Run `reqwest`/tokio in your own runtime (dedicated thread) and bridge with channels (pattern in §11.3).
9. **Keybinding landmine (verified by a runtime panic):** `KeyBinding::new("secondary-q", …)` **panics** with `InvalidKeystrokeError { keystroke: "secondary-q" }` because `KeyBinding::new` parses without an OS. Use `KeyBinding::new("ctrl-q", …)`, or `KeyBinding::load("secondary-q", Box::new(Quit), None, false, None, cx).unwrap()` inside `run(|cx| …)` which resolves `secondary` against the running OS (Ctrl on Windows, Cmd on macOS). `"cmd-x"`/`"win-x"`/`"super-x"` mean the **Windows key** on Windows, not Ctrl.
10. **Toolchain:** Rust **1.100+** (gpui repo pins `1.100.0`; GPUI Kit docs: 1.100 required because `gpui-pre-macros 0.3.16` uses `str::trim_prefix`). This machine has 1.100.1 — fine. MSVC toolchain + VS C++ Build Tools + Windows SDK (for `link.exe`, headers, and `fxc.exe` for D3D11 shaders). Edition 2024 crates; an **edition 2021** consumer works too (verified: `.gpui-probe` is `edition = "2021"` and compiles both examples).

---

## 1. How this was verified (provenance)

### 1.1 Machine / toolchain

| Item | Value |
| --- | --- |
| OS | Windows (win32), PowerShell |
| `rustc` | `rustc 1.100.1 (20ddd0171 2026-11-25)` |
| `cargo` | `cargo 1.100.1 (3acc79c0b 2026-11-05)` |
| Toolchain | `stable-x86_64-pc-windows-msvc` |
| `cmake` | present on PATH (`C:\Program Files\CMake\bin\cmake.exe`) |
| `link.exe` | **not on PATH** in the shell used, yet builds linked fine (rustc located MSVC itself) |
| `fxc.exe` | **not on PATH**, yet `gpui_renderer_d3d11`'s build script found it in the installed Windows SDK via `find_msvc_tools::find_windows_sdk` |
| Cargo registry source root | `C:\Users\wired\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\` |

### 1.2 Probe projects (kept on disk, outside the repo)

| Path | `Cargo.toml` deps | Examples | Result |
| --- | --- | --- | --- |
| `C:\Users\wired\Desktop\zwork-rust-prt\.gpui-probe` | `gpui = "0.3"`, `gpui_platform = "0.3"` (probe `edition = "2021"`) | `examples/minimal.rs` (counter from official Quick Start), `examples/tour.rs` (large API tour) | `cargo check --example minimal` **OK** 200.7 s · `cargo build --example minimal` **OK** 235.6 s · `cargo check --example tour` **OK** · `cargo build --example tour` **OK** · both ran, window alive, tour window title `GPUI 0.3 Tour` read back from Win32 |
| `C:\Users\wired\Desktop\zwork-rust-prt\.gpui-probe-kit` | `gpui-kit = "1.0.0"` (probe `edition = "2024"`) | `examples/kit_min.rs` (`Label`, `Button::primary`, `Input::new(&state).cleanable(true)`, `cx.subscribe` on `InputEvent`, `input.set_value("", window, cx)` in an `on_click`) | `cargo check --example kit_min` **OK** 239.3 s · `cargo build --example kit_min` **OK** 196 s · ran 7 s, HWND present, `InputEvent::Change` events printed (`t`, `te`, `tes`, `test`, then empty) |

Unique packages resolved for `x86_64-pc-windows-msvc` (`cargo tree --target x86_64-pc-windows-msvc -e normal`): **246** for the gpui probe, **366** for the gpui-kit probe. `tokio` and `reqwest` are **not** in either resolved Windows tree (they appear in `Cargo.lock` only for other targets/dev-deps).

### 1.3 Crate sources read (ground truth)

All under `C:\Users\wired\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\`:

| Crate | Version | Released (crates.io) | `.cargo_vcs_info.json` | Key files read |
| --- | --- | --- | --- | --- |
| `gpui` | 0.3.0 | 2026-12-09 | git `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`, path `crates/gpui` | `Cargo.toml.orig`, `README.md`, `build.rs`, `src/gpui.rs`, `src/prelude.rs`, `src/app.rs`, `src/app/context.rs`, `src/app/async_context.rs`, `src/window.rs`, `src/platform.rs`, `src/platform/keystroke.rs`, `src/keymap/binding.rs`, `src/executor.rs`, `src/styled.rs`, `src/style.rs`, `src/elements/div.rs`, `src/elements/img.rs`, `src/elements/svg.rs`, `src/elements/uniform_list.rs`, `src/elements/list.rs`, `src/elements/text.rs`, `src/assets.rs`, `src/asset_cache.rs`, `docs/*.md`, and all of `examples/*` |
| `gpui-macros` | 0.3.0 | — | — | `src/styles.rs` (the `style_helpers!` proc-macro that generates `p_4`, `gap_2`, `rounded_md`, …) |
| `gpui_platform` | 0.3.0 | — | — | `Cargo.toml`, `src/gpui_platform.rs` |
| `gpui_platform_windows` | 0.3.0 | — | — | `Cargo.toml.orig`, `src/system_notifications.rs`, file list |
| `gpui_renderer_d3d11` | 0.3.0 | — | — | `build.rs` |
| `gpui_http_client` (lib name `http_client`) | 0.3.0 | — | — | `Cargo.toml.orig`, file list |
| `gpui-component` | 1.0.0 | 2026-12-14 | git (repo `longbridge/gpui-kit`) | `Cargo.toml.orig`, `README.md`, `src/lib.rs`, `src/input/*`, `src/button/button.rs`, `src/checkbox.rs`, `src/switch.rs`, `src/dialog/*`, `src/notification.rs`, `src/tooltip.rs`, `src/title_bar.rs`, `src/theme/mod.rs`, `src/window_ext.rs` |
| `gpui-base` | 1.0.0 | — | — | `src/lib.rs`, `src/input/mod.rs`, `src/input/input/mod.rs`, `src/input/base/state.rs`, `src/root.rs` |
| `gpui-kit` (downloaded separately to `.gpui-probe\refdocs\gpui-kit-1.0.0`) | 1.0.0 | 2026-12-14 | repo `longbridge/gpui-kit` | `src/lib.rs`, `Cargo.toml.orig` |
| `gpui-component-macros` | 1.0.0 | — | — | `src/crate_path.rs` |

Lockfile-pinned versions in the probes (Windows target): `gpui* 0.3.0`, `gpui-base 1.0.0`, `gpui-component 1.0.0`, `gpui-kit 1.0.0`, `gpui-kit-assets 1.0.0`, `windows 0.62.2`, `accesskit 0.24.1`, `accesskit_windows 0.34.0`, `image 0.25.10`, `resvg/usvg 0.49.0`, `taffy 0.16.1`, `harfrust 0.12.0`, `ropey 2.0.0-beta.1` (kit only), `rust-embed 8.14.0` (kit only).

### 1.4 Official docs fetched (repo `zed-industries/gpui`, `main` as of 2026-12-18, tree sha `0905f884a690af7dd70e260767bad81ec3d8c862`)

Downloaded raw markdown into `.gpui-probe\refdocs\docs__src__*.md`: `installation.md`, `quick-start.md`, `troubleshooting.md`, `platforms/windows.md`, `concepts/{overview,entities,contexts,views-elements,focus,actions,async,testing}.md`, `app/accessibility.md`, `reference/{versioning,migrations,release-notes}.md`, `rust-toolchain.toml` (channel `1.100.0`, components rustfmt+clippy). Also fetched `gpui-kit.com/docs/{getting-started,installation,window}` (rendered text, v1.0.0 docs).

> Caveat on the docs: the `docs/src/reference/release-notes.md` page only points to `gpui.rs/docs/reference/release-notes/`; the per-change fragments live in `release_notes/` in the repo but the website renders them. This guide relies on the 0.3.0 source, not on a hand-curated changelog.

---

## 2. What `gpui` 0.3.0 is, and its Windows support

### 2.1 Facts

- **Identity:** "Zed's GPU-accelerated UI framework" (crates.io description); homepage `https://gpui.rs`, repo `https://github.com/zed-industries/gpui`, docs `https://docs.rs/gpui/0.3.0`, license Apache-2.0. README: *"It runs natively on macOS, Windows, Linux, and in the browser via WebAssembly (with experimental iOS support)"*, *"Draws directly on each platform's graphics API (`Metal`, `DirectX 11`, `wgpu`, WebAssembly) at 120fps"*, *"GPUI is pre-1.0 and evolves actively alongside Zed and Delta, so releases can include breaking API changes"*, *"makes no guarantees about a minimum supported Rust version (MSRV) and tracks the latest stable release"*.
- **Release history on crates.io:** 0.3.0 (2026-12-09) ← 0.2.2 (2025-10-22) ← 0.2.0 (2025-10-09). `0.3` is a breaking minor bump (Cargo treats `0.2` and `0.3` as incompatible). 📖 `src/reference/versioning.md`: upgrade `gpui` and `gpui_platform` together; mixing versions gives "two distinct Rust types named `App`"; check with `cargo tree -d`.
- **Crate family in 0.3.0** (all published at 0.3.0, all `=0.3.0` pinned to each other): `gpui`, `gpui-macros`, `gpui_platform`, `gpui_platform_{windows,macos,linux,web,apple,ios}`, `gpui_renderer_{d3d11,wgpu}` (Metal renderer lives in `gpui_platform_macos`), `gpui_scheduler`, `gpui_shared_string`, `gpui_sum_tree`, `gpui_util`, `gpui_refineable`, `gpui_http_client` (lib name `http_client`), `gpui_derive_refineable`.
- **Edition:** `edition = "2024"` on all crates (normalized `Cargo.toml`). Consumers may stay on edition 2021 (verified: `.gpui-probe` is edition 2021 and compiles both `minimal.rs` and `tour.rs` with the 0.3 API, including `cx.spawn(async move |this, cx| …)`).
- **`rust-version`:** not declared on crates.io ("unknown"). The gpui repo's `rust-toolchain.toml` pins `1.100.0`. GPUI Kit's install docs: *"Use Rust 1.100 or later for this repository's current locked dependency graph: gpui-pre-macros 0.3.16 calls `str::trim_prefix`, which became stable in Rust 1.100"*. ⇒ **Rust ≥ 1.100**; 1.100.1 verified.
- **What `gpui` exports** (`src/gpui.rs`): `pub use` of `action::*`, `app::*`, `asset_cache::*`, `assets::*`, `color::*`, `element::*`, `elements::*`, `executor::*`, `geometry::*`, `gestures::*`, `global::*`, `input::*`, `interactive::*`, `keymap::*`, `path_builder::*`, `platform::*`, `profiler::*`, `refineable::*`, `scene::*`, `shared_uri::*`, `spring::*`, `style::*`, `styled::*`, `subscription::*`, `svg_renderer::*`, `text_system::*`, `view::*`, `window::*`, plus `accesskit::{Action as AccessibleAction, Orientation, Role, Toggled}`, `gpui_macros::{Action, AppContext, IntoElement, Render, VisualContext, test, register_action, bench, property_test}`, `gpui_shared_string::*` (`SharedString`), `pollster::block_on`, `Result` (= `anyhow::Result`). `pub mod colors; pub mod prelude; pub mod profiler;` and `pub mod test` only with `test-support`. **It does not re-export `gpui_platform`.**
- **Prelude** (`src/prelude.rs`): `AppContext as _`, `BorrowAppContext`, `Context`, `Element`, `InteractiveElement`, `IntoElement`, `ParentElement`, `Refineable`, `Render`, `RenderOnce`, `StatefulInteractiveElement`, `Styled`, `StyledImage`, `TaskExt as _`, `VisualContext`, `util::FluentBuilder`.

### 2.2 Feature flags

`gpui` 0.3.0 (`Cargo.toml.orig` lines 18-55, `cargo info gpui`):

| Feature | Default? | Effect |
| --- | --- | --- |
| `default` | — | `["font-kit", "wayland", "x11", "windows-manifest"]` |
| `font-kit` | ✔ | (macOS text backend selector; no-op on Windows) |
| `wayland`, `x11` | ✔ | Linux platform features (`x11` also enables `scap?/x11`) |
| `windows-manifest` | ✔ | On Windows, embeds `resources/windows/gpui.rc` → `gpui.manifest.xml` via `embed-resource 3.0` (`build.rs`): `asInvoker`, Win10/11 `supportedOS`, **PerMonitorV2 DPI awareness**, SegmentHeap, Common-Controls 6.0 |
| `inspector` | | element inspector (`gpui_macros/inspector`) |
| `test-support` | | `#[gpui::test]`, `TestAppContext`, `VisualTestContext`, proptest, etc. |
| `profiler`, `bench-support`, `bench` | | frame profiler / benchmarks |
| `leak-detection` | | entity leak tracking (or env `GPUI_LEAK_DETECTION`) |
| `screen-capture` | | `scap` + `windows-capture` (`>=1.3.6, <1.5`) |
| `stacker` | | `stacksafe` |
| `hot-reload` | | debug-only, `subsecond` + `dioxus-devtools` + `smol` + `async-tungstenite` |

`gpui_platform` 0.3.0 features: `default = ["multithreaded"]`; `font-kit` (forwards to `gpui_platform_macos/font-kit`), `wayland`, `x11`, `inspector`, `test-support`, `screen-capture`, `runtime_shaders`, `bench-support`. **Windows needs none of them** (📄 `installation.md` table: "Windows | None | Uses Win32 and DirectWrite"). On Windows `gpui_platform` pulls `gpui_platform_windows = "=0.3.0"` whose own `default = ["gpui/default", "d3d11"]` — i.e. Direct3D 11 renderer (`gpui_renderer_d3d11`) + `gpui` with the manifest.

### 2.3 Windows system requirements (what is actually needed)

- **Rust MSVC toolchain** (`x86_64-pc-windows-msvc` or `aarch64-pc-windows-msvc`). The GNU toolchain is not covered by the docs.
- **Visual Studio Build Tools / VS 2022 with "Desktop development with C++"** (MSVC C++ tools for your target arch) + **Windows 10/11 SDK** → provides `link.exe`, import libs, headers and `fxc.exe`. 📄 `platforms/windows.md`: `where.exe link.exe` should point inside the VS/Build Tools install; if Cargo cannot find `link.exe`, reopen a Developer PowerShell. On this machine the plain shell worked without `link.exe` on PATH.
- **`fxc.exe` (Windows SDK) for D3D11 shaders.** `gpui_renderer_d3d11/build.rs` compiles 8 HLSL modules × 2 stages at `ps_4_1`/`vs_4_1`:
  - on a Windows host it runs `fxc.exe` for **both debug (`/Od /Zi`) and release (`/O3`)** builds (it searches `GPUI_FXC_PATH`, then the installed Windows SDK found through `find_msvc_tools::find_windows_sdk`);
  - if not found: `Failed to find fxc.exe in Windows SDK … Set GPUI_FXC_PATH to its location.`;
  - environment overrides: **`GPUI_FXC_PATH`** = full path to `fxc.exe`; **`GPUI_SHADERS_DIR`** = directory of precompiled `*.cso` files (for cross-compiling from non-Windows hosts, e.g. `cargo-xwin`).
  - ⚠️ Note the disagreement: 📄 `platforms/windows.md` says *"A default debug build does not use `fxc.exe` at build time"*, but `build.rs` on a Windows host calls `compile_shaders` unconditionally (the "no fxc" path is only for **non-Windows** hosts doing debug builds). Observed here: `cargo check`/`cargo build` in debug profile invoked the build script and succeeded because the SDK's `fxc.exe` was auto-discovered. **Plan on fxc being needed for every Windows build.**
- **GPU/driver with Direct3D 11** support (docs: "Use a GPU and driver that support Direct3D 11").
- **CMake:** GPUI Kit's install page lists *"CMake available on PATH; check with `cmake --version`"* for Windows. CMake is on PATH on this machine, so it was not possible to prove whether a plain gpui build needs it. ⚠️ (Likely only some optional/transitive dependency of gpui-kit needs it.) Keep CMake installed to be safe.
- **Windows 10 or later** per GPUI Kit docs; the embedded gpui manifest declares Windows 10/11 `supportedOS` and PerMonitorV2 DPI awareness.

### 2.4 Directory layout of the `gpui` 0.3.0 crate (what ships)

`docs/` (`contexts.md`, `key_dispatch.md`), `examples/` (50+ runnable examples — listed below), `resources/windows/{gpui.manifest.xml,gpui.rc}`, `src/`, `tests/`, `test_fonts/`, `README.md`, `build.rs`, `Cargo.lock`, `Cargo.toml.orig`.

Examples shipped in `gpui-0.3.0/examples/` (all ground truth for 0.3.0 API): `hello_world.rs`, `input.rs`, `text.rs`, `text_layout.rs`, `text_wrapper.rs`, `a11y.rs`, `anchor.rs`, `animation.rs`, `data_table.rs`, `drag_drop.rs`, `focus_visible.rs`, `gif_viewer.rs`, `gradient.rs`, `grid_layout.rs`, `image/image.rs`, `image_gallery.rs`, `image_loading.rs`, `list_example.rs`, `move_entity_between_windows.rs`, `native_view.rs`, `on_window_close_quit.rs`, `opacity.rs`, `ownership_post.rs`, `painting.rs`, `pattern.rs`, `popover.rs`, `scrollable.rs`, `set_menus.rs`, `shadow.rs`, `svg/svg.rs`, `svg_animation.rs`, `system_notifications.rs`, `tab_stop.rs`, `testing.rs`, `toggle_headless.rs`, `tree.rs`, `uniform_list.rs`, `view_example/{view_example_main,example_editor,example_input,example_text_area,example_tests}.rs`, `window.rs`, `window_movable.rs`, `window_positioning.rs`, `window_shadow.rs`, `mouse_pressure.rs`, `active_state_bug.rs`, `layer_shell.rs` (Linux). Support code: `example_support/{fonts.rs,image_http.rs}`.

> ✅ **Runnable upstream examples:** `cargo run -p gpui --example hello_world` from the gpui repo root (📄 `examples/README.md`). They are **not** in the published registry crate's `Cargo.toml` as binaries you can run from the crate alone (dev-dependency `gpui_platform` is stripped on publish); copy the code into your project or clone the repo.
>
> **Verified against:** `gpui-0.3.0/{Cargo.toml.orig,README.md,build.rs,src/gpui.rs,src/prelude.rs,docs/*}`; `gpui_platform-0.3.0/{Cargo.toml,src/gpui_platform.rs}`; `gpui_platform_windows-0.3.0/Cargo.toml.orig`; `gpui_renderer_d3d11-0.3.0/build.rs`; `refdocs/docs__src__{installation,quick-start,troubleshooting,platforms__windows,reference__versioning}.md`; `refdocs/rust-toolchain.toml`; crates.io API (`/api/v1/crates/gpui`, `/dependencies`); probe builds listed in §1.2.

---

## 3. Cargo.toml for Windows — three supported setups

### 3.1 Option A — plain gpui 0.3.0 (smallest; ✅ compiled, ✅ ran)

```toml
# Shape of .gpui-probe/Cargo.toml (verified; package name changed here from "gpui-probe")
[package]
name = "zwork-app"
version = "0.1.0"
edition = "2024"          # 2021 works too (verified in probe)

[dependencies]
gpui = "0.3"              # resolves to 0.3.0
gpui_platform = "0.3"     # resolves to 0.3.0; selects gpui_platform_windows on Windows
```

- 246 packages resolved on Windows; `cargo check` 3 m 20 s from cold, debug `cargo build` 3 m 55 s, incremental example rebuilds 2–60 s.
- No extra `features = [...]` is needed on Windows. For a cross-platform app you may copy the official command: `cargo add gpui gpui_platform --features gpui_platform/font-kit,gpui_platform/wayland,gpui_platform/x11` (those features are harmless no-ops on Windows per the docs table).
- For tests later: `gpui = { version = "0.3", features = ["test-support"] }` as a dev-dependency (⚠️ not probe-compiled here). 📄 `installation.md` mentions `test-support` on `gpui_platform` as optional feature too.

### 3.2 Option B — `gpui-kit = "1.0.0"` (gpui + gpui-base + gpui-component + icons in one dep; ✅ compiled, ✅ ran)

```toml
# Shape of .gpui-probe-kit/Cargo.toml (verified; package name changed here from "gpui-probe-kit")
[package]
name = "zwork-app"
version = "0.1.0"
edition = "2024"

[dependencies]
gpui-kit = "1.0.0"
```

What you get (`gpui-kit-1.0.0/src/lib.rs`):
- `use gpui_kit::*;` → **all of `gpui::*`** (re-export, lines 103-106) plus `gpui_kit::{application, init, open_window, assets, base, component, platform, gpui}`;
- `gpui_kit::component::*` = `gpui_component` (styled widgets), `gpui_kit::base` = `gpui_base`, `gpui_kit::assets::Assets` = bundled Lucide icons (default features `component` + `assets`), `gpui_kit::platform` = `gpui_platform`;
- `gpui_kit::init(cx)` → calls `gpui_component::init(cx)` (which also calls `gpui_base::init(cx)`);
- `gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| MyView::new(window, cx)))` → wraps your view in `gpui_base::Root` and returns `Task<Result<(AnyWindowHandle, Entity<V>)>>` (your content entity, *not* the Root);
- default features: `gpui-pre` (upstream gpui 0.3.0 snapshot), `component`, `assets`, `x11`, `web-threads`. On Windows only `gpui-pre`, `component`, `assets` matter. Feature `gpui-fast` swaps in the alternative "GPUI Fast" engine (0.1.23) across all layers; do not mix with a direct `gpui = "0.3"` dependency.

- 366 packages resolved on Windows; `cargo check` 3 m 58 s cold; `cargo build` 3 m 15 s after the check (full cold build-to-exe is therefore roughly 7 min).

### 3.3 Option C — explicit `gpui` + `gpui_platform` + `gpui-component` (⚠️ not probe-compiled; inferred from manifests)

```toml
[dependencies]
gpui = "0.3"
gpui_platform = "0.3"
gpui-component = "1.0.0"                                   # default feature "gpui-pre" pulls gpui =0.3.0
gpui-kit-assets = { version = "1.0.0", features = ["bundled"] }  # needed for icons: Assets
```

Per `gpui-component-1.0.0/Cargo.toml.orig`: `default = ["gpui-pre"]`, `gpui-pre = ["dep:gpui", "gpui-base/gpui-pre", "gpui-kit-assets/gpui-pre"]`, `gpui = { workspace = true, optional = true }` (normalized: `=0.3.0`), `gpui-base ^1.0.0`, `gpui-kit-assets ^1.0.0`, `gpui-component-macros ^1.0.0`. Because you then depend on `gpui` directly, you call `application()` yourself and must mount `gpui_component::Root` around your view (see §12.5). gpui-component's macros resolve the consumer's crate path via `proc_macro_crate` (`gpui-kit` → `gpui-pre` → `gpui` → `gpui-fast`), so both layouts are supported. **Option B is the tested path; prefer it** unless you have a reason to pin crates individually.

Other `gpui-component` features you may add later (from `Cargo.toml.orig`): `decimal`, `inspector`, `tree-sitter` (+ `tree-sitter-<lang>` per language), `syntect`, `speech` (cpal + WinRT speech; pulls `windows-collections`/`windows-future`), `test-support`, `gpui-fast`.

> **Verified against:** `.gpui-probe/Cargo.toml`, `.gpui-probe-kit/Cargo.toml`, both `Cargo.lock`, `cargo tree --target x86_64-pc-windows-msvc -e normal`, `gpui-component-1.0.0/Cargo.toml.orig`, `gpui-kit-1.0.0/{Cargo.toml.orig,src/lib.rs}`, `gpui-component-macros-1.0.0/src/crate_path.rs`, crates.io deps API for `gpui-component/1.0.0`, `gpui-kit/1.0.0`, `gpui/0.3.0`.

---

## 4. Application bootstrap on Windows

### 4.1 There is no `Application::new()` any more — use `gpui_platform::application()`

📖 `gpui-0.3.0/src/app.rs`: `pub struct Application(Rc<AppCell>)` (line 216). Constructors in 0.3.0: `Application::with_platform(Rc<dyn Platform>)`, `Application::new_inaccessible(platform)`. `Application::new()` does not exist (grep: only `new_inaccessible` is referenced). The platform selector lives in the separate `gpui_platform` crate (`src/gpui_platform.rs`):

```rust
// gpui_platform-0.3.0/src/gpui_platform.rs (lines 16-82, abridged)
pub fn application() -> gpui::Application { gpui::Application::with_platform(current_platform(false)) }
pub fn headless() -> gpui::Application { gpui::Application::with_platform(current_platform(true)) }
pub fn background_executor() -> gpui::BackgroundExecutor { current_platform(true).background_executor() }
pub fn current_platform(headless: bool) -> Rc<dyn Platform> {
    // Windows arm: Rc::new(gpui_platform_windows::WindowsPlatform::new(headless).expect("failed to initialize Windows platform"))
}
```

`Application` builder methods (`src/app.rs` lines 245-406), all consuming `self` except where noted:

| Method | Signature (source) | Notes |
| --- | --- | --- |
| `with_platform` | `fn with_platform(platform: Rc<dyn Platform>) -> Self` | what `application()` calls |
| `new_inaccessible` | `fn new_inaccessible(platform: Rc<dyn Platform>) -> Self` | forces AccessKit off; `div().role()` becomes a no-op |
| `with_assets` | `fn with_assets(self, asset_source: impl AssetSource) -> Self` | sets `asset_source` + `SvgRenderer` |
| `with_http_client` | `fn with_http_client(self, http_client: Arc<dyn HttpClient>) -> Self` | used for remote `img(...)`; default is `NullHttpClient` |
| `with_quit_mode` | `fn with_quit_mode(self, mode: QuitMode) -> Self` | see §4.4 |
| `with_restart_arguments` | `fn with_restart_arguments(self, arguments: Vec<OsString>) -> Self` | for restart-based updates |
| `with_windowing` | `fn with_windowing(self, request: WindowingRequest) -> Self` | Linux/macOS relevance only |
| `run` | `fn run<F>(self, on_finish_launching: F) where F: 'static + FnOnce(&mut App)` | blocks in the platform event loop; callback runs on the UI thread |
| `run_embedded` | `fn run_embedded<F>(self, …) -> ApplicationHandle` | embedders that own the run loop |
| `on_open_urls` / `on_reopen` | `&self` registration | macOS open-URL / reopen events |
| `background_executor` / `foreground_executor` / `text_system` | accessors | `BackgroundExecutor`, `ForegroundExecutor`, `Arc<TextSystem>` |

`QuitMode` (`src/app.rs` 531-539): `Default` (= `Explicit` on macOS, `LastWindowClosed` elsewhere), `LastWindowClosed`, `Explicit`.

### 4.2 Minimal compiling `main.rs` + view (✅ compiled, ✅ ran; adapted verbatim from the official Quick Start)

```rust
// examples/minimal.rs in .gpui-probe — compiled & ran on Windows with `gpui = "0.3"`, `gpui_platform = "0.3"`
use gpui::{
    App, AppContext, Bounds, Context, InteractiveElement, IntoElement, ParentElement, QuitMode,
    Render, StatefulInteractiveElement, Styled, TaskExt, Window, WindowBounds, WindowOptions, div,
    px, rgb, size,
};
use gpui_platform::application;

struct Counter {
    count: i32,
}

impl Render for Counter {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_4()
            .bg(rgb(0x1e1e2e))
            .size_full()
            .justify_center()
            .items_center()
            .child(div().text_3xl().text_color(rgb(0xcdd6f4)).child(self.count.to_string()))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .id("decrement")            // .id() is required before .on_click
                            .px_4()
                            .py_2()
                            .bg(rgb(0x313244))
                            .hover(|style| style.bg(rgb(0x45475a)))
                            .rounded_md()
                            .cursor_pointer()
                            .text_color(rgb(0xcdd6f4))
                            .on_click(cx.listener(|counter, _, _, cx| {
                                counter.count -= 1;
                                cx.notify();
                            }))
                            .child("-"),
                    )
                    .child(
                        div()
                            .id("increment")
                            .px_4()
                            .py_2()
                            .bg(rgb(0x313244))
                            .hover(|style| style.bg(rgb(0x45475a)))
                            .rounded_md()
                            .cursor_pointer()
                            .text_color(rgb(0xcdd6f4))
                            .on_click(cx.listener(|counter, _, _, cx| {
                                counter.count += 1;
                                cx.notify();
                            }))
                            .child("+"),
                    ),
            )
    }
}

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(300.0), px(200.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| Counter { count: 0 }),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
```

Observed: `cargo check --example minimal` → `Finished dev profile … in 3m 20s`; `cargo build --example minimal` → `3m 55s`; launching `target\debug\examples\minimal.exe` → alive after 6 s, `MainWindowHandle` non-zero, empty stderr.

### 4.3 `cx.open_window`

📖 `src/app.rs` 1768-1776:

```rust
pub fn open_window<V: 'static + Render>(
    &mut self,
    options: crate::WindowOptions,
    build_root_view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<anyhow::Result<WindowHandle<V>>>
```

- It is **async**: returns a `Task<Result<WindowHandle<V>>>`. Use `.detach_and_log_err(cx)` (from `TaskExt`, for `Task<Result<T, E: Display + Debug>>`) or `.detach()`. Dropping the task before completion cancels the request; dropping after completion does not close the window.
- The build closure receives `&mut Window` and `&mut App`; to create an entity with window access use the `cx.new(|cx| MyView::new(window, cx))` pattern inside the closure (the closure's `App`-context `cx.new` gives `Context<T>`; `window` is captured from the outer closure).
- 📄 `gpui.rs/docs` and `examples/window.rs`: to get a `WindowHandle` later, `cx.spawn(async move |cx| { let handle = opening.await?; ... })`. `WindowHandle::update(cx, |view, window, cx| …)` returns `Result` (the window may have closed).
- Secondary windows: call `cx.open_window(...)` again from any `&mut App` (e.g. `Context<T>` derefs to `App`), as done in `tour.rs::open_secondary` (✅ compiled) and in `examples/window.rs` (Normal / PopUp / Floating / Dialog / titlebar-less / invisible / unmovable / unresizable / unminimizable variants).
- There is no `window.open_window(...)`.

### 4.4 Activation, quitting, window-closed hooks

```rust
// tour.rs (compiled) — startup closure
cx.set_app_identity("dev.example.gpui-tour", "GPUI Tour"); // AppUserModelID + display name (Windows toasts)
cx.bind_keys([ /* … */ ]);
cx.on_action(|_: &Quit, cx| cx.quit());
cx.on_system_notification_response(|response, _cx| {
    println!("notification: {:?} {:?}", response.tag, response.action_id);
});
cx.on_window_closed(|cx, _window_id| {
    if cx.windows().is_empty() { cx.quit(); }
}).detach();                       // from examples/on_window_close_quit.rs
cx.set_menus([ /* Menu::new(...).items([...]) */ ]);
cx.open_window(WindowOptions { /* … */ }, |window, cx| cx.new(|cx| Tour::new(window, cx)))
    .detach_and_log_err(cx);
cx.activate(true);                 // bring app to foreground (ignoring_other_apps = true)
```

- `cx.quit()` — `pub fn quit(&self)` (`app.rs` 1456); `QuitMode::LastWindowClosed` makes closing the last window quit on Windows without a handler; `QuitMode::Explicit` requires `cx.quit()`. `on_window_closed` returns a `Subscription` (`app.rs` 3132) — `.detach()` it.
- `cx.activate(true)` / `cx.activate(false)` (`app.rs` 1830); `cx.hide()` hides app; `window.activate_window()` activates a specific window.
- `cx.windows() -> Vec<AnyWindowHandle>`, `cx.active_window() -> Option<AnyWindowHandle>`, `cx.window_stack()`, `cx.refresh_windows()`, `cx.defer(f)` (`app.rs` 1714-1736, 1533, 2743).
- `cx.on_app_quit(...)` (`app.rs` 3107) for async cleanup before quit (⚠️ not compiled here).
- On Windows, `cmd-w`/window close calls `Window::remove_window()`; `examples/on_window_close_quit.rs` shows the last-window-quits pattern.

### 4.5 `WindowOptions` (the complete list of fields, `src/platform.rs` 2829-2914)

```rust
#[derive(Debug)]
pub struct WindowOptions {
    pub window_bounds: Option<WindowBounds>,          // Windowed(Bounds) | Maximized(Bounds) | Fullscreen(Bounds)
    pub titlebar: Option<TitlebarOptions>,            // default Some(TitlebarOptions{ title: None, appears_transparent: false, traffic_light_position: None })
    pub focus: bool,                                  // default true
    pub show: bool,                                   // default true (false = create hidden)
    pub kind: WindowKind,                             // Normal | PopUp | AnchoredPopup(PopupOptions) | Floating | Dialog (+ LayerShell on Linux wayland)
    pub is_movable: bool,                             // default true
    pub app_owns_titlebar_drag: bool,                 // macOS only; default false
    pub inactive_frame_interval: Option<Duration>,    // default ~33.3 ms
    pub low_power_frame_interval: Option<Duration>,   // default ~33.3 ms
    pub thermal_frame_interval: Option<Duration>,     // default ~16.7 ms
    pub is_resizable: bool,                           // default true
    pub is_minimizable: bool,                         // default true
    pub display_id: Option<DisplayId>,
    pub window_background: WindowBackgroundAppearance,// Opaque (default) | Transparent | Blurred | MicaBackdrop | MicaAltBackdrop (last two: Windows 11)
    pub app_id: Option<String>,
    pub window_min_size: Option<Size<Pixels>>,        // e.g. Some(size(px(480.), px(400.)))
    pub window_decorations: Option<WindowDecorations>,// X11/Wayland CSD/SSD
    pub icon: Option<Arc<image::RgbaImage>>,          // X11 only
    pub tabbing_identifier: Option<String>,           // macOS tabs
    pub use_display_p3: bool,                         // macOS
}
// impl Default for WindowOptions exists (platform.rs 3020-3049).
// WindowBounds::centered(display_id: Option<DisplayId>, size: Size<Pixels>, cx: &App) -> WindowBounds  (already Windowed)
// Bounds::centered(None, size(px(500.), px(400.)), cx) -> Bounds<Pixels>
```

- **Title:** set at creation via `titlebar: Some(TitlebarOptions { title: Some("My App".into()), appears_transparent: false, traffic_light_position: None })`; afterwards `window.set_window_title("New title")` (`&mut self`, `window.rs` 3737). ✅ In the tour, the title set through `TitlebarOptions` was read back from Win32 (`MainWindowTitle == "GPUI 0.3 Tour"`).
- **Min size:** `window_min_size: Some(size(px(480.), px(400.)))`. There is no `max_size` field.
- **Custom title bar (frameless look):** `titlebar: None` (examples `window.rs` "Custom Titlebar": draws its own 32 px bar and uses `window.start_window_move()` / `window.window_control_area(WindowControlArea::Drag)` — ⚠️ the latter is on `div()` interactivity, not exercised here). With gpui-component use `TitleBar::window_options()` instead (§12.7).
- **Transparent / Mica:** `window_background: WindowBackgroundAppearance::Transparent | Blurred | MicaBackdrop | MicaAltBackdrop` (Mica is Windows 11). `window.set_background_appearance(...)` at runtime. ⚠️ Not visually verified here.
- **Default size** when `window_bounds` is `None`: `DEFAULT_WINDOW_SIZE = size(px(1536.), px(1095.))` (`window.rs`).

### 4.6 Window controls and other `Window` methods used in the tour (✅ compiled; signatures from `src/window.rs`)

| Need | Call | Source line |
| --- | --- | --- |
| Close this window | `window.remove_window()` (`&mut self`) | 3039 |
| Minimize | `window.minimize_window()` (`&self`) | 7670 |
| Maximize/zoom (toggle) | `window.zoom_window()` (`&self`) — note: on Win32 this maps to the platform `zoom()` (maximize toggle) | 3683 |
| Fullscreen | `window.toggle_fullscreen()`, `window.is_fullscreen()` | 7670+, 3689 |
| Raise/activate | `window.activate_window()`, `window.request_attention()` (taskbar flash) | 7660 |
| Title | `window.set_window_title("…")` | 3737 |
| Resize / bounds | `window.resize(size(px(..), px(..)))`, `window.bounds()`, `window.viewport_size()`, `window.window_bounds()`, `window.is_maximized()` | 3582, 3579… |
| Move window by drag | `window.start_window_move()` (call on mouse-down of a custom titlebar) | 3690 |
| Custom titlebar drag region | `.window_control_area(WindowControlArea::Drag)` on a `div` | `elements/div.rs` |
| Native message box | `let rx = window.prompt(PromptLevel::Warning, "Are you sure?", Some("detail"), &["OK", "Cancel"], cx);` → `oneshot::Receiver<usize>` (await gives index) | 7702 (`examples/window.rs` "Prompt") |
| File/folder picker | `let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Choose a file".into()) });` | `app.rs` 2289 |
| Reveal / open with OS | `cx.reveal_path(&path)`, `cx.open_with_system(&path)` | `app.rs` 2311, 2316 |
| Focus | `window.focus(&focus_handle, cx)`, `handle.focus(window, cx)`, `window.blur(cx)`, `window.focus_next(cx)`, `window.focus_prev(cx)` | `window.rs` |
| Key state | `window.window_handle() -> AnyWindowHandle`, `window.handle` | — |
| Pointer | `window.mouse_position()` | — |
| Prevent close | `window.on_window_should_close(cx, |window, cx| -> bool)` | 7905 |
| Observe bounds | `cx.observe_window_bounds(window, |this, window, cx| …)` (returns `Subscription`) | `context.rs` (`examples/window.rs`) |

```rust
// Prompt usage from examples/window.rs
let answer = window.prompt(PromptLevel::Info, "Are you sure?", None, &["OK", "Cancel"], cx);
cx.spawn(async move |_| {
    if answer.await.unwrap() == 0 { println!("OK clicked"); }
}).detach();
```

> **Verified against:** `src/app.rs` (216-406, 531-539, 1456-1470, 1714-1736, 1768-1776, 1826-1834, 2199-2358, 2995-3200), `src/platform.rs` (2829-3148), `src/window.rs` (3039, 3417, 3582, 3683-3695, 3737, 5147-5173, 6380, 7660-7715, 7905), `src/elements/div.rs` (`window_control_area`), `gpui_platform-0.3.0/src/gpui_platform.rs`, `refdocs/docs__src__quick-start.md`, `examples/{hello_world,window,on_window_close_quit,set_menus,scrolling…}.rs`, `.gpui-probe/examples/{minimal,tour}.rs` (✅ compiled, ✅ ran).

## 5. Views, entities, events, focus, actions, keybindings

### 5.1 The View pattern (✅ compiled in `tour.rs`)

```rust
use gpui::{App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Window, div, px};

struct Counter { value: i32, focus: gpui::FocusHandle }

impl Counter {
    fn new(cx: &mut Context<Self>) -> Self {
        Self { value: 0, focus: cx.focus_handle() }   // FocusHandle created from the entity context
    }
}

impl Render for Counter {
    // exact signature required by `Render`
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().child(self.value.to_string())
    }
}

// In the window build closure: `cx` is `&mut App`, `cx.new` returns `Entity<Counter>`
let counter: Entity<Counter> = cx.new(Counter::new);     // closure form: cx.new(|cx| Counter { .. })
```

- `cx.new(|cx| …)` / `cx.new(Counter::new)` are the same (`AppContext::new<T>(&mut self, build_entity: impl FnOnce(&mut Context<T>) -> T) -> Entity<T>`, `src/gpui.rs`).
- A "view" is simply an `Entity<T>` where `T: Render`. `RenderOnce` is for stateless inline components:

```rust
#[derive(IntoElement)]                       // gpui_macros::IntoElement derive
struct Badge { label: SharedString, color: Hsla }

impl gpui::RenderOnce for Badge {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {   // consumes self, takes &mut App
        div().px_2().py_0p5().rounded_full().bg(self.color.opacity(0.15)).child(self.label)
    }
}
// used inline: .child(Badge { label: "ok".into(), color: rgb(0x89b4fa).into() })
```

📄 `concepts/views-elements.md`: *"Use `RenderOnce` for a component you construct while building the element tree. Its `render` method consumes `self` and receives `&mut App` … Derive `IntoElement` so you can pass the component directly to `.child(...)` … Keep any state that must survive rendering in a view or another entity."*

### 5.2 State handles: `Entity<T>` / `WeakEntity<T>` / `Context<T>` / `AsyncApp`

`src/app/entity_map.rs` (lines 515-620, 847-925):

| Call | Signature (abridged) | Meaning |
| --- | --- | --- |
| `entity.read(cx)` | `fn read<'a>(&self, cx: &'a App) -> &'a T` | borrow state (panics if already mutably borrowed) |
| `entity.read_with(cx, f)` | `fn read_with<R, C: AppContext>(&self, cx: &C, f: impl FnOnce(&T, &App) -> R) -> R` | read with any context |
| `entity.update(cx, f)` | `fn update<R, C: AppContext>(&self, cx: &mut C, f: impl FnOnce(&mut T, &mut Context<T>) -> R) -> R` | mutate; use the closure's inner `cx`; does **not** auto-`notify` |
| `entity.update_in(cx, f)` | `fn update_in<R, C: VisualContext>(&self, cx: &mut C, f: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R) -> R` | mutate with `&mut Window` (e.g. from `WindowHandle::update`) |
| `entity.write(cx, value)` | `fn write<C: AppContext>(&self, cx: &mut C, value: T)` | replace whole value and notify |
| `entity.downgrade()` | `-> WeakEntity<T>` | non-owning reference (break cycles) |
| `weak.upgrade()` | `-> Option<Entity<T>>` | `None` if dropped |
| `weak.update(cx, f)` / `weak.read_with(cx, f)` | `-> Result<…>` | fallible (entity may be gone) — used as `this.update(cx, …).is_err()` in tasks |
| `cx.entity()` | `Context::entity(&self) -> Entity<T>` | self handle |
| `cx.weak_entity()` / `cx.entity_id()` | | |

`Context<T>` (`src/app/context.rs`) adds: `notify()`, `emit(ev)`, `subscribe(&emitter, f)`, `observe(&entity, f)`, `listener(f)`, `processor(f)`, `spawn(f)`, `spawn_in(window, f)`, `on_focus/on_blur/on_focus_in/on_focus_out/on_focus_lost(&handle, window, f)`, `observe_window_bounds(window, f)`, `observe_window_activation`, `observe_window_visibility`, `observe_keystrokes`, `defer_in(window, f)`, `on_release(f)`, `observe_release(&entity, f)`, `on_action(TypeId, window, f)`, `focus_view(&entity, window)`, `focus_self(window)`. It **derefs to `App`**, so any `&mut App` method (e.g. `open_window`, `write_to_clipboard`, `global`, `spawn`) is callable on it.

`AsyncApp`/`AsyncWindowContext` (`src/app/async_context.rs`): `cx.update(|cx: &mut App| …)`, `cx.update_global`, `cx.read_global`, `cx.background_executor()`, `cx.foreground_executor()`, `cx.spawn(...)`, `cx.refresh()`, `AsyncWindowContext::update(|window, cx| …) -> Result<R>`, `AsyncWindowContext::update_root(...)`.

### 5.3 `cx.spawn` and friends (exact signatures, `src/app/context.rs` / `src/app.rs`)

```rust
// Context<T>:
pub fn spawn<AsyncFn, R>(&self, f: AsyncFn) -> Task<R>
where T: 'static, AsyncFn: AsyncFnOnce(WeakEntity<T>, &mut AsyncApp) -> R + 'static, R: 'static;

// Context<T> — also gives you the window in the async closure:
pub fn spawn_in<AsyncFn, R>(&self, window: &Window, f: AsyncFn) -> Task<R>
where R: 'static, AsyncFn: AsyncFnOnce(WeakEntity<T>, &mut AsyncWindowContext) -> R + 'static;

// App (and therefore any Context via Deref):
pub fn spawn<AsyncFn, R>(&self, f: AsyncFn) -> Task<R>
where AsyncFn: AsyncFnOnce(&mut AsyncApp) -> R + 'static, R: 'static;

// App / AppContext: run a Send future on the background worker pool
fn background_spawn<R>(&self, future: impl Future<Output = R> + Send + 'static) -> Task<R> where R: Send + 'static;
```

Note the closures are **`async move |this, cx| { … }`** (async closures, Rust 1.85+; they work from edition 2021 too, verified).

```rust
// tour.rs — self-cancelling background ticker stored in a field (✅ compiled)
struct Tour { ticks: u32, timer: Option<Task<()>>, /* … */ }

fn toggle_ticker(&mut self, cx: &mut Context<Self>) {
    if self.timer.is_some() {
        self.timer = None;               // dropping the Task cancels at its next .await
    } else {
        self.timer = Some(cx.spawn(async move |this, cx: &mut AsyncApp| loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let alive = this.update(cx, |this, cx| { this.ticks += 1; cx.notify(); });
            if alive.is_err() { break; } // entity was dropped
        }));
    }
    cx.notify();
}

// tour.rs — blocking work on the background executor, result applied on the UI thread
fn run_background_job(&mut self, cx: &mut Context<Self>) {
    cx.spawn(async move |this, cx| {
        let result: u64 = cx.background_executor()
            .spawn(async move { std::thread::sleep(Duration::from_millis(300)); 6 * 7 })
            .await;
        this.update(cx, |this, cx| { this.status = format!("background result = {result}").into(); cx.notify(); })
    })
    .detach();                            // fire-and-forget (Task<T> where T is not Result)
}
```

`Task` / `TaskExt` (`src/executor.rs` 55-72): `Task<T>` is a handle to work already running; **dropping it cancels** (at the next `.await`); `await`ing yields `T`; `.detach()` forgets it; for `Task<Result<T, E>>` with `E: Display + Debug` there is `.detach_and_log_err(cx)` and `.detach_and_log_err_with_backtrace(cx)` (`TaskExt` is in the prelude). `Task::ready(v)` creates a finished task. `examples/window.rs` uses `window.spawn(cx, async move |cx| { … cx.background_executor().timer(..).await; cx.update(|_, cx| { cx.activate(false); }) }).detach()`.

### 5.4 Child views as elements

`impl<V: 'static + Render> IntoElement for Entity<V>` (`src/view.rs` 112) plus `AnyView` (125). So `self.counter.clone()` is passed straight to `.child(...)` (✅ compiled in `tour.rs`, and the official `input.rs` uses `.child(self.text_input.clone())`). Other `Child`/`IntoElement` sources seen in the examples: `&str`, `String`, `SharedString`, `Cow<'static, str>`, numbers via `to_string()`, `Vec<impl IntoElement>` via `.children(vec)`, iterators via `.children(iter.map(..))`, `Option<impl IntoElement>` (use `.when_some(opt, …)` or `children(opt)`), `Div`, `Stateful<Div>`, `Img`, `Svg`, `UniformList`, `List`, `Anchored`, `Deferred`, `Badge` (derive `IntoElement`), `text!(...)`.

### 5.5 Notifications, observers, typed events

```rust
// tour.rs (✅ compiled): child emits typed events, parent subscribes
enum CounterEvent { Changed(i32), Submitted }
impl gpui::EventEmitter<CounterEvent> for Counter {}          // marker trait

// inside Counter::bump(&mut self, delta, cx: &mut Context<Self>)
self.value += delta;
cx.emit(CounterEvent::Changed(self.value));                  // delivered after the current update finishes
cx.notify();                                                  // invalidates the view + wakes observers

// inside Tour::new(window, cx: &mut Context<Self>)
let sub: Subscription = cx.subscribe(&counter, |this, _counter, ev: &CounterEvent, cx| {
    match ev {
        CounterEvent::Changed(v) => this.status = format!("counter changed -> {v}").into(),
        CounterEvent::Submitted => this.status = "enter pressed".into(),
    }
    cx.notify();
});
// store `sub` in a field: dropping the Subscription unregisters; `.detach()` keeps it alive forever.
```

- `cx.subscribe(&emitter, f)` → `f(&mut T, Entity<Emitter>, &Evt, &mut Context<T>)` (context.rs 93).
- `cx.observe(&entity, f)` → `f(&mut T, Entity<W>, &mut Context<T>)` runs when that entity calls `notify()` (context.rs 63). `cx.observe_self(f)`, `cx.observe_global::<G>(f)`.
- 📄 `concepts/entities.md`: *"Neither call runs your callback inline: GPUI delivers these effects after the outermost app update finishes."*

### 5.6 Focus

- Create: `let focus: FocusHandle = cx.focus_handle();` (from `Context<T>`); attach in render: `div().track_focus(&self.focus)` (✅ compiled). Style while focused: `.focus_visible(|s| …)` and `.focus(|s| …)` exist as generated builders in `div.rs` (lines 1341-1355 and the `focus` entry in the method list; ⚠️ not compiled in the probes).
- Move focus: `focus.focus(window, cx)` or `window.focus(&focus, cx)`; `window.focus_next(cx)` / `window.focus_prev(cx)`; `window.blur(cx)`; `cx.focus_view(&entity, window)`; `cx.focus_self(window)`.
- Query: `focus.is_focused(window)`, `focus.contains_focused(window, cx)`, `focus.within_focused(window, cx)`, `window.focused(cx) -> Option<FocusHandle>`.
- Implement `Focusable` so `cx.focus_view(&entity, window)` works and children can be focused by parents: `impl Focusable for Counter { fn focus_handle(&self, _: &App) -> FocusHandle { self.focus.clone() } }` (✅ compiled).
- Listen: `let sub = cx.on_focus(&focus, window, |this, window, cx| { … });` / `cx.on_blur(...)` (context.rs 519, 568). `examples/view_example/example_editor.rs` uses on_focus/on_blur to start/stop a cursor-blink task.
- Tab navigation is **not** automatic: mark elements `.tab_stop(true)` / `.tab_index(isize)` and bind Tab/Shift-Tab yourself to `window.focus_next(cx)`/`focus_prev(cx)` (📄 `concepts/focus.md`).

### 5.7 Actions, `.on_action`, `App::on_action`, `dispatch_action`

```rust
// tour.rs (✅ compiled)
actions!(tour, [Quit, Refresh, OpenSecondary]);      // unit actions in namespace `tour` → names "tour::Quit", …

// data-carrying action (📄 concepts/actions.md):
#[derive(Clone, PartialEq, serde::Deserialize, schemars::JsonSchema, gpui::Action)]
#[action(namespace = editor)]
pub struct SelectNext { pub replace_newest: bool }
// or, Rust-only data action: #[action(namespace = menu, no_json)]

// Global handler (bubble phase reaches App only if no focused element handled it):
cx.on_action(|_: &Quit, cx| cx.quit());                       // Fn(&A, &mut App)
cx.on_action(|_: &Refresh, cx| { cx.refresh_windows(); });

// Element handler inside render(): runs only while its element is on the focus path (hence track_focus/key_context).
div()
    .id("counter")
    .key_context("Counter")
    .track_focus(&self.focus)
    .on_action(cx.listener(|this, _: &MyAction, _window, cx| { /* … */ }))
    .on_action(cx.listener(Self::backspace))   // fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>)
```

- 📄 `concepts/actions.md`: dispatch order is **capture** (root → focused, `.capture_action(...)`, continues unless `cx.stop_propagation()`) then **bubble** (focused → root, `.on_action(...)`, stops unless `cx.propagate()`); then global `cx.on_action` handlers.
- From code: `window.dispatch_action(Backspace.boxed_clone(), cx)` (type-erased box), `focus_handle.dispatch_action(&action, window, cx)`, `App::dispatch_action(&mut self, action: &dyn Action)` (`app.rs` 3204).
- Key contexts: `.key_context("TextInput")`; a binding with `Some("TextInput")` matches only while such an element is on the focus path; deeper context wins; later binding wins at equal depth.
- `cx.on_action` on `Context<T>` also exists but with a lower-level signature (`context.rs` 709): `cx.on_action(TypeId::of::<A>(), window, |this, action: &dyn Any, phase, window, cx| …)`.

### 5.8 Keybindings (`KeyBinding`)

```rust
// tour.rs (✅ compiled, ✅ ran): all of these are accepted inside application().run(|cx| { … })
cx.bind_keys([
    KeyBinding::new("ctrl-q", Quit, None),            // None = no key-context predicate; Some("Counter") scopes it
    KeyBinding::new("ctrl-r", Refresh, None),
    KeyBinding::new("ctrl-n", OpenSecondary, None),
    // "secondary" = Cmd (macOS) / Ctrl (Windows, Linux); needs the running OS, so use load():
    KeyBinding::load("secondary-q", Box::new(Quit), None, false, None, cx).unwrap(),
]);
```

- `KeyBinding::new<A: Action>(keystrokes: &'static str, action: A, context: Option<&str>) -> Self` (`src/keymap/binding.rs` 35). **It parses with `Keystroke::parse` (no OS) and `.unwrap()`s.** `"secondary-q"` therefore **panics at runtime**: `InvalidKeystrokeError { keystroke: "secondary-q" }` (observed when `tour.exe` first ran!). `KeyBinding::load(keystrokes: &str, action: Box<dyn Action>, context_predicate: Option<Rc<KeyBindingContextPredicate>>, use_key_equivalents: bool, action_input: Option<SharedString>, cx: &App) -> Result<Self, InvalidKeystrokeError>` (binding.rs 51) resolves `secondary-` against `cx.platform_info().os`.
- Modifier parsing (`src/platform/keystroke.rs` 140-176): `ctrl` → Control; `alt`, `shift`, `fn`; `secondary` → Cmd on macOS, **Ctrl elsewhere** (only when an OS is known, i.e. `load`/JSON keymaps); `cmd` / `super` / `win` → **platform modifier** (= the Windows key on Windows). Sequences are space-separated (`"ctrl-k ctrl-s"`). So on Windows write **`ctrl-…`** (or `secondary-…` via `load`) — the upstream examples' `"cmd-q"`/`"cmd-a"`/`"cmd-c"` do **not** mean Ctrl on Windows. ⚠️ (I did not test whether gpui's Win32 backend remaps the Windows key; the parser clearly treats `cmd` as `platform`.)
- Other App methods: `clear_key_bindings()`, `key_bindings()`, `observe_keystrokes(f) -> Subscription` (gives `KeystrokeEvent` for every keystroke; `examples/input.rs` displays them), `intercept_keystrokes(f) -> Subscription` (can swallow keystrokes), `all_bindings_for_input(&[Keystroke])`.

> **Verified against:** `src/app.rs` (2710-2742, 2995-3034, 3107-3147, 3164-3204), `src/app/entity_map.rs` (515-620, 847-925), `src/app/context.rs` (63-110, 216-310, 519-600, 709-760), `src/app/async_context.rs`, `src/executor.rs` (1-80), `src/view.rs` (112-135), `src/elements/div.rs` (791, 1352), `src/keymap/binding.rs` (31-70), `src/platform/keystroke.rs` (125-200, 236-300, 520-560), `docs/key_dispatch.md`, `refdocs/docs__src__concepts__{entities,contexts,views-elements,focus,actions,async}.md`, `examples/{input,view_example/*,window,testing}.rs`, `.gpui-probe/examples/tour.rs` (✅ compiled, ✅ ran — including the observed `secondary-q` panic).

---

## 6. Building UI: `div()`, styling, interactivity, a11y

### 6.1 How the styling API is built

The `Styled` trait (`src/styled.rs` line 22) is mostly **generated by proc-macros** from `gpui_macros` (`gpui-macros-0.3.0/src/styles.rs`): `gpui_macros::style_helpers!()` expands to the Tailwind-like `p_4`, `gap_2`, `size_full`, `rounded_md`, `border_1`, `w_full`, … methods; separate macros add `visibility_style_methods!`, `margin_style_methods!`, `padding_style_methods!`, `position_style_methods!`, `overflow_style_methods!`, `cursor_style_methods!`, `border_style_methods!`, `box_shadow_style_methods!`. `style_helpers!` also emits the custom-value setters (`p(impl Into<AbsoluteLength>)`, `gap(impl Into<DefiniteLength>)`, `rounded(impl Into<AbsoluteLength>)`, `w/h/size(impl Into<Length>)`, `rounded_tl/...`, …).

Generated families (prefix × suffix; suffix set from `styles.rs`: numeric spacing ramp `0, 0p5, 1, 1p5, 2, 2p5, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16, 20, 24, 28, 32, 36, 40, 44, 48, 52, 56, 60, 64, 72, 80, 96` where defined, plus `px`, `auto`, `full`, `neg_*`):

| Family | Prefixes | Custom setter (arbitrary value) |
| --- | --- | --- |
| Margin | `m_*`, `mt_*`, `mb_*`, `my_*`, `mx_*`, `ml_*`, `mr_*` (+ `m_auto`, …) | `m(px(8.))`, `mt(rems(1.))` |
| Padding | `p_*`, `pt_*`, `pb_*`, `px_*`, `py_*`, `pl_*`, `pr_*` | `p(px(12.))`, `px(rems(0.5))` |
| Position | `inset_*`, `top_*`, `bottom_*`, `left_*`, `right_*` + `.relative()` / `.absolute()` | `top(px(4.))`, `left(rems(-1.))` |
| Size | `w_*`, `h_*`, `size_*`, `min_w_*`, `min_h_*`, `min_size_*`, `max_w_*`, `max_h_*`, `max_size_*` (+ `w_full`, `h_full`, `size_full`, `w_auto`, `max_w_full`, …) | `w(px(320.))`, `h(relative(0.5))`, `size(px(24.))` |
| Gap (generated in `style_helpers!` — used throughout examples) | `gap_*`, `gap_x_*`, `gap_y_*` | `gap(px(12.))`, `gap_x(px(8.))` |
| Corners | `rounded`, `rounded_t/b/l/r`, `rounded_tl/tr/bl/br` + suffix `_xs/_sm/_md/_lg/_xl/_2xl/_3xl/_full/_none/_t/_b/_l/_r`… | `rounded(px(6.))`, `rounded_md()` |
| Border | `border_0..border_8` (width), `border_t_*`, `border_b_*`, `border_l_*`, `border_r_*`, `border_x_*`, `border_y_*`; `.border_color(impl Into<Hsla>)`, `.border_dashed()`, `.border_style(...)` | — |
| Cursor | `cursor_pointer()`, `cursor_default()`, `cursor_text()`, `cursor_move()`, `cursor_not_allowed()`, `cursor_grab()`, `cursor_grabbing()`, `cursor_ew_resize()`, …, or `cursor(CursorStyle::IBeam)` | — |
| Overflow | `overflow_hidden()`, `overflow_x_hidden()`, `overflow_y_hidden()`, and on stateful elements `overflow_y_scroll()`, `overflow_x_scroll()`, `overflow_scroll()` | — |
| Shadow | `shadow_none()`, `shadow_2xs()`, `shadow_xs()`, `shadow_sm()`, `shadow_md()`, `shadow_lg()`, `shadow_xl()`, `shadow_2xl()`, `shadow(vec![BoxShadow{..}])` | `shadow(Vec<BoxShadow>)` |
| Visibility | `visible()`, `invisible()` | — |

Hand-written `Styled` methods (verified names in `src/styled.rs`): `block()`, `flex()`, `grid()`, `hidden()`, `flex_row()`, `flex_row_reverse()`, `flex_col()`, `flex_col_reverse()`, `flex_wrap()`, `flex_wrap_reverse()`, `flex_nowrap()`, `flex_1()`, `flex_auto()`, `flex_initial()`, `flex_none()`, `flex_grow(f32)`, `flex_grow_0/1()`, `flex_shrink(f32)`, `flex_shrink_0/1()`, `flex_basis(impl Into<Length>)`, `items_start/end/center/baseline/stretch()`, `justify_start/end/center/between/around/evenly()`, `content_start/end/center/between/around/evenly/stretch/normal()`, `self_start/end/center/baseline/stretch/flex_start/flex_end/flex_basis…`, `grid_cols(n)`, `grid_cols_min_content/max_content`, `grid_rows(n)`, `col_start/end/span/span_full`, `row_start/end/span/span_full`, `gap`-family, `aspect_square()`, `aspect_ratio(f32)`, `bg(impl Into<Background>)`, `opacity(f32)`, `text_color(impl Into<Hsla>)`, `text_size(impl Into<AbsoluteLength>)`, `text_xs/sm/base/lg/xl/2xl/3xl()` (predefined ramps), `font_family(impl Into<SharedString>)`, `font_weight(FontWeight)`, `font_style`, `italic()`, `not_italic()`, `font(..)`, `font_features(..)`, `line_height(impl Into<DefiniteLength>)` (e.g. `relative(1.4)`), `line_clamp(usize)`, `truncate()`, `text_ellipsis()`, `text_ellipsis_start()`, `text_ellipsis_middle()`, `text_overflow(TextOverflow)`, `text_align(TextAlign)`, `text_left/center/right()`, `whitespace_normal()`, `whitespace_nowrap()`, `underline()`, `line_through()`, `text_decoration_0/1/2/4/8()`, `text_decoration_color(..)`, `text_decoration_solid/wavy()`, `text_bg(..)`, `scrollbar_width(impl Into<AbsoluteLength>)`, `style()`, `debug()`, `debug_below()` (debug builds).

### 6.2 Colors & units

```rust
use gpui::{rgb, rgba, hsla, px, rems, relative, point, size, Pixels, Hsla, Rgba};

rgb(0x1e1e2e);          // Rgba, hex 0xRRGGBB
rgba(0xffffff20);       // Rgba with alpha byte
hsla(220. / 360., 0.8, 0.5, 1.0);   // hue 0..1, saturation, lightness, alpha
gpui::red(); gpui::blue(); gpui::white(); gpui::black(); gpui::yellow(); gpui::green(); // theme-independent constants
rgb(0x89b4fa).into()    // Rgba -> Hsla via Into (needed for fields typed Hsla, e.g. BoxShadow::new / custom structs)
color.opacity(0.15)     // Hsla/Rgba -> Hsla with alpha multiplied
px(16.0) -> Pixels; rems(1.0) -> Rems (via Into<AbsoluteLength>); relative(1.4) // fraction for line_height / size
size(px(300.), px(200.)), point(px(0.), px(4.))
```

Type notes (verified through compiler errors while writing `tour.rs`): `rgb()`/`rgba()` return **`Rgba`**; `hsla()` returns **`Hsla`**. `.bg(...)`, `.text_color(...)`, `.border_color(...)` accept `impl Into<Hsla>`/`impl Into<Background>` (so `rgb(..)` works directly), but struct fields and functions typed `Hsla` (e.g. `BoxShadow::new(x: Pixels, y: Pixels, color: Hsla)`) require `.into()`.

### 6.3 `div()` interactivity, states, events, accessibility (all names read from `src/elements/div.rs`)

- `InteractiveElement` (trait, line 791) is implemented for `Div` and `Stateful<Div>`; `StatefulInteractiveElement` (line 1352) is implemented for `Stateful<Div>` (i.e. **after `.id(...)`**).
- `.id(impl Into<ElementId>)` turns `Div` into `Stateful<Div>`; strings and tuples are valid ids (`"increment"`, `("row", i)`; `ElementId::Name`, `ElementId::Integer`, `ElementId::CodeLocation`).
- Style-state callbacks take `FnOnce(StyleRefinement) -> StyleRefinement` and **panic if set twice** (`debug_assert!` "hover style already set"): `.hover(|s| s.bg(rgb(0x45475a)))`, `.active(|s| s.opacity(0.8))`, `.focus(|s| s.border_color(..))`, `.focus_visible(|s| …)`, `.group(...)` / `.group_hover("name", |s| …)` (also `group_active`, `group_drag_over`, `group_hover_styles_update_only_on_transitions`).
- Mouse events:
  - `.on_click(impl Fn(&ClickEvent, &mut Window, &mut App) + 'static)` — needs `.id()`; `ClickEvent` has `.modifiers() -> Modifiers` (field access `modifiers.shift`) and derefs to the mouse-up event; `cx.listener(|this, ev: &ClickEvent, window, cx| …)` (✅ compiled).
  - `.on_mouse_down(MouseButton::Left, |ev: &MouseDownEvent, window, cx| …)` (also `Right`, `Middle`; `.on_any_mouse_down`, `.on_mouse_up`, `.on_mouse_up_out`, `.on_mouse_down_out`, `.on_mouse_move`, `.on_mouse_exit`).
  - `.on_scroll_wheel(|ev: &ScrollEvent, window, cx| …)` (alias of `.on_scroll`), `.on_pinch`, `.on_mouse_pressure`.
  - `.on_hover(|hovered: &bool, window, cx| …)` / `.hoverable_tooltip`, `.on_drag`, `.drag_over`, `.can_drop`, `.on_drop`.
- Keyboard events on an element: `.on_key_down(|ev: &KeyDownEvent, window, cx| …)` (✅ compiled), `.on_key_up`, `.on_modifiers_changed`, `.key_context("Name")`; on stateful elements `.on_action(...)`, `.capture_action(...)`, `.on_boxed_action(...)`.
- Scrolling: make an element stateful (`.id("scroller")`), add `.overflow_y_scroll()` (or `.overflow_x_scroll()`, `.overflow_scroll()`) — the element becomes scrollable by wheel/drag; `.track_scroll(&scroll_handle)` attaches a `ScrollHandle` (`let handle = ScrollHandle::new();` then `handle.offset()`, `handle.set_offset(..)`, `handle.scroll_to_item(..)` — ⚠️ only `track_scroll` + creation compiled here). For lists: `uniform_list(id, count, |range: Range<usize>, window, cx| -> Vec<impl IntoElement>)` + `.track_scroll(&UniformListScrollHandle)` (✅ compiled; `UniformListScrollHandle::new()`, `scroll_to_item(ix, ScrollStrategy)`), and `list(ListState, render_item)` for variable-height rows (`ListState::new(item_count, ListAlignment, overdraw: Pixels)`).
- Clipping / hit-testing: `.occlude()` (makes the element and its children block mouse events to elements behind it), `.block_mouse_except_scroll()`, `.window_control_area(WindowControlArea::Drag | Close | Minimize | Maximize)`.
- Tooltips: `.tooltip(|window: &mut Window, cx: &mut App| -> AnyView { cx.new(|_| Tip("…".into())).into() })` on a stateful element with `.id(...)` (✅ compiled); `.tooltip_show_delay(..)`.
- Conditional building: `.when(bool, |el| el…)`, `.when_some(Option<T>, |el, v| el…)`, `.map(|el| el…)` (`FluentBuilder` from prelude). Plain `if/else` works too because both branches produce a `Div` (or use `.into_any_element()` for mismatched types).

```rust
// tour.rs — typical button (✅ compiled, ran)
div()
    .id("bg")
    .px_3().py_1().rounded_md()
    .bg(rgb(0x313244))
    .hover(|s| s.bg(rgb(0x45475a)))
    .active(|s| s.opacity(0.85))
    .cursor_pointer()
    .child("Background job")
    .on_click(cx.listener(|this, _, _w, cx| this.run_background_job(cx)));
```

**Accessibility (AccessKit is built into core gpui; on Windows via `accesskit_windows 0.34`, `AccessibleAction`, `Role`, `Toggled` re-exported from `gpui`):**

```rust
// tour.rs — accessible, focusable, clickable "counter" div (✅ compiled, ✅ ran)
div()
    .id("counter")
    .key_context("Counter")
    .track_focus(&self.focus)
    .tab_stop(true)
    .role(Role::Group)          // accesskit::Role; `debug_assert!(role != Role::GenericContainer)` — that role is filtered out
    .aria_label("Counter")
    // …further builders in the same chain (signatures read from div.rs, ⚠️ not compiled in tour.rs):
    // .aria_value(self.value.to_string())     fn aria_value(self, value: impl Into<SharedString>) -> Self      (div.rs 1472)
    // .aria_description(..) .aria_expanded(..) .aria_selected(..) .aria_toggled(..) .aria_orientation(..)
    // .aria_keyshortcuts(..) .aria_placeholder(..) .aria_active_descendant(..) .aria_level(..) .aria_position_in_set(..)
    // .aria_size_of_set(..) .aria_row_count(..) .aria_row_index(..) .aria_column_count(..) .aria_column_index(..)
    // .aria_min_numeric_value(..) .aria_max_numeric_value(..) .aria_numeric_value(..) .aria_numeric_value_step(..)
    // .on_a11y_action(accesskit::Action::Click, |data: Option<&accesskit::ActionData>, window, cx| { … })  (div.rs 1549)
```

- `text!("Hello")` (macro in `src/elements/text.rs` 160) creates an accessible `Text` element (`Role::Label` with value) with an id derived from call-site; plain `.child("Hello")` is not exposed as a labelled node (📄 gpui-kit docs say the same: *"The greeting is a Label rather than a bare string so that screen readers can read it. `.child("Hello")` looks the same but is not exposed to assistive technology."*). `Text` also has `Text::new(id, text)`.
- GPUI's own accessibility guide: 📄 `gpui.rs/docs/app/accessibility/` (`docs/src/app/accessibility.md`). `.role(...)` is a no-op if the app was built with `Application::new_inaccessible`.
- Debug: `window.is_a11y_enabled()`, `window.is_a11y_active()`, `window.debug_a11y_tree_json()` (`window.rs`).

### 6.4 Popovers, overlays, lists — the built-in primitives

```rust
// Stateful popover (from examples/popover.rs, 0.3.0 API)
div()
    .id("popover1")
    .on_click(cx.listener(|this, _, _, cx| { this.open = true; cx.notify(); }))
    .when(self.open, |this| {
        this.child(
            gpui::deferred(
                gpui::anchored()
                    .anchor(gpui::Anchor::TopLeft)
                    .snap_to_window_with_margin(px(8.))
                    .child(div().shadow_lg().p_3().rounded_md().bg(gpui::white())
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| { this.open = false; cx.notify(); }))
                        .child("Popover content")),
            ).priority(1),
        )
    })
```

`uniform_list` usage is in `tour.rs` (Appendix A). `ScrollHandle`, `UniformListScrollHandle`, `ListState`, `ListAlignment::{Top, Bottom}`, `deferred`, `anchored`, `Anchor`, `canvas`, `img`, `svg` are all re-exported at the crate root (`pub use elements::*`).

> **Verified against:** `gpui-macros-0.3.0/src/styles.rs` (lists in `box_prefixes()`, `box_style_suffixes()`, `corner_prefixes()`, `corner_suffixes()`, `*_box_style_prefixes()`, `generate_methods()`); `src/styled.rs` (whole trait); `src/elements/div.rs` (614, 698, 721, 791, 865, 1296, 1341-1356, 1352, 1595-1607); `src/color.rs`; `src/elements/text.rs` (160-185); `src/elements/{uniform_list,list,anchored,deferred}.rs`; `examples/{popover,scrollable,uniform_list,list_example,data_table,a11y,text_layout,gallery…}.rs`; `refdocs/docs__src__app__accessibility.md`; `gpui-kit.com/docs/getting-started`; `.gpui-probe/examples/tour.rs` (✅ compiled, ✅ ran).

---

## 7. Text rendering, styling, fonts

### 7.1 Plain and styled text

```rust
use gpui::{div, text, StyledText, FontWeight, FontStyle, rgb, px, relative, prelude::*};

div()
    .font_family("Segoe UI")          // SharedString family name; falls back to system default if missing
    .text_size(px(14.))               // text_size(impl Into<AbsoluteLength>) — also text_xs/sm/base/lg/xl/2xl/3xl()
    .font_weight(FontWeight::BOLD)    // FontWeight::BOLD / NORMAL / SEMIBOLD / EXTRA_BOLD / … or numeric consts
    .line_height(relative(1.4))       // DefiniteLength: relative(1.4) or px(20.)
    .text_color(rgb(0xcdd6f4))
    .italic()                         // or .not_italic(), .underline(), .line_through(), .text_decoration_wavy()
    .child("plain &str / String / SharedString child")   // basic text run
    .child(text!("accessible label"))                    // Text element with Role::Label (for screen readers)
    .child(self.value.to_string());
```

Each element has one text style; nested divs inherit and can override (see `examples/text.rs`: root sets `font_family`, `text_size`, `line_height`; children override). `line_clamp(lines)`, `truncate()`, `text_ellipsis()`, `text_ellipsis_start()`, `text_ellipsis_middle()`, `whitespace_nowrap()`, `whitespace_normal()`, `text_align(TextAlign::Left|Center|Right)`, `text_left()/text_center()/text_right()`, `text_bg(..)`, `text_decoration_1/2/4/8()`, `text_decoration_color(..)` are `Styled` methods (styled.rs). For nowrap + overflow: `.whitespace_nowrap().overflow_hidden()` inside a fixed-width box (see `examples/text_layout.rs`).

### 7.2 Inline styled spans: `StyledText`, `TextRun`, `HighlightStyle`

```rust
// tour.rs (✅ compiled) — range-based highlights over a SharedString:
use gpui::{StyledText, FontWeight, FontStyle, rgb};
StyledText::new("StyledText: bold + italic + color spans").with_highlights([
    (0..10, FontWeight::BOLD.into()),          // impl Into<HighlightStyle>
    (13..17, FontStyle::Italic.into()),
    (20..25, rgb(0xf38ba8).into()),
])
// → pass the StyledText as a child: div().child(styled_text)
```

`StyledText::new(text: impl Into<SharedString>)`, `.with_highlights(impl IntoIterator<Item = (Range<usize>, impl Into<HighlightStyle>)>)`, `.with_runs(Vec<TextRun>)` (`src/text.rs` 367-505). `HighlightStyle` fields (`src/style.rs` 580): `color: Option<Hsla>`, `font_weight: Option<FontWeight>`, `font_style: Option<FontStyle>`, `background_color: Option<Hsla>`, `underline: Option<UnderlineStyle>`, `strikethrough: Option<StrikethroughStyle>`, `fade_out: Option<f32>`. `TextRun` fields (used in `examples/input.rs` 519-526): `len: usize` (byte length of the run), `font: Font`, `color: Hsla`, `background_color: Option<Hsla>`, `underline: Option<UnderlineStyle>`, `strikethrough: Option<StrikethroughStyle>`.

### 7.3 Selecting/copying text

- Core gpui 0.3.0 has **no** `Selectable`/`text_selector()` helper for labels (grep found none). Selectable/editable text requires a custom `Element` that shapes lines with `window.text_system().shape_line(display_text, font_size, &runs, None)` and registers an input handler via `window.handle_input(&focus_handle, ElementInputHandler::new(bounds, entity), cx)` — the official `examples/input.rs` + `view_example/example_editor.rs` pattern (see §9.1).
- gpui-component/gpui-base provide `gpui_base::SelectableText`, and the `Input`/`Textarea`/`Editor` widgets are fully selectable/copyable. ⚠️ `SelectableText` not compiled in probes.

### 7.4 Custom fonts

```rust
// From examples/text.rs (lines ~330-340) and examples/example_support/fonts.rs — 0.3.0 API
use std::borrow::Cow;
let fonts: Vec<Cow<'static, [u8]>> = vec![
    Cow::Borrowed(include_bytes!("../assets/fonts/MyFont-Regular.ttf").as_slice()),
    Cow::Borrowed(include_bytes!("../assets/fonts/MyFont-Bold.ttf").as_slice()),
];
cx.text_system().add_fonts(fonts).expect("failed to load fonts");
// then reference by family name in styles: div().font_family("My Font")
```

- `TextSystem::add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()>` (`cx.text_system()` returns `&Arc<TextSystem>` on `App`/`Context`; `window.text_system()` also works). Call it inside `run(|cx| …)` before opening windows. ✅ (`examples/text.rs` does exactly `let fonts = [include_bytes!(…)].iter().map(|b| Cow::Borrowed(&b[..])).collect(); let _ = cx.text_system().add_fonts(fonts);`). ⚠️ `add_fonts` itself not executed in the probes.
- On Windows the system text backend is DirectWrite; `font-kit` is a macOS-only feature (no-op on Windows). `.font_family("Segoe UI")` in `tour.rs` compiled and ran (text glyph rendering itself wasn't visually inspected).
- Dynamic fonts / missing glyphs: `App::on_missing_glyphs(callback)` exists in 0.3.0 (`app.rs` 2769) and `cx.text_system().all_font_names()` is mentioned in GPUI Kit docs. ⚠️ not exercised.
- `FontWeight` constants: `THIN`, `EXTRA_LIGHT`, `LIGHT`, `NORMAL`, `MEDIUM`, `SEMIBOLD`, `BOLD`, `EXTRA_BOLD`, `BLACK` (used `FontWeight::BOLD`, `EXTRA_BOLD` from examples). `FontStyle::{Normal, Italic, Oblique}`. `TextStyle` struct fields (style.rs 438): `color`, `font_family`, `font_features`, `font_fallbacks`, `font_size: AbsoluteLength`, `line_height: DefiniteLength`, `font_weight`, `font_style`, `background_color`, `underline`, `strikethrough`, `white_space`, `text_overflow`, `text_align`, `line_clamp`.

> **Verified against:** `src/style.rs` (438-620), `src/styled.rs`, `src/text.rs` (367-510), `src/elements/text.rs` (120-200, 296-310), `src/text_system.rs`, `examples/{text,text_layout,text_wrapper,input,view_example/example_editor}.rs`, `.gpui-probe/examples/tour.rs` (✅ compiled, ✅ ran).

## 8. Assets, images, SVG

### 8.1 `AssetSource` — one trait for SVG, icons and embedded images

```rust
// gpui-0.3.0/src/assets.rs (exact)
pub trait AssetSource: 'static + Send + Sync {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>>;   // Result = anyhow::Result
    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>>;
}
impl AssetSource for () { … }   // the default: load → Ok(None), list → Ok(vec![])
```

Register it on the `Application` before `run`:

```rust
application()
    .with_assets(Assets)            // Application::with_assets(self, impl AssetSource) -> Self   (app.rs 271)
    .run(|cx: &mut App| { … });
```

`with_assets` sets the asset source **and** rebuilds the `SvgRenderer` from it (`app.rs` 271-278).

```rust
// .gpui-probe/examples/tour.rs — embedded-bytes AssetSource (✅ compiled, ✅ ran; svg()/img() resolved through it)
struct Assets;
impl gpui::AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let bytes: Option<&'static [u8]> = match path {
            "icons/arrow_circle.svg" => Some(include_bytes!("../assets/arrow_circle.svg")),
            "images/app-icon.png" => Some(include_bytes!("../assets/app-icon.png")),
            _ => None,
        };
        Ok(bytes.map(Cow::Borrowed))
    }
    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> { Ok(vec![]) }
}
```

Other patterns:

- **Disk directory** (dev mode; `examples/svg/svg.rs` & `examples/image/image.rs`): `load` = `fs::read(self.base.join(path)).map(|d| Some(Cow::Owned(d))).map_err(Into::into)`, `list` = `fs::read_dir(self.base.join(path))…`; base = `PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")`.
- **`rust-embed`** (what `gpui-kit-assets 1.0.0` itself uses for Lucide icons on native: lock has `rust-embed 8.14.0`; its `native_assets.rs` is private). ⚠️ Not compiled here; the shape is `#[derive(RustEmbed)] #[folder = "assets/"] struct Embedded;` then `load(path)` → `Embedded::get(path).map(|f| Cow::Owned(f.data.into_owned()))` and `list(path)` → `Embedded::iter().filter(...)`. `include_bytes!`-backed match (above) is dependency-free and verified.
- `cx.asset_source() -> &Arc<dyn AssetSource>` and `cx.svg_renderer()` are available at runtime (`app.rs` 2750, 2375).

### 8.2 SVG

```rust
// tour.rs (✅ compiled): asset path resolved through AssetSource; tinted via text_color
svg()
    .path("icons/arrow_circle.svg")
    .size(px(24.))
    .text_color(rgb(0xf9e2af))
```

Svg builder methods (`src/elements/svg.rs` 47-75): `.path(impl Into<SharedString>)` (asset path via `AssetSource`), `.external_path(path)` (path outside the asset source), `.data(bytes: &[u8])` (raw SVG bytes rendered directly; hashed for caching — handy for `svg().data(include_bytes!(…))`), plus animation helpers `with_transformation`, `with_translated_rotation`, `with_rotation`, `with_scaling`, `with_translation`, `with_rem_size(..)` (see `svg_animation.rs`). It is styled via `Styled` (`.size()`, `.text_color()` tints monochrome SVGs), so it can be passed to `.child(svg()…)`.

### 8.3 Images (`img`)

`pub fn img(source: impl Into<ImageSource>) -> Img` (`src/elements/img.rs` 212). `ImageSource` enum (img.rs): `Resource(Resource)`, `Render(Arc<RenderImage>)`, `Image(Arc<Image>)`, `Custom(Arc<dyn Fn(&mut Window, &mut App) -> Option<Result<Arc<RenderImage>, ImageCacheError>>>)`. `Resource` (`src/asset_cache.rs` 79): `Uri(SharedUri)`, `Path(Arc<Path>)`, `Embedded(SharedString)`.

| What you pass to `img(...)` | How it is interpreted | Verified |
| --- | --- | --- |
| `PathBuf` / `&Path` | `Resource::Path` — local file read directly from disk (EXIF orientation applied; see `examples/image/image.rs`) | 📖 source (`From<&Path>`, `From<PathBuf>`) |
| `"images/app-icon.png"` (non-URL `&str`/`String`/`SharedString`) | `Resource::Embedded` — loaded via your `AssetSource` | ✅ tour compiled/ran |
| `"https://…"` / `SharedUri` | `Resource::Uri` — fetched with the app's `HttpClient` (**`NullHttpClient` unless you call `Application::with_http_client`**) | 📖 img.rs, app.rs 251, examples/README |
| `Arc<Image>` (`Image::from_bytes(ImageFormat::Png, bytes.to_vec())`) | decoded lazily by gpui when painted | ✅ tour compiled/ran (`ImageFormat` is re-exported by `gpui`) |
| `Arc<RenderImage>` | already-decoded frame(s) | ⚠️ not exercised |

```rust
// tour.rs (✅ compiled)
img("images/app-icon.png").size(px(28.)).rounded_md()          // AssetSource path + StyledImage
img(Arc::new(Image::from_bytes(ImageFormat::Png, PNG.to_vec())))
    .w(px(28.)).h(px(28.)).object_fit(ObjectFit::Contain)       // in-memory PNG bytes
```

- `StyledImage` trait (`elements/img.rs`): `.object_fit(ObjectFit::{Cover, Contain, Fill, ScaleDown, None})` (✅ compiled), `.grayscale()`, `.with_fallback(..)`, `.with_loading(..)`, `.image_cache(..)`; plus `Styled` for width/height (`.w()`, `.h()`, `.size()`, `.max_w_full()`, `.rounded_md()`).
- `Image` API (`src/platform.rs` 3584-3720): `Image { format: ImageFormat, bytes: Vec<u8>, id: u64 }`; `Image::from_bytes(format, bytes) -> Self`, `Image::empty()`, `id()`, `Arc<Image>::use_render_image(self, window, cx) -> Option<Arc<RenderImage>>`, `get_render_image`, `remove_asset`. Decoded formats come from `image 0.25.10` (PNG, JPEG, GIF incl. animation, WebP, TIFF, …) and `resvg/usvg 0.49` for SVG assets.
- **Remote images:** `Application::with_http_client(Arc<dyn HttpClient>)` (`app.rs` 287). The trait lives in `gpui::http_client` (`gpui_http_client-0.3.0`, lib name `http_client`), is a small `http`-crate-style abstraction (`get(uri, headers, follow_redirects) -> Response<AsyncBody>`; `examples/example_support/image_http.rs` implements a `FakeHttpClient::create(|request| async move { … })`). It is **not** a networking stack: you must write an adapter over `reqwest`/`ureq` if you want remote `img("https://…")`. Not needed for bundled/local images. ⚠️ adapter not written/compiled here.
- **Image caches:** `div().image_cache(entity: Entity<impl ImageCache>).id("…").children(...)` with `RetainAllImageCache` (create via `cx.new(|cx| RetainAllImageCache::new(cx))` pattern — see `examples/image_gallery.rs` lines 19-45, 60-90), or `image_cache(provider).child(...)` with a `SimpleLruCacheProvider { id, max_items }` implementing `ImageCacheProvider`. Cache is keyed by image source; `image_cache.clear(window, cx)` drops decoded images (gallery example). ⚠️ Not compiled in probes.

> **Verified against:** `src/assets.rs`, `src/app.rs` (251, 271-292, 2347-2376, 2750), `src/elements/{img,svg}.rs`, `src/asset_cache.rs`, `src/platform.rs` (3584-3720), `gpui_http_client-0.3.0/{Cargo.toml.orig,src/*}`, `examples/{svg/svg,image/image,image_gallery,image_loading}.rs`, `examples/example_support/image_http.rs`, `.gpui-probe/examples/tour.rs` (✅ compiled, ✅ ran).

---

## 9. Text input

### 9.1 Core gpui: no widget — the `EntityInputHandler` + `Element` pattern

Core gpui 0.3.0 ships **no** text field, text area or editor widget. It provides the platform text-input plumbing, and the official `examples/input.rs` (≈840 lines) builds a complete single-line input from it:

1. **State view** `struct TextInput { focus_handle, content: SharedString, placeholder, selected_range: Range<usize>, selection_reversed: bool, marked_range: Option<Range<usize>>, last_layout: Option<ShapedLine>, last_bounds: Option<Bounds<Pixels>>, is_selecting: bool }` (`examples/input.rs` 39-49).
2. **`impl EntityInputHandler for TextInput`** (`input.rs` 288-461) — required methods (exact 0.3.0 signatures):
   ```rust
   fn text_for_range(&mut self, range_utf16: Range<usize>, actual_range: &mut Option<Range<usize>>, window: &mut Window, cx: &mut Context<Self>) -> Option<String>
   fn selected_text_range(&mut self, ignore_disabled_input: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<UTF16Selection>
   fn marked_text_range(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>>
   fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>)
   fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, new_text: &str, window: &mut Window, cx: &mut Context<Self>)
   fn replace_and_mark_text_in_range(&mut self, range_utf16: Option<Range<usize>>, new_text: &str, new_selected_range_utf16: Option<Range<usize>>, window: &mut Window, cx: &mut Context<Self>)
   fn bounds_for_range(&mut self, range_utf16: Range<usize>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Option<Bounds<Pixels>>
   fn character_index_for_point(&mut self, point: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Option<usize>
   // provided: set_selected_text_range, text_length_utf16, selection_bounds_for_range, text_for_position …
   ```
   UTF-16 ↔ UTF-8 index conversion is your job (`offset_from_utf16`, `offset_to_utf16` in `input.rs` 222-258); grapheme boundaries via `unicode_segmentation::UnicodeSegmentation::grapheme_indices`. Call `window.notify_text_input_changed(&self.focus_handle)` after programmatic edits and `window.notify_text_selection_changed(&self.focus_handle)` after selection changes.
3. **Actions** `actions!(text_input, [Backspace, Delete, Left, Right, SelectLeft, SelectRight, SelectAll, Home, End, ShowCharacterPalette, Paste, Cut, Copy, Quit]);` (`input.rs` 19-37) handled with `cx.listener(Self::backspace)` etc. and bound with `cx.bind_keys([KeyBinding::new("backspace", Backspace, None), KeyBinding::new("left", Left, None), …])` (`input.rs` 757-771; uses `"cmd-a"`, `"cmd-v"`, `"cmd-c"`, `"cmd-x"` upstream — on Windows use `"ctrl-…"` per §5.8).
4. **Custom `Element`** (`struct TextElement { input: Entity<TextInput> }`, `input.rs` 463-637) implementing `request_layout` → `prepaint` (shape with `window.text_system().shape_line(text, font_size, &runs, None)`; build cursor/selection quads via `fill(Bounds::new(..), color)`) → `paint`, where the crucial call is:
   ```rust
   window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.input.clone()), cx);
   ```
   `Window::handle_input(&mut self, focus_handle: &FocusHandle, input_handler: impl InputHandler, cx: &App)` (`window.rs` 6380) registers the IME/text-input handler for the focused element. `ElementInputHandler::new(bounds, entity)` is the standard `InputHandler` bridging `EntityInputHandler` entities.
5. **Root element** (`input.rs` 639-675):
   ```rust
   div()
       .flex()
       .key_context("TextInput")
       .track_focus(&self.focus_handle(cx))
       .cursor(CursorStyle::IBeam)
       .on_action(cx.listener(Self::backspace))
       // … all actions …
       .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
       .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
       .on_mouse_move(cx.listener(Self::on_mouse_move))
       .child(div().h(px(30. + 4. * 2.)).w_full().p(px(4.)).bg(white()).child(TextElement { input: cx.entity() }))
   ```
6. **Clipboard inside input handlers:** `cx.read_from_clipboard().and_then(|item| item.text())`, `cx.write_to_clipboard(ClipboardItem::new_string(text))` (`input.rs` 153-173).
7. Focus the field after opening: `window.focus(&view.text_input.focus_handle(cx), cx)` (`input.rs` 817-820).

`examples/view_example/` (run with `cargo run -p gpui --example view_example`) is the 0.3.0 "new style" take: a reusable `Editor` entity (`example_editor.rs`, lines 22-541: owns `Entity<String>` value, `cursor`, blink `Task`, `impl EntityInputHandler`, `impl Render` returning `EditorText` custom `Element`), and a generic `Input` / `TextArea` wrapper implementing the new **`gpui::View` trait** (`fn entity_id(&self) -> Option<EntityId>` + `fn render(self, window, cx) -> impl IntoElement`) plus `editor.cached(StyleRefinement::default().size_full())`. This is the blueprint if you must build your own input without gpui-component. `window.use_state(cx, |window, cx| Editor::new("", window, cx))` shows storing it in window keyed state.

> ⚠️ We did **not** copy/compile `input.rs` here (it needs `unicode-segmentation` + `env_logger` deps). The API signatures quoted are read from the shipped 0.3.0 example source, which targets exactly this crate version.

### 9.2 gpui-component / GPUI Kit inputs (✅ compiled & ran in `.gpui-probe-kit`)

Use these. `gpui-component-1.0.0/src/input/` re-exports gpui-base's input engine (`gpui-base-1.0.0/src/input/`):

| Type | Definition | Constructor (from source) |
| --- | --- | --- |
| `gpui_component::input::InputState` | `pub type InputState = InputBaseState<InputMode>;` (gpui-base `input/input/mod.rs` 10) | `InputState::new(window: &mut Window, cx: &mut Context<Self>) -> Self` (state.rs 15823) |
| `gpui_component::input::TextareaState` | `pub type TextareaState = InputBaseState<TextareaMode>;` (textarea/mod.rs 10) | `TextareaState::new(window, cx)` (state.rs 16137) + `.rows(usize)` (16154) |
| `gpui_component::input::EditorState` | code editor state (`editor::EditorState`) | `EditorState::new(window, cx)` (state.rs 16195 region) |
| `gpui_component::input::Input` | styled single-line widget, `Input::new(state: &Entity<InputState>)` | `.cleanable(true)`, `.prefix(..)`, `.suffix(..)`, `.mask_toggle()`, `.bordered(bool)`, `.focus_bordered(bool)`, `.disabled(bool)`, `.readonly(bool)`, `.h(..)`, `.aria_label(..)`, `.accessibility_id(..)` (gpui-component `src/input/input.rs` 324-560) |
| `gpui_component::input::Textarea` | styled multi-line widget, `Textarea::new(state: &Entity<TextareaState>)` | `.h(..)`, `.bordered(..)`, `.disabled(..)`, `.readonly(..)`, `.aria_label(..)` |
| `gpui_component::input::Editor` | styled code editor (LSP, diagnostics, syntax highlighting; optional tree-sitter/syntect features) | — |

State configuration methods on `InputBaseState<M>` (gpui-base `input/base/state.rs`, builder = `mut self`, setter = `&mut self, .., cx`): `.placeholder(impl Into<SharedString>)` (1214), `.default_value(impl Into<SharedString>)` (1780), `.clean_on_escape()` (1629), `.submit_on_enter(bool)` (1643), `.masked(bool)` / `.set_masked(bool, window, cx)` (InputState only), `.pattern(regex::Regex)` (InputState only), `set_value(impl Into<SharedString>, window, cx)` (1413), `set_placeholder(..)` (1357), `set_disabled(bool, cx)`, `set_readonly(bool, cx)`, `value() -> SharedString` (1796), `text() -> &Rope` (1826), `selected_value()`, `focus(window, cx)` (1879), `select_all(window, cx)` (4393), `is_composing()`. Emits `InputEvent` and `InputEditsEvent` (`impl EventEmitter<InputEvent> for InputBaseState<M>`, state.rs 817-818).

```rust
// InputEvent (gpui-base-1.0.0/src/input/base/state.rs:147)
pub enum InputEvent {
    Change,
    PressEnter { secondary: bool, shift: bool },
    Focus,
    Blur,
}
```

Full working probe (`examples/kit_min.rs` in `.gpui-probe-kit`, ✅ compiled, ✅ ran — real `Change` events and cleared text observed):

```rust
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    label::Label,
};
use gpui_kit::*;

struct HelloWorld {
    input: Entity<InputState>,
    submitted: SharedString,
    _sub: Subscription,               // must be kept alive; dropping unsubscribes
}

impl HelloWorld {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Type here..."));
        let _sub = cx.subscribe(&input, |this, state, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. } => {
                this.submitted = state.read(cx).value();
                cx.notify();
            }
            InputEvent::Change => {
                println!("changed: {}", state.read(cx).value());
            }
            _ => {}
        });
        Self { input, submitted: "".into(), _sub }
    }
}

impl Render for HelloWorld {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex().flex_col().size_full().items_center().justify_center().gap_2()
            .child(Label::new("Hello, World!"))
            .child(Input::new(&self.input).cleanable(true))
            .child(Label::new(format!("Submitted: {}", self.submitted)))
            .child(
                Button::new("clear").primary().label("Clear")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.input.update(cx, |input, cx| {
                            input.set_value("", window, cx);    // programmatic edit: pass the &mut Window
                        });
                    })),
            )
    }
}

fn main() {
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);                                              // REQUIRED before using components
        open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| HelloWorld::new(window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
```

Notes:
- `InputState::new` needs `&mut Window` (IME + blink scheduling), so create it in the view constructor or in an `on_click`/`spawn_in` callback that has a window.
- The event closure has **no `Window`**; to change text from a subscriber use `cx.listener`/`on_click` (has `window`) or `cx.spawn_in(window, …)`.
- Windows IME: the gpui-base input implements the full `EntityInputHandler` (composition, UTF-16 ranges, `replace_and_mark_text_in_range`); `tests/integration/input/composition.rs` in gpui-kit exercises it. ⚠️ Not manually tested with a real CJK IME here.
- Multi-line: `TextareaState::new(window, cx).rows(4)` + `Textarea::new(&state)`; code editing: `EditorState` + `Editor` (LSP types `lsp-types 0.97`; syntax highlighting via `tree-sitter`/`syntect` features).

> **Verified against:** `examples/input.rs` (whole file), `examples/view_example/{example_editor,example_input,example_text_area,view_example_main}.rs`, `src/window.rs` (6380-6410), `src/elements/div.rs` (`on_key_down`…), `gpui-base-1.0.0/src/input/{mod.rs,input/input/mod.rs,textarea/mod.rs,base/state.rs}` (line numbers above), `gpui-component-1.0.0/src/input/{mod.rs,input.rs,textarea.rs,state.rs}`, `gpui-component-1.0.0/src/lib.rs` (104-150), `.gpui-probe-kit/examples/kit_min.rs` (✅ compiled, ✅ ran, events observed).

---

## 10. Clipboard, menus, notifications, URLs and platform integration

### 10.1 Clipboard (`App` methods, `app.rs` 2088-2160)

```rust
// tour.rs (✅ compiled)
cx.write_to_clipboard(ClipboardItem::new_string("hello from gpui".into()));
let text: Option<String> = cx.read_from_clipboard().and_then(|item| item.text());
```

`ClipboardItem { entries: Vec<ClipboardEntry> }` with `ClipboardEntry::String(ClipboardString)` / image; `ClipboardItem::new_string(impl Into<String>)`, `.text() -> Option<String>`. Also `read_from_primary`/`write_to_primary` (X11), `read_from_find_pasteboard`/`write_to_find_pasteboard` (macOS), `read_from_clipboard_async(...)` (web). gpui_platform_windows has `clipboard.rs` (text + PNG per release-notes fragment `windows-clipboard-png`).

### 10.2 Menu bar (`App::set_menus`, `Menu`, `MenuItem`)

```rust
// tour.rs (✅ compiled) — examples/set_menus.rs is the full upstream demo
use gpui::{Menu, MenuItem};
cx.set_menus([Menu::new("File").items([
    MenuItem::action("Refresh", Refresh),          // dispatches the `Refresh` action (handled by cx.on_action / elements)
    MenuItem::action("New Window", OpenSecondary),
    MenuItem::separator(),
    MenuItem::action("Quit", Quit),
])]);
```

- `Menu::new(name: impl Into<SharedString>) -> Menu`, `.items(impl IntoIterator<Item = MenuItem>)`, `.disabled(bool)` (`src/platform/app_menu.rs`).
- `MenuItem`: `MenuItem::action(name, impl Action)`, `MenuItem::separator()`, `MenuItem::submenu(Menu)`, `MenuItem::os_submenu(name, SystemMenuType)` (macOS), `.checked(bool)` (for toggle items, e.g. `MenuItem::action("List Mode", ToggleCheck).checked(flag)`), `.disabled(bool)` (`examples/set_menus.rs`). `set_menus` takes `&self`; call it again to rebuild/refresh check marks. `cx.get_menus()` returns the current menus. On Windows this goes through `gpui_platform_windows` (Win32 menu bar); ⚠️ rendering not visually verified here.
- Dock menu (macOS) `cx.set_dock_menu`, recent docs `cx.add_recent_document(&path)` (jump list on Windows per `update_jump_list` at app.rs 3194 — ⚠️ unverified).

### 10.3 System notifications (native; **not** in-app toasts)

```rust
// tour.rs (✅ compiled) — upstream demo: examples/system_notifications.rs
cx.set_app_identity("dev.example.gpui-tour", "GPUI Tour");     // early in startup: Windows AppUserModelID + name
cx.show_system_notification(SystemNotification {
    tag: "gpui-tour".into(),                       // posting again with same tag replaces it
    title: "GPUI".into(),
    body: "Hello from gpui 0.3.0".into(),
    actions: vec![SystemNotificationAction { id: "open".into(), label: "Open".into() }],
});
// later:
cx.dismiss_system_notification("gpui-tour").detach();          // -> Task<()>
cx.on_system_notification_response(|response: SystemNotificationResponse, _cx| {
    // response.tag: SharedString, response.action_id: Option<SharedString> (None = body clicked)
});
```

`SystemNotification`/`SystemNotificationAction`/`SystemNotificationResponse` are defined in `src/platform.rs` 722-756. On Windows `gpui_platform_windows/src/system_notifications.rs` uses WinRT `windows::UI::Notifications::{ToastNotificationManager, ToastNotifier, ToastNotification, …}` (features `UI_Notifications`, `UI_ViewManagement`, `Data_Xml_Dom` in its Cargo.toml) and handles both packaged (`has_package_identity`) and unpackaged apps. 📄 `on_system_notification_response`: *"Subsequent registrations replace the handler."* ⚠️ Actual toast display not visually verified; `set_app_identity` + `show_system_notification` compiled. gpui-component also has `window.push_notification(Notification::info("…"), cx)` for **in-app** toasts plus `Notification::system`/`in_app_and_system` for OS delivery (§12).

### 10.4 Opening URLs / files

```rust
cx.open_url("https://gpui.rs");          // App::open_url(&self, url: &str) — default browser (app.rs 2199)  ✅ compiled
cx.reveal_path(&path);                   // show in Explorer (app.rs 2311)
cx.open_with_system(&path);              // "Open with" default app (app.rs 2316)
cx.register_url_scheme("zwork")          // Task<Result<()>> — macOS can register bundles; runtime registration where supported (⚠️ Windows unverified)
```

### 10.5 Platform integration reality check for gpui 0.3.0

| Feature | In gpui 0.3.0? | Evidence / workaround |
| --- | --- | --- |
| Tray icon / notification-area icon | **No** | grep over `gpui-0.3.0/src`, `gpui_platform_windows-0.3.0/src`, `gpui-base-1.0.0/src`, `gpui-component-1.0.0/src`, `gpui-kit-1.0.0/src` finds no tray / `Shell_NotifyIcon`. Workaround: add `tray-icon` crate + drive it on a dedicated thread / with `muda`/`windows` crate, or run GPUI headless in background and show/hide windows. ⚠️ untested |
| Global hotkeys | **No** | no `RegisterHotKey` / `global-hotkey` anywhere; add the `global-hotkey` crate yourself (⚠️ untested) |
| Single instance | **No** | nothing in the crates; use a named mutex / `interprocess` / `single-instance` crate and forward args to the running instance yourself. ⚠️ untested |
| Native window / taskbar | Yes | Win32 window, min/zoom/close, title, taskbar attention (`request_attention`), `WindowKind::Dialog/PopUp/Floating`, DPI PerMonitorV2 via manifest |
| OS notifications | Yes | `show_system_notification` + `on_system_notification_response` (§10.3) |
| Native message box | Yes | `window.prompt(PromptLevel, message, detail, answers, cx)` (§4.6) |
| File dialogs | Yes | `cx.prompt_for_paths(PathPromptOptions{..})`, `prompt_for_new_path` (IFileOpenDialog/IFileSaveDialog in `gpui_platform_windows/src/dialog.rs`); gpui-component also has file dialogs? ⚠️ not enumerated |
| Default browser / shell open | Yes | `cx.open_url`, `cx.open_with_system` |
| Opening files dropped on window | Yes | `FileDropEvent` (`.on_drop`? — window-level; see `drag_drop.rs`), `on_file_drop_exit` on divs; `windows-file-drag-out` release note |
| Embedded web view / native controls | Partial | `NativeView` exists but the shipped example `native_view.rs` is WKWebView (macOS). Windows WebView2 integration is not provided by gpui 0.3.0 (⚠️ release notes mention no WebView2; GPUI Kit docs list a "WebView" capability — that is a separate add-on, not verified) |
| Auto-update | No | not in gpui; implement yourself |

> **Verified against:** `src/app.rs` (2088-2260, 2876-3200), `src/platform.rs` (722-756), `src/platform/app_menu.rs`, `examples/{set_menus,system_notifications}.rs`, `gpui_platform_windows-0.3.0/{Cargo.toml.orig,src/system_notifications.rs,src/dialog.rs file list}`, grep of tray/hotkey/single-instance patterns across the five crates, `.gpui-probe/examples/tour.rs` (✅ compiled, ✅ ran).

---

## 11. Async, timers, HTTP/SSE and tokio

### 11.1 What gpui gives you

- **Foreground executor** (`ForegroundExecutor`, `src/executor.rs`): runs on the UI thread; `cx.spawn(async move |…| …)` schedules a task there; the task starts running immediately (you don't await it to make progress). `foreground_executor().spawn(future)` / `.spawn_with_priority(priority, future)` / `.spawn_when_idle(..)` / `.block_on(..)`.
- **Background executor** (`BackgroundExecutor`): worker threads; `cx.background_executor().spawn(future: Send + 'static) -> Task<R>`; `cx.background_spawn(future)` (AppContext); `executor().timer(duration) -> Task<()>` (awaitable sleep); `.num_cpus()`, `.now() -> Instant`.
- **No tokio, no reqwest** in the dependency tree for the Windows target (verified with `cargo tree -i tokio` → nothing; `gpui` has its own scheduler in `gpui_scheduler-0.3.0`, `smol 2.0.2` in the lock for Linux/hot-reload/web related code; `app.rs:1027` mentions a tokio runtime only in a comment about `block_on` pitfalls: *"As any task attempting to spawn a blocking tokio task…"*).

### 11.2 Timers

```rust
// one-shot delay on the UI thread (does NOT block rendering)
cx.spawn(async move |this, cx| {
    cx.background_executor().timer(Duration::from_millis(250)).await;
    this.update(cx, |this, cx| { this.status = "debounced".into(); cx.notify(); })
}).detach();

// periodic ticker: cx.spawn(async move |this, cx| loop { cx.background_executor().timer(..).await; … })   (tour.rs, ✅ compiled)
// window-owned variant: window.spawn(cx, async move |cx| { cx.background_executor().timer(..).await; … }) (examples/window.rs)
// debounce pattern: store the Task in a field, replace/drop it to cancel the previous timer (cancellation happens at the .await)
```

`std::thread::sleep` on the foreground thread freezes the UI (📄 `concepts/async.md`).

### 11.3 Running `reqwest`/tokio (recommended pattern — ⚠️ design, not compiled in the probes)

Because gpui's executors are not tokio, do **not** call `tokio::spawn` from gpui tasks. Two workable shapes:

**A. Process-wide tokio runtime, results bridged by a channel into gpui (recommended for HTTP + SSE streaming).**

```rust
// Cargo.toml: tokio = { version = "1", features = ["rt-multi-thread", "macros", "sync", "time"] }, reqwest = { version = "0.12", features = ["stream", "json"] }, futures-util = "0.3"
use tokio::sync::mpsc;

enum NetEvent { Delta(String), Done, Error(String) }

// In main(), before application().run(...):
let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();

// In a view method: keep a `tokio::runtime::Handle` (rt.handle().clone()) in app state or a global.
fn start_stream(&mut self, rt: &tokio::runtime::Handle, cx: &mut Context<Self>) {
    let (tx, mut rx) = mpsc::unbounded_channel::<NetEvent>();
    let client = reqwest::Client::new();
    rt.spawn(async move {                                   // tokio worker thread
        match client.get("https://example.com/events").send().await {
            Ok(resp) => {
                use futures_util::StreamExt;
                let mut body = resp.bytes_stream();         // SSE / chunked body
                while let Some(chunk) = body.next().await {
                    match chunk {
                        Ok(bytes) => { if tx.send(NetEvent::Delta(String::from_utf8_lossy(&bytes).into_owned())).is_err() { break; } }
                        Err(e) => { let _ = tx.send(NetEvent::Error(e.to_string())); return; }
                    }
                }
                let _ = tx.send(NetEvent::Done);
            }
            Err(e) => { let _ = tx.send(NetEvent::Error(e.to_string())); }
        }
    });

    // UI side: tokio's mpsc Receiver::recv() is runtime-agnostic, so it can be awaited from gpui's foreground executor.
    cx.spawn(async move |this, cx| {
        while let Some(ev) = rx.recv().await {
            let ok = this.update(cx, |this, cx| {
                match ev {
                    NetEvent::Delta(s) => this.buffer.push_str(&s),
                    NetEvent::Done => this.streaming = false,
                    NetEvent::Error(e) => { this.buffer.push_str(&format!("\n[error] {e}")); this.streaming = false; }
                }
                cx.notify();
            });
            if ok.is_err() { break; }          // view was dropped; dropping rx makes the sender fail and the tokio task exits
        }
    }).detach();
}
```

**B. `std::thread` + `std::sync::mpsc` → `cx.background_executor().spawn(...)` or `foreground_executor().spawn(...)`**: simplest for blocking calls (`ureq`, `reqwest::blocking`): spawn a thread, send the result on a `std::sync::mpsc::Sender`; in the UI use `cx.spawn(async move |this, cx| { let res = cx.background_executor().spawn(async move { rx.recv() }).await; … })`, or from any thread call `foreground_executor.spawn(async move { … }).detach()` and update entities via `AsyncApp::update`. (`SendForegroundExecutor` is `foreground_executor().to_send()`; this is the pattern `gpui_http_client` uses for the web backend.)

For **streaming SSE specifically**: a dedicated thread owning a `reqwest::blocking::Response` read loop that pushes parsed events into an `async_channel`/`tokio::sync::mpsc`/`std::sync::mpsc`, consumed by one `cx.spawn` task that batches UI updates (`cx.notify()` per batch, not per byte). Keep the `Task` in a field to cancel on view close; cancelling the receiver makes the next `send` fail, which should stop the producer. ⚠️ All of §11.3 is a recommended pattern, **not compiled** here; the only compiled pieces are `tokio`-free parts (`cx.spawn`, `background_executor().spawn`, `.timer().await`, `this.update`).

> **Verified against:** `src/executor.rs` (whole file, signature list), `src/app.rs` (2644-2745), `src/app/async_context.rs`, `refdocs/docs__src__concepts__async.md`, `examples/{window,testing}.rs`, `cargo tree --target x86_64-pc-windows-msvc -i tokio` (no output), `.gpui-probe/Cargo.lock`, `.gpui-probe/examples/tour.rs` (✅ compiled, ✅ ran).

## 12. gpui-component 1.0.0 / GPUI Kit 1.0.0

### 12.1 What it is (Dec 2026 state)

- **`gpui-component` 1.0.0** — crates.io 2026-12-14, Apache-2.0, edition 2024, description: *"GPUI Component: the styled component library of GPUI Kit, with 60+ desktop UI components for GPUI."* Homepage `https://gpui-kit.com`, repo **`https://github.com/longbridge/gpui-kit`** (the project was renamed from `gpui-component` to GPUI Kit; older docs/tutorials pointing at `longbridge/gpui-component` are stale). README: *"Used to build Longbridge Pro from day one"*, design inspired by shadcn/ui, *"Cross Platform: Ship one Rust codebase to macOS, Windows, and Linux"*, plus WebAssembly.
- **GPUI Kit layering** (README + `gpui-kit/src/lib.rs`):
  - **`gpui-base` 1.0.0** — "Unstyled behavior, state, and infrastructure" (the editing engine, focus traps, overlays, scrollbars, motion, calendar, dialog/popover/select state machines, `Root`, `SelectableText`, etc.).
  - **`gpui-component` 1.0.0** — the styled component layer ("shadcn's styled component layer" over gpui-base ≈ "Base UI"); styled widgets, themes, icons, i18n, title bar, `WindowExt`, dock/table/editor styling.
  - **`gpui-kit` 1.0.0** — "The one crate applications depend on": re-exports gpui + platform + base + component + assets. Published deps: `gpui = "=0.3.0"` (optional, feature `gpui-pre`), `gpui-base 1.0.0`, `gpui-component 1.0.0` (optional, `component`), `gpui-kit-assets 1.0.0` (optional, `assets`), `gpui_macros =0.3.16` (package `gpui-pre-macros` — macros only), `gpui-fast 0.1.23` (optional, `gpui-fast`).
  - `gpui-shell` (separate crate, JS extensions), `gpui-fast` (alternative engine, `0.1.23`).
- **gpui-component 1.0.0 features**: `default = ["gpui-pre"]`; `gpui-pre` (dep:gpui =0.3.0), `gpui-fast` (alternative backend), `test-support`, `decimal`, `inspector`, `tree-sitter`, `syntect`, `speech`, `tree-sitter-languages`, `tree-sitter-<lang>` per grammar.
- **Compatibility with gpui 0.3.0:** exact pin `=0.3.0` — yes. ✅ compiled & ran here through `gpui-kit = "1.0.0"` against `gpui 0.3.0`.
- **gpui-kit default features:** `["gpui-pre", "component", "assets", "x11", "web-threads"]`; `gpui-kit/1.0.0/Cargo.toml` normalized deps confirm `gpui = "=0.3.0"` (same crate as Option A, so the two setups can even be mixed in one workspace).

### 12.2 Windows support & caveats

- ✅ Compiles and runs on Windows (`cargo check` 3 m 58 s cold; `cargo build` of example 3 m 15 s more; `kit_min.exe` and its `Input` worked; `kit_widgets.rs` check OK in 2.3 s).
- Windows-specific deps pulled by gpui-component: `windows ^0.62` (features include `Win32_Foundation`, `Win32_Graphics_Gdi`, `Win32_Graphics_GdiPlus`, `Win32_System_Com`, `Win32_System_Com_StructuredStorage`, `Win32_System_LibraryLoader`, `Win32_System_Memory`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_WindowsAndMessaging`) for **`NativeMenu`** ("drives Win32 popup menus" — `gpui-component/src/native_menu.rs`), `windows-collections`/`windows-future` (only with `speech`), `resvg 0.49`, `raw-window-handle`. `core-text = "=21.0.0"` and `objc2*` are macOS-only. `cmake` is listed by GPUI Kit install docs for Windows (see §2.3).
- Startup cost: gpui-kit probe has 366 resolved packages on Windows, target dir 2.37 GB (debug, one example) vs 1.68 GB for plain gpui (two examples). Advise `[profile.dev.package."*"] opt-level = 1 or 2` + `debug = 0` (or `"line-tables-only"`) for dependencies; the workspace's current `opt-level = 2, debug = 1` for all deps in `zwork-rs/Cargo.toml` will make the first build the slowest option.
- Icons: gpui-component icons render through `gpui_kit::assets::Assets` (Lucide SVGs embedded with `rust-embed`); *"without it they render blank"* (gpui-kit doc). Always call `.with_assets(assets::Assets)` (or your own `AssetSource` containing the icon paths) on the application.
- i18n: `rust-i18n` with bundled `locales/` (en, zh); `gpui_component::set_locale("en")`.
- No tray/hotkey/single-instance here either (§10.5).

### 12.3 Widgets / modules shipped by gpui-component 1.0.0

`gpui-component-1.0.0/src/lib.rs` declares these public modules (✅ source-verified list):

`accordion`, `alert`, `attachment`, `avatar`, `badge`, `breadcrumb`, `bubble`, `button` (`Button`, `ButtonGroup`, `ButtonIcon`, `DropdownButton`, `Toggle`), `carousel`, `chart`, `checkbox`, `clipboard`, `collapsible`, `color_picker`, `combobox`, `command` (command palette), `description_list`, `dialog` (`Dialog`, `AlertDialog`, `DialogFooter`/`DialogAction`…), `diff`, `dock` (resizable dock panels/tabs), `empty`, `form`, `grid_layout`, `group_box`, `highlighter`, `history`, `hover_card`, `input` (`Input`, `InputState`, `Textarea`, `Editor`, `NumberInput`, `OtpInput`, `Search`…), `kbd`, `label`, `link`, `list`, `live_region`, `marker`, `menu`, `message`, `message_scroller`, `native_menu`, `notification`, `pagination`, `plot` (charts), `popover`, `progress`, `questionnaire`, `radio`, `rating`, `resizable`, `scroll`, `searchable_list`, `select`, `separator`, `setting` (settings pages/fields), `sheet`, `shimmer`, `sidebar`, `skeleton`, `slider`, `speech`, `spinner`, `status_bar`, `stepper`, `switch`, `tab` (`TabBar`, `Tab`), `table` (virtualized data table), `tag`, `text` (rich text / markdown / HTML), `theme`, `toolbar`, `tooltip`, `tree`.

Re-exported at `gpui_component::*` (`lib.rs` 100-135): **`Root`** (from gpui-base), `animation`, `AxisExt`, `Edges`, `FocusTrapElement`, `InteractiveElementExt`, `LengthExt`, `Measure`, `OngoingScrollExt`, `Placement`, `Side`, `h_resizable`/`v_resizable`/`ResizablePanel*`, `Theme`/`ActiveTheme`/`ThemeMode`/themes, `TitleBar`, `VirtualList`, `WindowBorder`, `WindowExt`, `IndexPath`, `icon_named!`, `init`, `locale`, `set_locale`. From gpui-base also: `Calendar`/`DatePicker`/`TimeField`, `ColorPicker`, `Combobox`, `Select`, `Slider`, `Tabs`, `Toast`, `Tooltip`, `SelectableText`, `NavStack`, `Sidebar` primitives, `Dialog`/`AlertDialog` primitives, motion system (`transition`, `spring`, `Keyframes`, `Presence`…), `NavStack`, `GridLayout`, `Plot`, `Questionnaire`, `Resizable*`, `VirtualList`, `IndexPath`.

Verified-by-compilation subset in the probes: `Label`, `Button` (`primary()`, `outline()`, `label()`, `tooltip()`, `on_click`), `Input` + `InputState` + `InputEvent` (`cleanable`, `placeholder`, `set_value`, `value`, `aria_label`), `Checkbox` (`label`, `checked`, `on_change`), `Switch` (`checked`, `on_change`), `TitleBar` (`new`, `child`, `window_options`), `Theme::change` + `ThemeMode` + `cx.theme()`, `Notification` + `window.push_notification` + `window.open_dialog` + `Dialog::{title, child, on_ok}`, `Tooltip::new(..).build(window, cx)` in `.tooltip(...)`. Everything else is 📖 source/README-level.

### 12.4 Minimal GPUI Kit app with styling, theme, title bar, dialog, notifications (✅ compiled: `.gpui-probe-kit/examples/kit_widgets.rs`)

```rust
// Compiles against gpui-kit = "1.0.0" on Windows (`cargo check --example kit_widgets` → Finished in 2.28s)
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    input::{Input, InputState},
    label::Label,
    notification::Notification,            // NOTE: module path, not re-exported at component root
    switch::Switch,
    tooltip::Tooltip,
    ActiveTheme, Theme, ThemeMode, TitleBar, WindowExt,
};
use gpui_kit::*;                           // all of gpui::* + application, init, open_window, assets, …

struct Form {
    agreed: bool,
    notifications: bool,
    dark: bool,
    name: Entity<InputState>,
}

impl Form {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Your name"));
        Self { agreed: false, notifications: false, dark: false, name }
    }
}

impl Render for Form {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();            // ActiveTheme for App (Context derefs to App)
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(TitleBar::new().child(Label::new("zWork").secondary(self.name.read(cx).value())))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .child(Label::new(if dark { "Dark theme" } else { "Light theme" }))
                    .child(Input::new(&self.name).cleanable(true).aria_label("Your name"))
                    .child(
                        Checkbox::new("agree")
                            .label("Agree")
                            .checked(self.agreed)
                            .on_change(cx.listener(|this, checked, _, cx| {
                                this.agreed = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        Switch::new("notifications")
                            .checked(self.notifications)
                            .on_change(cx.listener(|this, checked, _, cx| {
                                this.notifications = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("tip")
                            .label("Hover for tooltip")
                            .tooltip("Tooltip via Button::tooltip")
                            .on_click(cx.listener(|this, _, window, cx| {
                                window.push_notification(Notification::success("Clicked").autohide(false), cx);
                                this.notifications = !this.notifications;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("dialog")
                            .primary()
                            .outline()
                            .label("Open dialog")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let _ = this;
                                window.open_dialog(cx, |dialog, _, _| {
                                    dialog
                                        .title("Confirm")
                                        .child("Are you sure?")
                                        .on_ok(|_, window, cx| {
                                            window.push_notification(Notification::info("Confirmed").autohide(false), cx);
                                            true                       // true = close the dialog
                                        })
                                });
                            })),
                    )
                    .child(
                        Button::new("theme")
                            .label("Toggle theme")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dark = !this.dark;
                                Theme::change(if this.dark { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("custom-tip")
                            .child("Custom tooltip")
                            .tooltip(|window, cx| Tooltip::new("Built by Tooltip::new").build(window, cx)),
                    ),
            )
    }
}

fn main() {
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);                                  // REQUIRED: theme, global state, root plugins, input/dialog/notification init
        // TitleBar::window_options() = transparent native titlebar + app_owns_titlebar_drag
        let options = WindowOptions {
            window_min_size: Some(size(px(640.), px(480.))),
            ..TitleBar::window_options()
        };
        open_window(options, cx, |window, cx| cx.new(|cx| Form::new(window, cx)))
            .detach_and_log_err(cx);
        cx.activate(true);
    });
}
```

Verified facts embedded above: `open_window` wraps your view in `Root` (so `cx.theme()`, `window.open_dialog`, `window.push_notification` work without you creating a Root); `dialog.title(..).child(..).on_ok(|_, window, cx| -> bool)` matches gpui-kit's own integration tests (`tests/integration/overlays.rs` 406-425, `root.rs` 22-23, `controls.rs` 32-56, `painted_text.rs` 87, `components.rs` 344).

### 12.5 Using `gpui-component` directly (Option C) — ⚠️ not compiled here

Without `gpui-kit`, you create the Root yourself and import from `gpui_component` / `gpui`:

```rust
use gpui::{AppContext, Application, AssetSource, WindowOptions, px, size, size};
use gpui_component::{Root, TitleBar, WindowExt, button::{Button, ButtonVariants}, input::{Input, InputState}};
use gpui_kit_assets::Assets;
use gpui_platform::application;

fn main() {
    application().with_assets(Assets).run(|cx| {
        gpui_component::init(cx);
        let options = WindowOptions { window_min_size: Some(size(px(800.), px(600.))), ..TitleBar::window_options() };
        cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| MyView::new(window, cx));
            cx.new(|cx| Root::new(view, window, cx))   // Root::new(view: impl Into<AnyView>, window, cx)  (gpui-base root.rs)
        })
        .detach_and_log_err(cx);
    });
}
```

`init(cx)` is `pub fn init(cx: &mut App)` in `gpui-component/src/lib.rs` line 133 (calls `theme::init`, `global_state::init`, `root::init`, `gpui_base::init`, `input::init`, `diff::init`, `date_picker::init`, `dock::init`, `sheet::init`, `list::init`, `command::init`, `carousel::init`, `notification::init`, `popover::init`, `questionnaire::init`, `menu::init`, `table::init`, `tooltip::init`). `TitleBar::window_options()` / `TitleBar::title_bar_options()` are inherent methods on `gpui_component::TitleBar`. ⚠️ This variant was not compiled because the verified path is `gpui-kit`.

### 12.6 Layout helper vocabulary in gpui-component

gpui-component/gpui-base add extension traits on top of gpui's `Styled`: `h_flex()`, `v_flex()` (flex row/column shorthands), `Sizable` (`with_size`, `.small()/.large()`…), `StyledExt` (`font_*`, `text_*` shorthands), `ThemeStyled` (`gpui_component/src/styled.rs`), `Disableable` (`.disabled(bool)`), `Selectable` (component selection state), `InteractiveElementExt`, `Measure`. The README/getting-started example uses `.v_flex().gap_2().size_full().items_center().justify_center()` and `Label::new("…")`, `Button::new("ok").primary().label("…").on_click(|_, _, _| …)`. Import `gpui_kit::component::*` (or `gpui_component::*`) for these; the code in §12.4 deliberately sticks to plain gpui `Styled` methods plus typed component imports, which is what was compiled.

### 12.7 Title bar & theming

- **TitleBar** (`gpui_component/src/title_bar.rs`): `TitleBar::new()` (the default `window_controls: true` draws the minimize/maximize/close buttons on Windows & Linux; `.window_controls(false)` hides them; macOS traffic lights stay native), `.child(impl IntoElement)` (it implements `ParentElement`, `Styled`, `RenderOnce`), `TitleBar::title_bar_options() -> TitlebarOptions` (`appears_transparent: true`, traffic-light position for macOS), `TitleBar::window_options() -> WindowOptions` (`titlebar: Some(title_bar_options())`, `app_owns_titlebar_drag: true`). Constant `TITLE_BAR_HEIGHT: Pixels = px(34.)`. Put `TitleBar::new()` as the first child of a full-size root `div().flex().flex_col().size_full()` (gpui-kit tests: `div().size_full().child(TitleBar::new().child("Library"))`).
- **Theme**: `gpui_component::theme::Theme` is stored as a gpui `Global`; `ActiveTheme::theme(&self) -> &Theme` is implemented for `App` (`cx.theme()`); `Theme::change(mode: impl Into<ThemeMode>, window: Option<&mut Window>, cx: &mut App)` (`theme/mod.rs` 419); `ThemeMode::{Light, Dark}` (also `From<WindowAppearance>`); `Theme::sync_system_appearance(window: Option<&mut Window>, cx: &mut App)` (385), `Theme::global(cx)`, `Theme::global_mut(cx)`, `Theme::update(cx, |theme| …)`, `theme.is_dark()`, `theme.theme_name()`, semantic tokens (`color_tokens()`, `radius_tokens()`, `spacing_tokens()`, `typography_tokens()`, `shadow_tokens()`, `motion_tokens()`, `semantic_tokens()`), `Theme::set_scrollbar_mode(ScrollbarMode, cx)`.
- Built-in themes (from `README` / `default-theme.json` / the theme picker list on gpui-kit.com): Default Light/Dark, macOS Classic Light/Dark, plus many ported themes (Ayu, Catppuccin, Everforest, Flexoki, Gruvbox, Hybrid, Jellybeans, Molokai, Solarized, Tokyo Night, …). `Theme::change(mode: impl Into<ThemeMode>, window: Option<&mut Window>, cx: &mut App)` takes a **`ThemeMode`** (`Light`/`Dark`, also `From<WindowAppearance>`); named themes are managed by the theme registry (`theme/registry.rs`, `Theme::global_mut`/`Theme::update`) — ⚠️ named-theme selection not exercised. Only `Theme::change(ThemeMode::Dark | Light, Some(window), cx)` was compiled.

### 12.8 Overlays, notifications, tooltips (via `WindowExt`, needs `Root` in the window)

`gpui_component::WindowExt` (`src/window_ext.rs`) is implemented for `gpui::Window`:

| Method | Signature (source) |
| --- | --- |
| `open_dialog` | `fn open_dialog<F>(&mut self, cx: &mut App, build: F) -> DialogId where F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static` (builder may run again on layer rebuild — keep it cheap, don't create entities inside) |
| `open_alert_dialog` | `fn open_alert_dialog<F>(&mut self, cx: &mut App, build: F) -> DialogId` |
| `close_dialog` / `close_dialog_by_id(id, cx)` / `close_all_dialogs` / `close_sheet` | close overlays |
| `has_active_dialog` / `has_active_sheet` | bool |
| `open_sheet` / `open_sheet_at(placement, cx, build)` | side sheets |
| `push_notification` | `fn push_notification(&mut self, note: impl Into<Notification>, cx: &mut App)` — in-app toast hosted by Root |
| `remove_notification::<T>(cx)` / `remove_notification1::<T>(key, cx)` / `clear_notifications(cx)` / `notifications(cx)` | manage toasts |
| `focused_input(cx) -> Option<AnyInputState>` / `has_focused_input(cx)` | inspect focused text input |

- `Notification` (`gpui_component::notification::Notification`): `Notification::new()`, `::info(msg)`, `::success(msg)`, `::warning(msg)`, `::error(msg)`, `::message(..)`, `::title(..)`, `::icon(..)`, `::with_type(..)`, `::placement(..)`, `::autohide(bool)`, `::action(..)`, `::on_click(..)`, `::on_close(..)`, `::system()` / `::in_app_and_system()` / `::delivery(NotificationDelivery)`, `::id::<T>()` / `::id1::<T>(..)`, `::dismiss(cx)`, `::clear(cx)`, `::push(window, cx)`; types `NotificationType`, `NotificationDelivery`, `NotificationList`. In-app toasts render through `Root`; `Notification::system()` maps to OS notifications (§10.3).
- `Dialog` builder (`dialog/dialog.rs`; **method names** present in the source, argument lists not all checked): `.title(..)`, `.child(..)` (content), `.content(..)`, `.footer(DialogFooter::new().child(DialogAction::new().child(button)))`, `.on_ok(|_, window, cx| -> bool)` (compiled), `.on_cancel(..)`, `.on_close(..)`, `.trigger(..)`, `.close_button(..)`, `.overlay(..)`, `.overlay_closable(..)`, `.keyboard(..)`, `.entrance(..)`, `.margin_top(..)`, `.w(..)`, `.width(..)`, `.max_w(..)`. `AlertDialog` has convenient ok/cancel props (source: `ok_text`, `ok_variant`, `cancel_text`, `cancel_variant`, `show_cancel`, `on_ok`, `on_cancel`, plus the builder methods around them).
- `Tooltip`: on components use `.tooltip("text")` (e.g. `Button::tooltip`, `Checkbox::tooltip`, `Switch::tooltip`); standalone: `.tooltip(|window, cx| Tooltip::new("…").build(window, cx))` on any stateful element; `Tooltip::element(|window, cx| …)`, `.action(..)`, `.key_binding(..)`.
- Other overlays: `Popover`, `HoverCard`, `Sheet`, `Menu`/context menus, `NativeMenu` (Win32 popup menus on Windows), `Command` palette, `Select`/`Combobox` dropdowns, `DatePicker`/`Calendar` popovers.
- `VirtualList` / `h_virtual_list` / `v_virtual_list`, `Table` (virtual scrolling, fixed/resizable columns, sorting, cell selection), `Dock` (serializable panels/tabs/splits), `GridLayout`, `Plot`/`Chart`, `Diff`, `Editor` (LSP, diagnostics, completion, folding).

### 12.9 GPUI Fast (optional engine) and what "Zed" uses

- `gpui-kit = { version = "1.0.0", features = ["gpui-fast"] }` switches gpui + platform + every enabled layer to `gpui-fast 0.1.23` (Longbridge's optimized fork, "retained rendering and layout engine"). Same `gpui_kit::*` imports; docs warn not to mix Kit's Fast types with a direct `gpui = "0.3"` dependency. ⚠️ Not tried here; stick to the default upstream gpui 0.3.0 backend for this project.
- The upstream `zed-industries/gpui` repo (with its `examples/` and `docs/`) is the reference for Zed-style core patterns: `view_example` (`View` trait + `Editor` entity + `editor.cached(..)`), `input.rs` (`EntityInputHandler`), `data_table.rs`, `list_example.rs`, `uniform_list.rs`, `animation.rs`, `popover.rs`, etc. gpui-component builds *on top* of exactly that 0.3.0 API and adds the styled/themeable layer, so core-gpui knowledge transfers 1:1.

> **Verified against:** `gpui-component-1.0.0/{Cargo.toml.orig,README.md,src/lib.rs,src/input/*,src/button/button.rs,src/checkbox.rs,src/switch.rs,src/tooltip.rs,src/notification.rs,src/title_bar.rs,src/window_ext.rs,src/theme/mod.rs,src/dialog/dialog.rs,src/native_menu.rs}`, `gpui-base-1.0.0/src/{lib.rs,root.rs,input/*}`, `gpui-kit-1.0.0/{Cargo.toml.orig,Cargo.toml,src/lib.rs,README.md,tests/integration/{overlays,controls,root,components,painted_text}.rs}`, `gpui-kit-assets-1.0.0/src/lib.rs`, `gpui-kit.com/docs/{getting-started,installation,window}`, `.gpui-probe-kit/examples/{kit_min,kit_widgets}.rs` (✅ compiled; `kit_min` ✅ ran), `.gpui-probe-kit/target` size measurement.

---

## 13. Testing, compile-checking and Windows pitfalls

### 13.1 Commands and what to expect

```powershell
# Plain gpui app
cargo check --example minimal                 # cold: ~3m20s, incremental: ~2s
cargo build --example minimal                 # +~3m55s cold (check is not reused for codegen)
.\target\debug\examples\minimal.exe           # opens window; no console output

# GPUI Kit / gpui-component app
cargo check --example kit_min                 # cold: ~3m58s
cargo build --example kit_min                 # +~3m15s
cargo check --example kit_widgets             # incremental: ~2s
```

Use `cargo check` during iteration on API questions (it still pays the full dependency + build-script cost once). First build creates a 1.7–2.4 GB `target/` dir for debug builds with `debug = 0` for the probe package only.

### 13.2 Pitfalls (all observed or read in source)

1. **`Application::new()` does not exist** → error `no function or associated item named 'new' found for struct 'Application'`-style. Use `gpui_platform::application()` and depend on `gpui_platform` (or use `gpui-kit`'s `application()`). (`gpui_platform::headless()` exists for headless start; `gpui_platform::background_executor()` returns a standalone `BackgroundExecutor`.)
2. **`KeyBinding::new("secondary-…", …)` panics at startup** (`InvalidKeystrokeError { keystroke: "secondary-q" }`, `keymap/binding.rs:47`). Use `"ctrl-…"` or `KeyBinding::load("secondary-…", Box::new(Action), None, false, None, cx).unwrap()`. Remember `"cmd-…"` = Windows key on Windows. (Observed runtime panic in `tour.exe` before the fix; fixed version ran.)
3. **`.on_click` without `.id(...)`** — compile error (the method is on `Stateful<Div>`, and `.id()` returns `Stateful<Div>`). Same for `.hover`? (hover is on `InteractiveElement` so it works on plain `Div`, but `active`/`track_scroll`/`on_click`/`tooltip`/`on_hover` need state). `cx.listener` closures need type annotations when ambiguous (`|this, ev: &ClickEvent, window, cx|`).
4. **`rgb()` / `rgba()` return `Rgba`, not `Hsla`** — struct fields or `BoxShadow::new(.., color: Hsla)` need `rgb(0x89b4fa).into()`. `ClickEvent::modifiers()` is a *method* returning `Modifiers` with public fields (`ev.modifiers().shift`), a common error is `ev.modifiers.shift` ("attempted to take value of method").
5. **`Entity` must be imported** from `gpui` (or `gpui_kit::*`); `Notification` from gpui-kit is `gpui_kit::component::notification::Notification` (not at component root); `Theme`, `ThemeMode`, `TitleBar`, `WindowExt`, `ActiveTheme` are at `gpui_component::*` root.
6. **Two gpui versions** ⇒ "two distinct types named `App`" (📄 versioning.md). Keep `gpui = "0.3"`, `gpui_platform = "0.3"`, `gpui-component = "1.0.0"`, `gpui-kit = "1.0.0"` in step; run `cargo tree -d | Select-String -Pattern "gpui"` (⚠️ expected duplicates in a mixed setup: `gpui-base` etc. should be single-version; `gpui` should appear once). The `gpui` / `gpui_platform` / `gpui-component` / `gpui-kit` pins all resolve to gpui 0.3.0 today.
7. **`windows` crate versions:** the Windows-target tree resolves `windows 0.62.2` only (0.57/0.61 in `Cargo.lock` belong to non-Windows targets). If you add `windows` yourself for tray/WebView2/etc., use `windows = "0.62"` (matching features) to avoid a second copy of the bindings. `windows-sys`/`windows-core` versions are transitive.
8. **Linker / SDK:** install VS Build Tools "Desktop development with C++" + Windows SDK; use the `*-pc-windows-msvc` toolchain. If `link.exe` isn't found, run from a Developer PowerShell (`where.exe link.exe` must show the VS one first). On this machine rustc auto-located the linker with no VS env vars set.
9. **`fxc.exe`:** needed by `gpui_renderer_d3d11/build.rs` on Windows hosts for both debug and release; it is auto-found in the Windows SDK, else set `GPUI_FXC_PATH` to the full path of `fxc.exe`. Cross-compiling from a non-Windows host: debug uses empty placeholder shaders, release requires `GPUI_SHADERS_DIR` with prebuilt `.cso`s. Inside a `sccache`/CI image without the SDK, set `GPUI_FXC_PATH`.
10. **`rust-version` / Rust 1.100:** toolchain must be ≥ 1.100 (gpui repo pins 1.100.0; GPUI Kit requires 1.100 for `gpui-pre-macros 0.3.16`). Edition 2024 crates, but a 2021 consumer compiles (verified).
11. **Build-script env & manifest:** gpui's `windows-manifest` feature embeds a PerMonitorV2-DPI-aware, Common-Controls-6, `asInvoker` manifest into your exe via `embed-resource`. If you supply your own `.rc`/manifest via `winresource`/`embed-resource` in your app crate, two manifests can conflict at link time (⚠️ not reproduced; be aware). `GPUI_LEAK_DETECTION` env or `leak-detection` feature toggles entity leak tracking; `hot-reload` is debug-assertions-only.
12. **Feature unification surprises:** enabling `gpui/test-support` (dev-dependency) pulls proptest, futures-concurrency, postage, web-time, wayland, x11 into the graph; `gpui-component` default feature `gpui-pre` is what pulls gpui — turning default features off without adding `gpui-fast` breaks the build (`gpui-base` has a `compile_error!` for "needs a GPUI engine").
13. **Testing:** `#[gpui::test]` needs `gpui = { version = "0.3", features = ["test-support"] }` (dev-dep) and `TestAppContext`/`VisualTestContext`; upstream patterns in `examples/testing.rs` (lines 227-470): `#[gpui::test] async fn test_counter_in_window(cx: &mut TestAppContext) { let window = cx.add_window(|_, cx| Counter::new(cx)); … focus_handle.dispatch_action(&Increment, window, cx); … }`, `cx.simulate_keystrokes`, `cx.run_until_parked()`, `cx.advance_clock(Duration…)`. GPUI Kit: `#[gpui_kit::test]` + `gpui_kit::test::{TestAppContextExt, TestQueryExt, TestWindowExt}` (seen in `tests/integration/*.rs`; needs `gpui-kit` feature `test-support`). ⚠️ Not compiled here.
14. **Docs vs. code disagreement:** the Windows platform doc says debug builds don't invoke `fxc.exe`; `build.rs` on Windows hosts does. Trust `build.rs`.
15. **`std::env::set_var` in Rust 2024 is `unsafe`** — if your app sets `GPUI_FXC_PATH` etc. at runtime it's unnecessary; set it in the shell/CI before `cargo build`.

> **Verified against:** probe build logs (§1.2), compiler diagnostics encountered while writing `.gpui-probe/examples/tour.rs`, `gpui_renderer_d3d11-0.3.0/build.rs`, `gpui-0.3.0/{build.rs,resources/windows/gpui.manifest.xml}`, `gpui-base-1.0.0/src/lib.rs`, `src/keymap/binding.rs`, `examples/testing.rs`, `refdocs/gpui-kit-1.0.0/tests/integration/*.rs`, `Cargo.lock` files, `docs__src__platforms__windows.md`, `gpui-kit.com/docs/installation`.

---

## 14. What was NOT verified here (and recommendations for zWork)

**Not exercised / unverified**
- Visual correctness of rendering (no screenshot comparison): `tour.exe` stayed alive with HWND + title, `kit_min.exe` stayed alive and processed input events, but rendering quality/fonts/SVG colours/D3D11 output were not inspected pixel-by-pixel.
- Release builds (`cargo build --release`) and `fxc.exe` behaviour in release; `GPUI_FXC_PATH`/`GPUI_SHADERS_DIR` overrides; `cargo-xwin` cross builds.
- `cargo test` with `test-support` for either gpui or gpui-kit; `#[gpui::test]`/`#[gpui_kit::test]`.
- Tokio/reqwest bridging (§11.3), SSE streaming, `with_http_client` adapter for remote `img()`.
- Remote image loading, image caches (`RetainAllImageCache`, `SimpleLruCacheProvider`), GIF/WebP animation.
- `examples/input.rs` / `view_example` self-built input compilation (needs `unicode-segmentation`); only read from source.
- Option C (`gpui` + `gpui-component` + `gpui-kit-assets` without `gpui-kit`) — only manifest-inspected.
- gpui-fast backend, WebView/WebView2, tray/hotkey/single-instance workarounds, speech/syntect/tree-sitter features of gpui-component.
- Windows toast notification rendering; Windows IME composition with CJK input; custom title bar dragging; Mica/transparent backgrounds; a11y tree inspection with a screen reader.
- `Window::zoom_window()` semantics on Win32 (maximize vs restore toggle) — only that the method exists and compiled.
- Whether `"cmd-q"` is remapped by the Win32 backend (parser says `platform` modifier = Windows key; rely on `ctrl-`/`secondary-`).
- gpui.rs website "Migration Guide"/"Release Notes" content beyond what was fetched (`migrations.md` was empty for "Unreleased"; per-fragment notes not reviewed).

**Practical recommendation for zWork**
- Start with **`gpui-kit = "1.0.0"`** (Option B) as the single UI dependency: it gives gpui 0.3.0 + the component library you need for inputs, dialogs, tables, toasts, theming and the window title bar, and it is the path that compiled and ran end-to-end here. Drop to plain `gpui` + `gpui_platform` only if dependency size/build time becomes a problem.
- Entry: `gpui_kit::application().with_assets(assets::Assets).run(|cx| { init(cx); open_window(WindowOptions { ..TitleBar::window_options() }, cx, |window, cx| cx.new(|cx| App::new(window, cx))).detach_and_log_err(cx); cx.activate(true); })`.
- Text input: `InputState` + `Input` (and `TextareaState`/`EditorState` for multiline/code), subscribe to `InputEvent::Change`/`PressEnter` via `cx.subscribe`, keep the `Subscription` in a field.
- Keybindings: `ctrl-…` or `KeyBinding::load("secondary-…", …, cx)`; never `KeyBinding::new("secondary-…")`.
- Background work/HTTP: own tokio runtime + channel bridge into `cx.spawn`; `.timer().await` for UI timers; never block the UI thread.
- Assets: `gpui_kit::assets::Assets` for icons; wrap/extend your own `AssetSource` for extra SVGs/images (embedded via `include_bytes!`/`rust-embed` or loaded from disk in dev).
- Add `[profile.dev.package."*"] opt-level = 1..2, debug = 0` (or `"line-tables-only"`) and expect 1.7–2.4 GB of `target/` and multi-minute cold builds; keep Rust ≥ 1.100 and VS Build Tools + Windows SDK (with `fxc.exe`) on every dev/CI machine.

---

## Appendix A — Probe projects on disk (reproducible)

| File | Purpose |
| --- | --- |
| `.gpui-probe/Cargo.toml` | `gpui = "0.3"`, `gpui_platform = "0.3"`, `edition = "2021"`, `[profile.dev] opt-level = 0, debug = 0` |
| `.gpui-probe/examples/minimal.rs` | Official Quick Start counter (full source in §4.2) — ✅ check/build/ran |
| `.gpui-probe/examples/tour.rs` | ~500-line API tour: embedded `AssetSource`, `Counter` view with emit/subscribe, `Badge` (`RenderOnce` + derive `IntoElement`), tooltip `AnyView`, ticker + background job + secondary window, clipboard, system notification, `open_url`, window min/zoom/retitle/close, `svg()`, `img()` (asset + `Arc<Image>`), `StyledText::with_highlights`, `overflow_y_scroll().track_scroll`, `uniform_list`, menus, actions, `KeyBinding::new`/`load`, `window.prompt`, `PathPromptOptions` — ✅ compiled, ✅ ran (window title `GPUI 0.3 Tour`) |
| `.gpui-probe/assets/{arrow_circle.svg,app-icon.png}` | Copied from `gpui-0.3.0/examples/image/` for the tour |
| `.gpui-probe/refdocs/` | Downloaded official docs markdown + `gpui-kit-1.0.0` crate source |
| `.gpui-probe-kit/Cargo.toml` | `gpui-kit = "1.0.0"`, `edition = "2024"` |
| `.gpui-probe-kit/examples/kit_min.rs` | `Label`, `Button`, `Input`/`InputState`/`InputEvent` + `set_value` (full source in §9.2) — ✅ check/build/ran |
| `.gpui-probe-kit/examples/kit_widgets.rs` | `TitleBar`, `Theme::change`, `Checkbox`, `Switch`, `Tooltip`, `open_dialog`, `push_notification` (full source in §12.4) — ✅ `cargo check` |

Reproduce from scratch:

```powershell
cd C:\Users\wired\Desktop\zwork-rust-prt\.gpui-probe
cargo check --example minimal      # ~3m20s cold
cargo build --example minimal      # ~3m55s cold; then run .\target\debug\examples\minimal.exe
cargo check --example tour         # incremental

cd ..\.gpui-probe-kit
cargo check --example kit_min      # ~3m58s cold
cargo build --example kit_min      # +~3m15s; then run .\target\debug\examples\kit_min.exe
cargo check --example kit_widgets  # incremental ~2s
```

Both directories can be deleted after the team has copied what it needs (they are scratch, outside `zwork-rs`).

## Appendix B — Source index (quick lookup)

`C:\Users\wired\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\`

| Topic | File : lines |
| --- | --- |
| `application()`, `headless()` | `gpui_platform-0.3.0/src/gpui_platform.rs` : 16-82 |
| `Application` builder/run, `QuitMode` | `gpui-0.3.0/src/app.rs` : 216-406, 531-539 |
| `App::quit/activate/open_url/notifications/clipboard` | `gpui-0.3.0/src/app.rs` : 1456, 1830, 2088-2260 |
| `App::open_window` | `gpui-0.3.0/src/app.rs` : 1768-1776 |
| `App::spawn`, `spawn_with_priority`, `defer` | `gpui-0.3.0/src/app.rs` : 2711-2750 |
| `App::bind_keys`, `on_action`, `set_menus`, `on_window_closed` | `gpui-0.3.0/src/app.rs` : 2995-3200 |
| `Context::subscribe/observe/notify/spawn/listener/emit/on_focus` | `gpui-0.3.0/src/app/context.rs` : 63-130, 216-310, 519-600, 709-760 |
| `AsyncApp`/`AsyncWindowContext` | `gpui-0.3.0/src/app/async_context.rs` |
| `BackgroundExecutor`/`ForegroundExecutor`/`TaskExt` | `gpui-0.3.0/src/executor.rs` : 1-80+ |
| `Entity`/`WeakEntity` | `gpui-0.3.0/src/app/entity_map.rs` : 515-620, 847-925 |
| `WindowOptions`, `TitlebarOptions`, `WindowKind`, `WindowBounds`, `WindowBackgroundAppearance` | `gpui-0.3.0/src/platform.rs` : 2829-3148 |
| `SystemNotification*` | `gpui-0.3.0/src/platform.rs` : 722-756 |
| `Keystroke` parsing (`secondary`, `cmd`) | `gpui-0.3.0/src/platform/keystroke.rs` : 125-200 |
| `KeyBinding::new` / `load` | `gpui-0.3.0/src/keymap/binding.rs` : 35, 51 |
| `Window` controls, `prompt`, `handle_input`, `use_state` | `gpui-0.3.0/src/window.rs` : 3039, 3683, 3737, 5147-5173, 6380, 7660-7715, 7905 |
| `Styled` + macro-generated helpers | `gpui-0.3.0/src/styled.rs` : 22+, `gpui-macros-0.3.0/src/styles.rs` |
| `HighlightStyle`, `TextStyle` | `gpui-0.3.0/src/style.rs` : 438, 580 |
| `StyledText` | `gpui-0.3.0/src/text.rs` : 367-510 |
| `text!` macro, `Text` element | `gpui-0.3.0/src/elements/text.rs` : 160-200 |
| `InteractiveElement` / `StatefulInteractiveElement` | `gpui-0.3.0/src/elements/div.rs` : 614, 698, 721, 791, 865, 1296, 1341-1356, 1352, 1472, 1549, 1595-1607 |
| `AssetSource` | `gpui-0.3.0/src/assets.rs` : 10-16 |
| `img`, `ImageSource`, `Resource` | `gpui-0.3.0/src/elements/img.rs` : 60-115, 212; `src/asset_cache.rs` : 79 |
| `svg()` / `Svg` builder | `gpui-0.3.0/src/elements/svg.rs` : 49-75 |
| `Image::from_bytes` etc. | `gpui-0.3.0/src/platform.rs` : 3584-3720 |
| Input example (`EntityInputHandler`, `TextElement`) | `gpui-0.3.0/examples/input.rs` : 19-37, 288-461, 463-637, 639-675, 757-771 |
| `View` trait editor example | `gpui-0.3.0/examples/view_example/example_editor.rs` : 22-541; `example_input.rs` |
| Official quick start | `gpui.rs/docs/get-started` (= `docs/src/quick-start.md`) |
| D3D11 shader build | `gpui_renderer_d3d11-0.3.0/build.rs` |
| Windows toasts | `gpui_platform_windows-0.3.0/src/system_notifications.rs` |
| gpui-component `init` / modules / icons | `gpui-component-1.0.0/src/lib.rs` : 30-150 |
| `InputState` type + `InputEvent` + `new`/`value`/`set_value` | `gpui-base-1.0.0/src/input/input/mod.rs` : 10; `base/state.rs` : 147, 1413, 1796, 15823 |
| `TitleBar` / `WindowExt` | `gpui-component-1.0.0/src/title_bar.rs`, `src/window_ext.rs` |
| `Theme` / `ActiveTheme` / `ThemeMode` | `gpui-component-1.0.0/src/theme/mod.rs` : 36-60, 162, 419, 846 |
| GPUI Kit facade, `open_window`, `init` | `gpui-kit-1.0.0/src/lib.rs` : 103-240 |

*End of guide.*

