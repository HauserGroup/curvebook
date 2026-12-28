#!/usr/bin/env bash
# Clean-VM smoke test for a built Linux release tarball: extract, launch the
# desktop executable (--headless-once) and curvebook-cli directly in an isolated
# HOME, verify bundled-font SVG/PDF/PNG export + .curvebook round-trip, verify
# non-weak GLIBC symbol ceilings when requested, exercise install.sh + installed
# launch + uninstall.sh, and optionally run a bounded real-window idle-CPU check
# (--check-window-idle).
#
# Usage: packaging/linux/smoke-test.sh [--check-glibc] [--check-help] [--skip-headless] [--check-window-idle] <release-dir|path/to/curvebook-linux.tar.gz>
set -euo pipefail

CHECK_GLIBC=0
CHECK_HELP=0
SKIP_HEADLESS=0
CHECK_WINDOW_IDLE=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    -h | --help)
      sed -n '2,9p' "$0"
      exit 0
      ;;
    --check-glibc)
      CHECK_GLIBC=1
      shift
      ;;
    --check-help)
      CHECK_HELP=1
      shift
      ;;
    --skip-headless)
      SKIP_HEADLESS=1
      shift
      ;;
    --check-window-idle)
      CHECK_WINDOW_IDLE=1
      shift
      ;;
    --)
      shift
      break
      ;;
    -*)
      echo "error: unknown option: $1" >&2
      echo "usage: $0 [--check-glibc] [--check-help] [--skip-headless] [--check-window-idle] <release-dir|path/to/curvebook-linux.tar.gz>" >&2
      exit 1
      ;;
    *)
      break
      ;;
  esac
done

