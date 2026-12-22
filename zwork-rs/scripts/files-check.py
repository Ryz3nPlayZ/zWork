#!/usr/bin/env python3
"""Files check: does what is inside an attached file reach the model?

Starts the real backend with a throwaway home folder and a stand-in model, then
attaches a text file, a picture and a PDF the way the app does: in a new chat,
and in a chat whose reply is still running. The stand-in model opens files with
the tools it is offered, like a real one, and this script checks what it got.
A message queued behind a running reply is checked too (the app keeps files in
the message box until the reply ends, so that one carries text only).

    cargo build -p rwork-backend
    python3 scripts/files-check.py            # exit 1 if anything didn't arrive

It never touches port 8787 and no real account or service.
"""
import base64
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent  # zwork-rs/
TOKEN = "files-check"
SEEN = []  # every request the stand-in model got
HOLD = threading.Event()  # a "slow" reply ends when this is set


def text_of(content):
    return content if isinstance(content, str) else " ".join(p.get("text", "") for p in content or [])


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers["content-length"])))
        SEEN.append(req)
        turns = [m for m in req["messages"] if m["role"] != "system"]
        last = text_of(turns[-1]["content"])
        tools = {t["function"]["name"] for t in req.get("tools", [])}
        delta = {"role": "assistant", "content": "Done."}
        if turns[-1]["role"] == "user" and "[Attached file: " in last and tools:
            path = last.split("(path: ", 1)[1].split(", mime:", 1)[0]
            tool = "extract_document" if path.endswith(".pdf") else "read"
            assert tool in tools, f"no {tool} tool offered"
            delta = {"role": "assistant", "tool_calls": [{"index": 0, "id": f"call_{len(SEEN)}", "type": "function",
                     "function": {"name": tool, "arguments": json.dumps({"path": path})}}]}
        elif turns[-1]["role"] == "user" and "take your time" in last and tools:
            HOLD.wait(30)
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        base = {"id": "x", "object": "chat.completion.chunk", "created": 0, "model": req.get("model")}
        for d, end in ((delta, None), ({}, "tool_calls" if "tool_calls" in delta else "stop")):
            self.wfile.write(f"data: {json.dumps({**base, 'choices': [{'index': 0, 'delta': d, 'finish_reason': end}]})}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")


def free_port():
    while True:
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            if s.getsockname()[1] != 8787:
                return s.getsockname()[1]


def png():
    def part(kind, data):
        return len(data).to_bytes(4, "big") + kind + data + zlib.crc32(kind + data).to_bytes(4, "big")
    size = (8).to_bytes(4, "big") * 2 + bytes([8, 2, 0, 0, 0])
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", size) + part(b"IDAT", zlib.compress((b"\0" + b"\x20\x80\xc0" * 8) * 8)) + part(b"IEND", b"")


