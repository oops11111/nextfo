# 内核选型调查依据（可追溯来源）

本文件只记录公开源码/文档位置与结论，不含任何节点地址、密钥或订阅信息。

## clash-rs（Nextfo 当前钉死版本）

- 二进制：本地 `clash-rs v0.10.12`，`clash-rs.exe -v` 输出；Git commit `2f62452678211746348b97e72fee0e78b8dc1b40`（tag `v0.10.12`）；SHA256 见 reports/core-comparison/environment.json。
- 仓库：https://github.com/ibigbug/clash-rs （README 指向 Watfaq/clash-rs releases）
- 许可证：Apache License 2.0（`LICENSE` 原文 "Apache License Version 2.0, January 2004"）。分发注意：Nextfo 文档 `docs/m2-clash-rs-license.md` 记录依赖 `sock2proc` 无许可证声明，本机冒烟可用但不应分发该二进制。
- 配置校验命令：`clash-rs -t -d <dir> -c <file>`，来自 `clash-rs --help`：`-t, --test-config  Test configuration and exit`。本地实测可用。
- 链式实现：`clash-lib/src/app/outbound/manager.rs` 中 `init_handler_connectors()` 读取 `support_dialer()` 返回的 connector 名（来源于 `common_opts.connector`，即 `connect-via`/`dialer-proxy`），用 `ProxyConnector::new(outbound, DirectConnector)` 注册；源码注释明确写道：若 provider 声明了 connector 但未注册，健康检查会 "silently fall back to a direct connection"。这提示**配置层面必须保证前置正确注册**，否则存在直连风险。
- 链式拨号：`clash-lib/src/proxy/utils/proxy_connector.rs` 的 `connect_stream()` 调用 `proxy.connect_stream_with_connector(&sess, resolver, self.connector.as_ref())`，链路名通过 `append_to_chain()` 记录；`connect_datagram()` 对 UDP 有对应实现。
- 协议支持：README 的 outbounds 表列出 `ss`/`anytls`/`vless`/`hysteria2`；VLESS 支持 REALITY；`anytls` 传输为 TLS。README help 中未见 `client-fingerprint` 相关选项。
- Nextfo 侧实现：`origin/main:crates/nextfo-dataplane/src/clashrs_config.rs` 的 `landing_proxy()` 在落地代理写 `connect-via`，`front_anytls()` 写 `type: anytls` 与 sni/skip-cert-verify/alpn/udp；`rules` 仅一条 `MATCH,nextfo-exit`；`socks_port()` 强制 127.0.0.1。

## Mihomo（对照内核）

- 二进制：本地 Clash Verge 附带 `verge-mihomo.exe`，`verge-mihomo.exe -v` 输出 `Mihomo Meta v1.19.33 windows amd64`；上游 tag v1.19.33 commit `3f27ef39f8c96bbfbc8b0b9bb10f5c9ef60149d8`（GitHub Git refs API）；SHA256 见 environment.json。
- 仓库：https://github.com/MetaCubeX/mihomo
- 许可证：MIT（`LICENSE` 原文 "Permission is hereby granted, free of charge..."，版权 2023 KT）。
- 配置校验命令：`mihomo -t -d <dir> -f <file>`，来自 `mihomo -h`：`-t test configuration and exit`。本地实测可用。
- `dialer-proxy`：官方 Wiki https://wiki.metacubex.one/config/proxies/ 原文："指定当前 proxies 通过 dialer-proxy 建立网络连接，值可以为策略组/出站代理的 name"；代理 `name` 必须唯一。与 clash-rs 的 `connect-via` 语义均为「经指定前置建立网络连接」。
- AnyTLS 会话参数：官方 Wiki https://wiki.metacubex.one/config/proxies/anytls/ 明确为代理级字段、单位秒、默认值：
  - `idle-session-check-interval` 默认 30 秒：检查空闲会话的时间间隔。
  - `idle-session-timeout` 默认 30 秒：检查中关闭闲置超过该值的会话。
  - `min-idle-session` 默认 0：检查中至少前 n 个空闲会话保持打开。
- Wiki 提示：Mihomo 不支持 AnyTLS+Reality 组合。
- 多复用：`smux` 仅限 TCP 传输协议，与 AnyTLS 会话复用是不同层次，不应混淆。

## 参数映射差异

1. 链式字段：`connect-via`（clash-rs）↔ `dialer-proxy`（Mihomo）。
2. AnyTLS 会话参数：Mihomo 暴露三个参数；clash-rs v0.10.12 生成器未暴露。
3. VLESS `client-fingerprint`：Mihomo 支持；clash-rs v0.10.12 不支持（Nextfo 文档亦说明）。

## 平台差异

Shadowrocket 为 iOS 平台客户端，与本次 Windows 实机环境不同，不作为同环境对照，本报告未采用。
