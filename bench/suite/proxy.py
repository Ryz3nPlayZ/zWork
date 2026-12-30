#!/usr/bin/env python3
"""Local proxy every harness talks to, so all of them are measured the same way.

Speaks OpenAI (/v1/chat/completions) and Anthropic (/v1/messages), forwards to one
OpenAI-compatible upstream, and appends one JSON line per model call to $SUITE_LOG.
"""
import json, os, sys, time, urllib.error, urllib.request, uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

UPSTREAM = os.environ["SUITE_BASE_URL"].rstrip("/") + "/chat/completions"
KEY, LOG = os.environ.get("SUITE_API_KEY", "none"), os.environ["SUITE_LOG"]
seen: list[str] = []  # earlier prompts, to see how much of each new one a cache could reuse


def text_of(content) -> str:
    if isinstance(content, str):
        return content
    return "\n".join(b.get("text", "") for b in content or [] if b.get("type") == "text")


def from_anthropic(r: dict) -> dict:
    msgs = [{"role": "system", "content": text_of(r["system"])}] if r.get("system") else []
    for m in r["messages"]:
        blocks = m["content"]
        if isinstance(blocks, str):
            blocks = [{"type": "text", "text": blocks}]
        msgs += [{"role": "tool", "tool_call_id": b["tool_use_id"], "content": text_of(b.get("content"))}
                 for b in blocks if b["type"] == "tool_result"]
        calls = [{"id": b["id"], "type": "function",
                  "function": {"name": b["name"], "arguments": json.dumps(b["input"])}}
                 for b in blocks if b["type"] == "tool_use"]
        if text_of(blocks) or calls:
            msgs.append({"role": m["role"], "content": text_of(blocks), **({"tool_calls": calls} if calls else {})})
    out = {"model": r["model"], "messages": msgs, "max_tokens": r.get("max_tokens")}
    tools = [{"type": "function", "function": {"name": t["name"], "description": t.get("description", ""),
                                               "parameters": t["input_schema"]}}
             for t in r.get("tools", []) if "input_schema" in t]  # server-side tools don't exist upstream
    return {**out, "tools": tools} if tools else out


def shared_prefix(a: str, b: str) -> int:
    lo, hi = 0, min(len(a), len(b))
    while lo < hi:
        mid = (lo + hi + 1) // 2
        lo, hi = (mid, hi) if a[:mid] == b[:mid] else (lo, mid - 1)
    return lo


def ask(req: dict) -> dict:
    """One upstream call, logged. Returns the raw OpenAI response."""
    prompt = json.dumps([req.get("tools"), req["messages"]])
    reusable = max((shared_prefix(p, prompt) for p in seen), default=0) / len(prompt)
    seen.append(prompt)
    body = {k: v for k, v in req.items() if k != "stream_options"} | {"stream": False}
    row = {"start": time.time(), "reusable": round(reusable, 4), "messages": len(req["messages"]),
           "tools_offered": len(req.get("tools") or [])}
    try:
        http = urllib.request.Request(UPSTREAM, json.dumps(body).encode(),
                                      {"Content-Type": "application/json", "Authorization": f"Bearer {KEY}"})
        reply = json.load(urllib.request.urlopen(http, timeout=600))
        msg = reply["choices"][0]["message"]
        row |= {"usage": reply.get("usage") or {}, "calls": [c["function"]["name"] for c in msg.get("tool_calls") or []]}
        return reply
    except urllib.error.HTTPError as e:
        row["error"] = f"{e.code}: {e.read()[:300].decode('utf-8', 'replace')}"
        raise
    finally:
        row["end"] = time.time()
        with open(LOG, "a") as f:
            f.write(json.dumps(row) + "\n")


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def send_json(self, status: int, obj: dict):
        data = json.dumps(obj).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def event(self, obj, name=None):
        self.wfile.write(((f"event: {name}\n" if name else "") + f"data: {json.dumps(obj)}\n\n").encode())

    def start_stream(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

    def do_GET(self):
        self.send_json(200, {"object": "list", "data": []})

    def do_POST(self):
        path, req = self.path.split("?")[0], json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        anthropic = path.endswith("/messages")
        if not anthropic and not path.endswith("/chat/completions"):
            return self.send_json(404, {"error": {"message": "not found"}})
        try:
            reply = ask(from_anthropic(req) if anthropic else req)
        except (OSError, KeyError, ValueError) as e:
            return self.send_json(getattr(e, "code", 502), {"type": "error", "error": {"type": "api_error", "message": str(e)}})
        (self.anthropic if anthropic else self.openai)(req, reply)

    def openai(self, req: dict, reply: dict):
        if not req.get("stream"):
            return self.send_json(200, reply)
        choice, base = reply["choices"][0], {**reply, "object": "chat.completion.chunk"}
        base.pop("usage", None)
        delta = dict(choice["message"])
        if delta.get("tool_calls"):
            delta["tool_calls"] = [{**c, "index": i} for i, c in enumerate(delta["tool_calls"])]
        self.start_stream()
        self.event({**base, "choices": [{"index": 0, "delta": delta, "finish_reason": None}]})
        self.event({**base, "choices": [{"index": 0, "delta": {}, "finish_reason": choice["finish_reason"]}]})
        self.event({**base, "choices": [], "usage": reply.get("usage")})
        self.wfile.write(b"data: [DONE]\n\n")

    def anthropic(self, req: dict, reply: dict):
        msg, use = reply["choices"][0]["message"], reply.get("usage") or {}
        blocks = [{"type": "text", "text": msg["content"]}] if msg.get("content") else []
        blocks += [{"type": "tool_use", "id": "toolu_" + uuid.uuid4().hex[:20], "name": c["function"]["name"],
                    "input": json.loads(c["function"]["arguments"] or "{}")} for c in msg.get("tool_calls") or []]
        stop = "tool_use" if msg.get("tool_calls") else "end_turn"
        usage = {"input_tokens": use.get("prompt_tokens", 0), "output_tokens": use.get("completion_tokens", 0)}
        out = {"id": "msg_" + uuid.uuid4().hex[:20], "type": "message", "role": "assistant", "model": req["model"],
               "content": blocks, "stop_reason": stop, "stop_sequence": None, "usage": usage}
        if not req.get("stream"):
            return self.send_json(200, out)
        self.start_stream()
        ev = lambda t, **k: self.event({"type": t, **k}, t)
        ev("message_start", message={**out, "content": [], "stop_reason": None})
        for i, b in enumerate(blocks):
            tool = b["type"] == "tool_use"
            ev("content_block_start", index=i, content_block={**b, "input": {}} if tool else {"type": "text", "text": ""})
            ev("content_block_delta", index=i, delta={"type": "input_json_delta", "partial_json": json.dumps(b["input"])}
               if tool else {"type": "text_delta", "text": b["text"]})
            ev("content_block_stop", index=i)
        ev("message_delta", delta={"stop_reason": stop, "stop_sequence": None}, usage=usage)
        ev("message_stop")


if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
