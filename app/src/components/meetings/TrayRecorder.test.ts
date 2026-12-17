import { describe, expect, it } from "vitest";
import { trayMeetingAction } from "./TrayRecorder";

describe("the tray's meeting item", () => {
  it("starts a recording when none is running and stops a running one", () => {
    expect(trayMeetingAction("idle")).toBe("start");
    expect(trayMeetingAction("recording")).toBe("stop");
  });

  it("does nothing while a recording is starting or stopping, so a second click can't start two", () => {
    expect(trayMeetingAction("starting")).toBeNull();
    expect(trayMeetingAction("stopping")).toBeNull();
  });
});
