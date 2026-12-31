//! 连接串和连接设置。

use std::fs;
use std::time::Duration;

use native_tls::{Certificate, Identity, TlsConnector};

use crate::conn::{Connection, Options, Tls, TlsOptions};
use crate::error::{Error, Result};
use crate::gmcert::Verify;
use crate::tlcp::GmOptions;

/// 什么时候加密。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SslMode {
    /// 不加密。
    Disable,
    /// 服务器要求时加密。
    #[default]
    Prefer,
    /// 必须加密。
    Require,
}

/// SSL 证书怎么校验、用哪些文件。
#[derive(Debug, Clone, Default)]
pub struct Ssl {
    pub mode: SslMode,
    pub verify: Verify,
    pub ca: Option<String>,
    pub cert: Option<String>,
    pub key: Option<String>,
    pub key_password: String,
    /// 校验证书时用的主机名。空则用连接的主机。
    pub host: String,
}

/// 建立连接要用的设置。
#[derive(Debug, Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub schema: Option<String>,
    pub app_name: String,
    pub host_name: String,
    pub read_only: bool,
    pub compress: bool,
    pub auto_commit: bool,
    pub connect_timeout: Duration,
    pub fetch_size: i64,
    pub ssl: Ssl,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            host: "localhost".into(),
            port: 5236,
            user: String::new(),
            password: String::new(),
            schema: None,
            app_name: "dm-rs".into(),
            host_name: String::new(),
            read_only: false,
            compress: false,
            auto_commit: true,
            connect_timeout: Duration::from_millis(5000),
            fetch_size: 10,
            ssl: Ssl::default(),
        }
    }
}

impl Config {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        user: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        Config {
            host: host.into(),
            port,
            user: user.into(),
            password: password.into(),
            ..Default::default()
        }
    }

    /// 解析 `dm://user:password@host:port[/schema][?…]` 或 `jdbc:dm://…`。
    pub fn parse(url: &str) -> Result<Self> {
        parse(url)
    }
}

/// 按连接串连接。
pub async fn connect(url: &str) -> Result<Connection> {
    connect_with(&Config::parse(url)?).await
}

/// 按设置连接。
pub async fn connect_with(cfg: &Config) -> Result<Connection> {
    let tcp = connect_tcp(&cfg.host, cfg.port, cfg.connect_timeout).await?;
    let (opts, tls_error) = options(cfg)?;
    let mut conn = match Connection::open(tcp, &opts).await {
        Ok(c) => c,
        Err(Error::TlsConfig) if tls_error.is_some() => {
            return Err(tls_error.unwrap());
        }
        Err(e) => return Err(e),
    };
    conn.set_fetch_size(cfg.fetch_size);
    conn.set_auto_commit(cfg.auto_commit);
    if let Some(schema) = &cfg.schema
        && !schema.is_empty()
        && conn.schema() != schema
    {
        let sql = format!("SET SCHEMA {}", quote_ident(schema));
        conn.execute(&sql).await?;
    }
    Ok(conn)
}

fn quote_ident(s: &str) -> String {
    if s.bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c == b'#')
        && s.bytes().next().is_some_and(|c| !c.is_ascii_digit())
    {
        s.to_string()
    } else {
        format!("\"{}\"", s.replace('"', "\"\""))
    }
}

async fn connect_tcp(host: &str, port: u16, timeout: Duration) -> Result<tokio::net::TcpStream> {
    let addrs: Vec<_> = tokio::net::lookup_host((host, port))
        .await
        .map_err(Error::from)?
        .collect();
    if addrs.is_empty() {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no address found for the host",
        )));
    }
    let mut last = None;
    for addr in addrs {
        let fut = tokio::net::TcpStream::connect(addr);
        let r = if timeout.is_zero() {
            fut.await
        } else {
            match tokio::time::timeout(timeout, fut).await {
                Ok(r) => r,
                Err(_) => Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "connect timed out",
                )),
            }
        };
        match r {
            Ok(s) => return Ok(s),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap().into())
}

