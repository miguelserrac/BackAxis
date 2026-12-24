//! Numeric helpers that reproduce numpy / Python results: pairwise sums, percentiles,
//! rounding rules, number formatting and `repr`.

use serde_json::Value;

/// numpy's pairwise summation (`np.add.reduce` over contiguous float64).
pub fn sum(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        let mut r = -0.0;
        for &x in a {
            r += x;
        }
        // An empty or all "-0.0" sum is reported by numpy as 0.0 for empty input only.
        return if n == 0 { 0.0 } else { r };
    }
    if n <= 128 {
        let mut r = [a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]];
        let mut i = 8;
        while i < n - n % 8 {
            for k in 0..8 {
                r[k] += a[i + k];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < n {
            res += a[i];
            i += 1;
        }
        return res;
    }
    let mut n2 = n / 2;
    n2 -= n2 % 8;
    sum(&a[..n2]) + sum(&a[n2..])
}

/// `np.mean`; NaN for an empty slice.
pub fn mean(a: &[f64]) -> f64 {
    sum(a) / a.len() as f64
}

/// Sum of squared deviations from the mean divided by `n - ddof`.
pub fn var(a: &[f64], ddof: usize) -> f64 {
    if a.len() <= ddof {
        return f64::NAN;
    }
    let m = mean(a);
    let sq: Vec<f64> = a.iter().map(|x| (x - m) * (x - m)).collect();
    sum(&sq) / (a.len() - ddof) as f64
}

pub fn std(a: &[f64], ddof: usize) -> f64 {
    var(a, ddof).sqrt()
}

/// `np.percentile` with linear interpolation. The input must not contain NaN.
pub fn percentile(values: &[f64], q: f64) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    percentile_sorted(&v, q)
}

/// [`percentile`] over data that is already sorted.
pub fn percentile_sorted(v: &[f64], q: f64) -> f64 {
    let n = v.len();
    if n == 0 {
        return f64::NAN;
    }
    let virt = (n - 1) as f64 * (q / 100.0);
    let lo = virt.floor();
    let gamma = virt - lo;
    let i = (lo as usize).min(n - 1);
    let j = (i + 1).min(n - 1);
    lerp(v[i], v[j], gamma)
}

/// numpy's `_lerp`: evaluated from the nearer end so it is monotonic.
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    let d = b - a;
    if t >= 0.5 {
        b - d * (1.0 - t)
    } else {
        a + d * t
    }
}

pub fn median(values: &[f64]) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n == 0 {
        f64::NAN
    } else if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// `x * y` and its rounding error (Dekker's product).
fn two_product(x: f64, y: f64) -> (f64, f64) {
    let split = |v: f64| {
        let c = 134_217_729.0 * v; // 2^27 + 1
        let high = c - (c - v);
        (high, v - high)
    };
    let (p, (xh, xl), (yh, yl)) = (x * y, split(x), split(y));
    (p, ((xh * yh - p) + xh * yl + xl * yh) + xl * yl)
}

/// `x³` with one rounding, like the `pow` of numpy. The `powf` of the standard library depends on
/// the operating system in the last digit, which is all that is left of a symmetrical sum.
pub fn pow3(x: f64) -> f64 {
    let (square, error) = two_product(x, x);
    let (cube, rest) = two_product(square, x);
    cube + (rest + error * x)
}

/// `x⁴` with one rounding. See [`pow3`].
pub fn pow4(x: f64) -> f64 {
    let (square, error) = two_product(x, x);
    let (fourth, rest) = two_product(square, square);
    fourth + (rest + 2.0 * error * square)
}

/// `np.round`: scale, round half to even, unscale.
pub fn np_round(x: f64, digits: i32) -> f64 {
    if !x.is_finite() {
        return x;
    }
    if digits == 0 {
        return x.round_ties_even();
    }
    let p = 10f64.powi(digits);
    (x * p).round_ties_even() / p
}

/// Python's `round(x, digits)`: correctly rounded from the exact value of `x`.
pub fn py_round(x: f64, digits: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{x:.digits$}").parse().unwrap_or(x)
}

