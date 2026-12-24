# Reference fixtures

Inputs and outputs recorded from the original Python engine (commit `8e0c2d5`, Python 3.13). They are
the specification that the Rust engine is tested against.

* Everything comes from fixed seeds or from the bundled demo dataset.
* `series/*.json.gz` are the inputs (`t` in UTC seconds, `o h l c v`); `series/provider/*` are the
  series served by the offline data provider listed in `provider.json.gz`.
* `providers/` holds real answers of Yahoo Finance and the exchanges together with the candles that
  `yfinance` and `ccxt` obtained from them; `store/` a database and backup files written by the Python
  releases; `server/` recorded sessions of the HTTP API and the MCP server.
* Non-finite numbers are the strings `"nan"`, `"inf"` and `"-inf"`; `null` means Python `None`.
  Signals are lists of the bar indexes where they are true.
* Wall-clock values (elapsed times, run ids, log offsets) are removed or replaced by `<T>`.

The Python engine and the scripts that wrote these files are in commit `778ec30` (`backend/` and
`tests/reference/`). To run them again:

```bash
git worktree add ../backaxis-python 778ec30
cd ../backaxis-python
python -m pip install -r backend/requirements-dev.txt
python tests/reference/export_fixtures.py
```

Never edit a fixture by hand to make a test pass.
