import { botAvatarTypes } from "bot-avatars";
import type { CrewMember } from "../../lib/api";
import { CREW_COLORS } from "./CrewEditor";

/** What a crew member file gives the editor to start from. Nothing is saved until the user adds it. */
export type CrewDraft = Pick<CrewMember, "name" | "avatar" | "color" | "instructions" | "apps">;

/** Files bigger than this aren't read: a crew member is a name and a page of instructions. */
export const CREW_FILE_MAX = 64 * 1024;
const NAME_MAX = 80;

/** A crew member as a small Markdown file: settings up top, the job below. */
export function toCrewFile(m: CrewDraft): string {
  const line = (k: string, v: string) => `${k}: ${JSON.stringify(v)}`;
  return [
    "---",
    line("name", m.name),
    line("avatar", m.avatar),
    line("color", m.color),
    line("apps", m.apps.join(", ")),
    "---",
    "",
    m.instructions.trim(),
    "",
  ].join("\n");
}

/** A file name from a member's name, e.g. "Chief of Staff" -> "chief-of-staff.md". */
export function crewFileName(name: string): string {
  const slug = name.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-+|-+$/g, "");
  return `${slug || "crew-member"}.md`;
}

const NOT_A_MEMBER = "That file isn't a saved crew member. Use a file made with \"Save as file\" in zWork.";

/**
 * Reads a crew member file, treating it as untrusted: settings are plain text
 * values only, unknown settings are ignored, and the avatar and color must be
 * ones zWork has. Throws a message for the user when the file doesn't fit.
 */
export function fromCrewFile(text: string): CrewDraft {
  if (new Blob([text]).size > CREW_FILE_MAX) throw new Error("That file is too big to be a crew member.");
  const lines = text.replace(/^﻿/, "").replace(/\r\n?/g, "\n").split("\n");
  if (lines[0]?.trim() !== "---") throw new Error(NOT_A_MEMBER);
  const end = lines.findIndex((l, i) => i > 0 && l.trim() === "---");
  if (end < 0) throw new Error(NOT_A_MEMBER);

  const fields: Record<string, string> = {};
  for (const raw of lines.slice(1, end)) {
    if (!raw.trim()) continue;
    // A line that isn't a plain `key: value` setting is skipped, like an unknown setting.
    const m = /^([a-z]+):[ \t]*(.*)$/.exec(raw);
    if (!m) continue;
    let value = m[2].trim();
    if (value.startsWith('"')) {
      try {
        const parsed: unknown = JSON.parse(value);
        if (typeof parsed !== "string") throw new Error();
        value = parsed;
      } catch {
        throw new Error(NOT_A_MEMBER);
      }
    }
    fields[m[1]] = value;
  }

  const name = (fields.name ?? "").trim().slice(0, NAME_MAX);
  const instructions = lines.slice(end + 1).join("\n").trim();
  if (!name || !instructions) throw new Error(NOT_A_MEMBER);
  const avatar = (botAvatarTypes as readonly string[]).includes(fields.avatar ?? "") ? fields.avatar! : "clover";
  const color = CREW_COLORS.find((c) => c.toLowerCase() === (fields.color ?? "").trim().toLowerCase()) ?? CREW_COLORS[0];
  const apps = [...new Set((fields.apps ?? "").split(",").map((a) => a.trim()).filter((a) => /^[\w.-]{1,64}$/.test(a)))];
  return { name, avatar, color, instructions, apps };
}
