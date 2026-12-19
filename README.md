# 跨步 / Nextfo

启用保护后，被接管的公网流量经用户指定的 VPS 出口。路径失败时保持阻断，不会改走直连。

跨步不是匿名工具，也不保证网站认定所在国家或身份。

## 构建

需要 Rust stable（见 `rust-toolchain.toml`）。

```text
cargo test --workspace
cargo build --workspace
```

在 Windows 上与 CI 对齐的检查：

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo build --workspace
```

数据平面仅使用 Rust 实现，不使用 mihomo、sing-box 或其他 Go 内核。

本仓库以 [Apache License 2.0](LICENSE) 许可发布。

## 落地文件

落地配置为 YAML 或 JSON，字段使用 snake_case，恰好包含 **一个** 落地节点，并可附带可选的 `check_url`。示例见 [`fixtures/exit/`](fixtures/exit/)。

| 字段 | 说明 |
|---|---|
| `version` | 目前为 `1`（缺省时按 `1` 处理） |
| `landing.name` | 名称 |
| `landing.protocol` | `vless-reality`、`ss-aead` 或 `hysteria2` |
| `landing.server` / `landing.port` | 服务器与端口 |
| `landing.uuid` / `landing.flow` / `landing.reality` | `vless-reality` 参数；`flow` 缺省为 `xtls-rprx-vision` |
| `landing.method` / `landing.password` | `ss-aead` 参数；`method` 允许 `aes-128-gcm`、`aes-256-gcm`、`chacha20-ietf-poly1305` |
| `landing.password` / `landing.sni` | `hysteria2` 参数；`sni` 可选 |
| `check_url` | 可选，必须是 `http://` 或 `https://`；缺省或空字符串视为未设置 |

`hysteria2` 在本里程碑只解析并标记为「仅解析 / 不作为连接验收」。MVP 连接验收暂以 VLESS Reality 与 SS 为准。

## 标识

- 命令行：`nextfo-cli`
- 服务显示名：`Nextfo Guard`（内部短名 `NextfoGuard`）
- 数据面进程名：`clash-rs.exe`，由 `nextfo-dataplane` 管理
- 守卫管道：`\\.\pipe\NextfoGuard`（协议 v2）

各进程的职责、启动顺序和故障处理见[运行架构](docs/design/runtime-process-boundary.md)。
