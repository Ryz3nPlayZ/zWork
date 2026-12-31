// Starts what the end-to-end tests run against: the fake model and the real
// zWork backend (sidecar), in a throwaway home folder. Playwright launches this
// as a web server (see playwright.config.ts) and stops it when the run ends.
//
//   node e2e/engine.mjs
//
// Env:
//   E2E_BACKEND_PORT   backend port (default 8799; never 8787, the real app's)
//   ZWORK_BACKEND_BIN  backend binary (default ../sidecar-rust/target/debug/rwork-backend)
//   E2E_TOKEN          sidecar token shared with vite (default "e2e")
//   E2E_CLOUD_PORT     fake zWork Cloud Connected apps (default backend port + 2)
//   E2E_FRESH          start like a new install: no models set up, no default model
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { startFakeCloud } from "./fake-cloud.mjs";
import { startFakeModel } from "./fake-model.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const port = Number(process.env.E2E_BACKEND_PORT || 8799);
const token = process.env.E2E_TOKEN || "e2e";
const exe = process.platform === "win32" ? ".exe" : "";
const bin = resolve(process.env.ZWORK_BACKEND_BIN || join(here, "../../sidecar-rust/target/debug/rwork-backend" + exe));

if (!existsSync(bin)) {
  console.error(
    `zWork backend not found at ${bin}.\n` +
      "Build it first: cargo build --manifest-path sidecar-rust/Cargo.toml --bin rwork-backend\n" +
      "or point ZWORK_BACKEND_BIN at a built rwork-backend.",
  );
  process.exit(1);
}

const model = await startFakeModel(0);
const modelUrl = `http://127.0.0.1:${model.address().port}/v1`;
// Connected apps, for tests that sign in to zWork Cloud with a stand-in token.
const cloudPort = Number(process.env.E2E_CLOUD_PORT || port + 2);
const cloud = startFakeCloud(cloudPort);

// A fresh home per run, so no real chats, keys or settings are touched.
const home = mkdtempSync(join(tmpdir(), "zwork-e2e-"));
// The agent writes relative paths into its working folder. Use the workspace,
// where a Finder launch puts it too: in-app previews only read files there.
const work = join(home, "workspace");
mkdirSync(work, { recursive: true });
writeFileSync(
  join(home, "settings.json"),
  JSON.stringify({
    default_model: process.env.E2E_FRESH ? undefined : "e2e",
    custom_models: process.env.E2E_FRESH ? undefined : [
      { id: "e2e", name: "E2E model", shape: "openai", credential: "ollama", model_id: "e2e-model", base_url_override: modelUrl },
      // The hosted lineup, as the app expects it. Without these the app
      // "migrates" settings on start and switches to the cloud router
      // (store.ts needsManagedRouterMigration). If that lineup changes, update it here.
      ...[
        ["zwork-auto", "zWork"],
        ["zwork-free", "zWork free"],
        ["zwork-apex", "Apex"],
      ].map(([id, name]) => ({ id, name, shape: "openai", credential: "zwork_router", model_id: id, base_url_override: modelUrl })),
    ],
    provider_config: { zwork_router: { base_url: modelUrl } },
    use_claude_code_config: false,
    telemetry_enabled: false,
  }),
);

const backend = spawn(bin, [], {
  cwd: work,
  stdio: ["ignore", "inherit", "inherit"],
  env: {
    ...process.env,
    // The stand-in OpenCode (fake-opencode.mjs), ahead of a real one.
    PATH: join(here, "fixtures/bin") + delimiter + process.env.PATH,
    // An AI service that goes quiet is given up on after seconds, not minutes (debug builds only).
    ZWORK_TEST_STALL_MINUTE_MS: "300",
    ZWORK_HOME: home,
    ZWORK_PORT: String(port),
    ZWORK_HOST: "127.0.0.1",
    ZWORK_SIDECAR_TOKEN: token,
    ZWORK_DISABLE_MODELS_FETCH: "1",
    // Meetings: skip the 190 MB speech model; any recorded sound "says" this.
    ZWORK_FAKE_TRANSCRIPT: "We agreed to move the launch to Friday. Sam will send the deck by Wednesday.",
    // Skip the first-launch download of Python and Node (hundreds of MB).
    ZWORK_NO_RUNTIME: "1",
    // Small hourly cap on group chat replies so the cap message is testable.
    ZWORK_GROUP_REPLIES_PER_HOUR: "6",
    ZWORK_CLOUD_API_BASE: `http://127.0.0.1:${cloudPort}/api/composio`,
    // Group chats with people go to the fake relay (fake-rooms.mjs) unless a run points them elsewhere.
    ZWORK_ROOMS_API_BASE: process.env.ZWORK_ROOMS_API_BASE || `http://127.0.0.1:${cloudPort}/api`,
  },
});
console.log(`e2e engine: backend on ${port}, fake model at ${modelUrl}, home ${home}`);

let stopping = false;
function stop(code = 0) {
  if (stopping) return;
  stopping = true;
  backend.kill();
  model.close();
  cloud.close();
  try {
    rmSync(home, { recursive: true, force: true });
  } catch {}
  process.exit(code);
}
backend.on("exit", (code) => {
  if (!stopping) {
    console.error(`zWork backend exited early (code ${code}).`);
    stop(1);
  }
});
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(sig, () => stop(0));