if [[ $# -ne 1 ]]; then
  echo "usage: $0 [--check-glibc] [--check-help] [--skip-headless] [--check-window-idle] <release-dir|path/to/curvebook-linux.tar.gz>" >&2
  exit 1
fi

if [[ "$SKIP_HEADLESS" -eq 1 && "$CHECK_WINDOW_IDLE" -eq 1 ]]; then
  echo "error: --check-window-idle cannot be combined with --skip-headless" >&2
  exit 1
fi

TARGET="$1"
ARCH="${CROSS_ARCH:-$(uname -m)}"
case "$ARCH" in
  arm64) ARCH=aarch64 ;;
esac

if [[ -d "$TARGET" ]]; then
  shopt -s nullglob
  matches=("$TARGET"/curvebook-*-linux-"$ARCH".tar.gz)
  shopt -u nullglob
  if [[ ${#matches[@]} -ne 1 ]]; then
    echo "error: expected 1 curvebook-*-linux-$ARCH.tar.gz in $TARGET, found ${#matches[@]}" >&2
    exit 1
  fi
  ARCHIVE="${matches[0]}"
else
  ARCHIVE="$TARGET"
fi

[[ -f "$ARCHIVE" ]] || { echo "error: Linux tarball not found: $ARCHIVE" >&2; exit 1; }

ARCHIVE_ABS="$(cd "$(dirname "$ARCHIVE")" && pwd)/$(basename "$ARCHIVE")"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$WORK/extract" "$WORK/home"
mkdir -p "$WORK/config" "$WORK/data"
chmod 0700 "$WORK/config" "$WORK/data"
echo "==> extracting $ARCHIVE"
tar -xzf "$ARCHIVE_ABS" -C "$WORK/extract"

shopt -s nullglob
roots=("$WORK/extract"/curvebook-*-linux-*)
shopt -u nullglob
if [[ ${#roots[@]} -ne 1 || ! -d "${roots[0]}" ]]; then
  echo "error: expected 1 top-level curvebook-*-linux-* directory in $ARCHIVE, found ${#roots[@]}" >&2
  exit 1
fi
ROOT_DIR="${roots[0]}"

GUI_BIN="$ROOT_DIR/bin/curvebook"
CLI_BIN="$ROOT_DIR/bin/curvebook-cli"
INSTALL_SH="$ROOT_DIR/install.sh"
UNINSTALL_SH="$ROOT_DIR/uninstall.sh"
[[ -x "$GUI_BIN" ]] || { echo "error: extracted curvebook missing or not executable: $GUI_BIN" >&2; exit 1; }
[[ -x "$CLI_BIN" ]] || { echo "error: extracted curvebook-cli missing or not executable: $CLI_BIN" >&2; exit 1; }
[[ -x "$INSTALL_SH" ]] || { echo "error: extracted install.sh missing or not executable: $INSTALL_SH" >&2; exit 1; }
[[ -x "$UNINSTALL_SH" ]] || { echo "error: extracted uninstall.sh missing or not executable: $UNINSTALL_SH" >&2; exit 1; }

echo "==> smoke-testing extracted desktop executable (curvebook --version)"
"$GUI_BIN" --version
if [[ "$CHECK_HELP" -eq 1 ]]; then
  "$GUI_BIN" --help >/dev/null
fi
if [[ "$SKIP_HEADLESS" -eq 0 ]]; then
  echo "==> smoke-testing extracted desktop executable (curvebook --headless-once)"
  HOME="$WORK/home" XDG_CONFIG_HOME="$WORK/config" XDG_DATA_HOME="$WORK/data" \
    "$GUI_BIN" --headless-once
fi

echo "==> smoke-testing extracted curvebook-cli"
"$CLI_BIN" --version
"$CLI_BIN" --help >/dev/null

if [[ "$CHECK_GLIBC" -eq 1 ]]; then
  MAX_GLIBC="${CURVEBOOK_MAX_GLIBC:-2.39}"
  check_max_glibc() {
    local bin="$1"
    [[ -x "$bin" ]] || return 0
    if ! command -v objdump >/dev/null 2>&1; then
      if [[ "${CI:-}" == "true" ]]; then
        echo "error: objdump is required in CI to verify GLIBC symbol floor on $bin" >&2
        exit 1
      fi
      return 0
    fi
    local dynsyms max_found
    if ! dynsyms="$(objdump -T "$bin")"; then
      echo "error: objdump -T failed on $bin" >&2
      exit 1
    fi
    max_found="$(
      printf '%s\n' "$dynsyms" \
        | awk '$2 != "w"' \
        | grep -oE 'GLIBC_[0-9]+\.[0-9]+(\.[0-9]+)?' \
        | sed 's/^GLIBC_//' \
        | sort -Vu \
        | tail -n 1 || true
    )"
    if [[ -z "$max_found" ]]; then
      return 0
    fi
    echo "==> $bin max non-weak GLIBC: $max_found (ceiling: $MAX_GLIBC)"
    if [[ "$(printf '%s\n%s\n' "$MAX_GLIBC" "$max_found" | sort -V | tail -n 1)" != "$MAX_GLIBC" ]]; then
      echo "error: $bin requires non-weak GLIBC_$max_found (exceeds allowed ceiling GLIBC_$MAX_GLIBC)" >&2
      exit 1
    fi
  }

  check_max_glibc "$GUI_BIN"
  check_max_glibc "$CLI_BIN"
fi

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
  local use_xvfb=0
  if [[ -z "${DISPLAY:-}" && -z "${WAYLAND_DISPLAY:-}" ]]; then
    if ! command -v xvfb-run >/dev/null 2>&1; then
      echo "error: --check-window-idle requires DISPLAY/WAYLAND_DISPLAY or xvfb-run on Linux" >&2
      exit 1
    fi
    use_xvfb=1
  fi
  mkdir -p "$idle_dir" "$idle_dir/portable" "$idle_dir/config"
  chmod 0700 "$idle_dir" "$idle_dir/config"
  echo "==> smoke-testing real desktop window launch + ${idle_secs}s idle CPU ceiling (<= ${max_cpu_pct}%)"
  python3 - "$gui_bin" "$project_file" "$idle_dir" "$use_xvfb" "$idle_secs" "$max_cpu_pct" <<'PY'
import json
import os
import signal
import socket
import subprocess
import sys
import time

gui_bin, project_file, idle_dir, use_xvfb_raw, idle_secs_raw, max_cpu_raw = sys.argv[1:7]
use_xvfb = use_xvfb_raw == "1"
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
env["XDG_CONFIG_HOME"] = cfg_dir
env["XDG_DATA_HOME"] = os.path.join(idle_dir, "data")
os.makedirs(env["XDG_DATA_HOME"], exist_ok=True)
cmd = [gui_bin, "--portable-dir", portable_dir, "--control", str(port), "--window", project_file]
if use_xvfb:
    env.setdefault("WGPU_BACKEND", "gl")
    env.setdefault("LIBGL_ALWAYS_SOFTWARE", "1")
    cmd = ["xvfb-run", "-a", *cmd]


def read_proc_cpu_seconds(pid: int) -> float:
    clk = os.sysconf("SC_CLK_TCK")
    with open(f"/proc/{pid}/stat", "r", encoding="utf-8") as fh:
        raw = fh.read()
    after_comm = raw[raw.rfind(")") + 2 :].split()
    utime = int(after_comm[11])
    stime = int(after_comm[12])
    return (utime + stime) / float(clk)


def find_target_pid(root_pid: int) -> int:
    if not use_xvfb:
        return root_pid
    children = {}
    comms = {}
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        pid = int(entry)
        try:
            with open(f"/proc/{pid}/stat", "r", encoding="utf-8") as fh:
                raw = fh.read()
            lpar = raw.find("(")
            rpar = raw.rfind(")")
            comm = raw[lpar + 1 : rpar]
            ppid = int(raw[rpar + 2 :].split()[1])
        except OSError:
            continue
        comms[pid] = comm
        children.setdefault(ppid, []).append(pid)
    stack = [root_pid]
    seen = set()
    while stack:
        cur = stack.pop()
        if cur in seen:
            continue
        seen.add(cur)
        if comms.get(cur) == "curvebook":
            return cur
        stack.extend(children.get(cur, ()))
    return root_pid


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
        target_pid = find_target_pid(proc.pid)
        cpu_before = read_proc_cpu_seconds(target_pid)
        wall_before = time.monotonic()
        time.sleep(idle_secs)
        cpu_after = read_proc_cpu_seconds(target_pid)
        wall_elapsed = max(time.monotonic() - wall_before, 0.001)
        cpu_pct = 100.0 * max(0.0, cpu_after - cpu_before) / wall_elapsed
        print(f"==> window idle CPU sample: pid={target_pid} cpu={cpu_after - cpu_before:.3f}s wall={wall_elapsed:.2f}s avg={cpu_pct:.1f}% (limit={max_cpu_pct:.1f}%)")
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

SMOKE_PROJECT=""
if [[ "$SKIP_HEADLESS" -eq 0 ]]; then
  smoke_cli_project_and_exports "$CLI_BIN" "$WORK/smoke-project"
  SMOKE_PROJECT="$WORK/smoke-project/smoke.curvebook"
fi

echo "==> smoke-testing install.sh and uninstall.sh in isolated HOME"
INSTALL_HOME="$WORK/install-home"
INSTALL_CONFIG="$WORK/install-config"
mkdir -p "$INSTALL_HOME"
mkdir -p "$INSTALL_HOME/.local" "$INSTALL_HOME/.local/share" "$INSTALL_CONFIG" "$INSTALL_CONFIG/curvebook"
chmod 0700 "$INSTALL_HOME/.local" "$INSTALL_HOME/.local/share" "$INSTALL_CONFIG" "$INSTALL_CONFIG/curvebook"
printf '{"theme":"light"}\n' >"$INSTALL_CONFIG/curvebook/preferences.json"

HOME="$INSTALL_HOME" XDG_DATA_HOME="$INSTALL_HOME/.local/share" XDG_CONFIG_HOME="$INSTALL_CONFIG" \
  "$INSTALL_SH"

INSTALLED_GUI="$INSTALL_HOME/.local/bin/curvebook"
INSTALLED_CLI="$INSTALL_HOME/.local/bin/curvebook-cli"
INSTALLED_DESKTOP="$INSTALL_HOME/.local/share/applications/org.curvebook.CurveBook.desktop"
INSTALLED_UNINSTALL="$INSTALL_HOME/.local/share/curvebook/uninstall.sh"
[[ -x "$INSTALLED_GUI" ]] || { echo "error: install.sh did not install $INSTALLED_GUI" >&2; exit 1; }
[[ -x "$INSTALLED_CLI" ]] || { echo "error: install.sh did not install $INSTALLED_CLI" >&2; exit 1; }
[[ -f "$INSTALLED_DESKTOP" ]] || { echo "error: install.sh did not install $INSTALLED_DESKTOP" >&2; exit 1; }
[[ -x "$INSTALLED_UNINSTALL" ]] || { echo "error: install.sh did not install $INSTALLED_UNINSTALL" >&2; exit 1; }
if ! grep -Fq "Exec=$INSTALLED_GUI -- %F" "$INSTALLED_DESKTOP" &&
  ! grep -Fq "Exec=\"$INSTALLED_GUI\" -- %F" "$INSTALLED_DESKTOP"; then
  echo "error: installed desktop entry did not rewrite Exec= to $INSTALLED_GUI" >&2
  exit 1
fi
if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$INSTALLED_DESKTOP"
fi

"$INSTALLED_GUI" --version
"$INSTALLED_CLI" --version
if [[ "$SKIP_HEADLESS" -eq 0 ]]; then
  HOME="$INSTALL_HOME" XDG_CONFIG_HOME="$INSTALL_CONFIG" XDG_DATA_HOME="$INSTALL_HOME/.local/share" \
    "$INSTALLED_GUI" --headless-once
  HOME="$INSTALL_HOME" XDG_CONFIG_HOME="$INSTALL_CONFIG" XDG_DATA_HOME="$INSTALL_HOME/.local/share" \
    "$INSTALLED_GUI" --headless-once "$SMOKE_PROJECT"
fi
if [[ "$CHECK_WINDOW_IDLE" -eq 1 ]]; then
  smoke_window_idle "$INSTALLED_GUI" "$SMOKE_PROJECT" "$WORK/idle-check"
fi

HOME="$INSTALL_HOME" XDG_DATA_HOME="$INSTALL_HOME/.local/share" XDG_CONFIG_HOME="$INSTALL_CONFIG" \
  "$INSTALLED_UNINSTALL"
for removed in "$INSTALLED_GUI" "$INSTALLED_CLI" "$INSTALLED_DESKTOP" "$INSTALLED_UNINSTALL" "$INSTALL_HOME/.local/share/doc/curvebook"; do
  if [[ -e "$removed" ]]; then
    echo "error: uninstall.sh left behind $removed" >&2
    exit 1
  fi
done
[[ -f "$INSTALL_CONFIG/curvebook/preferences.json" ]] || {
  echo "error: uninstall.sh removed user config $INSTALL_CONFIG/curvebook/preferences.json" >&2
  exit 1
}

echo "==> Linux tarball smoke test passed"