fn options(cfg: &Config) -> Result<(Options, Option<Error>)> {
    let ssl_host = if cfg.ssl.host.is_empty() {
        cfg.host.clone()
    } else {
        cfg.ssl.host.clone()
    };
    let gm = GmOptions {
        host: ssl_host,
        verify: cfg.ssl.verify,
        ca: cfg.ssl.ca.as_ref().map(|p| read_text(p)).transpose()?,
        client: match (&cfg.ssl.cert, &cfg.ssl.key) {
            (Some(c), Some(k)) => {
                Some((read_text(c)?, read_text(k)?, cfg.ssl.key_password.clone()))
            }
            _ => None,
        },
    };
    let (connector, tls_error) = match cfg.ssl.mode {
        SslMode::Disable => (None, None),
        _ => match tls_connector(&cfg.ssl) {
            Ok(c) => (Some(c), None),
            Err(e) => (None, Some(e)),
        },
    };
    let tls = match cfg.ssl.mode {
        SslMode::Disable => Tls::Off,
        SslMode::Prefer => Tls::Prefer(TlsOptions { connector, gm }),
        SslMode::Require => Tls::Require(TlsOptions { connector, gm }),
    };
    Ok((
        Options {
            user: cfg.user.clone(),
            password: cfg.password.clone(),
            read_only: cfg.read_only,
            compress: cfg.compress,
            tls,
            app_name: cfg.app_name.clone(),
            host_name: cfg.host_name.clone(),
        },
        tls_error,
    ))
}

fn tls_connector(s: &Ssl) -> Result<TlsConnector> {
    let mut b = TlsConnector::builder();
    b.danger_accept_invalid_certs(s.verify == Verify::None)
        .danger_accept_invalid_hostnames(s.verify != Verify::Full);
    if let Some(ca) = &s.ca {
        let pem = fs::read(ca).map_err(|e| Error::Config(format!("cannot read CA {ca}: {e}")))?;
        let cert = Certificate::from_pem(&pem).map_err(Error::from)?;
        b.add_root_certificate(cert).disable_built_in_roots(true);
    }
    if let (Some(cert), Some(key)) = (&s.cert, &s.key) {
        let cert =
            fs::read(cert).map_err(|e| Error::Config(format!("cannot read cert {cert}: {e}")))?;
        let id = if looks_pkcs12(&cert) {
            Identity::from_pkcs12(&cert, &s.key_password)
        } else {
            let key =
                fs::read(key).map_err(|e| Error::Config(format!("cannot read key {key}: {e}")))?;
            Identity::from_pkcs8(&cert, &key)
        };
        b.identity(id.map_err(Error::from)?);
    }
    b.build().map_err(Error::from)
}

fn looks_pkcs12(b: &[u8]) -> bool {
    b.first() == Some(&0x30) && !b.starts_with(b"-----")
}

fn read_text(path: &str) -> Result<String> {
    fs::read_to_string(path).map_err(|e| Error::Config(format!("cannot read {path}: {e}")))
}

fn parse(url: &str) -> Result<Config> {
    let url = url.trim();
    let rest = if let Some(r) = url.strip_prefix("jdbc:dm://") {
        r
    } else if let Some(r) = url.strip_prefix("dm://") {
        r
    } else {
        return Err(Error::Config(
            "url must start with dm:// or jdbc:dm://".into(),
        ));
    };
    let (rest, query) = match rest.split_once('?') {
        Some((r, q)) => (r, q),
        None => (rest, ""),
    };
    let mut cfg = Config::default();
    if let Some((auth, hostpart)) = rest.rsplit_once('@') {
        let (user, pass) = auth.split_once(':').unwrap_or((auth, ""));
        cfg.user = pct_decode(user);
        cfg.password = pct_decode(pass);
        parse_host(&mut cfg, hostpart)?;
    } else if !rest.is_empty() {
        parse_host(&mut cfg, rest)?;
    }
    for kv in query.split('&').filter(|x| !x.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        apply(&mut cfg, k, &pct_decode(v))?;
    }
    if cfg.user.is_empty() {
        return Err(Error::Config("user is required".into()));
    }
    Ok(cfg)
}

