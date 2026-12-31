import { describe, expect, it } from "vitest";
import type { ProvidersResponse } from "./api";
import { modelForChat, pickAvailableModel } from "./chatModel";

const providers = {
  default_model: "zwork-auto",
  models: [
    { id: "zwork-auto", configured: true },
    { id: "zwork-apex", configured: true },
    { id: "mine", configured: true },
    { id: "gone", configured: false },
  ],
} as ProvidersResponse;

describe("the model a chat goes on with", () => {
  it("is its own, not the one new chats use", () => {
    expect(modelForChat("mine", "zwork-auto", providers, "free")).toBe("mine");
    expect(modelForChat("zwork-auto", "mine", providers, "pro")).toBe("zwork-auto");
  });
  it("is the one for new chats when its own can't be used any more", () => {
    expect(modelForChat("gone", "mine", providers, "pro")).toBe("mine");
    expect(modelForChat("deleted", "", providers, "pro")).toBe("zwork-auto");
    expect(modelForChat("", "mine", providers)).toBe("mine");
  });
  it("never needs a bigger plan than the person has", () => {
    expect(modelForChat("zwork-apex", "", providers, "free")).toBe("zwork-auto");
    expect(modelForChat("zwork-apex", "", providers, "pro")).toBe("zwork-apex");
    expect(modelForChat("zwork-apex", "", providers, undefined), "the account hasn't loaded yet").toBe("zwork-apex");
  });
  it("waits for the list of models before giving up on one", () => {
    expect(modelForChat("mine", "", null)).toBe("mine");
    expect(pickAvailableModel(null, "mine")).toBe("mine");
    expect(pickAvailableModel(providers, "gone")).toBe("zwork-auto");
  });
});
