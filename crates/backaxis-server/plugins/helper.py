"""Runs the user's strategy plugins for BackAxis in their own Python installation.

The engine starts this script and talks to it over standard input and output. Every message is a
4-byte length, a JSON header and the binary block announced by its "bytes" field. The helper only
computes signals: it receives candles and parameters and returns entries and exits. It ends when
the engine closes its standard input.
"""

import collections
import importlib.util
import inspect
import json
import os
import platform
import re
import struct
import sys

# Whatever a plugin prints goes to the log, never into the protocol.
OUT = os.fdopen(os.dup(1), "wb")
os.dup2(2, 1)
IN = sys.stdin.buffer
# "python -c" puts the working directory first in the search path.
sys.path[:] = [p for p in sys.path if p]

SHAPES = "signals() must return a dict with 'entries' and 'exits'"
NAMES = ("entries", "exits", "short_entries", "short_exits")
#: Must match FRAMES in plugins.rs.
KEEP_FRAMES = 4

modules = {}
frames = collections.OrderedDict()


def read(n):
    data = IN.read(n)
    if len(data) < n:
        sys.exit(0)
    return data


def receive():
    header = json.loads(read(struct.unpack("<I", read(4))[0]))
    return header, read(header.get("bytes", 0))


def send(header, block=b""):
    text = json.dumps({**header, "bytes": len(block)}, default=str).encode("utf-8")
    OUT.write(struct.pack("<I", len(text)) + text + block)
    OUT.flush()


def load(path):
    """Imports a plugin and returns its description and a function (df, params) -> signals."""
    stem = os.path.splitext(os.path.basename(path))[0]
    spec = importlib.util.spec_from_file_location("backaxis_user_" + re.sub(r"\W", "_", stem), path)
    if spec is None or spec.loader is None:
        raise ValueError("Cannot import file")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    meta = getattr(module, "STRATEGY", None)
    fn = getattr(module, "signals", None)
    if not isinstance(meta, dict) or "name" not in meta:
        raise ValueError("Missing STRATEGY dict with a 'name'")
    if not callable(fn):
        raise ValueError("Missing signals(df, params) function")
    kinds = (inspect.Parameter.POSITIONAL_ONLY, inspect.Parameter.POSITIONAL_OR_KEYWORD)
    count = sum(p.kind in kinds for p in inspect.signature(fn).parameters.values())
    if count not in (2, 3):
        raise ValueError("signals() must accept (df, params) or (df, params, ctx)")
    params = [
        {
            "key": str(p["key"]),
            "label": str(p.get("label", p["key"])),
            "type": str(p.get("type", "float")),
            "default": p.get("default", 0),
            "min": p.get("min"),
            "max": p.get("max"),
            "step": p.get("step"),
            "options": p.get("options"),
            "help": "",
        }
        for p in meta.get("params", []) or []
    ]
    description = {
        "name": str(meta["name"]),
        "category": str(meta.get("category", "Custom")),
        "description": str(meta.get("description", "")),
        "params": params,
    }

    def run(df, values):
        res = fn(df, values, {}) if count == 3 else fn(df, values)
        if not isinstance(res, dict) or "entries" not in res or "exits" not in res:
            raise ValueError(SHAPES)
        entries, exits = clean(res["entries"], df), clean(res["exits"], df)
        short = [res.get(name) for name in NAMES[2:]]
        return [entries, exits] + [None if s is None else clean(s, df) for s in short]

    return description, run


def clean(s, df):
    if not isinstance(s, pd.Series):
        s = pd.Series(np.asarray(s, dtype=bool), index=df.index)
    return s.reindex(df.index).fillna(False).astype(bool)


def resolve(params):
    """Default value of each parameter, as the engine passes them."""
    out = {}
    for p in params:
        v = p["default"]
        if p["type"] == "int":
            v = int(round(float(v)))
        elif p["type"] == "float":
            v = float(v)
        elif p["type"] == "choice":
            v = str(v)
            if p["options"] and v not in p["options"]:
                v = p["default"]
        if p["min"] is not None and p["type"] != "choice":
            v = max(v, type(v)(p["min"]))
        if p["max"] is not None and p["type"] != "choice":
            v = min(v, type(v)(p["max"]))
        out[p["key"]] = v
    return out


def check(path):
    """Loads a plugin and runs it once on synthetic candles."""
    description, run = load(path)
    n = 300
    close = 100 * np.exp(np.cumsum(np.random.default_rng(0).normal(0, 0.01, n)))
    index = pd.date_range("2020-01-01", periods=n, freq="D", tz="UTC")
    df = pd.DataFrame({"open": close, "high": close * 1.01, "low": close * 0.99, "close": close, "volume": 1000.0},
                      index=index)
    for name, s in zip(NAMES, run(df, resolve(description["params"]))):
        if s is not None and len(s) != n:
            raise ValueError(f"'{name}' must have one value per bar")
    modules[path] = run
    return description


def keep_frame(header, block):
    n = header["rows"]
    ts = np.frombuffer(block, dtype="<i8", count=n)
    values = np.frombuffer(block, dtype="<f8", offset=8 * n).reshape(5, n)
    columns = dict(zip(("open", "high", "low", "close", "volume"), values))
    frames[header["frame"]] = pd.DataFrame(columns, index=pd.to_datetime(ts, unit="s", utc=True))
    while len(frames) > KEEP_FRAMES:
        frames.popitem(last=False)


def signals(header):
    path = header["path"]
    if path not in modules:
        modules[path] = load(path)[1]
    # A copy, so a plugin that adds columns does not change the next run.
    out = modules[path](frames[header["frame"]].copy(), header["params"])
    block = b"".join(s.to_numpy(dtype="u1").tobytes() for s in out if s is not None)
    return {"short": [s is not None for s in out[2:]]}, block


try:
    import numpy as np
    import pandas as pd

    ready = {"pandas": pd.__version__, "numpy": np.__version__}
except ImportError as exc:
    ready = {"error": str(exc)}
send({**ready, "python": platform.python_version()})

while "error" not in ready:
    request, data = receive()
    try:
        if request["op"] == "frame":
            keep_frame(request, data)
        elif request["op"] == "check":
            send(check(request["path"]))
        else:
            send(*signals(request))
    except Exception as exc:  # the plugin is the user's code: any error is theirs to see
        send({"error": str(exc), "type": type(exc).__name__})
