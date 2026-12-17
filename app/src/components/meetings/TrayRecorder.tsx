import { useEffect } from "react";
import { IS_WEB } from "../../lib/api";
import { IS_TAURI } from "../../lib/platform";
import { recorderState, startRecording, stopRecording, useRecorder, type RecorderState } from "../../lib/meetingRecorder";
import { useApp } from "../../lib/store";

/** What the tray's meeting item does right now; nothing while a recording is starting or stopping. */
export function trayMeetingAction(phase: RecorderState["phase"]): "start" | "stop" | null {
  if (phase === "idle") return "start";
  if (phase === "recording") return "stop";
  return null;
}

/**
 * "Record a meeting" in the tray menu. The app brings its window up, and this
 * starts the recording on Meetings, or stops a running one so its notes get
 * written. The item's label follows the recorder.
 */
export function TrayRecorder() {
  const { phase } = useRecorder();

  useEffect(() => {
    if (!IS_TAURI || IS_WEB) return;
    let off: (() => void) | undefined;
    let gone = false;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen("tray-meeting", () => {
          const action = trayMeetingAction(recorderState().phase);
          useApp.getState().setView("meetings");
          if (action === "start") void startRecording();
          else if (action === "stop") void stopRecording();
        }),
      )
      .then((unlisten) => (gone ? unlisten() : (off = unlisten)))
      .catch(() => {});
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  useEffect(() => {
    if (!IS_TAURI || IS_WEB) return;
    void import("@tauri-apps/api/core")
      .then(({ invoke }) => invoke("set_tray_recording", { recording: phase !== "idle" }))
      .catch(() => {});
  }, [phase]);

  return null;
}