fn parse_host(cfg: &mut Config, hostpart: &str) -> Result<()> {
    let (hostport, schema) = match hostpart.split_once('/') {
        Some((h, s)) if !s.is_empty() => (h, Some(pct_decode(s))),
        Some((h, _)) => (h, None),
        None => (hostpart, None),
    };
    if let Some(s) = schema {
        cfg.schema = Some(s);
    }
    if hostport.is_empty() {
        return Ok(());
    }
    if let Some(rest) = hostport.strip_prefix('[') {
        let (h, p) = rest
            .split_once(']')
            .ok_or_else(|| Error::Config("invalid IPv6 host".into()))?;
        cfg.host = h.into();
        if let Some(p) = p.strip_prefix(':') {
            cfg.port = p
                .parse()
                .map_err(|_| Error::Config(format!("invalid port {p}")))?;
        }
        return Ok(());
    }
    match hostport.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && p.bytes().all(|c| c.is_ascii_digit()) => {
            cfg.host = h.into();
            cfg.port = p
                .parse()
                .map_err(|_| Error::Config(format!("invalid port {p}")))?;
        }
        _ => cfg.host = hostport.into(),
    }
    Ok(())
}

fn apply(cfg: &mut Config, key: &str, value: &str) -> Result<()> {
    let k = key.to_ascii_lowercase();
    match k.as_str() {
        "user" => cfg.user = value.into(),
        "password" => cfg.password = value.into(),
        "host" => cfg.host = value.into(),
        "port" => {
            cfg.port = value
                .parse()
                .map_err(|_| Error::Config(format!("invalid port {value}")))?
        }
        "schema" => cfg.schema = Some(value.into()),
        "appname" => cfg.app_name = value.into(),
        "hostname" | "osname" => cfg.host_name = value.into(),
        "autocommit" => cfg.auto_commit = parse_bool(value)?,
        "connecttimeout" => {
            let ms: u64 = value
                .parse()
                .map_err(|_| Error::Config(format!("invalid connectTimeout {value}")))?;
            cfg.connect_timeout = Duration::from_millis(ms);
        }
        "rowprefetch" => {
            cfg.fetch_size = value
                .parse()
                .map_err(|_| Error::Config(format!("invalid rowPrefetch {value}")))?;
        }
        "compress" => cfg.compress = matches!(value, "1" | "2" | "true"),
        "readonly" => cfg.read_only = parse_bool(value)?,
        "ssl" => {
            cfg.ssl.mode = match value.to_ascii_lowercase().as_str() {
                "disable" | "off" | "0" | "false" => SslMode::Disable,
                "prefer" => SslMode::Prefer,
                "require" | "on" | "1" | "true" => SslMode::Require,
                _ => return Err(Error::Config(format!("invalid ssl {value}"))),
            }
        }
        "sslverify" => {
            cfg.ssl.verify = match value.to_ascii_lowercase().as_str() {
                "none" | "false" | "0" => Verify::None,
                "ca" => Verify::Ca,
                "full" | "true" | "1" => Verify::Full,
                _ => return Err(Error::Config(format!("invalid sslVerify {value}"))),
            }
        }
        "sslca" | "sslfilespath" => cfg.ssl.ca = Some(value.into()),
        "sslcert" | "sslcertpath" => cfg.ssl.cert = Some(value.into()),
        "sslkey" | "sslkeypath" => cfg.ssl.key = Some(value.into()),
        "sslkeypassword" | "sslkeystorepass" => cfg.ssl.key_password = value.into(),
        "sslhost" | "sslservername" => cfg.ssl.host = value.into(),
        _ => return Err(Error::Config(format!("unknown url parameter {key:?}"))),
    }
    Ok(())
}

fn parse_bool(v: &str) -> Result<bool> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => Err(Error::Config(format!("invalid boolean {v}"))),
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dm_url() {
        let o = Config::parse("dm://SYSDBA:p%40ss@127.0.0.1:5237/MYSCHEMA").unwrap();
        assert_eq!(
            (
                o.user.as_str(),
                o.password.as_str(),
                o.host.as_str(),
                o.port
            ),
            ("SYSDBA", "p@ss", "127.0.0.1", 5237)
        );
        assert_eq!(o.schema.as_deref(), Some("MYSCHEMA"));
        assert_eq!(Config::parse("dm://a:b@h").unwrap().port, 5236);
        let o = Config::parse(
            "jdbc:dm://[::1]:5236?user=SYSDBA&password=x&schema=SYSDBA&autoCommit=false",
        )
        .unwrap();
        assert_eq!(
            (o.host.as_str(), o.port, o.user.as_str()),
            ("::1", 5236, "SYSDBA")
        );
        assert!(!o.auto_commit);
        assert!(Config::parse("mysql://a:b@h").is_err());
        assert!(Config::parse("dm://a:b@h?foo=1").is_err());
    }
}
