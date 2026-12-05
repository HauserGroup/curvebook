#!/usr/bin/env python3
"""Developer loop for polishing the CurveBook desktop GUI (see docs/gui-polish-loop.md).

Builds and (re)launches `curvebook --control <port> [--window]` against an isolated profile,
seeds a fixed fixture project, and drives the live window over the loopback control
protocol (docs/control-protocol.md): screenshots, widget-tree inspection, and raw calls.
`mcp` runs `curvebook-cli mcp --control-port <port>` with the same token so an AI agent
can attach as an MCP client (.mcp.json).

Standard library only. All state lives under log/gui-loop/ (gitignored):
  token        persistent dev control token (0600), shared by the app and the MCP bridge
  profile/     --portable-dir, so preferences and recovery never touch your real profile
  app.pid      pid of the running instance
  app.log      stdout/stderr of the running instance
  shots/       screenshots, named <HHMMSS>-<name>-<target>.png

This is a development aid. Driving the window this way is semantic agent-harness input,
never evidence for human-path GUI claims (docs/pitfalls.md #6).
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import secrets
import shutil
import signal
import socket
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
STATE = ROOT / "log" / "gui-loop"
SEED = Path(__file__).resolve().parent / "seed.ndjson"
DEFAULT_PORT = 9123
DEFAULT_TARGET_DIR = "/tmp/cb-slot-1"
IO_TIMEOUT_S = 120.0


def target_dir() -> Path:
    return Path(os.environ.get("CARGO_TARGET_DIR", DEFAULT_TARGET_DIR))


def binary(name: str, release: bool) -> Path:
    return target_dir() / ("release" if release else "debug") / name


def port_from_env() -> int:
    return int(os.environ.get("CURVEBOOK_GUI_LOOP_PORT", DEFAULT_PORT))


def token() -> str:
    path = STATE / "token"
    if path.exists():
        return path.read_text(encoding="utf-8").strip()
    STATE.mkdir(parents=True, exist_ok=True)
    tok = secrets.token_hex(32)
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as fh:
        fh.write(tok + "\n")
    return tok


class ControlError(RuntimeError):
    pass


def call(port: int, method: str, params: dict | None = None, timeout: float = IO_TIMEOUT_S) -> dict:
    """Send one request on a fresh connection and return its `result`."""
    envelope = {"id": 1, "token": token(), "method": method, "params": params or {}}
    with socket.create_connection(("127.0.0.1", port), timeout=2.0) as sock:
        sock.settimeout(timeout)
        sock.sendall((json.dumps(envelope) + "\n").encode("utf-8"))
        buf = bytearray()
        while not buf.endswith(b"\n"):
            chunk = sock.recv(1 << 20)
            if not chunk:
                break
            buf.extend(chunk)
    if not buf:
        raise ControlError(f"{method}: connection closed without a response")
    resp = json.loads(buf.decode("utf-8"))
    if not resp.get("ok"):
        detail = resp.get("error_detail")
        raise ControlError(f"{method}: {resp.get('error')}" + (f"\n{json.dumps(detail, indent=2)}" if detail else ""))
    return resp.get("result") or {}


def is_up(port: int) -> bool:
    try:
        call(port, "ping", timeout=2.0)
        return True
    except (OSError, ControlError, ValueError):
        return False


def cargo_build(release: bool) -> None:
    cmd = ["cargo", "build", "-p", "curvebook", "-p", "curvebook-cli"] + (["--release"] if release else [])
    env = dict(os.environ, CARGO_TARGET_DIR=str(target_dir()))
    print(f"building ({'release' if release else 'debug'}) into {target_dir()} ...", flush=True)
    subprocess.run(cmd, cwd=ROOT, env=env, check=True)


def stop(port: int) -> None:
    pid_file = STATE / "app.pid"
    if is_up(port):
        try:
            call(port, "app.quit", timeout=5.0)
        except (OSError, ControlError, ValueError):
            pass
        for _ in range(50):
            if not is_up(port):
                break
            time.sleep(0.1)
    if pid_file.exists():
        try:
            pid = int(pid_file.read_text().strip())
            for _ in range(30):
                os.kill(pid, 0)
                time.sleep(0.1)
            os.kill(pid, signal.SIGTERM)
        except (ValueError, ProcessLookupError, PermissionError):
            pass
        pid_file.unlink(missing_ok=True)
    if is_up(port):
        raise SystemExit(f"port {port} is still answering; another CurveBook instance owns it (set CURVEBOOK_GUI_LOOP_PORT)")


def seed(port: int, path: Path) -> None:
    commands = []
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        step = json.loads(line)
        commands.append({"command_id": step["cmd"], "params": step.get("params", {})})
    call(port, "command.batch", {"atomic": True, "commands": commands})
    print(f"seeded {len(commands)} commands from {path.relative_to(ROOT) if path.is_relative_to(ROOT) else path}")


def cmd_up(args: argparse.Namespace) -> None:
    port = args.port
    if not args.no_build:
        cargo_build(args.release)
    app = binary("curvebook", args.release)
    if not app.exists():
        raise SystemExit(f"{app} does not exist; drop --no-build or set CARGO_TARGET_DIR")
    stop(port)
    STATE.mkdir(parents=True, exist_ok=True)
    profile = STATE / "profile"
    if args.fresh_profile and profile.exists():
        shutil.rmtree(profile)
    elif not args.keep_recovery:
        # Otherwise the new instance restores the last session's autosave and the seed collides.
        shutil.rmtree(profile / "curvebook-data" / "recovery", ignore_errors=True)
    # The app refuses a group/world-writable config dir for its control token file.
    for d in (STATE, profile, profile / "curvebook-data"):
        d.mkdir(parents=True, exist_ok=True)
        d.chmod(0o700)
    window = args.window if args.window is not None else bool(os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY"))
    argv = [str(app), "--control", str(port), "--portable-dir", str(profile)] + (["--window"] if window else [])
    if args.open:
        argv += ["--", str(Path(args.open).resolve())]
    env = dict(os.environ, CURVEBOOK_CONTROL_TOKEN=token())
    log = open(STATE / "app.log", "wb")  # noqa: SIM115 - handed to the detached child
    proc = subprocess.Popen(argv, cwd=ROOT, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True)
    (STATE / "app.pid").write_text(f"{proc.pid}\n")
    deadline = time.monotonic() + args.wait
    while not is_up(port):
        if proc.poll() is not None:
            raise SystemExit(f"curvebook exited with {proc.returncode}; see {STATE / 'app.log'}")
        if time.monotonic() > deadline:
            raise SystemExit(f"curvebook did not answer on 127.0.0.1:{port} within {args.wait}s; see {STATE / 'app.log'}")
        time.sleep(0.2)
    mode = "visible window" if window else "headless (no DISPLAY/WAYLAND_DISPLAY; screenshots still render off-screen)"
    print(f"curvebook pid {proc.pid} listening on 127.0.0.1:{port}, {mode}")
    if not args.open and not args.no_seed:
        seed(port, Path(args.seed).resolve() if args.seed else SEED)
    if args.select:
        call(port, "ui.switch_tab", {"sheet_id": args.select})


def cmd_down(args: argparse.Namespace) -> None:
    stop(args.port)
    print("stopped")


def cmd_shot(args: argparse.Namespace) -> None:
    params = {"target": args.target, "width_px": args.width, "height_px": args.height, "dpi": args.dpi}
    if args.select:
        call(args.port, "ui.switch_tab", {"sheet_id": args.select})
    result = call(args.port, "ui.screenshot", params)
    data = base64.b64decode(result["data_base64"])
    out = Path(args.out) if args.out else STATE / "shots" / f"{time.strftime('%H%M%S')}-{args.name}-{args.target}.png"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(data)
    print(out.resolve())


def cmd_inspect(args: argparse.Namespace) -> None:
    params = {"scope": args.scope, "include_bounds": args.bounds}
    print(json.dumps(call(args.port, "ui.inspect", params), indent=1))


def strip_blobs(value):
    if isinstance(value, dict):
        return {k: (f"<{len(v)} base64 chars>" if k == "data_base64" else strip_blobs(v)) for k, v in value.items()}
    if isinstance(value, list):
        return [strip_blobs(v) for v in value]
    return value


def cmd_call(args: argparse.Namespace) -> None:
    params = json.loads(args.params) if args.params else {}
    print(json.dumps(strip_blobs(call(args.port, args.method, params)), indent=1))


def cmd_mcp(args: argparse.Namespace) -> None:
    cli = binary("curvebook-cli", args.release)
    if not cli.exists():
        print(f"gui-loop mcp: {cli} not built; run `python3 scripts/gui-loop/gui_loop.py up` first", file=sys.stderr)
        raise SystemExit(1)
    env = dict(os.environ, CURVEBOOK_CONTROL_TOKEN=token())
    os.execve(str(cli), [str(cli), "mcp", "--control-port", str(args.port)], env)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("--port", type=int, default=port_from_env(), help="control port (env CURVEBOOK_GUI_LOOP_PORT, default 9123)")
    p.add_argument("--release", action="store_true", help="use the release profile instead of debug")
    sub = p.add_subparsers(dest="cmd", required=True)

    up = sub.add_parser("up", help="build, stop any previous instance, launch with a visible window, seed the fixture")
    up.add_argument("--no-build", action="store_true", help="skip cargo build")
    up.add_argument("--open", metavar="FILE", help="open this project instead of seeding")
    up.add_argument("--seed", metavar="NDJSON", help="seed from this command list instead of scripts/gui-loop/seed.ndjson")
    up.add_argument("--no-seed", action="store_true", help="start from the empty Welcome Hub")
    up.add_argument("--select", metavar="SHEET_ID", help="switch to this sheet after seeding (e.g. g-xy)")
    up.add_argument("--keep-recovery", action="store_true", help="keep the autosave so the previous session is restored")
    up.add_argument("--fresh-profile", action="store_true", help="delete log/gui-loop/profile first (first-run state)")
    vis = up.add_mutually_exclusive_group()
    vis.add_argument("--window", dest="window", action="store_true", default=None, help="force a visible window (default when a display is set)")
    vis.add_argument("--headless", dest="window", action="store_false", help="no window; control port and screenshots only")
    up.add_argument("--wait", type=float, default=60.0, help="seconds to wait for the control port")
    up.set_defaults(func=cmd_up)

    sub.add_parser("down", help="quit the running instance").set_defaults(func=cmd_down)

    shot = sub.add_parser("shot", help="save a screenshot PNG and print its path")
    shot.add_argument("name", nargs="?", default="shot", help="label used in the file name (e.g. before, after)")
    shot.add_argument("--target", default="full_window", help="full_window | workspace | canvas | dialog")
    shot.add_argument("--width", type=int, default=1440)
    shot.add_argument("--height", type=int, default=900)
    shot.add_argument("--dpi", type=int, default=144)
    shot.add_argument("--select", metavar="SHEET_ID", help="switch to this sheet first")
    shot.add_argument("--out", metavar="PATH", help="write here instead of log/gui-loop/shots/")
    shot.set_defaults(func=cmd_shot)

    insp = sub.add_parser("inspect", help="print the ui.inspect widget tree")
    insp.add_argument("scope", nargs="?", default="workspace", help="all | menus | toolbar | navigator | tabs | canvas | grid | dialog")
    insp.add_argument("--bounds", action="store_true", help="include widget bounds")
    insp.set_defaults(func=cmd_inspect)

    c = sub.add_parser("call", help="send any control method, e.g. call ui.invoke_menu '{\"path\": [\"Analyze\"]}'")
    c.add_argument("method")
    c.add_argument("params", nargs="?", help="JSON object")
    c.set_defaults(func=cmd_call)

    sub.add_parser("mcp", help="exec curvebook-cli mcp attached to the running window (for .mcp.json)").set_defaults(func=cmd_mcp)

    args = p.parse_args()
    try:
        args.func(args)
    except ControlError as err:
        raise SystemExit(f"control error: {err}") from None
    except ConnectionRefusedError:
        raise SystemExit(f"nothing listening on 127.0.0.1:{args.port}; run `python3 scripts/gui-loop/gui_loop.py up`") from None


if __name__ == "__main__":
    main()
