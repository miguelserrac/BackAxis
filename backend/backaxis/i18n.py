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
    # orchestration / risk events
    "Benchmark {symbol} unavailable: {error}": "Benchmark {symbol} no disponible: {error}",
    "Annualization: {ppy} bars/year ({cls}, {days} trading days)": "Anualización: {ppy} velas/año ({cls}, {days} días hábiles)",
    "Engine: {kind}": "Motor: {kind}",
    "event-driven": "por eventos",
    "vectorized": "vectorizado",
    "Circuit breaker: daily loss {loss}% reached, entries blocked until the next session": "Cortacircuitos: pérdida diaria del {loss}% alcanzada; entradas bloqueadas hasta la siguiente sesión",
    "Circuit breaker: drawdown {drawdown}%, trading paused for {bars} bars": "Cortacircuitos: drawdown del {drawdown}%; operativa en pausa durante {bars} velas",
    "Circuit breaker: drawdown {drawdown}%, position size halved": "Cortacircuitos: drawdown del {drawdown}%; tamaño de posición reducido a la mitad",
    "Circuit breaker: drawdown recovered ({drawdown}%), full position size restored": "Cortacircuitos: drawdown recuperado ({drawdown}%); tamaño de posición completo restablecido",
    "Circuit breaker: {losses} consecutive losses, trading paused for {bars} bars": "Cortacircuitos: {losses} pérdidas consecutivas; operativa en pausa durante {bars} velas",
    "Kelly sizing: fewer than 10 closed trades, using the base position size": "Sizing de Kelly: menos de 10 operaciones cerradas; se usa el tamaño base",
    "Risk sizing needs a stop-loss (% or ATR); falling back to percent sizing": "El sizing por riesgo necesita un stop-loss (% o ATR); se usa el tamaño porcentual",
    "… and {n} more risk events": "… y {n} eventos de riesgo más",
    "In-sample / out-of-sample split at {date}": "Corte in-sample / out-of-sample el {date}",
    "Out-of-sample split ignored: each segment needs at least 20 bars": "Corte out-of-sample ignorado: cada tramo necesita al menos 20 velas",
    "Ranking on in-sample data only (split at {date})": "Ranking solo con datos in-sample (corte el {date})",
    "Not enough data for {n} walk-forward folds": "No hay datos suficientes para {n} ventanas walk-forward",
    "Fold {k}: no valid parameter combination": "Ventana {k}: ninguna combinación de parámetros válida",
    "Fold {k}: best {params} · IS {metric} {is_v} · OOS {oos_v}": "Ventana {k}: mejor {params} · IS {metric} {is_v} · OOS {oos_v}",
    "Walk-forward produced no out-of-sample segments": "El walk-forward no ha generado tramos out-of-sample",
    "Walk-forward: {n} folds in {seconds}s · WFE {wfe}%": "Walk-forward: {n} ventanas en {seconds} s · WFE {wfe}%",
    "Not enough data for Monte Carlo": "No hay datos suficientes para Monte Carlo",
    "Monte Carlo needs at least 5 trades": "Monte Carlo necesita al menos 5 operaciones",
    "Monte Carlo: {n} paths · P(drawdown ≤ -{thr}%) = {p}%": "Monte Carlo: {n} trayectorias · P(drawdown ≤ -{thr}%) = {p}%",
    "Not enough overlapping history between the selected assets": "No hay suficiente histórico común entre los activos seleccionados",
    "Manual weighting needs one weight per asset ({weights} weights for {symbols} assets)": "La ponderación manual necesita un peso por activo ({weights} pesos para {symbols} activos)",
    "Add at least one asset to the portfolio": "Añade al menos un activo a la cartera",
    "Manual weights add up to zero": "Los pesos manuales suman cero",
    "{symbol} appears more than once; its rows were merged into one component": "{symbol} aparece más de una vez; sus filas se han combinado en un único componente",
    "Portfolio: {k} assets · {n} bars · return {ret}% · costs {costs}": "Cartera: {k} activos · {n} velas · rentabilidad {ret}% · costes {costs}",
    "Strategy not found": "Estrategia no encontrada",
    "Watchlist not found": "Lista no encontrada",
    "Turtle Trend (Donchian + EMA + ATR)": "Tendencia Turtle (Donchian + EMA + ATR)",
    "Keltner Channel": "Canal de Keltner",
    "SuperTrend": "SuperTrend",
    "Stochastic RSI Reversion": "Reversión con RSI estocástico",
    "VWAP Reversion": "Reversión a VWAP",
    "Dual Momentum": "Momentum dual",
    # data integrity, resilience and FX
    "Data cleaning for {symbol}: {details}": "Limpieza de datos de {symbol}: {details}",
    "Data quality: {details} (see Data / Cache inspector)": "Calidad de datos: {details} (ver el inspector de Datos / Caché)",
    "Extreme moves: {n} bars far outside recent volatility (informational, usually genuine market moves)": "Movimientos extremos: {n} velas muy por encima de la volatilidad reciente (informativo, suele ser volatilidad real de mercado)",
    "Unknown demo series {symbol}. Available: {options}": "Serie de demostración desconocida {symbol}. Disponibles: {options}",
    "The demo dataset is daily only: use the 1D timeframe": "El dataset de demostración es solo diario: usa la temporalidad 1D",
    "Demo dataset {symbol} loaded (synthetic, bundled with BackAxis)": "Dataset de demostración {symbol} cargado (sintético, incluido en BackAxis)",
    "Loaded {n} candles of the demo dataset {symbol} (synthetic)": "{n} velas cargadas del dataset de demostración {symbol} (sintético)",
    "Add at least one symbol to scan": "Añade al menos un activo para escanear",
    "Not enough closed bars for {symbol}": "No hay suficientes velas cerradas de {symbol}",
    "Scanner: {n} assets · {k} strategies · {a} active signals · {e} errors · {s}s": "Escáner: {n} activos · {k} estrategias · {a} señales activas · {e} errores · {s} s",
    "Paper trade not found": "Operación simulada no encontrada",
    "Test notification from BackAxis": "Notificación de prueba de BackAxis",
    "FX series {pair} unavailable: {error}": "Serie FX {pair} no disponible: {error}",
    "FX {pairs} covers only {pct}% of {symbol}: left in {src}": "El FX {pairs} solo cubre el {pct}% de {symbol}: se deja en {src}",
    "FX {pairs} starts after {symbol}: {n} early bars dropped": "El FX {pairs} empieza después que {symbol}: se descartan {n} velas iniciales",
    "FX: {symbol} {src} → {dst} via {pairs}": "FX: {symbol} {src} → {dst} vía {pairs}",
    "Mixed currencies: {symbols} not converted to {base}": "Divisas mezcladas: {symbols} sin convertir a {base}",
    "No FX series for {src}→{dst}: {symbol} left in {src}": "No hay serie FX para {src}→{dst}: {symbol} se deja en {src}",
    "{cur} treated as USD (stablecoin)": "{cur} se trata como USD (stablecoin)",
    "Local data (offline): {symbol} {timeframe} served from the SQLite cache": "Datos locales (sin conexión): {symbol} {timeframe} servido desde la caché SQLite",
    "No connection and no local data for {symbol} ({timeframe})": "Sin conexión y sin datos locales para {symbol} ({timeframe})",
    "No connection: {error}": "Sin conexión: {error}",
    "Source: {source}": "Fuente: {source}",
    "Price return series (splits only, dividends excluded): {symbol}": "Serie Price Return (solo splits, sin dividendos): {symbol}",
    "Session filters on exchange time ({tz})": "Filtros de sesión en hora del mercado ({tz})",
    # intrabar resolution
    "conservative (stop first)": "conservadora (stop primero)",
    "optimistic (target first)": "optimista (objetivo primero)",
    "sub-timeframe": "sub-temporalidad",
    "Intrabar policy: {policy} · {n} ambiguous bars (stop and target inside the same bar)": "Resolución intravela: {policy} · {n} velas ambiguas (stop y objetivo dentro de la misma vela)",
    "Intrabar policy: {policy} · {n} ambiguous bars · {ok} resolved with {tf} · {fb} conservative fallback": "Resolución intravela: {policy} · {n} velas ambiguas · {ok} resueltas con {tf} · {fb} con respaldo conservador",
    "Intrabar resolution with {tf} bars: {n} candles ({start} → {end})": "Resolución intravela con velas de {tf}: {n} velas ({start} → {end})",
    "No lower timeframe below {tf}: ambiguous bars use the conservative assumption": "No hay temporalidad inferior a {tf}: las velas ambiguas usan el supuesto conservador",
    "Sub-timeframe {tf} data unavailable ({error}); ambiguous bars use the conservative assumption": "Datos de {tf} no disponibles ({error}); las velas ambiguas usan el supuesto conservador",
    "{n} ambiguous bars had no usable lower-timeframe data: stop assumed first": "{n} velas ambiguas sin datos útiles de temporalidad inferior: se asume el stop primero",
    # jobs
    "Operation cancelled": "Operación cancelada",
    "Job not found": "Tarea no encontrada",
    # api
    "Backtest not found": "Backtest no encontrado",
    "Run not found": "Ejecución no encontrada",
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
