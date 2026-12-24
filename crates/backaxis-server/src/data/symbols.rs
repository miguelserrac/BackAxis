//! Well-known symbols offered by the search box, so it works without a connection.

pub struct Known {
    pub symbol: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
}

const fn known(symbol: &'static str, name: &'static str, kind: &'static str) -> Known {
    Known { symbol, name, kind }
}

pub const POPULAR: [Known; 45] = [
    known("SPY", "SPDR S&P 500 ETF", "ETF"),
    known("QQQ", "Invesco QQQ Trust", "ETF"),
    known("IWM", "iShares Russell 2000 ETF", "ETF"),
    known("DIA", "SPDR Dow Jones Industrial Average ETF", "ETF"),
    known("VTI", "Vanguard Total Stock Market ETF", "ETF"),
    known("GLD", "SPDR Gold Shares", "ETF"),
    known("TLT", "iShares 20+ Year Treasury Bond ETF", "ETF"),
    known("AAPL", "Apple Inc.", "Equity"),
    known("MSFT", "Microsoft Corporation", "Equity"),
    known("NVDA", "NVIDIA Corporation", "Equity"),
    known("AMZN", "Amazon.com Inc.", "Equity"),
    known("GOOGL", "Alphabet Inc. Class A", "Equity"),
    known("META", "Meta Platforms Inc.", "Equity"),
    known("TSLA", "Tesla Inc.", "Equity"),
    known("BRK-B", "Berkshire Hathaway Inc. Class B", "Equity"),
    known("JPM", "JPMorgan Chase & Co.", "Equity"),
    known("V", "Visa Inc.", "Equity"),
    known("JNJ", "Johnson & Johnson", "Equity"),
    known("XOM", "Exxon Mobil Corporation", "Equity"),
    known("KO", "The Coca-Cola Company", "Equity"),
    known("NFLX", "Netflix Inc.", "Equity"),
    known("AMD", "Advanced Micro Devices Inc.", "Equity"),
    known("INTC", "Intel Corporation", "Equity"),
    known("SAN.MC", "Banco Santander S.A.", "Equity"),
    known("ITX.MC", "Industria de Diseño Textil S.A.", "Equity"),
    known("^GSPC", "S&P 500 Index", "Index"),
    known("^NDX", "Nasdaq 100 Index", "Index"),
    known("^DJI", "Dow Jones Industrial Average", "Index"),
    known("^IBEX", "IBEX 35", "Index"),
    known("^GDAXI", "DAX Performance Index", "Index"),
    known("^STOXX50E", "EURO STOXX 50", "Index"),
    known("EURUSD=X", "EUR/USD", "Forex"),
    known("GBPUSD=X", "GBP/USD", "Forex"),
    known("USDJPY=X", "USD/JPY", "Forex"),
    known("EURGBP=X", "EUR/GBP", "Forex"),
    known("GC=F", "Gold Futures", "Future"),
    known("CL=F", "Crude Oil Futures", "Future"),
    known("BTC/USDT", "Bitcoin / Tether", "Crypto"),
    known("ETH/USDT", "Ethereum / Tether", "Crypto"),
    known("SOL/USDT", "Solana / Tether", "Crypto"),
    known("BNB/USDT", "BNB / Tether", "Crypto"),
    known("XRP/USDT", "XRP / Tether", "Crypto"),
    known("ADA/USDT", "Cardano / Tether", "Crypto"),
    known("DOGE/USDT", "Dogecoin / Tether", "Crypto"),
    known("BTC-USD", "Bitcoin USD (Yahoo)", "Crypto"),
];
