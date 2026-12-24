"""CSV files as users have them, with what the Python importer makes of each one."""

from __future__ import annotations

import common  # noqa: F401 - sets the import path

from backaxis.data.cache import to_unix
from backaxis.data.providers import DataError, infer_timeframe, parse_csv

HEAD = "Date,Open,High,Low,Close,Volume\n"


def bars(dates, sep=",", vol=True):
    rows = [[d, 100 + i, 102.5 + i, 99.25 + i, 101 + i] + ([1000 + i] if vol else []) for i, d in enumerate(dates)]
    return "".join(sep.join(map(str, r)) + "\n" for r in rows)


D = ["2024-01-02", "2024-01-03", "2024-01-04", "2024-01-05"]
CASES = {
    "plain": HEAD + bars(D),
    "crlf": (HEAD + bars(D)).replace("\n", "\r\n"),
    "no_final_newline": (HEAD + bars(D)).rstrip("\n"),
    "bom": "\ufeff" + HEAD + bars(D),
    "semicolon": HEAD.replace(",", ";") + bars(D, ";"),
    "tab": HEAD.replace(",", "\t") + bars(D, "\t"),
    "pipe": HEAD.replace(",", "|") + bars(D, "|"),
    "quoted": '"Date","Open","High","Low","Close","Volume"\n' + "".join(f'"{d}","100.5","101","99","100.75","1,234"\n' for d in D),
    "no_volume": "date,open,high,low,close\n" + bars(D, vol=False),
    "upper_and_spaces": " DATE , OPEN , HIGH , LOW , CLOSE , VOLUME \n" + bars(D),
    "spaces_after_comma": "Date, Open, High, Low, Close, Volume\n" + bars(D, ", "),
    "extra_columns": "Symbol,Timestamp,Open,High,Low,Close,Adj Close,Volume\n" + "".join(f"X,{d},1,2,0.5,1.5,1.4,10\n" for d in D),
    "open_time_ms": "Open Time,Open,High,Low,Close,Volume\n" + bars([1704067200000 + k * 3600000 for k in range(5)]),
    "epoch_seconds": "timestamp;open;high;low;close\n" + bars([1704067200 + k * 900 for k in range(5)], ";", vol=False),
    "epoch_float": "time,open,high,low,close\n" + bars([1704067200.0 + k * 14400 for k in range(5)], vol=False),
    "compact_dates": HEAD + bars([20240102, 20240103, 20240104]),
    "datetime_space": HEAD + bars(["2024-01-02 09:30:00", "2024-01-02 10:30:00", "2024-01-02 11:30:00"]),
    "datetime_t_z": HEAD + bars(["2024-01-02T09:30:00Z", "2024-01-02T10:30:00Z", "2024-01-02T11:30:00Z"]),
    "datetime_offset": HEAD + bars(["2024-01-02 09:30:00-05:00", "2024-01-02 10:30:00-05:00", "2024-01-02 11:30:00-05:00"]),
    "datetime_minutes": HEAD + bars(["2024-01-02 09:30", "2024-01-02 09:45", "2024-01-02 10:00"]),
    "datetime_fraction": HEAD + bars(["2024-01-02 09:30:00.500", "2024-01-02 09:45:00.500", "2024-01-02 10:00:00.500"]),
    "mixed_date_and_time": HEAD + bars(["2024-01-02", "2024-01-03 00:00:00", "2024-01-04"]),
    "us_dates": HEAD + bars(["01/02/2024", "01/03/2024", "01/04/2024"]),
    "us_dates_then_day_first": HEAD + bars(["01/02/2024", "13/02/2024", "14/02/2024"]),
    "day_first": HEAD + bars(["13/01/2024", "14/01/2024", "15/01/2024", "02/02/2024"]),
    "us_datetime": HEAD + bars(["01/02/2024 09:30", "01/02/2024 10:30", "01/02/2024 11:30"]),
    "us_12_hours": HEAD + bars(["01/02/2024 09:30 AM", "01/02/2024 01:30 PM", "01/02/2024 02:30 PM"]),
    "slash_iso": HEAD + bars(["2024/01/02", "2024/01/03", "2024/01/04"]),
    "dash_day_first": HEAD + bars(["13-01-2024", "14-01-2024", "15-01-2024"]),
    "dash_month_first": HEAD + bars(["01-02-2024", "01-03-2024", "01-04-2024"]),
    "dots": HEAD + bars(["13.01.2024", "14.01.2024", "15.01.2024"]),
    "short_year": HEAD + bars(["01/02/24", "01/03/24", "01/04/24"]),
    "month_name": '"Date","Open","High","Low","Close"\n' + "".join(f'"Jan {d:02d}, 2024","1","2","0.5","1.5"\n' for d in (2, 3, 4)),
    "month_name_long": '"Date","Open","High","Low","Close"\n' + "".join(f'"January {d}, 2024","1","2","0.5","1.5"\n' for d in (2, 3, 4)),
    "day_month_name": HEAD + bars(["02-Jan-2024", "03-Jan-2024", "04-Jan-2024"]),
    "day_month_name_spaces": HEAD + bars(["2 Jan 2024", "3 Jan 2024", "4 Jan 2024"]),
    "weekly": HEAD + bars(["2024-01-01", "2024-01-08", "2024-01-15"]),
    "unsorted_and_repeated": HEAD + bars(["2024-01-04", "2024-01-02", "2024-01-03", "2024-01-02"]),
    "empty_cells": HEAD + "2024-01-02,1,2,0.5,1.5,10\n2024-01-03,,2,0.5,1.5,10\n2024-01-04,1,2,0.5,1.5,\n2024-01-05,1,2,0.5,1.5,10\n",
    "missing_words": HEAD + "2024-01-02,1,2,0.5,1.5,10\n2024-01-03,null,2,0.5,1.5,10\n2024-01-04,N/A,2,0.5,1.5,1\n2024-01-05,abc,2,0.5,1.5,10\n",
    "bad_date_row": HEAD + "2024-01-02,1,2,0.5,1.5,10\nTotal,1,2,0.5,1.5,10\n2024-01-05,1,2,0.5,1.5,10\n",
    "thousands": HEAD + '2024-01-02,"1,000.5",1001,999,1000,10\n2024-01-03,1000,1001,999,1000,10\n',
    "blank_lines": HEAD + "\n2024-01-02,1,2,0.5,1.5,10\n\n2024-01-03,1,2,0.5,1.5,10\n\n",
    "short_rows": HEAD + "2024-01-02,1,2,0.5,1.5\n2024-01-03,1,2,0.5,1.5,10\n",
    "long_row": HEAD + "2024-01-02,1,2,0.5,1.5,10\n2024-01-03,1,2,0.5,1.5,10,99\n",
    "trailing_commas": HEAD + "2024-01-02,1,2,0.5,1.5,10,\n2024-01-03,1,2,0.5,1.5,10,\n",
    "bad_ohlc": HEAD + "2024-01-02,10,9,11,10.5,1\n2024-01-03,10,12,9,-1,1\n2024-01-04,0,12,9,10,1\n2024-01-05,10,12,9,11,1\n",
    "scientific": HEAD + "2024-01-02,1e2,1.1e2,9e1,1.05E+2,1e6\n2024-01-03,1e2,1.1e2,9e1,1.05E+2,1e6\n",
    "no_date": "foo,bar\n1,2\n3,4",
    "missing_columns": "date,open,close\n2024-01-02,1,2\n",
    "header_only": HEAD,
    "empty": "",
    "only_text": "hello world\n",
}


def main() -> None:
    out = {}
    for name, text in CASES.items():
        try:
            df = parse_csv(text)
            res = {"t": to_unix(df.index), **{c[0]: df[c] for c in ("open", "high", "low", "close", "volume")},
                   "repairs": df.attrs.get("repairs"), "timeframe": infer_timeframe(df)}
            out[name] = {"csv": text, "ok": res}
            print(name, len(df), res["timeframe"], str(df.index[0]), df.attrs.get("repairs"))
        except DataError as exc:
            out[name] = {"csv": text, "error": str(exc)}
            print(name, "ERROR", exc)
    common.write("providers/csv", out)


if __name__ == "__main__":
    main()
