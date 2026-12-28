#!/usr/bin/env bash
# Clean-VM smoke test for a built macOS universal DMG: mount the DMG, copy
# CurveBook.app into a clean directory, optionally check Gatekeeper/notarization,
# launch the desktop executable with --headless-once, verify bundled-font
# curvebook-cli SVG/PDF/PNG export + .curvebook round-trip, and optionally run
# a bounded real-window idle-CPU check (--check-window-idle).
#
# Usage: packaging/macos/smoke-test.sh [--require-notarized] [--check-window-idle] <release-dir|path/to/CurveBook.dmg>
set -euo pipefail

REQUIRE_NOTARIZED=0
CHECK_WINDOW_IDLE=0
TARGET=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    -h | --help)
      sed -n '2,8p' "$0"
      exit 0
      ;;
    --require-notarized)
      REQUIRE_NOTARIZED=1
      shift
      ;;
    --check-window-idle)
      CHECK_WINDOW_IDLE=1
      shift
      ;;
    *)
      if [[ -n "$TARGET" ]]; then
        echo "usage: $0 [--require-notarized] [--check-window-idle] <release-dir|path/to/CurveBook.dmg>" >&2
        exit 1
      fi
      TARGET="$1"
      shift
      ;;
  esac
done

if [[ -z "$TARGET" ]]; then
  echo "usage: $0 [--require-notarized] [--check-window-idle] <release-dir|path/to/CurveBook.dmg>" >&2
  exit 1
fi