def pdf(words):
    draw = f"BT /F1 18 Tf 72 720 Td ({words}) Tj ET".encode()
    objects = [b"<</Type/Catalog/Pages 2 0 R>>", b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
               b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
               b"<</Length %d>>stream\n%s\nendstream" % (len(draw), draw), b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"]
    out, at = b"%PDF-1.4\n", []
    for n, body in enumerate(objects, 1):
        at.append(len(out))
        out += b"%d 0 obj%s\nendobj\n" % (n, body)
    table = b"".join(b"%010d 00000 n \n" % i for i in at)
    return out + b"xref\n0 6\n0000000000 65535 f \n" + table + b"trailer<</Size 6/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF" % len(out)


def main():
    backend = ROOT / "target" / "debug" / ("rwork-backend.exe" if sys.platform == "win32" else "rwork-backend")
    if not backend.is_file():
        sys.exit(f"{backend} is missing: cargo build -p rwork-backend")
    model_port, port = free_port(), free_port()
    server = ThreadingHTTPServer(("127.0.0.1", model_port), Model)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()

    def call(path, body=None, timeout=60):
        req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", None if body is None else json.dumps(body).encode(),
                                     {"x-zwork-token": TOKEN, "content-type": "application/json"})
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.read().decode()

    def send(message, chat=None, files=()):
        """One message, read to the end of its reply. Returns the chat's id."""
        out = call("/api/chat/stream", {"message": message, "chat_id": chat, "model": "test", "attachments": list(files)})
        events = [json.loads(line[6:]) for line in out.splitlines() if line.startswith("data: ")]
        errors = [e for e in events if e["type"] == "error"]
        assert not errors, errors
        return chat or next(e["id"] for e in events if e["type"] == "chat")

    def attach(name, mime, data):
        """Uploads like the app (attach.rs): text as text, the rest as a data URL, and only a picture's goes with the message."""
        url = f"data:{mime};base64,{base64.b64encode(data).decode()}"
        item = {"client_id": name, "name": name, "mime": mime, "size": len(data)}
        item |= {"text_content": data.decode()} if mime == "text/plain" else {"data_url": url}
        saved = json.loads(call("/api/uploads", {"files": [item]}))["files"][0]
        image = mime.startswith("image/")
        return {"client_id": name, "name": name, "path": saved["path"], "mime": mime, "kind": "image" if image else "file",
                "size": len(data), **({"data_url": url} if image else {})}

    picture = png()
    files = {"notes.txt": ("text/plain", lambda w: w.encode()), "photo.png": ("image/png", lambda w: picture), "letter.pdf": ("application/pdf", pdf)}

    def arrived(name, words, since):
        messages = [m for r in SEEN[since:] for m in r["messages"]]
        if name == "photo.png":
            urls = [p["image_url"]["url"] for m in messages if isinstance(m["content"], list) for p in m["content"] if p.get("type") == "image_url"]
            return any(base64.b64decode(u.split(",", 1)[1]) == picture for u in urls)
        return any(m["role"] == "tool" and words in text_of(m["content"]) for m in messages)

    problems = []

    def check(ok, what):
        print(("ok      " if ok else "MISSING ") + what)
        if not ok:
            problems.append(what)

    with tempfile.TemporaryDirectory(prefix="zwork-files-", ignore_cleanup_errors=True) as tmp:
        (Path(tmp) / "settings.json").write_text(json.dumps({
            "default_model": "test", "telemetry_enabled": False, "use_claude_code_config": False,
            "custom_models": [{"id": "test", "name": "Test model", "shape": "openai", "credential": "ollama", "model_id": "test",
                               "supports_images": True, "base_url_override": f"http://127.0.0.1:{model_port}/v1"}]}))
        dead = "http://127.0.0.1:9"
        env = {**os.environ, "HOME": tmp, "ZWORK_HOME": tmp, "ZWORK_PORT": str(port), "ZWORK_SIDECAR_TOKEN": TOKEN,
               "ZWORK_NO_RUNTIME": "1", "ZWORK_DISABLE_MODELS_FETCH": "1", "ZWORK_ERROR_REPORTS": "0",
               "HTTP_PROXY": dead, "HTTPS_PROXY": dead, "http_proxy": dead, "https_proxy": dead,
               "NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost"}
        with (Path(tmp) / "log").open("wb") as log:
            proc = subprocess.Popen([str(backend)], env=env, cwd=tmp, stdout=log, stderr=log)
        try:
            for _ in range(120):
                try:
                    call("/api/health", timeout=2)
                    break
                except OSError:
                    time.sleep(0.25)
            for name, (mime, make) in files.items():
                words = f"Meet at the {name.split('.')[0]} harbour"
                since = len(SEEN)
                send(f"What does {name} say?", files=[attach(name, mime, make(words))])
                check(arrived(name, words, since), f"{name} in a new chat")

            for name, (mime, make) in files.items():
                words = f"Bring the {name.split('.')[0]} ladder"
                HOLD.clear()
                chat = send("hello")
                since = len(SEEN)
                slow = threading.Thread(target=send, args=("take your time", chat))
                slow.start()
                while not any("take your time" in text_of(r["messages"][-1]["content"]) for r in SEEN[since:]):
                    time.sleep(0.1)
                threading.Timer(1, HOLD.set).start()
                send(f"And what does {name} say?", chat, [attach(name, mime, make(words))])
                slow.join()
                check(arrived(name, words, since), f"{name} while a reply is running")

            HOLD.clear()
            chat = send("hello")
            slow = threading.Thread(target=send, args=("take your time", chat))
            since = len(SEEN)
            slow.start()
            while not any("take your time" in text_of(r["messages"][-1]["content"]) for r in SEEN[since:]):
                time.sleep(0.1)
            queued = json.loads(call(f"/api/chats/{chat}/follow-up", {"message": "and then water the plants"}))
            HOLD.set()
            slow.join()
            check(queued.get("queued") is True and any("water the plants" in text_of(m["content"]) for r in SEEN[since:] for m in r["messages"]),
                  "a message queued behind a running reply")
        except Exception:
            print((Path(tmp) / "log").read_text(errors="replace")[-4000:], file=sys.stderr)
            raise
        finally:
            HOLD.set()
            proc.terminate()
            proc.wait()
    if problems:
        sys.exit(f"{len(problems)} did not reach the model")


if __name__ == "__main__":
    main()
