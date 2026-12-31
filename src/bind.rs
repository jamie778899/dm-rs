//! 绑定参数：按服务器类型编码，以及 `{call …}` 转义。

use crate::error::{Error, Result};
use crate::types::*;
use crate::wire::Encoding;

/// 一个输入参数。
#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// 十进制文本，如 `123.45`。
    Decimal(String),
    Text(String),
    Bytes(Vec<u8>),
}

impl From<bool> for Param {
    fn from(v: bool) -> Self {
        Param::Bool(v)
    }
}
impl From<i8> for Param {
    fn from(v: i8) -> Self {
        Param::Int(v.into())
    }
}
impl From<i16> for Param {
    fn from(v: i16) -> Self {
        Param::Int(v.into())
    }
}
impl From<i32> for Param {
    fn from(v: i32) -> Self {
        Param::Int(v.into())
    }
}
impl From<i64> for Param {
    fn from(v: i64) -> Self {
        Param::Int(v)
    }
}
impl From<u32> for Param {
    fn from(v: u32) -> Self {
        Param::Int(v.into())
    }
}
impl From<f32> for Param {
    fn from(v: f32) -> Self {
        Param::Float(v.into())
    }
}
impl From<f64> for Param {
    fn from(v: f64) -> Self {
        Param::Float(v)
    }
}
impl From<&str> for Param {
    fn from(v: &str) -> Self {
        Param::Text(v.into())
    }
}
impl From<String> for Param {
    fn from(v: String) -> Self {
        Param::Text(v)
    }
}
impl From<&String> for Param {
    fn from(v: &String) -> Self {
        Param::Text(v.clone())
    }
}
impl From<Vec<u8>> for Param {
    fn from(v: Vec<u8>) -> Self {
        Param::Bytes(v)
    }
}
impl From<&[u8]> for Param {
    fn from(v: &[u8]) -> Self {
        Param::Bytes(v.to_vec())
    }
}
impl<T: Into<Param>> From<Option<T>> for Param {
    fn from(v: Option<T>) -> Self {
        v.map(Into::into).unwrap_or(Param::Null)
    }
}

impl Param {
    pub fn is_null(&self) -> bool {
        matches!(self, Param::Null)
    }

    /// 服务器没有给出类型时，按值本身选类型。
    pub fn natural_type(&self) -> (i32, i32, i32) {
        match self {
            Param::Null => (VARCHAR, VARCHAR_PREC, 0),
            Param::Bool(_) => (BIT, 1, 0),
            Param::Int(n) if i32::try_from(*n).is_ok() => (INT, 10, 0),
            Param::Int(_) => (BIGINT, 19, 0),
            Param::Float(_) => (DOUBLE, 53, 0),
            Param::Decimal(s) => decimal_prec(s),
            Param::Text(s) => (VARCHAR, bucket_prec(s.len() as i32), 0),
            Param::Bytes(b) => (VARBINARY, bucket_prec(b.len() as i32), 0),
        }
    }

    fn as_i64(&self) -> Result<i64> {
        match self {
            Param::Bool(b) => Ok(*b as i64),
            Param::Int(n) => Ok(*n),
            Param::Float(n) if n.fract() == 0.0 => Ok(*n as i64),
            Param::Decimal(s) | Param::Text(s) => {
                s.trim().parse().map_err(|_| convert(self, "integer"))
            }
            _ => Err(convert(self, "integer")),
        }
    }

    fn as_f64(&self) -> Result<f64> {
        match self {
            Param::Int(n) => Ok(*n as f64),
            Param::Float(n) => Ok(*n),
            Param::Decimal(s) | Param::Text(s) => {
                s.trim().parse().map_err(|_| convert(self, "number"))
            }
            Param::Bool(b) => Ok(*b as i64 as f64),
            _ => Err(convert(self, "number")),
        }
    }

    fn as_text(&self) -> Result<String> {
        Ok(match self {
            Param::Text(s) | Param::Decimal(s) => s.clone(),
            Param::Bool(b) => u8::from(*b).to_string(),
            Param::Int(n) => n.to_string(),
            Param::Float(n) => n.to_string(),
            Param::Bytes(b) => String::from_utf8(b.clone()).map_err(|_| convert(self, "text"))?,
            Param::Null => return Err(convert(self, "text")),
        })
    }
}

fn convert(v: &Param, what: &str) -> Error {
    Error::Convert(format!("cannot convert {v:?} to {what}"))
}

