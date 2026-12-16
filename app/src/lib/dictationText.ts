// Tidying what the speech model writes down. Adapted from Hex (MIT,
// github.com/kitlangton/Hex and github.com/anomalyco/hex): its word
// remappings, its clean-up after removing words, and its English filler list.

/** One "heard -> meant" pair from Settings › Dictation › Word fixes. */
export interface WordFix {
  heard: string;
  meant: string;
}

export const WORD_FIXES_KEY = "zwork.dictation.fixes";

/** One fix per line, "heard -> meant" (or →). Other lines are ignored. */
export function parseWordFixes(text: string): WordFix[] {
  return text.split("\n").flatMap((line) => {
    const m = line.match(/^(.+?)\s*(?:->|→)\s*(.*)$/);
    const heard = m?.[1].trim();
    return heard ? [{ heard, meant: m![2].trim() }] : [];
  });
}

export function savedWordFixes(): WordFix[] {
  try {
    return parseWordFixes(window.localStorage.getItem(WORD_FIXES_KEY) ?? "");
  } catch {
    return [];
  }
}

const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
// \n and \t in a fix's "meant" side, as in Hex, so a spoken word can become a line break.
const unescape = (s: string) =>
  s.replace(/\\(\\|n|t)/g, (_, c) => (c === "n" ? "\n" : c === "t" ? "\t" : "\\"));

/** Whole-word, case-insensitive replacement of each "heard" with its "meant". */
export function applyWordFixes(text: string, fixes: WordFix[]): string {
  let out = text;
  for (const { heard, meant } of fixes) {
    const re = new RegExp(`(?<![\\p{L}\\p{N}_])${escapeRe(heard)}(?![\\p{L}\\p{N}_])`, "giu");
    const to = unescape(meant);
    out = out.replace(re, () => to);
  }
  return out;
}

// The hesitations a model writes down verbatim. Whole words only, lowercase or
// with a capital first letter, so "umbrella", "uh-huh" and "ER" stay. A comma
// or ellipsis after one goes with it.
const FILLER = /(?<![\p{L}\p{N}'’-])([Uu]mm?|[Uu]hh?|[Ee]rm?|[Aa]h)(?![\p{L}\p{N}'’-])[,…]*[ \t]*/gu;
const CAPITAL = "\u0001";

function stripFillers(text: string): string {
  return text
    .replace(FILLER, (word: string) => (word[0] === word[0].toUpperCase() ? CAPITAL : ""))
    .replace(new RegExp(`${CAPITAL}[ \\t]*(\\p{L})`, "gu"), (_, c: string) => c.toUpperCase())
    .replaceAll(CAPITAL, "");
}

/** Hex's clean-up: no doubled spaces or punctuation, no space before punctuation. */
function tidy(text: string): string {
  return text
    .replace(/[ \t]{2,}/g, " ")
    .replace(/[ \t]+([,.!?;:])/g, "$1")
    .replace(/([,.!?;:])[ \t]*\1+/g, "$1")
    .replace(/^[ \t]*[,.!?;:]+[ \t]*/gm, "")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n[ \t]+/g, "\n")
    .trim();
}

/** The model's text, ready for the composer. Fillers only go from English:
 *  "er" and "um" are real words in German and Portuguese. */
export function cleanDictation(text: string, fixes: WordFix[], lang: string): string {
  const english = lang.toLowerCase().startsWith("en");
  return tidy(applyWordFixes(english ? stripFillers(text) : text, fixes));
}
