# Reference exporter

`export_fixtures.py` runs the original Python engine (commit `8e0c2d5`, dependency versions in
`backend/requirements.lock`, Python 3.13) and writes its inputs and outputs to `tests/fixtures/`.
Those files are the specification the Rust engine is tested against.

```
python -m pip install -r backend/requirements-dev.txt
python tests/reference/export_fixtures.py          # about 20 s, no network
```

* Everything comes from fixed seeds or from the bundled demo dataset, and regenerating the files
  gives the same bytes.
* `series/*.json.gz` are the inputs (`t` in UTC seconds, `o h l c v`); `series/provider/*` are the
  series served by the offline data provider listed in `provider.json.gz`.
* Non-finite numbers are the strings `"nan"`, `"inf"` and `"-inf"`; `null` means Python `None`.
  Signals are lists of the bar indexes where they are true.
* Wall-clock values (elapsed times, run ids, log offsets) are removed or replaced by `<T>`.

`record_providers.py` needs the network and records answers of Yahoo Finance and the exchanges;
`export_csv.py` covers the CSV importer and `export_store.py` writes a database and backup files as
the Python releases did. Their output goes to `tests/fixtures/providers/` and `tests/fixtures/store/`.

Never edit a fixture by hand to make a Rust test pass.