if [[ -d "$TARGET" ]]; then
  shopt -s nullglob
  matches=("$TARGET"/curvebook-*-macos-universal.dmg)
  shopt -u nullglob
  if [[ ${#matches[@]} -ne 1 ]]; then
    echo "error: expected 1 curvebook-*-macos-universal.dmg in $TARGET, found ${#matches[@]}" >&2
    exit 1
  fi
  DMG="${matches[0]}"
else
  DMG="$TARGET"
fi

[[ -f "$DMG" ]] || { echo "error: DMG not found: $DMG" >&2; exit 1; }

WORK="$(mktemp -d)"
MOUNT="$WORK/mount"
cleanup() {
  if [[ -d "$MOUNT" ]]; then
    hdiutil detach "$MOUNT" -quiet 2>/dev/null || hdiutil detach "$MOUNT" -force -quiet 2>/dev/null || true
  fi
  rm -rf "$WORK"
}
trap cleanup EXIT

mkdir -p "$MOUNT" "$WORK/Applications" "$WORK/home"

echo "==> mounting $DMG"
hdiutil attach "$DMG" -mountpoint "$MOUNT" -nobrowse -readonly -quiet

SRC_APP="$MOUNT/CurveBook.app"
[[ -d "$SRC_APP" ]] || { echo "error: CurveBook.app missing from DMG: $DMG" >&2; exit 1; }

APP="$WORK/Applications/CurveBook.app"
echo "==> copying CurveBook.app into clean install directory"
ditto "$SRC_APP" "$APP"

if [[ "$REQUIRE_NOTARIZED" -eq 1 ]]; then
  echo "==> checking Gatekeeper assessment on copied app"
  spctl --assess --type execute -vvv "$APP"
fi

GUI_BIN="$APP/Contents/MacOS/curvebook"
CLI_BIN="$APP/Contents/MacOS/curvebook-cli"
[[ -x "$GUI_BIN" ]] || { echo "error: curvebook binary missing or not executable: $GUI_BIN" >&2; exit 1; }
[[ -x "$CLI_BIN" ]] || { echo "error: curvebook-cli binary missing or not executable: $CLI_BIN" >&2; exit 1; }

echo "==> smoke-testing desktop executable (curvebook --version and --headless-once)"
"$GUI_BIN" --version
HOME="$WORK/home" "$GUI_BIN" --headless-once

echo "==> smoke-testing bundled curvebook-cli"
"$CLI_BIN" --version
"$CLI_BIN" --help >/dev/null

smoke_cli_project_and_exports() {
  local cli_bin="$1"
  local out_dir="$2"
  local batch_json="$out_dir/smoke-batch.json"
  local pdf_hdr png_hdr
  mkdir -p "$out_dir"
  cat >"$batch_json" <<'JSON'
{
  "schema": "curvebook.batch.v1",
  "commands": [
    {"cmd": "sheet.createData", "params": {"sheet_id": "smoke-xy", "title": "Smoke Assay", "kind": "xy", "cols": 1, "rows": 6}},
    {"cmd": "table.setXCells", "params": {"sheet_id": "smoke-xy", "values": [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0]}},
    {"cmd": "table.setCells", "params": {"sheet_id": "smoke-xy", "rows": [[10.0], [18.0], [45.0], [78.0], [95.0], [99.0]]}},
    {"cmd": "fit.run", "params": {"sheet_id": "smoke-fit", "source_sheet_id": "smoke-xy", "kind": "four_parameter_logistic"}},
    {"cmd": "graph.create", "params": {"sheet_id": "smoke-graph", "data_sheet_id": "smoke-xy", "kind": "xy", "title": "Dose Response"}},
    {"cmd": "graph.setRegressionOverlay", "params": {"sheet_id": "smoke-graph", "result_sheet_id": "smoke-fit", "show_confidence_band": true}},
    {"cmd": "export.svg", "params": {"sheet_id": "smoke-graph", "path": "smoke.svg"}},
    {"cmd": "export.pdf", "params": {"sheet_id": "smoke-graph", "path": "smoke.pdf"}},
    {"cmd": "export.png", "params": {"sheet_id": "smoke-graph", "path": "smoke.png", "dpi": 144}},
    {"cmd": "project.save", "params": {"path": "smoke.curvebook"}}
  ]
}
JSON
  echo "==> smoke-testing bundled-font curvebook-cli batch fit + SVG/PDF/PNG export"
  "$cli_bin" batch "$batch_json" --workdir "$out_dir" >/dev/null
  [[ -s "$out_dir/smoke.svg" ]] || { echo "error: smoke.svg missing or empty" >&2; exit 1; }
  grep -q '<svg' "$out_dir/smoke.svg" || { echo "error: smoke.svg missing <svg element" >&2; exit 1; }
  [[ -s "$out_dir/smoke.pdf" ]] || { echo "error: smoke.pdf missing or empty" >&2; exit 1; }
  pdf_hdr="$(head -c 8 "$out_dir/smoke.pdf")"
  [[ "$pdf_hdr" == "%PDF-1.7" ]] || { echo "error: smoke.pdf expected %PDF-1.7 header, got '$pdf_hdr'" >&2; exit 1; }
  [[ -s "$out_dir/smoke.png" ]] || { echo "error: smoke.png missing or empty" >&2; exit 1; }
  png_hdr="$(od -An -tx1 -N 8 "$out_dir/smoke.png" | tr -d ' \n')"
  [[ "$png_hdr" == "89504e470d0a1a0a" ]] || { echo "error: smoke.png invalid PNG signature '$png_hdr'" >&2; exit 1; }
  [[ -s "$out_dir/smoke.curvebook" ]] || { echo "error: smoke.curvebook missing or empty" >&2; exit 1; }
  "$cli_bin" info "$out_dir/smoke.curvebook" >/dev/null
}

smoke_window_idle() {
  local gui_bin="$1"
  local project_file="$2"
  local idle_dir="$3"
  local idle_secs="${CURVEBOOK_IDLE_SAMPLE_SECS:-5}"
  local max_cpu_pct="${CURVEBOOK_IDLE_MAX_CPU_PCT:-20}"
  if ! command -v python3 >/dev/null 2>&1; then
    echo "error: python3 is required for --check-window-idle" >&2
    exit 1
  fi
  mkdir -p "$idle_dir" "$idle_dir/portable" "$idle_dir/config"
  chmod 0700 "$idle_dir" "$idle_dir/config"
  echo "==> smoke-testing real macOS window launch + ${idle_secs}s idle CPU ceiling (<= ${max_cpu_pct}%)"
  python3 - "$gui_bin" "$project_file" "$idle_dir" "$idle_secs" "$max_cpu_pct" <<'PY'
import json
import os
import signal
import socket
import subprocess
import sys
import time

gui_bin, project_file, idle_dir, idle_secs_raw, max_cpu_raw = sys.argv[1:6]
idle_secs = float(idle_secs_raw)
max_cpu_pct = float(max_cpu_raw)
if idle_secs <= 0 or max_cpu_pct <= 0:
    raise SystemExit("error: CURVEBOOK_IDLE_SAMPLE_SECS and CURVEBOOK_IDLE_MAX_CPU_PCT must be positive")

with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
    probe.bind(("127.0.0.1", 0))
    port = probe.getsockname()[1]

cfg_dir = os.path.join(idle_dir, "config")
portable_dir = os.path.join(idle_dir, "portable")
token_path = os.path.join(cfg_dir, f"control-{port}.token")
stdout_path = os.path.join(idle_dir, "window.stdout.log")
stderr_path = os.path.join(idle_dir, "window.stderr.log")

env = os.environ.copy()
env["CI"] = "true"
env["CURVEBOOK_CONFIG_DIR"] = cfg_dir
env["HOME"] = idle_dir
cmd = [gui_bin, "--portable-dir", portable_dir, "--control", str(port), "--window", project_file]


def read_ps_cpu_seconds(pid: int) -> float:
    out = subprocess.check_output(["/bin/ps", "-o", "cputime=", "-p", str(pid)], text=True).strip()
    if not out:
        raise RuntimeError(f"ps returned empty cputime for pid {pid}")
    days = 0
    rest = out
    if "-" in rest:
        day_part, rest = rest.split("-", 1)
        days = int(day_part)
    parts = rest.split(":")
    if len(parts) == 2:
        hours, mins, secs = 0, int(parts[0]), float(parts[1])
    elif len(parts) == 3:
        hours, mins, secs = int(parts[0]), int(parts[1]), float(parts[2])
    else:
        raise RuntimeError(f"unexpected ps cputime format: {out!r}")
    return days * 86400.0 + hours * 3600.0 + mins * 60.0 + secs


def send_rpc(sock_file, sock, payload: dict) -> dict:
    sock.sendall((json.dumps(payload) + "\n").encode("utf-8"))
    line = sock_file.readline()
    if not line:
        raise RuntimeError(f"EOF waiting for response to {payload['method']}")
    resp = json.loads(line)
    if not resp.get("ok"):
        raise RuntimeError(f"RPC {payload['method']} failed: {resp}")
    return resp


def dump_logs() -> str:
    parts = []
    for label, path in (("stdout", stdout_path), ("stderr", stderr_path)):
        if os.path.exists(path):
            with open(path, "r", encoding="utf-8", errors="replace") as fh:
                text = fh.read().strip()
            if text:
                parts.append(f"--- {label} ---\n{text}")
    return "\n".join(parts)


with open(stdout_path, "wb") as out_f, open(stderr_path, "wb") as err_f:
    proc = subprocess.Popen(cmd, env=env, stdout=out_f, stderr=err_f, start_new_session=True)
try:
    deadline = time.monotonic() + 20.0
    token = None
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"curvebook exited early ({proc.returncode}) before control socket became ready\n{dump_logs()}")
        if os.path.isfile(token_path):
            with open(token_path, "r", encoding="utf-8") as fh:
                tok = fh.read().strip()
            if tok:
                token = tok
                break
        time.sleep(0.1)
    if not token:
        raise RuntimeError(f"timed out waiting for {token_path}\n{dump_logs()}")

    with socket.create_connection(("127.0.0.1", port), timeout=5.0) as sock:
        sock.settimeout(5.0)
        sock_file = sock.makefile("r", encoding="utf-8")
        send_rpc(sock_file, sock, {"id": "1", "method": "auth", "params": {"token": token}})
        send_rpc(sock_file, sock, {"id": "2", "method": "ping"})
        send_rpc(sock_file, sock, {"id": "3", "method": "ui.state"})

        time.sleep(2.0)
        cpu_before = read_ps_cpu_seconds(proc.pid)
        wall_before = time.monotonic()
        time.sleep(idle_secs)
        cpu_after = read_ps_cpu_seconds(proc.pid)
        wall_elapsed = max(time.monotonic() - wall_before, 0.001)
        cpu_pct = 100.0 * max(0.0, cpu_after - cpu_before) / wall_elapsed
        print(f"==> window idle CPU sample: pid={proc.pid} cpu={cpu_after - cpu_before:.3f}s wall={wall_elapsed:.2f}s avg={cpu_pct:.1f}% (limit={max_cpu_pct:.1f}%)")
        if cpu_pct > max_cpu_pct:
            raise RuntimeError(f"idle window CPU {cpu_pct:.1f}% exceeded ceiling {max_cpu_pct:.1f}%")

        quit_resp = send_rpc(sock_file, sock, {"id": "4", "method": "app.quit"})
        if quit_resp.get("result", {}).get("quit") is not True:
            raise RuntimeError(f"app.quit did not acknowledge quit=true: {quit_resp}")

    rc = proc.wait(timeout=10.0)
    if rc != 0:
        raise RuntimeError(f"curvebook exited with status {rc} after app.quit\n{dump_logs()}")
    if os.path.exists(token_path):
        raise RuntimeError(f"control token file was not cleaned up on exit: {token_path}")
finally:
    if proc.poll() is None:
        try:
            os.killpg(proc.pid, signal.SIGTERM)
            proc.wait(timeout=5.0)
        except Exception:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except Exception:
                pass
PY
}

smoke_cli_project_and_exports "$CLI_BIN" "$WORK/smoke-project"
echo "==> smoke-testing desktop executable on generated .curvebook project (--headless-once)"
HOME="$WORK/home" "$GUI_BIN" --headless-once "$WORK/smoke-project/smoke.curvebook"

if [[ "$CHECK_WINDOW_IDLE" -eq 1 ]]; then
  smoke_window_idle "$GUI_BIN" "$WORK/smoke-project/smoke.curvebook" "$WORK/idle-check"
fi

echo "==> macOS clean-VM smoke test passed"
