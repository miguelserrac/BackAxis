"""Build the BackAxis engine sidecar with PyInstaller.

Produces a one-folder bundle (fast start-up: nothing is extracted at launch) and
copies it to ``src-tauri/engine/`` where Tauri picks it up as an app resource.

    python backend/build_sidecar.py
"""

from __future__ import annotations

import shutil
import sys
from pathlib import Path

import PyInstaller.__main__

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
NAME = "backaxis-engine"
DIST = HERE / "dist"
BUILD = HERE / "build"
TAURI_ENGINE_DIR = ROOT / "src-tauri" / "engine"


def main() -> None:
    args = [
        str(HERE / "main.py"),
        "--name", NAME,
        "--onedir",
        "--noconfirm",
        "--clean",
        "--console",  # the shell starts it with CREATE_NO_WINDOW, so no console is shown
        "--distpath", str(DIST),
        "--workpath", str(BUILD),
        "--specpath", str(BUILD),
        "--paths", str(HERE),
        "--collect-submodules", "uvicorn",
        "--collect-submodules", "backaxis",
        # Bundled synthetic demo dataset (first launch works offline).
        "--collect-data", "backaxis",
        # MCP server (Streamable HTTP + stdio): SDK, wire types and the metadata they read at runtime
        "--collect-submodules", "mcp.server",
        "--collect-submodules", "mcp.shared",
        "--collect-submodules", "mcp.os",
        "--collect-submodules", "mcp_types",
        "--collect-submodules", "sse_starlette",
        "--collect-data", "jsonschema_specifications",
        "--copy-metadata", "mcp",
        "--copy-metadata", "mcp-types",
        "--copy-metadata", "opentelemetry-api",
        "--exclude-module", "mcp.cli",
        "--collect-data", "certifi",
        # IANA time zones for exchange-clock session filters (Windows has no system tz database).
        "--collect-data", "tzdata",
        "--collect-all", "curl_cffi",
        "--copy-metadata", "yfinance",
        "--hidden-import", "multiprocessing",
        "--exclude-module", "tkinter",
        "--exclude-module", "matplotlib",
        "--exclude-module", "IPython",
        "--exclude-module", "pytest",
        "--exclude-module", "PyInstaller",
        # Optional extras pulled in transitively but never used by the engine
        "--exclude-module", "PIL",
        "--exclude-module", "lxml",
        "--exclude-module", "uvloop",
        "--exclude-module", "scipy",
        "--exclude-module", "pyarrow",
        "--exclude-module", "IPython",
        "--exclude-module", "jedi",
    ]
    PyInstaller.__main__.run(args)

    bundle = DIST / NAME
    exe = bundle / (NAME + (".exe" if sys.platform == "win32" else ""))
    if not exe.exists():
        raise SystemExit(f"Build failed: {exe} not found")

    # Replace previous engine files, keep the placeholder README for clean checkouts.
    TAURI_ENGINE_DIR.mkdir(parents=True, exist_ok=True)
    for item in TAURI_ENGINE_DIR.iterdir():
        if item.name == "README.md":
            continue
        shutil.rmtree(item) if item.is_dir() else item.unlink()
    shutil.copytree(bundle, TAURI_ENGINE_DIR, dirs_exist_ok=True)
    size = sum(f.stat().st_size for f in TAURI_ENGINE_DIR.rglob("*") if f.is_file())
    print(f"\nEngine bundle copied to {TAURI_ENGINE_DIR} ({size / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
