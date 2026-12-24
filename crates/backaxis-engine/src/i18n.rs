//! Translation of engine messages. The English template is the key of the catalogue, so a
//! missing translation degrades to English.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::context::{lang, Lang};

fn spanish() -> &'static HashMap<String, String> {
    static ES: OnceLock<HashMap<String, String>> = OnceLock::new();
    ES.get_or_init(|| serde_json::from_str(include_str!("es.json")).unwrap_or_default())
}

/// Translates `template` and replaces its `{name}` placeholders.
pub fn tr(template: &str, args: &[(&str, &str)]) -> String {
    let text = match lang() {
        Lang::En => template,
        Lang::Es => spanish().get(template).map_or(template, String::as_str),
    };
    if args.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    while let Some(a) = rest.find('{') {
        out.push_str(&rest[..a]);
        let Some(len) = rest[a..].find('}') else {
            rest = &rest[a..];
            break;
        };
        let key = &rest[a + 1..a + len];
        match args.iter().find(|(k, _)| *k == key) {
            Some((_, v)) => out.push_str(v),
            None => out.push_str(&rest[a..=a + len]),
        }
        rest = &rest[a + len + 1..];
    }
    out.push_str(rest);
    out
}

/// `tr!("Hello {name}", name = value)`: values are formatted with `Display`.
#[macro_export]
macro_rules! tr {
    ($t:expr) => { $crate::i18n::tr($t, &[]) };
    ($t:expr, $($k:ident = $v:expr),+ $(,)?) => {
        $crate::i18n::tr($t, &[$((stringify!($k), &$v.to_string())),+])
    };
}

/// Number with thousands separators in the active language (`1,234.5` / `1.234,5`).
pub fn num(value: f64, digits: usize) -> String {
    let s = crate::num::thousands(value, digits);
    match lang() {
        Lang::En => s,
        Lang::Es => s
            .chars()
            .map(|c| match c {
                ',' => '.',
                '.' => ',',
                c => c,
            })
            .collect(),
    }
}
