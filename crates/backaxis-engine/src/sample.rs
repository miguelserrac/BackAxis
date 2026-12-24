//! Bundled demonstration dataset, so the first launch never depends on a data provider.
//!
//! Two synthetic daily series, labelled as demo data everywhere in the interface. They are not
//! quotes of any real asset.

use crate::calendar::parse_iso;
use crate::frame::Frame;

pub struct Demo {
    pub symbol: &'static str,
    pub name: &'static str,
    csv: &'static str,
}

pub static DEMO_SERIES: [Demo; 2] = [
    Demo {
        symbol: "DEMO:INDEX",
        name: "Demo index (synthetic)",
        csv: include_str!("../sample_data/demo_index_1d.csv"),
    },
    Demo {
        symbol: "DEMO:CRYPTO",
        name: "Demo crypto (synthetic)",
        csv: include_str!("../sample_data/demo_crypto_1d.csv"),
    },
];

/// Candles of a demo symbol (upper case).
pub fn load(symbol: &str) -> Option<Frame> {
    let demo = DEMO_SERIES.iter().find(|d| d.symbol == symbol)?;
    let mut df = Frame::default();
    for line in demo.csv.lines().skip(1) {
        let mut cells = line.split(',');
        let ts = parse_iso(cells.next()?)?;
        let mut row = [0.0; 5];
        for x in &mut row {
            *x = cells.next()?.parse().ok()?;
        }
        df.push(ts, row);
    }
    Some(df)
}