fn decimal_prec(s: &str) -> (i32, i32, i32) {
    let s = s.trim().trim_start_matches(['+', '-']);
    let (ip, fp) = s.split_once('.').unwrap_or((s, ""));
    let digits = ip.trim_start_matches('0').len() + fp.len();
    let scale = fp.len() as i32;
    (
        DECIMAL,
        (digits as i32).max(scale).clamp(1, 38),
        scale.min(38),
    )
}

/// 字符和二进制参数的精度分档。
pub fn bucket_prec(len: i32) -> i32 {
    if len < VARCHAR_PREC / 4 {
        VARCHAR_PREC / 4
    } else if len < VARCHAR_PREC / 2 {
        VARCHAR_PREC / 2
    } else if len < VARCHAR_PREC * 3 / 4 {
        VARCHAR_PREC * 3 / 4
    } else {
        VARCHAR_PREC
    }
}

/// 输出参数在类型未知时用的声明。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeHint {
    pub col_type: i32,
    pub prec: i32,
    pub scale: i32,
}

impl TypeHint {
    pub const fn new(col_type: i32, prec: i32, scale: i32) -> Self {
        TypeHint {
            col_type,
            prec,
            scale,
        }
    }
    pub const fn int() -> Self {
        Self::new(INT, 10, 0)
    }
    pub const fn bigint() -> Self {
        Self::new(BIGINT, 19, 0)
    }
    pub const fn varchar(prec: i32) -> Self {
        Self::new(VARCHAR, prec, 0)
    }
    pub const fn decimal(prec: i32, scale: i32) -> Self {
        Self::new(DECIMAL, prec, scale)
    }
    pub const fn cursor() -> Self {
        Self::new(CURSOR, 0, 0)
    }
}

/// 过程调用的一个参数。
#[derive(Debug, Clone)]
pub enum Arg {
    In(Param),
    Out(TypeHint),
    InOut(Param),
}

impl Arg {
    pub fn io_type(&self) -> i8 {
        match self {
            Arg::In(_) => 0,
            Arg::Out(_) => 1,
            Arg::InOut(_) => 2,
        }
    }
}

impl From<Param> for Arg {
    fn from(v: Param) -> Self {
        Arg::In(v)
    }
}

/// 把值编成目标类型的字节。NULL 由调用方处理。
pub fn encode(v: &Param, ty: i32, enc: Encoding) -> Result<Vec<u8>> {
    Ok(match ty {
        BIT | BOOLEAN => vec![u8::from(v.as_i64()? != 0)],
        TINYINT => vec![v.as_i64()? as i8 as u8],
        SMALLINT => (v.as_i64()? as i16).to_le_bytes().to_vec(),
        INT => (v.as_i64()? as i32).to_le_bytes().to_vec(),
        BIGINT => v.as_i64()?.to_le_bytes().to_vec(),
        REAL => (v.as_f64()? as f32).to_le_bytes().to_vec(),
        DOUBLE => v.as_f64()?.to_le_bytes().to_vec(),
        DECIMAL => encode_decimal(&v.as_text()?)?,
        CHAR | VARCHAR | VARCHAR2 | CLOB => match v {
            Param::Bytes(b) if ty == CLOB => b.clone(),
            _ => enc.encode(&v.as_text()?)?,
        },
        BINARY | VARBINARY | BLOB => match v {
            Param::Bytes(b) => b.clone(),
            Param::Text(s) => s.as_bytes().to_vec(),
            _ => return Err(convert(v, "binary")),
        },
        DATE => encode_date(&v.as_text()?)?,
        TIME | TIME_TZ => encode_time(&v.as_text()?, ty == TIME_TZ)?,
        DATETIME | DATETIME_TZ | DATETIME2 | DATETIME2_TZ => encode_datetime(&v.as_text()?, ty)?,
        t => {
            return Err(Error::Unsupported(format!("parameter type {t}")));
        }
    })
}

