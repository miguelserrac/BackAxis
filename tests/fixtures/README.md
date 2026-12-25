# Reference fixtures

Inputs and outputs recorded from the original Python engine (commit `8e0c2d5`, Python 3.13), with the
corrections of `python-fixes.patch`. They are the specification that the Rust engine is tested against.

* Everything comes from fixed seeds or from the bundled demo dataset.
* `series/*.json.gz` are the inputs (`t` in UTC seconds, `o h l c v`); `series/provider/*` are the
  series served by the offline data provider listed in `provider.json.gz`.
* `providers/` holds real answers of Yahoo Finance and the exchanges together with the candles that
  `yfinance` and `ccxt` obtained from them; `store/` a database and backup files written by the Python
  releases; `server/` recorded sessions of the HTTP API and the MCP server.
* Non-finite numbers are the strings `"nan"`, `"inf"` and `"-inf"`; `null` means Python `None`.
  Signals are lists of the bar indexes where they are true.
* Wall-clock values (elapsed times, run ids, log offsets) are removed or replaced by `<T>`.

The Python engine and the scripts that wrote these files are in commit `ea2002e` (`backend/` and
`tests/reference/`). To run them again:

```bash
git worktree add ../backaxis-python ea2002e
cd ../backaxis-python
git apply ../BackAxis/tests/fixtures/python-fixes.patch
python -m pip install -r backend/requirements-dev.txt
python tests/reference/export_fixtures.py
```

The patch corrects the defects of the Python engine that are marked as fixed in
`docs/migration-notes.md`. Without it the scripts write the original results. To correct another defect,
fix it in both implementations and record the fixtures again.

The scanner stores the day of the recording in an error message: `RECORDED_AT` in the tests is that
moment (run the scripts with `faketime '2026-12-24 18:30:00'` to keep it).

Never edit a fixture by hand to make a test pass.

## Added after the recording

The Python engine never had these fields. They were inserted with a script that takes them from the
answers of the Rust engine and leaves every other recorded value as it was; their own tests check them
against reference values.

| Release | Files | Added |
| --- | --- | --- |
| 0.9.0 | `optimize`, `server/api`, `server/mcp` | `dsr`, `pbo`, and the warnings of a low deflated Sharpe ratio and of a high probability of overfitting |
| 0.9.0 | `server/api` | `trials` in the backup, the restore and the diagnostics; `schema_version` and `schema` are 5 |
| 0.9.0 | `backtest`, `montecarlo`, `server/api` | `run_key` in `reproducibility` |
| 0.9.0 | `optimize`, `walkforward`, `server/api` | `reproducibility`; `dsr_base` and `best_run_key` in the grids |
| 0.9.0 | `server/api` | `crises` in the backtests |
