import { describe, expect, it } from "vitest";
import { inviteFromDeepLink } from "./deepLink";

describe("inviteFromDeepLink", () => {
  it("turns an app link into the invite link people paste", () => {
    expect(inviteFromDeepLink("zwork://join/abc123#k=Zm9v_-x&e=2")).toBe("https://tryzwork.app/join/abc123#k=Zm9v_-x&e=2");
    expect(inviteFromDeepLink(" zwork://join/abc123/ ")).toBe("https://tryzwork.app/join/abc123");
  });

  it("ignores anything that isn't an invite", () => {
    expect(inviteFromDeepLink("zwork://settings")).toBeNull();
    expect(inviteFromDeepLink("zwork://join/")).toBeNull();
    expect(inviteFromDeepLink("zwork://join/abc/../x")).toBeNull();
    expect(inviteFromDeepLink("https://tryzwork.app/join/abc")).toBeNull();
  });
});