/// 定点数：指数加百进制数字。
fn encode_decimal(s: &str) -> Result<Vec<u8>> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return Err(Error::Convert(format!("invalid decimal: {s:?}")));
    }
    let (ip, fp) = s.split_once('.').unwrap_or((s, ""));
    let digits = format!("{}{}", ip.trim_start_matches('0'), fp);
    let digits = digits.trim_end_matches('0');
    if digits.is_empty() {
        return Ok(vec![0x80]);
    }
    let scale = fp.len();
    let mut ds = if ip.trim_start_matches('0').is_empty() {
        format!("0{fp}")
    } else {
        format!("{}{fp}", ip.trim_start_matches('0'))
    };
    if scale > 0 && ds.len() <= scale {
        ds = format!("{}{}", "0".repeat(scale - ds.len() + 1), ds);
    }
    let split = ds.len() - scale;
    let (mut ip, mut fp) = (ds[..split].to_string(), ds[split..].to_string());
    if ip.len() % 2 == 1 {
        ip.insert(0, '0');
    }
    if fp.len() % 2 == 1 {
        fp.push('0');
    }
    let mut k = (ip.len() / 2) as i32;
    let all = format!("{ip}{fp}");
    let mut pairs: Vec<u8> = all
        .as_bytes()
        .chunks(2)
        .map(|c| (c[0] - b'0') * 10 + (c[1] - b'0'))
        .collect();
    let mut lead = 0;
    while lead < pairs.len() && pairs[lead] == 0 {
        lead += 1;
    }
    pairs.drain(..lead);
    k -= lead as i32;
    while pairs.last() == Some(&0) {
        pairs.pop();
    }
    if pairs.len() > 20 {
        return Err(Error::Convert(
            "decimal has more than 40 significant digits".into(),
        ));
    }
    let exp = k - 1;
    let mut out = Vec::with_capacity(pairs.len() + 2);
    if !neg {
        if !(-64..=62).contains(&exp) {
            return Err(Error::Convert("decimal exponent out of range".into()));
        }
        out.push((exp + 193) as u8);
        out.extend(pairs.iter().map(|p| p + 1));
    } else {
        if !(-64..=61).contains(&exp) {
            return Err(Error::Convert("decimal exponent out of range".into()));
        }
        out.push((62 - exp) as u8);
        out.extend(pairs.iter().map(|p| 101 - p));
        if out.len() < 21 {
            out.push(0x66);
        }
    }
    Ok(out)
}

fn encode_date(s: &str) -> Result<Vec<u8>> {
    let (y, m, d) = parse_date(s)?;
    let mut o = Vec::with_capacity(3);
    put_date(y, m, d, &mut o);
    Ok(o)
}

fn encode_time(s: &str, tz: bool) -> Result<Vec<u8>> {
    let (h, mi, se, nanos, zone) = parse_time(s)?;
    let mut o = Vec::with_capacity(7);
    put_time(h, mi, se, nanos, false, &mut o);
    if tz {
        o.extend_from_slice(&zone.unwrap_or(0).to_le_bytes());
    }
    Ok(o)
}

fn encode_datetime(s: &str, ty: i32) -> Result<Vec<u8>> {
    let s = s.trim();
    let (date, rest) = s.split_once([' ', 'T']).unwrap_or((s, "00:00:00"));
    let (y, m, d) = parse_date(date)?;
    let (h, mi, se, nanos, zone) = parse_time(rest)?;
    let nano = ty == DATETIME2 || ty == DATETIME2_TZ;
    let mut o = Vec::with_capacity(11);
    put_date(y, m, d, &mut o);
    put_time(h, mi, se, nanos, nano, &mut o);
    if ty == DATETIME_TZ || ty == DATETIME2_TZ {
        o.extend_from_slice(&zone.unwrap_or(0).to_le_bytes());
    }
    Ok(o)
}

fn parse_date(s: &str) -> Result<(i32, u8, u8)> {
    let s = s.trim();
    let bad = || Error::Convert(format!("invalid date: {s:?}"));
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, s),
    };
    let mut p = rest.split('-');
    let y: i32 = p.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
    let m: u8 = p.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
    let d: u8 = p.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
    if p.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Err(bad());
    }
    Ok((sign * y, m, d))
}

fn parse_time(s: &str) -> Result<(u8, u8, u8, u32, Option<i16>)> {
    let s = s.trim();
    let bad = || Error::Convert(format!("invalid time: {s:?}"));
    let (main, zone) = split_zone(s);
    let mut p = main.split(':');
    let h: u8 = p.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
    let mi: u8 = p.next().unwrap_or("0").parse().map_err(|_| bad())?;
    let sec = p.next().unwrap_or("0");
    if p.next().is_some() {
        return Err(bad());
    }
    let (se, nanos) = match sec.split_once('.') {
        Some((a, b)) => {
            let se: u8 = a.parse().map_err(|_| bad())?;
            let mut frac = b.chars().take(9).collect::<String>();
            while frac.len() < 9 {
                frac.push('0');
            }
            (se, frac.parse().map_err(|_| bad())?)
        }
        None => (sec.parse().map_err(|_| bad())?, 0),
    };
    Ok((h, mi, se, nanos, zone))
}

fn split_zone(s: &str) -> (&str, Option<i16>) {
    let s = s.trim();
    if let Some(i) = s.rfind(['+', '-'])
        && i > 0
    {
        let (main, z) = s.split_at(i);
        if let Some(m) = parse_zone(z) {
            return (main.trim(), Some(m));
        }
    }
    (s, None)
}