/// Python's `round(x)` to an integer (half to even).
pub fn py_round_int(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// `np.histogram(values, bins)`: counts and edges.
pub fn histogram(values: &[f64], bins: usize) -> (Vec<i64>, Vec<f64>) {
    let (mut lo, mut hi) = (0.0, 1.0);
    if !values.is_empty() {
        lo = values.iter().copied().fold(f64::INFINITY, f64::min);
        hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    }
    if lo == hi {
        lo -= 0.5;
        hi += 0.5;
    }
    let edges = linspace(lo, hi, bins + 1);
    let mut counts = vec![0i64; bins];
    let norm = bins as f64;
    let denom = hi - lo;
    for &x in values {
        let f = (x - lo) / denom * norm;
        let mut i = f as usize;
        if i == bins {
            i -= 1;
        }
        if x < edges[i] {
            i -= 1;
        } else if x >= edges[i + 1] && i != bins - 1 {
            i += 1;
        }
        counts[i] += 1;
    }
    (counts, edges)
}

/// `np.linspace(start, stop, num)`.
pub fn linspace(start: f64, stop: f64, num: usize) -> Vec<f64> {
    if num == 0 {
        return vec![];
    }
    if num == 1 {
        return vec![start];
    }
    let div = (num - 1) as f64;
    let delta = stop - start;
    let step = delta / div;
    let mut out: Vec<f64> =
        (0..num).map(|i| if step == 0.0 { i as f64 / div * delta + start } else { i as f64 * step + start }).collect();
    out[num - 1] = stop;
    out
}

/// `f"{value:,.{digits}f}"`.
pub fn thousands(value: f64, digits: usize) -> String {
    let s = format!("{value:.digits$}");
    let (sign, body) = s.strip_prefix('-').map_or(("", s.as_str()), |b| ("-", b));
    let (int, frac) = body.split_once('.').map_or((body, None), |(a, b)| (a, Some(b)));
    if !int.bytes().all(|b| b.is_ascii_digit()) {
        return s.to_lowercase();
    }
    let mut out = String::from(sign);
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

/// `f"{x:g}"`.
pub fn fmt_g(x: f64) -> String {
    if !x.is_finite() {
        return py_float_repr(x);
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let sci = format!("{x:.5e}");
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if !(-4..6).contains(&exp) {
        format!("{}e{}{:02}", trim(mant), if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        trim(&format!("{:.*}", (5 - exp).max(0) as usize, x))
    }
}

/// Python's `repr(float)`.
pub fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let sci = format!("{x:e}");
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if x != 0.0 && !(-4..16).contains(&exp) {
        return format!("{mant}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    let s = format!("{x}");
    if s.contains('.') {
        s
    } else {
        format!("{s}.0")
    }
}

/// Python's `str()` of a JSON-like value.
pub fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => py_repr(other),
    }
}

/// Python's `repr()` of a JSON-like value.
pub fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(n) => {
            if n.is_f64() {
                py_float_repr(n.as_f64().unwrap_or(f64::NAN))
            } else {
                n.to_string()
            }
        }
        Value::String(s) => py_str_repr(s),
        Value::Array(a) => format!("[{}]", a.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => format!(
            "{{{}}}",
            m.iter().map(|(k, v)| format!("{}: {}", py_str_repr(k), py_repr(v))).collect::<Vec<_>>().join(", ")
        ),
    }
}

fn py_str_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python's `float(value)` for JSON-like values.
pub fn py_float(v: &Value) -> crate::Result<f64> {
    match v {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => Ok(f64::from(u8::from(*b))),
        Value::String(s) => parse_py_float(s)
            .ok_or_else(|| crate::Error::value(format!("could not convert string to float: {}", py_repr(v)))),
        _ => Err(crate::Error::Internal(format!(
            "float() argument must be a string or a real number, not '{}'",
            py_type(v)
        ))),
    }
}

pub fn parse_py_float(s: &str) -> Option<f64> {
    let t = s.trim().replace('_', "");
    let low = t.to_ascii_lowercase();
    match low.trim_start_matches(['+', '-']) {
        "nan" => return Some(f64::NAN),
        "inf" | "infinity" => return Some(if low.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY }),
        _ => {}
    }
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E')) {
        return None;
    }
    t.parse().ok()
}

pub fn py_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// JSON number, or null when it is not finite.
pub fn json_num(x: f64) -> Value {
    serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
}

pub fn opt_num(x: Option<f64>) -> Value {
    x.map_or(Value::Null, json_num)
}

/// Python's built-in `sum()` of floats, which compensates rounding errors (Neumaier).
pub fn py_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let (mut s, mut c) = (0.0f64, 0.0f64);
    for x in values {
        let t = s + x;
        if s.abs() >= x.abs() {
            c += (s - t) + x;
        } else {
            c += (x - t) + s;
        }
        s = t;
    }
    if c != 0.0 && c.is_finite() {
        s + c
    } else {
        s
    }
}

/// Values rounded for the API: `null` when not finite.
pub fn rounded(values: &[f64], digits: i32) -> Value {
    values.iter().map(|x| json_num(np_round(*x, digits))).collect()
}
