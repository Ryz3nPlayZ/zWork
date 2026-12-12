// The packaged app's CSP must let PostHog through, or analytics silently
// stops once the release has a token.
import { describe, expect, it } from "vitest";
import conf from "../../src-tauri/tauri.conf.json";
import { posthogOptions } from "./posthog";

const csp: string = conf.app.security.csp;
const sources = (directive: string) =>
  csp.split(";").map((d) => d.trim().split(/\s+/)).find(([name]) => name === directive)?.slice(1) ?? [];

describe("PostHog in the app CSP", () => {
  const api = new URL(posthogOptions.api_host);
  // posthog-js loads its extensions and remote config from the region's assets host.
  const assets = `https://${api.hostname.replace(/^(\w+)\.i\./, "$1-assets.i.")}`;

  it("allows the API host it sends events to", () => {
    expect(sources("connect-src")).toContain(api.origin);
  });

  it("allows scripts from the assets host and nowhere else on posthog.com", () => {
    expect(assets).toBe("https://us-assets.i.posthog.com");
    const script = sources("script-src");
    expect(script).toContain(assets);
    expect(script.filter((s) => s.includes("posthog"))).toEqual([assets]);
  });
});
