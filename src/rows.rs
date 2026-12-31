//! 查询结果：按行取出，列可以按名字或位置读取。

use crate::conn::Connection;
use crate::error::{Error, Result};
use crate::msg::Column;
use crate::value::Value;

/// 一行。
#[derive(Debug, Clone)]
pub struct Row {
    columns: Vec<Column>,
    values: Vec<Value>,
}

impl Row {
    pub(crate) fn new(columns: Vec<Column>, values: Vec<Value>) -> Self {
        Row { columns, values }
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn values(&self) -> &[Value] {
        &self.values
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// 按位置取值。
    pub fn get<T: FromValue>(&self, i: usize) -> Result<T> {
        let v = self
            .values
            .get(i)
            .ok_or_else(|| Error::Convert(format!("no column {i}")))?;
        T::from_value(v)
    }

    /// 按列名取值，不区分大小写。
    pub fn get_named<T: FromValue>(&self, name: &str) -> Result<T> {
        let i = self
            .columns
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| Error::Convert(format!("no column {name}")))?;
        self.get(i)
    }
}

/// 正在读取的结果集。
pub struct Rows<'a> {
    conn: &'a mut Connection,
    columns: Vec<Column>,
    buf: Vec<Vec<Value>>,
    done: bool,
}

impl<'a> Rows<'a> {
    pub(crate) fn new(conn: &'a mut Connection, columns: Vec<Column>) -> Self {
        Rows {
            conn,
            columns,
            buf: Vec::new(),
            done: false,
        }
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    /// 下一行。读完后返回 `None`。
    pub async fn next(&mut self) -> Result<Option<Row>> {
        if self.buf.is_empty() && !self.done {
            let batch = self.conn.fetch(usize::MAX).await?;
            if batch.is_empty() {
                self.done = true;
            } else {
                self.buf = batch;
            }
        }
        if self.buf.is_empty() {
            return Ok(None);
        }
        let values = self.buf.remove(0);
        Ok(Some(Row::new(self.columns.clone(), values)))
    }

    /// 剩下的全部行。
    pub async fn collect(mut self) -> Result<Vec<Row>> {
        let mut out = Vec::new();
        while let Some(r) = self.next().await? {
            out.push(r);
        }
        Ok(out)
    }

    pub(crate) async fn collect_values(mut self) -> Result<Vec<Vec<Value>>> {
        let mut out = Vec::new();
        while let Some(r) = self.next().await? {
            out.push(r.values);
        }
        Ok(out)
    }
}

/// 从一格的值转成 Rust 类型。
pub trait FromValue: Sized {
    fn from_value(v: &Value) -> Result<Self>;
}

impl FromValue for Value {
    fn from_value(v: &Value) -> Result<Self> {
        Ok(v.clone())
    }
}

impl FromValue for String {
    fn from_value(v: &Value) -> Result<Self> {
        match v {
            Value::Null => Err(Error::Convert("NULL cannot convert to text".into())),
            Value::Text(s) => Ok(s.clone()),
            Value::Bytes { data, .. } => String::from_utf8(data.to_vec())
                .map_err(|_| Error::Convert("binary value is not text".into())),
        }
    }
}

impl FromValue for Option<String> {
    fn from_value(v: &Value) -> Result<Self> {
        match v {
            Value::Null => Ok(None),
            _ => String::from_value(v).map(Some),
        }
    }
}

impl FromValue for Vec<u8> {
    fn from_value(v: &Value) -> Result<Self> {
        match v {
            Value::Null => Err(Error::Convert("NULL cannot convert to binary".into())),
            Value::Bytes { data, .. } => Ok(data.to_vec()),
            Value::Text(s) => Ok(s.as_bytes().to_vec()),
        }
    }
}

impl FromValue for bool {
    fn from_value(v: &Value) -> Result<Self> {
        match v {
            Value::Text(s) if s == "1" || s.eq_ignore_ascii_case("true") => Ok(true),
            Value::Text(s) if s == "0" || s.eq_ignore_ascii_case("false") => Ok(false),
            _ => Err(Error::Convert(format!("cannot convert {v:?} to bool"))),
        }
    }
}

macro_rules! from_int {
    ($($t:ty),*) => {$(
        impl FromValue for $t {
            fn from_value(v: &Value) -> Result<Self> {
                match v {
                    Value::Text(s) => s.parse().map_err(|_| {
                        Error::Convert(format!("cannot convert {s:?} to {}", stringify!($t)))
                    }),
                    _ => Err(Error::Convert(format!("cannot convert {v:?} to {}", stringify!($t)))),
                }
            }
        }
        impl FromValue for Option<$t> {
            fn from_value(v: &Value) -> Result<Self> {
                match v {
                    Value::Null => Ok(None),
                    _ => <$t>::from_value(v).map(Some),
                }
            }
        }
    )*};
}
from_int!(i8, i16, i32, i64, u32, u64, f32, f64);

impl FromValue for Option<bool> {
    fn from_value(v: &Value) -> Result<Self> {
        match v {
            Value::Null => Ok(None),
            _ => bool::from_value(v).map(Some),
        }
    }
}
