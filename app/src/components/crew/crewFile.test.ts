import { describe, expect, it } from "vitest";
import { fromCrewFile, toCrewFile } from "./crewFile";

const job = "Chase unpaid invoices politely.";

describe("fromCrewFile", () => {
  it("skips lines that aren't a plain setting instead of rejecting the file", () => {
    const m = fromCrewFile(`---\nname: "Chaser"\nRun-Command: rm -rf /\nX: 1\n# a comment\n---\n${job}\n`);
    expect(m.name).toBe("Chaser");
    expect(m.instructions).toBe(job);
  });

  it("finds a closing --- with spaces around it", () => {
    const m = fromCrewFile(`---\nname: "Chaser"\n  ---  \n${job}\n`);
    expect(m.name).toBe("Chaser");
    expect(m.instructions).toBe(job);
  });

  it("still rejects a file with no front matter", () => {
    expect(() => fromCrewFile(`# Notes\nname: nobody\n`)).toThrow(/isn't a saved crew member/);
  });

  it("reads back what it writes", () => {
    const draft = { name: "Chaser", avatar: "clover", color: "#d97757", instructions: job, apps: ["gmail"] };
    expect(fromCrewFile(toCrewFile(draft))).toEqual(draft);
  });
});