fn parse_zone(s: &str) -> Option<i16> {
    let (sign, rest) = match s.as_bytes().first()? {
        b'+' => (1i16, &s[1..]),
        b'-' => (-1, &s[1..]),
        _ => return None,
    };
    let (h, m) = rest.split_once(':').unwrap_or((rest, "0"));
    let h: i16 = h.parse().ok()?;
    let m: i16 = m.parse().ok()?;
    Some(sign * (h * 60 + m))
}

fn put_date(year: i32, month: u8, day: u8, out: &mut Vec<u8>) {
    let y = (year as u32) & 0x7fff;
    out.push((y & 0xff) as u8);
    out.push(((y >> 8) & 0x7f) as u8 | ((month & 1) << 7));
    out.push(((month >> 1) & 7) | (day << 3));
}

fn put_time(hour: u8, minute: u8, second: u8, nanos: u32, nano: bool, out: &mut Vec<u8>) {
    out.push(hour | ((minute & 7) << 5));
    out.push(((minute >> 3) & 7) | ((second & 0x1f) << 3));
    let frac = if nano { nanos } else { nanos / 1000 };
    out.push(((second >> 5) & 1) | (((frac & 0x7f) as u8) << 1));
    out.push(((frac >> 7) & 0xff) as u8);
    if nano {
        out.push(((frac >> 15) & 0xff) as u8);
        out.push(((frac >> 23) & 0x7f) as u8);
    } else {
        out.push(((frac >> 15) & 0x1f) as u8);
    }
}

/// `{call p(?)}` / `{?=call f(?)}` 改写成匿名块。服务器不接受花括号写法。
pub fn rewrite_call(sql: &str) -> String {
    let trimmed = sql.trim();
    let candidate = trimmed.trim_end_matches(';').trim();
    let Some(inner) = candidate
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
    else {
        return sql.to_string();
    };
    let inner = inner.trim();
    let bytes = inner.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut returning = false;
    if bytes.get(i) == Some(&b'?') {
        returning = true;
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) != Some(&b'=') {
            return sql.to_string();
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    let rest = &inner[i..];
    let is_call = rest.len() >= 4
        && rest[..4].eq_ignore_ascii_case("call")
        && rest
            .as_bytes()
            .get(4)
            .map(|b| b.is_ascii_whitespace())
            .unwrap_or(true);
    if !is_call {
        return sql.to_string();
    }
    let invocation = rest[4..].trim();
    if invocation.is_empty() {
        return sql.to_string();
    }
    if returning {
        format!("begin ? := {invocation}; end;")
    } else {
        format!("begin {invocation}; end;")
    }
}

/// 语句里有没有绑定占位符。字符串、注释和引号里的不算。
pub fn has_placeholder(sql: &str) -> bool {
    placeholders(sql) > 0
}

pub fn placeholders(sql: &str) -> usize {
    let b = sql.as_bytes();
    let mut i = 0;
    let mut n = 0;
    while i < b.len() {
        match b[i] {
            b'\'' | b'"' => {
                let q = b[i];
                i += 1;
                while i < b.len() {
                    if b[i] == q {
                        if b.get(i + 1) == Some(&q) {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'-' if b.get(i + 1) == Some(&b'-') => {
                i += 2;
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
            }
            b'?' => {
                n += 1;
                i += 1;
            }
            b':' if b
                .get(i + 1)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') =>
            {
                n += 1;
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_known_bytes() {
        assert_eq!(encode_decimal("0").unwrap(), [0x80]);
        assert_eq!(encode_decimal("1").unwrap(), [193, 2]);
        assert_eq!(encode_decimal("100").unwrap(), [194, 2]);
        assert_eq!(encode_decimal("0.5").unwrap(), [192, 51]);
        assert_eq!(encode_decimal("-1").unwrap(), [62, 100, 0x66]);
    }

    #[test]
    fn placeholders_skip_literals() {
        assert_eq!(placeholders("select ? from t where a = :id"), 2);
        assert_eq!(
            placeholders("select '?' , \":x\" from t -- ?\n where a = ?"),
            1
        );
        assert!(!has_placeholder("select 1"));
    }

    #[test]
    fn call_escape() {
        assert_eq!(rewrite_call("{call P(?, ?)}"), "begin P(?, ?); end;");
        assert_eq!(rewrite_call("{?=call F(?, ?)}"), "begin ? := F(?, ?); end;");
        assert_eq!(rewrite_call("call P(?)"), "call P(?)");
    }
}
