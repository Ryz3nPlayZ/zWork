#!/usr/bin/env python3
"""Agent-harness suite: 8 prompts x zWork, Claude Code and OpenCode on one model.

    export SUITE_BASE_URL=https://host/v1 SUITE_API_KEY=... SUITE_MODEL=some-model
    python3 bench/suite/run.py --out /tmp/suite [--harness zwork] [--prompts p2-cron,p5-excel]

No containers: each run gets an empty HOME and work folder, a scrubbed environment and
(on macOS) a sandbox that can't read your home folder or write outside the run. zWork's
~900 MB Python/Node runtime is installed once in <out>/runtime-home and shared; caches and
app state are deleted after every run. The three harnesses run side by side, one job each.
"""
import argparse, json, os, shutil, subprocess, sys, tempfile, time, urllib.request
from pathlib import Path
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "lite"))
import run as lite  # noqa: E402  (process and settings helpers shared with bench/lite)

HARNESSES = ["zwork", "claude", "opencode"]
PROMPTS = sorted(p.stem for p in (HERE / "prompts").glob("*.md"))
KEEP_ENV = ("PATH", "LANG", "TERM", "SHELL", "USER")
ZWORK_BIN = os.environ.get("ZWORK_BIN", "/Applications/zWork.app/Contents/MacOS/zwork-backend")


def wrap(binary: str, name: str, bindir: Path, writable: list[Path], hidden: list[Path]):
    """A same-named launcher that starts the real binary in a sandbox."""
    real, home = Path(shutil.which(binary)).resolve(), Path.home()
    subs = lambda ps: " ".join(f'(subpath "{Path(p).resolve()}")' for p in ps)
    path_dirs = [d for d in os.environ["PATH"].split(":") if d]  # commands installed under home must stay runnable
    profile = bindir / f"{name}.sb"
    profile.write_text(
        f'(version 1)(allow default)(deny file-write*)(allow file-write* {subs([*writable, "/dev", "/private/var/folders"])})\n'
        f'(deny file-read-data {subs([home, "/private/tmp", *hidden])})(allow file-read-data {subs([real.parent, *writable, *path_dirs])})\n'
        f'(deny file-write* {subs([bindir])})\n')
    sandbox = f"sandbox-exec -f '{profile}' " if shutil.which("sandbox-exec") else ""
    launcher = bindir / name
    launcher.write_text(f"#!/bin/sh\nexec {sandbox}'{real}' \"$@\"\n")
    launcher.chmod(0o755)


