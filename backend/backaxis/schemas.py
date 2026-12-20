"""Request models shared by the API and the services."""

from __future__ import annotations

from typing import Any, Literal

from pydantic import BaseModel, Field, field_validator

from .engine import EngineConfig

Timeframe = Literal["15m", "1h", "4h", "1d", "1wk"]


class BacktestRequest(BaseModel):
    symbol: str = Field(..., min_length=1, max_length=64)
    timeframe: Timeframe = "1d"
    start: str | None = None  # ISO date
    end: str | None = None
    strategy: str = "ma_cross"
    params: dict[str, Any] = Field(default_factory=dict)
    initial_capital: float = Field(10_000.0, gt=0)
    commission_pct: float = Field(0.1, ge=0, le=10)
    slippage_pct: float = Field(0.05, ge=0, le=10)
    position_size_pct: float = Field(100.0, gt=0, le=100)
    stop_loss_pct: float | None = Field(None, ge=0, le=99)
    take_profit_pct: float | None = Field(None, ge=0, le=10_000)
    refresh: bool = False
    label: str | None = None

    @field_validator("symbol")
    @classmethod
    def _strip(cls, v: str) -> str:
        return v.strip()

    def engine_config(self) -> EngineConfig:
        return EngineConfig(
            initial_capital=self.initial_capital,
            commission=self.commission_pct / 100.0,
            slippage=self.slippage_pct / 100.0,
            position_size=self.position_size_pct / 100.0,
            stop_loss=(self.stop_loss_pct / 100.0) if self.stop_loss_pct else None,
            take_profit=(self.take_profit_pct / 100.0) if self.take_profit_pct else None,
        )


class CompareRequest(BaseModel):
    runs: list[BacktestRequest] = Field(..., min_length=1, max_length=12)


class GridAxis(BaseModel):
    key: str
    start: float
    stop: float
    step: float = Field(..., gt=0)

    def values(self) -> list[float]:
        out: list[float] = []
        v = self.start
        guard = 0
        while v <= self.stop + 1e-9 and guard < 500:
            out.append(round(v, 10))
            v += self.step
            guard += 1
        return out


class OptimizeRequest(BaseModel):
    base: BacktestRequest
    x: GridAxis
    y: GridAxis | None = None
    metric: str = "sharpe"


class CsvImportRequest(BaseModel):
    name: str = Field(..., min_length=1, max_length=128)
    content: str = Field(..., min_length=10)
    timeframe: Timeframe | None = None


class SaveBacktestRequest(BaseModel):
    name: str = Field(..., min_length=1, max_length=120)
    request: BacktestRequest
    summary: dict[str, Any] = Field(default_factory=dict)


class SeriesRef(BaseModel):
    symbol: str
    timeframe: Timeframe
