import { describe, expect, it } from "vitest";
import type { ScheduledTask } from "../../lib/api";
import { startOfWeek, weekItems } from "./week";

const task = (over: Partial<ScheduledTask>): ScheduledTask => ({
  id: "t",
  title: "Job",
  prompt: "",
  trigger_type: "time",
  interval_minutes: null,
  daily_time: null,
  daily_weekdays: null,
  enabled: true,
  notify_channel: "inbox",
  model: null,
  created_at: 0,
  updated_at: 0,
  last_run_at: null,
  next_run_at: null,
  last_chat_id: null,
  ...over,
});

// Wednesday 16 Dec 2026, noon, local time.
const now = new Date(2026, 11, 16, 12, 0).getTime();
const week = startOfWeek(new Date(now));

describe("week calendar", () => {
  it("starts on Monday", () => {
    expect(week.getDay()).toBe(1);
    expect(week.getDate()).toBe(14);
  });

  it("places a weekday job on Mon-Fri at its time, earlier ones marked past", () => {
    const days = weekItems([task({ daily_time: "09:00", daily_weekdays: [1, 2, 3, 4, 5] })], [], week, now);
    expect(days.map((d) => d.length)).toEqual([1, 1, 1, 1, 1, 0, 0]);
    const wed = days[2][0];
    expect(wed.kind === "run" && new Date(wed.at).getHours()).toBe(9);
    expect(days.map((d) => d[0]?.past)).toEqual([true, true, true, false, false, undefined, undefined]);
  });

  it("skips runs before the job existed, paused jobs and email jobs", () => {
    const created = new Date(2026, 11, 16, 10, 0).getTime();
    const days = weekItems(
      [
        task({ id: "a", daily_time: "09:00", created_at: created }),
        task({ id: "b", daily_time: "09:00", enabled: false }),
        task({ id: "c", trigger_type: "email" }),
      ],
      [],
      week,
      now,
    );
    expect(days.map((d) => d.length)).toEqual([0, 0, 0, 1, 1, 1, 1]);
  });

  it("shows a frequent interval job once per day and steps a slow one from its next run", () => {
    const frequent = weekItems([task({ interval_minutes: 120 })], [], week, now);
    expect(frequent.every((d) => d.length === 1 && d[0].kind === "repeat")).toBe(true);
    const next = new Date(2026, 11, 16, 18, 0).getTime();
    const slow = weekItems([task({ interval_minutes: 24 * 60 * 2, next_run_at: next })], [], week, now);
    // Every two days from Wed 18:00: Mon, Wed, Fri, Sun.
    expect(slow.map((d) => d.length)).toEqual([1, 0, 1, 0, 1, 0, 1]);
  });

  it("puts saved meetings on their date, all-day ones first", () => {
    const days = weekItems(
      [task({ daily_time: "08:00", daily_weekdays: [4] })],
      [
        { id: "m1", title: "Dentist", date: "2026-12-17", created_at: 0, start_time: "10:00", end_time: "10:30" },
        { id: "m2", title: "Holiday", date: "2026-12-17", created_at: 0, start_time: null, end_time: null },
        { id: "m3", title: "Next week", date: "2026-12-21", created_at: 0, start_time: null, end_time: null },
      ],
      week,
      now,
    );
    expect(days[3].map((x) => x.key)).toEqual(["ev-m2", expect.stringMatching(/^t-/), "ev-m1"]);
    expect(days.flat()).toHaveLength(3);
  });
});