def shared_runtime(out: Path) -> Path:
    """Let zWork install its Python/Node runtime once, in the place it will stay."""
    home = out / "runtime-home"
    if not (home / "runtime/ready.json").exists():
        home.mkdir(parents=True, exist_ok=True)
        env = {**os.environ, "ZWORK_HOME": str(home), "ZWORK_PORT": str(lite.free_port()), "ZWORK_SIDECAR_TOKEN": "t"}
        proc = subprocess.Popen([ZWORK_BIN], env=env, start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        deadline = time.time() + 600
        while not (home / "runtime/ready.json").exists() and time.time() < deadline and proc.poll() is None:
            time.sleep(1)
        lite.kill_tree(proc)
    if not (home / "runtime/ready.json").exists():
        sys.exit("zWork could not install its runtime")
    return home / "runtime"


def run_claude(prompt: str, work: Path, run_dir: Path, args) -> dict:
    env = {**os.environ, "PWD": str(work), "CLAUDE_CONFIG_DIR": str(run_dir / "home/.claude"),
           "ANTHROPIC_BASE_URL": args.proxy, "ANTHROPIC_API_KEY": "local",
           "ANTHROPIC_SMALL_FAST_MODEL": args.model, "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}
    # WebSearch runs on Anthropic's servers, so it can't work against another provider.
    cmd = ["claude", "-p", prompt, "--model", args.model, "--output-format", "stream-json", "--verbose",
           "--no-session-persistence", "--strict-mcp-config", "--permission-mode", "acceptEdits",
           "--allowedTools", "Bash,Read,Write,Edit,Glob,Grep,WebFetch,TodoWrite,Agent,Monitor,Skill,ToolSearch", "--disallowedTools", "WebSearch"]
    with open(run_dir / "events.jsonl", "w") as out, open(run_dir / "stderr.log", "w") as err:
        proc = subprocess.Popen(cmd, cwd=work, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=err, start_new_session=True)
        try:
            return {"finish": "done" if proc.wait(timeout=args.timeout) == 0 else f"exit_{proc.returncode}"}
        except subprocess.TimeoutExpired:
            return {"finish": "timeout"}
        finally:
            lite.kill_tree(proc)


def read_events(path: Path) -> dict:
    """Tool sequence, failed calls and final reply from any harness's event stream."""
    tools, failed, reply = [], [], ""
    names = {}
    for line in path.read_text(errors="replace").split("\n") if path.exists() else []:  # not splitlines(): JSON may hold U+2028
        ev = json.loads(line) if line.startswith("{") else {}
        kind, part = ev.get("type"), ev.get("part") or {}
        if kind == "delta":  # zWork
            reply += ev.get("text", "")
        elif kind == "tool_use" and part:  # OpenCode
            state = part.get("state") or {}
            tools.append({"name": part.get("tool"), "input": state.get("input")})
            reply = ""
            if state.get("status") == "error" or (state.get("metadata") or {}).get("exit") not in (None, 0):
                failed.append(part.get("tool"))
        elif kind == "tool_use":
            names[ev.get("id")] = ev.get("name")
            tools.append({"name": ev.get("name"), "input": ev.get("input") or ev.get("args")})
            reply = ""
        elif kind == "tool_result" and ev.get("ok") is False:
            failed.append(ev.get("tool"))
        elif kind == "text":
            reply += part.get("text", "")
        elif kind in ("assistant", "user") and not ev.get("parent_tool_use_id"):  # Claude Code
            content = ev["message"]["content"]
            for b in content if isinstance(content, list) else []:
                if b["type"] == "text" and kind == "assistant":
                    reply += b["text"]
                elif b["type"] == "tool_use":
                    names[b["id"]] = b["name"]
                    tools.append({"name": b["name"], "input": b["input"]})
                    reply = ""
                elif b["type"] == "tool_result" and b.get("is_error"):
                    failed.append(names.get(b["tool_use_id"]))
    seen, repeats = set(), 0
    for t in tools:
        key = json.dumps(t, sort_keys=True)
        repeats += key in seen
        seen.add(key)
    return {"tools": [t["name"] for t in tools], "failed": failed, "repeated": repeats, "reply": reply.strip()}


def measure(calls_log: Path, t0: float) -> dict:
    rows = [json.loads(l) for l in calls_log.read_text().splitlines()] if calls_log.exists() else []
    ok = [r for r in rows if "usage" in r]
    tokens = [r["usage"].get("prompt_tokens", 0) for r in ok]
    # Time lost to a gateway that had to retry (it reports this itself) or that gave up.
    waste = lambda r: r["usage"].get("retry_s", 0) if "usage" in r else r["end"] - r["start"]
    first = next((r for r in ok if r["calls"]), None)
    first_s = first and round(first["end"] - t0 - sum(waste(r) for r in rows if r["end"] <= first["end"]), 1)
    return {"model_calls": len(ok), "model_errors": len(rows) - len(ok), "retry_s": round(sum(map(waste, rows)), 1), "input_tokens": sum(tokens),
            "reusable_tokens": round(sum(r["reusable"] * n for r, n in zip(ok, tokens))),
            "output_tokens": sum(r["usage"].get("completion_tokens", 0) for r in ok),
            "peak_context": max(tokens, default=0), "first_tool_s": first_s,
            "model_s": round(sum(r["end"] - r["start"] for r in rows), 1)}


def run_one(harness: str, name: str, out: Path, args) -> dict:
    run_dir = out / "runs" / name / harness
    shutil.rmtree(run_dir, ignore_errors=True)
    work, home, bindir = run_dir / "work", run_dir / "home", run_dir / "bin"
    for d in (home / "tmp", bindir):
        d.mkdir(parents=True)
    if name == "p1-trace":  # the only prompt that needs a repo; -c makes a free copy-on-write clone on APFS
        subprocess.run(["cp", *(["-c"] if sys.platform == "darwin" else []), "-R", str(out / "repo"), str(work)], check=True)
    else:
        work.mkdir()
    port = lite.free_port()
    proxy = subprocess.Popen([sys.executable, str(HERE / "proxy.py"), str(port)], start_new_session=True,
                             env={**args.real_env, "SUITE_LOG": str(run_dir / "calls.jsonl")})
    args.proxy = f"http://127.0.0.1:{port}"
    args.prov = {"url": args.proxy + "/v1", "key": "local", "zwork_credential": "bench", "zwork_base": args.proxy + "/v1",
                 "zwork_key": "local", "zwork_env": {
                     "ZWORK_DISABLE_MODELS_FETCH": "1",
                     "ZWORK_RESOURCES": str(Path(ZWORK_BIN).resolve().parent.parent / "Resources")}}  # as the desktop app does: its bundled skills
    writable = [run_dir, *([out / "runtime-home"] if harness == "zwork" else [])]
    if harness == "opencode":  # kept for the whole suite: its very first start is slow
        tempfile.tempdir = str(out)
        args.oc_config = lite.opencode_config_dir(args.prov, args.model)
        writable.append(args.oc_config.parent)
    if harness == "zwork":
        (run_dir / "zhome").mkdir()
        (run_dir / "zhome/runtime").symlink_to(out / "runtime-home/runtime")
    wrap(ZWORK_BIN if harness == "zwork" else harness, harness, bindir, writable, [out])
    args.zwork_bin = bindir / "zwork"
    os.environ.clear()
    os.environ.update({k: v for k, v in args.real_env.items() if k in KEEP_ENV})
    os.environ.update(HOME=str(home), TMPDIR=str(home / "tmp"), CLAUDE_CODE_TMPDIR=str(home / "tmp"), PATH=f"{bindir}:{args.real_env['PATH']}")
    time.sleep(0.5)
    t0, w0 = time.time(), time.monotonic()
    try:
        go = {"zwork": lite.run_zwork, "opencode": lite.run_opencode, "claude": run_claude}[harness]
        finish = go((HERE / "prompts" / f"{name}.md").read_text().strip(), work, run_dir, args)
        res = {"harness": harness, "prompt": name, "finish": finish["finish"], "errors": finish.get("errors", [])}
    finally:
        lite.kill_tree(proxy)
        os.environ.clear()
        os.environ.update(args.real_env)
    res |= {"seconds": round(time.monotonic() - w0, 1)} | measure(run_dir / "calls.jsonl", t0) | read_events(run_dir / "events.jsonl")
    for d in (home, bindir, run_dir / "zhome", *([work] if name == "p1-trace" and not args.keep_repo else [])):
        shutil.rmtree(d, ignore_errors=True)
    (run_dir / "result.json").write_text(json.dumps(res, indent=2))
    print(f"{name:15s} {harness:9s} {res['finish']:8s} {res['seconds']:6.1f}s calls={res['model_calls']} tools={len(res['tools'])} "
          f"failed={len(res['failed'])} in={res['input_tokens']} out={res['output_tokens']}", flush=True)
    return res


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--harness", default=",".join(HARNESSES))
    ap.add_argument("--prompts", default=",".join(PROMPTS))
    ap.add_argument("--model", default=os.environ.get("SUITE_MODEL"))
    ap.add_argument("--commit", default="HEAD", help="zWork commit that p1-trace explores")
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--keep-repo", action="store_true", help="keep p1-trace's repo copies")
    args = ap.parse_args()
    if not (args.model and os.environ.get("SUITE_BASE_URL")):
        sys.exit("Set SUITE_BASE_URL and SUITE_MODEL")
    out, names, prompts = args.out.resolve(), args.harness.split(","), args.prompts.split(",")
    args.zwork_coding_only, args.real_env = False, dict(os.environ)
    if "zwork" in names:
        shared_runtime(out)
    if "p1-trace" in prompts and not (out / "repo").exists():
        (out / "repo").mkdir(parents=True)
        subprocess.run(f"git -C '{lite.REPO}' archive --format=tar '{args.commit}' | tar -x -C '{out / 'repo'}'", shell=True, check=True)
    if "p1-trace" in prompts and not any((out / "repo").iterdir()):
        sys.exit("The repo copy for p1-trace is empty")
    if len(names) > 1:  # one process per harness: each run swaps HOME and the environment
        rest = ["--out", str(out), "--prompts", args.prompts, "--model", args.model, "--timeout", str(args.timeout),
                *(["--keep-repo"] if args.keep_repo else [])]
        lanes = [subprocess.Popen([sys.executable, __file__, "--harness", h, *rest]) for h in names]
        sys.exit(max(p.wait() for p in lanes))
    for name in prompts:
        run_one(names[0], name, out, args)


if __name__ == "__main__":
    main()
