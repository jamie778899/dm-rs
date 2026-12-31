# dm-rs

达梦 DM8 的异步驱动。纯 Rust 实现，不用安装客户端。支持普通 SSL、国密 SSL（TLCP）和 SM4 通信加密。

改自 [dm-rust](https://github.com/daxiangme/dm-rust) 0.1.1（Apache-2.0，见 [LICENSE](./LICENSE) 和 [NOTICE](./NOTICE)）。

只支持 DM8。在 8.1.4.6 上测过，其他版本还没有验证。

## 连接

连接串：

```text
dm://用户:密码@主机:端口[/模式][?属性=值&…]
jdbc:dm://主机:端口?user=用户&password=密码&schema=模式
```

主机省略时是 `localhost`，端口省略时是 `5236`。用户名和密码里的特殊字符用 `%XX` 转义。IPv6 地址写在 `[]` 里。

```rust
let mut conn = dm::connect("dm://SYSDBA:SYSDBA@127.0.0.1:5236").await?;
```

也可以先填 [`Config`](src/dsn.rs)，再连接。调用方已经建好 TCP（例如 SSH 隧道）时，用 [`Connection::open`](src/conn.rs)。

常用属性：

| 属性 | 说明 |
| :--- | :--- |
| `schema` | 登录后的当前模式 |
| `autoCommit` | 是否自动提交，默认 `true` |
| `appName` | 会话列表里显示的程序名 |
| `connectTimeout` | 连接超时，单位毫秒，默认 `5000`，`0` 表示不限制 |
| `rowPrefetch` | 每次预取的行数，默认 `10` |
| `compress` | `0` 不压缩，`1` 或 `2` 压缩较长的消息 |
| `ssl` | `disable`、`prefer`、`require`。服务器要求加密时必须打开 |
| `sslVerify` | `none`、`ca`、`full`，默认 `full` |
| `sslCa` | CA 证书文件 |
| `sslCert` / `sslKey` / `sslKeyPassword` | 客户端证书和私钥。国密 SSL 用 PEM；普通 SSL 用 PEM 或 PKCS#12 |
| `sslHost` | 校验证书时用的主机名，默认用连接的主机 |

服务器用普通 SSL 还是国密 SSL，要握手之后才知道，两种设置都要先准备好。加密失败直接报错，不退回明文。

## 查询和更新

占位符是 `?`、`:1` 或 `:name`。结果按预取行数继续取，读到一半可以停，会话继续用。

```rust
let n = conn.exec("insert into t(id, name) values(?, ?)", &[1.into(), "达梦".into()]).await?;

let mut rows = conn.query("select id, name from t where id = ?", &[1.into()]).await?;
while let Some(row) = rows.next().await? {
    let id: i64 = row.get(0)?;
    let name: String = row.get(1)?;
}

let stmt = conn.prepare("select name from t where id = ?").await?;
let mut rows = stmt.query(&mut conn, &[2.into()]).await?;
stmt.close(&mut conn).await?;
```

`query` 返回游标。`query_all` 一次取完全部行。二进制大字段默认整段读出；只要开头时用连接上的 `fetch`。

过程调用：

```rust
let out = conn.call("begin p(?, ?); end;", &[
    dm::Arg::In(1.into()),
    dm::Arg::Out(dm::TypeHint::int()),
]).await?;
```

`{call p(?)}` 和 `{?=call f(?)}` 会改写成匿名块再发送。

## 事务

默认自动提交。`begin` 之后关闭自动提交，直到 `commit` 或 `rollback`。

```rust
conn.begin().await?;
conn.exec("update t set name = ? where id = ?", &["新名字".into(), 1.into()]).await?;
conn.commit().await?;
```

## 测试

不连服务器的测试：`cargo test --lib`。

连真实库：`tests/live.rs`。`DM_TEST` 是逗号分隔的 `主机:端口`，`DM_TEST_PASSWORD` 是 `SYSDBA` 的密码；没有设置时跳过。会新建并删除以 `RDT_` 开头的对象。`DM_TEST_GM` 是打开了国密 SSL 的服务器，证书在 `tests/gm`。
