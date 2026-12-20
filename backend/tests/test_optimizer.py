from __future__ import annotations

from backaxis.optimizer import run_optimization
from backaxis.schemas import OptimizeRequest


def test_parallel_matches_serial(market_data):
    req = OptimizeRequest.model_validate({
        "base": {"symbol": "SPY", "timeframe": "1d", "start": "2015-01-01", "end": "2022-12-31", "strategy": "rsi_reversion"},
        "x": {"key": "period", "start": 5, "stop": 25, "step": 2},
        "y": {"key": "oversold", "start": 20, "stop": 40, "step": 5},
    })
    serial = run_optimization(market_data, req, max_workers=1)
    parallel = run_optimization(market_data, req, max_workers=2)
    assert serial["combinations"] == parallel["combinations"] == 11 * 5
    assert "process" in parallel["mode"] or "thread" in parallel["mode"]
    for a, b in zip(serial["cells"], parallel["cells"]):
        assert a == b
