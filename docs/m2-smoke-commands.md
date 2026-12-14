# M2 实机冒烟操作说明

给操作者在 DESKTOP-K93N3P8 上跑单跳 / 两跳 SOCKS 冒烟用。本文不附真实 UUID、密码、Reality 公钥/私钥、订阅 token 或完整订阅 URL。落地文件与订阅副本必须放在仓库之外。

- clash-rs 钉死版本：`v0.10.12`（`https://github.com/ibigbug/clash-rs`）。
- 集成方式：sidecar。拉起的进程名是 `clash-rs` / `clash-rs.exe`，不要把该二进制改名为 `nextfo-dataplane`，也不要提交进 git。
- `v0.10.12` 尚未实现 `client-fingerprint`（uTLS）。若 VLESS Reality 握手失败，改测备用 SS 落地，不要改仓库里的生成器去猜字段。
- `sock2proc` 无许可证声明。本机冒烟可以拉起已构建的 clash-rs；**不要分发**该二进制。
- 临时 clash 配置写在 `%TEMP%\nextfo-smoke\<唯一目录>\`，尽可能收紧 ACL。`Ctrl+C` 后 CLI 会 `stop` 并删除该目录。不要把配置写进源码树。
- 验证出口时只用 `--socks5-hostname`（DNS 也走代理）。期望经 SOCKS 看到的公网 IPv4 为 `<EGRESS>`。直连 `ifconfig.me` 看到的本机公网 IP **不要**写进仓库、PR 或本文件。

## 准备

仓库根目录：

```text
cargo build -p nextfo-cli
```

将 `nextfo-cli` 路径记为 `NF`（PowerShell 例：`$NF = "$PWD\target\debug\nextfo-cli.exe"`）。sidecar 需要仓库外的 clash-rs 二进制，用 `--clash-bin` 指向它。监听地址用 `127.0.0.1:17890`，若被占用再换端口。

实机落地文件与订阅副本（不要入库）：

```text
%USERPROFILE%\.nextfo\smoke\exit-vless.yaml
%USERPROFILE%\.nextfo\smoke\exit-ss.yaml          （若有备用 SS 落地）
%USERPROFILE%\.nextfo\smoke\subscription.yaml     （订阅正文的本地副本，不要把 URL 写进仓库）
```

## 7.1 单跳（PR-b）

终端 A（保持运行）：

```text
& $NF smoke --exit-file $env:USERPROFILE\.nextfo\smoke\exit-vless.yaml --listen 127.0.0.1:17890 --clash-bin <path-to-clash-rs.exe>
```

期望：退出码在 Ctrl+C 之前保持运行（启动成功后不立即退出）、打印本机回环监听地址、协议、单跳或两跳以及 `check_url` 是否存在。连接提示不显示节点名、节点 ID、远端地址、检查网址或密钥。仅显式运行 `--list-fronts` 时列出节点供选择。若落地是 HY2 或 `!enabled_for_connect()`，进程以非 0 退出，并说明「仅解析，不作为连接验收」。

终端 B：

```text
curl.exe -sS --max-time 25 --socks5-hostname 127.0.0.1:17890 https://ifconfig.me
```

若落地文件有 `check_url`，再跑：

```text
curl.exe -sS --max-time 25 --socks5-hostname 127.0.0.1:17890 "<check_url>"
```

期望：`ifconfig.me` 的标准输出为 **`<EGRESS>`**（允许末尾换行）。`check_url` 的响应须能表明同一出口（若它返回的是 IP，同样应为 `<EGRESS>`）。必须使用 `--socks5-hostname`，不要用只代理连接、本地解析 DNS 的形式。

再测备用 SS 落地（若有 `exit-ss.yaml`），同样期望 `<EGRESS>`：

```text
& $NF smoke --exit-file $env:USERPROFILE\.nextfo\smoke\exit-ss.yaml --listen 127.0.0.1:17890 --clash-bin <path-to-clash-rs.exe>
```

否定检查：在终端 A 用 Ctrl+C 停掉后，同样的 `curl --socks5-hostname` 应失败（连接被拒绝或类似错误），而不是仍然返回一个公网 IP。

可选：保持单跳运行，每隔几分钟 curl 一次，累计约 1 小时（可与两跳测试分担，但至少有一种成功路径跑满）。

## 7.2 两跳（PR-d）

可用前置包括：**无插件 SS AEAD/TCP**、传输字段完整的 **VLESS**（`tcp+tls` / `tcp+reality` / `ws+tls` / `grpc+tls`）、以及 **AnyTLS**。`--list-fronts` 会打印可用前置的 `id` / `name` / 协议变体，以及 `skipped` 摘要（类型 + 原因，无密钥）。VMess、Trojan、带 `plugin` / `plugin-opts` 或非 TCP `network` 的 SS、传输字段不完整或未支持的 VLESS、以及 **Hysteria2**（试验报告：clash-rs v0.10.12 不能把 Hysteria2 用作 TCP 中继 / `connect-via` 前置，解析保留、永不拿去拨号），只用于跳过，不会拿去拨号。链式字段是 clash-rs v0.10.12 的 `connect-via`（写在 Reality 落地上，指向 `nextfo-front`）。失败时 CLI **不会**降级成单跳、直连或只走机场。

若列表里没有可用前置，输出会写「链式未测，等待协调方」，不要把它当成内核止损。

先列出前置：

```text
& $NF smoke --sub-file $env:USERPROFILE\.nextfo\smoke\subscription.yaml --list-fronts
```

（上面 PowerShell 示例里的路径与简报第 7 节一致。也可加 `--clash-bin`，列出前置时不需要它。）

每种可用前置协议至少测一条（同一变体有多条时取列表中第一条）：有 HY2 就测 HY2 → Reality；有完整 VLESS 就测 VLESS → Reality；若还有无插件 SS，也测一条。记住其 `NodeId`。终端 A（也可改用 `--front-name <唯一名称>`）：

```text
& $NF smoke --exit-file $env:USERPROFILE\.nextfo\smoke\exit-vless.yaml --sub-file $env:USERPROFILE\.nextfo\smoke\subscription.yaml --front-id <id> --listen 127.0.0.1:17890 --clash-bin <path-to-clash-rs.exe>
```

终端 B 重复 7.1 的 curl。期望仍是 **`<EGRESS>`**，不是前置机场的出口 IP。若得到的是其它 IP，视为链式失败（可能走成了只经机场），**不要**把它写成成功。落地仍是 Reality / `exit-vless.yaml`；没有 `exit-ss.yaml` 时如实记录，不要改配置蒙混，也不要把 HY2 当落地。

## 7.3 写入报告时

只写：日期（Australia/Perth）、clash-rs tag、集成方式（sidecar）、题目、通过或失败、出口是否为 `<EGRESS>`、大约耗时与稳定性。不要贴落地文件、订阅、完整配置或未打码 URL。

