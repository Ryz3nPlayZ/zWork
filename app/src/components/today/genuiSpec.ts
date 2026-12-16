// A small reader for widget specs written in OpenUI Lang (openui.com, MIT):
// one `name = value` statement per line, components called with positional
// arguments, names usable before they're defined, and the page rendered from
// `root`. The model writes this instead of HTML when a widget is numbers, a
// list or a chart, and Home draws it with zWork's own components.
//
// shortcut: only the static subset (literals, lists, objects, calls,
// references, @ToAssistant / @OpenUrl). No expressions, $state, Query or
// @Each; upgrade to @openuidev/lang-core if widgets need live data in-spec.

export type Value = string | number | boolean | null | Value[] | { [k: string]: Value } | Call | Ref;
// "$" keys can't come from the model (it drops "$" from object keys), so they can't be faked.
export interface Call {
  $call: string;
  args: Value[];
}
interface Ref {
  $ref: string;
}

type Tok = { t: "id" | "comp" | "at" | "str" | "num" | "p"; v: string };

function lex(src: string): Tok[] {
  const out: Tok[] = [];
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    if (c === "/" && src[i + 1] === "/") {
      while (i < src.length && src[i] !== "\n") i++;
    } else if (c === "\n") {
      out.push({ t: "p", v: "\n" });
      i++;
    } else if (c === '"' || c === "'") {
      let s = "";
      i++;
      while (i < src.length && src[i] !== c) {
        if (src[i] === "\\" && i + 1 < src.length) {
          const n = src[++i];
          s += n === "n" ? "\n" : n === "t" ? "\t" : n;
        } else s += src[i];
        i++;
      }
      i++; // closing quote, or past the end of a half-streamed string
      out.push({ t: "str", v: s });
    } else if (/[0-9]/.test(c) || (c === "-" && /[0-9]/.test(src[i + 1] ?? ""))) {
      const m = /^-?[0-9]+(\.[0-9]+)?([eE][+-]?[0-9]+)?/.exec(src.slice(i))!;
      out.push({ t: "num", v: m[0] });
      i += m[0].length;
    } else if (/[A-Za-z_@$]/.test(c)) {
      const m = /^[@$]?[A-Za-z_][A-Za-z0-9_]*/.exec(src.slice(i));
      if (!m) {
        i++;
        continue;
      }
      out.push({ t: c === "@" ? "at" : /[A-Z]/.test(c) ? "comp" : "id", v: m[0] });
      i += m[0].length;
    } else if ("=()[]{}:,".includes(c)) {
      out.push({ t: "p", v: c });
      i++;
    } else i++; // anything else is skipped, so lexing never fails
  }
  return out;
}

/** Reads statements; an open bracket at the end (mid-stream) is closed for you. */
export function parse(text: string): Map<string, Value> {
  // The program may come inside a markdown fence.
  const fence = /```[a-z-]*\s*\n?([\s\S]*?)(```|$)/.exec(text);
  const toks = lex(fence ? fence[1] : text);
  const stmts = new Map<string, Value>();
  let i = 0;
  const peek = () => toks[i];
  const skipNl = () => {
    while (peek()?.v === "\n" && peek().t === "p") i++;
  };

  function value(): Value {
    skipNl();
    const k = toks[i++];
    if (!k) return null;
    if (k.t === "str") return k.v;
    if (k.t === "num") return Number(k.v);
    if (k.t === "p" && k.v === "[") return list("]") as Value[];
    if (k.t === "p" && k.v === "{") return object();
    if ((k.t === "comp" || k.t === "at") && peek()?.v === "(") {
      i++;
      return { $call: k.v, args: list(")") };
    }
    if (k.t === "id" || k.t === "comp") {
      if (k.v === "true" || k.v === "false") return k.v === "true";
      if (k.v === "null") return null;
      return { $ref: k.v };
    }
    return null;
  }

  function list(close: string): Value[] {
    const out: Value[] = [];
    for (;;) {
      skipNl();
      const k = peek();
      if (!k) return out;
      if (k.t === "p" && k.v === close) {
        i++;
        return out;
      }
      if (k.t === "p" && k.v === ",") {
        i++;
        continue;
      }
      if (k.t === "p" && (k.v === ")" || k.v === "]" || k.v === "}")) {
        i++; // a stray closer: drop it
        continue;
      }
      out.push(value());
    }
  }

  function object(): Value {
    const out: Record<string, Value> = {};
    for (;;) {
      skipNl();
      const k = toks[i++];
      if (!k || (k.t === "p" && k.v === "}")) return out;
      if (k.t === "p") continue;
      if (peek()?.v === ":") i++;
      out[k.v.replace(/^\$/, "")] = value();
    }
  }

  while (i < toks.length) {
    skipNl();
    const name = toks[i];
    if (name && (name.t === "id" || name.t === "comp") && toks[i + 1]?.v === "=") {
      i += 2;
      stmts.set(name.v, value()); // a later statement with the same name wins
    }
    // Skip whatever is left of the line.
    while (i < toks.length && !(toks[i].t === "p" && toks[i].v === "\n")) i++;
  }
  return stmts;
}

/** Follows references from `root` (or the first component statement), with no cycles. */
export function resolve(stmts: Map<string, Value>): Value {
  const entry = stmts.has("root") ? "root" : [...stmts.keys()].find((k) => isCall(stmts.get(k)!)) ?? null;
  if (!entry) return null;
  const walk = (v: Value, seen: Set<string>): Value => {
    if (v === null || typeof v !== "object") return v;
    if (Array.isArray(v)) return v.map((x) => walk(x, seen));
    if ("$ref" in v && typeof v.$ref === "string") {
      const r = v.$ref;
      // Not defined yet (still streaming) or circular: render nothing there.
      if (seen.has(r) || !stmts.has(r)) return null;
      return walk(stmts.get(r)!, new Set(seen).add(r));
    }
    if (isCall(v)) return { $call: v.$call, args: v.args.map((x) => walk(x, seen)) };
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, walk(x as Value, seen)]));
  };
  return walk({ $ref: entry }, new Set());
}

export const isCall = (v: Value): v is Call => !!v && typeof v === "object" && !Array.isArray(v) && "$call" in v && Array.isArray((v as Call).args);
