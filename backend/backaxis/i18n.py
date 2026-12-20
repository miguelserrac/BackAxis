"""Per-request translation of engine messages (execution log lines and errors).

The UI sends ``Accept-Language: es`` or ``en``; a middleware stores it in a
context variable and :func:`tr` renders the message in that language. English
templates double as translation keys, so untranslated text degrades gracefully.
"""

from __future__ import annotations

from contextvars import ContextVar

SUPPORTED = ("en", "es")
_lang: ContextVar[str] = ContextVar("backaxis_lang", default="en")

ES: dict[str, str] = {
    # data service
    "{exchange} unavailable, data served by {used}": "{exchange} no disponible; datos servidos por {used}",
    "Imported series {symbol} not found in cache; import the CSV again": "La serie importada {symbol} no está en la caché; vuelve a importar el CSV",
    "Unsupported timeframe '{timeframe}'. Use one of {options}": "Temporalidad '{timeframe}' no admitida. Usa una de {options}",
    "Start date must be before end date": "La fecha de inicio debe ser anterior a la fecha de fin",
    "Loaded {n} candles for {symbol} from imported CSV": "{n} velas de {symbol} cargadas desde el CSV importado",
    "Cache hit: {symbol} {timeframe} served from local SQLite": "Acierto de caché: {symbol} {timeframe} servido desde SQLite local",
    "Downloading {symbol} {timeframe} {start} → {end} ({source})": "Descargando {symbol} {timeframe} {start} → {end} ({source})",
    "{error}. Using cached data only.": "{error}. Se usan solo los datos en caché.",
    "Stored {n} candles in cache": "{n} velas guardadas en caché",
    "No data for {symbol} ({timeframe}) between {start} and {end}": "No hay datos de {symbol} ({timeframe}) entre {start} y {end}",
    "{n} candles ready ({start} → {end})": "{n} velas listas ({start} → {end})",
    # providers
    "Yahoo Finance request failed for {symbol}: {error}": "La petición a Yahoo Finance ha fallado para {symbol}: {error}",
    "Unknown exchange '{name}'": "Exchange desconocido '{name}'",
    "Crypto data unavailable. {details}": "Datos de cripto no disponibles. {details}",
    "Could not read CSV: {error}": "No se ha podido leer el CSV: {error}",
    "CSV must contain a date/datetime/timestamp column": "El CSV debe contener una columna date/datetime/timestamp",
    "CSV is missing columns: {columns}": "Faltan columnas en el CSV: {columns}",
    "CSV contains no valid rows": "El CSV no contiene filas válidas",
    # backtest
    "Backtest {symbol} · {timeframe} · {strategy} {params}": "Backtest {symbol} · {timeframe} · {strategy} {params}",
    "Signals: {entries} entries / {exits} exits · commission {commission}% · slippage {slippage}%": "Señales: {entries} entradas / {exits} salidas · comisión {commission}% · deslizamiento {slippage}%",
    "{trades} trades · return {ret}% · data {data} ms · engine {engine} ms": "{trades} operaciones · rentabilidad {ret}% · datos {data} ms · motor {engine} ms",
    # optimizer
    "Strategy has no parameter '{key}'": "La estrategia no tiene el parámetro '{key}'",
    "Parameter '{key}' is not numeric": "El parámetro '{key}' no es numérico",
    "Empty parameter grid": "La rejilla de parámetros está vacía",
    "Grid too large ({total} combinations, max {max})": "Rejilla demasiado grande ({total} combinaciones, máx. {max})",
    "{n} processes": "{n} procesos",
    "{n} threads": "{n} hilos",
    "serial": "secuencial",
    "Process pool unavailable ({error}); falling back to threads": "Pool de procesos no disponible ({error}); se usan hilos",
    "Evaluated {total} combinations in {seconds}s ({mode})": "{total} combinaciones evaluadas en {seconds} s ({mode})",
    # strategies
    "Unknown strategy '{id}'": "Estrategia desconocida '{id}'",
    "Fast period must be shorter than slow period": "El periodo rápido debe ser menor que el lento",
    "Oversold must be below overbought": "La sobreventa debe ser inferior a la sobrecompra",
    "Fast EMA must be shorter than slow EMA": "La EMA rápida debe ser menor que la lenta",
    # strategy names (used in log lines)
    "Moving Average Crossover": "Cruce de medias móviles",
    "RSI Mean Reversion": "Reversión a la media con RSI",
    "Bollinger Bands": "Bandas de Bollinger",
    "MACD Signal Crossover": "Cruce de señal MACD",
    "Donchian Channel Breakout": "Ruptura de canal de Donchian",
    # api
    "Backtest not found": "Backtest no encontrado",
}

CATALOG = {"es": ES}


def set_language(header: str | None) -> None:
    """Pick the first supported language from an Accept-Language header."""
    lang = "en"
    for part in (header or "").split(","):
        code = part.split(";")[0].strip().lower()[:2]
        if code in SUPPORTED:
            lang = code
            break
    _lang.set(lang)


def current_language() -> str:
    return _lang.get()


def num(value: float, digits: int = 0) -> str:
    """Thousands-separated number in the active language (1,234.5 / 1.234,5)."""
    s = f"{value:,.{digits}f}"
    if _lang.get() == "es":
        s = s.replace(",", "\u2009").replace(".", ",").replace("\u2009", ".")
    return s


def tr(template: str, **kwargs: object) -> str:
    text = CATALOG.get(_lang.get(), {}).get(template, template)
    return text.format(**kwargs) if kwargs else text
