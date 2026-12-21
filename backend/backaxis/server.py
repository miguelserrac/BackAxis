"""Sidecar entry point: ``python -m backaxis --port 8765``.

The desktop shell starts this process on a localhost port and passes its own
PID with ``--parent-pid``; a watchdog thread terminates the engine if the shell
disappears (crash, task kill), so no orphan processes are left behind.

``--mcp`` starts the same executable as an MCP server over stdio instead of the
HTTP engine (no window, no port), for MCP clients that launch their servers.
The engine only ever listens on the loopback interface.
"""

from __future__ import annotations

import argparse
import logging
import os
import sys
import threading
import time


def _ensure_streams() -> None:
    # Windowed/frozen builds may start without stdio handles.
    if sys.stdout is None:
        sys.stdout = open(os.devnull, "w")
    if sys.stderr is None:
        sys.stderr = open(os.devnull, "w")


def _pid_alive(pid: int) -> bool:
    if pid <= 0:
        return True
    if sys.platform == "win32":
        import ctypes

        PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
        STILL_ACTIVE = 259
        kernel32 = ctypes.windll.kernel32
        handle = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
        if not handle:
            return False
        try:
            code = ctypes.c_ulong()
            if not kernel32.GetExitCodeProcess(handle, ctypes.byref(code)):
                return False
            return code.value == STILL_ACTIVE
        finally:
            kernel32.CloseHandle(handle)
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def _watch_parent(pid: int, interval: float = 2.0) -> None:
    def loop() -> None:
        while True:
            time.sleep(interval)
            if not _pid_alive(pid):
                logging.getLogger("backaxis").info("Parent process %s gone, shutting down", pid)
                os._exit(0)

    threading.Thread(target=loop, name="parent-watchdog", daemon=True).start()


LOOPBACK = ("127.0.0.1", "localhost", "::1")


def main(argv: list[str] | None = None) -> None:
    _ensure_streams()
    parser = argparse.ArgumentParser(prog="backaxis-engine", description="BackAxis quantitative engine")
    parser.add_argument("--host", default="127.0.0.1", help="Loopback address to listen on (127.0.0.1, localhost or ::1)")
    parser.add_argument("--port", type=int, default=int(os.environ.get("BACKAXIS_PORT", "8765")))
    parser.add_argument("--data-dir", default=None, help="Directory for backaxis_cache.db")
    parser.add_argument("--log-dir", default=None, help="Directory for the rotating backend.log (default: <data dir>/logs)")
    parser.add_argument("--parent-pid", type=int, default=0)
    parser.add_argument("--log-level", default="info")
    parser.add_argument("--mcp", action="store_true", help="Serve the MCP tools over stdio instead of starting the HTTP engine")
    args = parser.parse_args(argv)

    if args.host not in LOOPBACK:
        parser.error(f"--host must be a loopback address ({', '.join(LOOPBACK)}); the engine is never exposed to the network")

    from .config import set_data_dir

    if args.data_dir:
        set_data_dir(args.data_dir)

    # Rotating backend.log + stderr. stdout carries the protocol in --mcp mode, so the
    # stream handler always writes to stderr (the desktop shell captures it).
    from .diagnostics import setup_logging

    try:
        setup_logging(args.log_dir, args.log_level, stream=sys.stderr)
    except Exception as exc:  # never block the engine on logging
        logging.basicConfig(level=args.log_level.upper(), stream=sys.stderr)
        logging.getLogger("backaxis").warning("Rotating log unavailable: %s", exc)
    if args.parent_pid:
        _watch_parent(args.parent_pid)

    if args.mcp:
        from .mcp_server import run_stdio

        run_stdio()
        return

    import uvicorn

    from .api import create_app

    app = create_app(port=args.port, log_dir=args.log_dir)
    print(f"BACKAXIS_ENGINE_READY http://{args.host}:{args.port}", flush=True)
    uvicorn.run(app, host=args.host, port=args.port, log_level=args.log_level, access_log=False, log_config=None)


if __name__ == "__main__":
    main()
