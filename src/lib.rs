//! 达梦 DM8 的异步驱动，改自 dm-rust 0.1.1（Apache-2.0），改动见 README。

mod bind;
mod codec;
mod conn;
mod crypto;
mod dsn;
mod error;
mod gmcert;
mod msg;
mod rows;
mod tlcp;
mod types;
mod value;
mod wire;

pub use bind::{Arg, Param, TypeHint};
pub use conn::{Connection, Options, Reply, Statement, Tls, TlsOptions};
pub use dsn::{Config, Ssl, SslMode, connect, connect_with};
pub use error::{Error, Result};
pub use gmcert::{CertError, Verify};
pub use msg::{Column, ParamDesc};
pub use rows::{FromValue, Row, Rows};
pub use tlcp::GmOptions;
pub use types::*;
pub use value::Value;
pub use wire::Encoding;
