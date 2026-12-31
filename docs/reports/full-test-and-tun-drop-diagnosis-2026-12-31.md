# Nextfo 全量软件测试与 TUN 会话断开诊断报告

- 测试时间：2026-12-30 23:22 至 2026-12-31 00:58（AWST，UTC+8）
- 仓库：`oops11111/nextfo`，分支 `main`
- 提交：`0710dd7f7ed0ead95ad23a35ee7268b67334f569`（`fix(ui): snap thin border widths to whole physical pixels`）
- 产品版本：0.1.22
- 内核：发布 `sidecar-clash-rs-4c30b4cb` 中的 `clash-rs.zip`（SHA-256 `00715a23f05295fd39cbfcdd8e5d6be84956f94736e91a55f677ca1f7b5ca60c`）
- 出口节点：测试用 VLESS Reality 单跳节点。本报告不记录节点地址、端口、名称和凭据。
- 环境：Linux 虚拟机；Windows Server 2022 测试机（无 OpenGL 2.0，无可用公网 IPv6）；Rust 1.99.0
- 源码改动：无。诊断版程序只在仓库外的副本中构建，测完已删除。
- 性质：工程验证。发布验收、许可证审核和打包批准均未成立。

## 1. 结论

1. **TUN 会话约 30 秒后自行断开，原因已确认。** 内核建立的两条分流路由下一跳是 `0.0.0.0`，而 Nextfo 的健康检查只接受 `198.18.0.1`，于是把正常工作的隧道判定为故障。只放宽这一条件的诊断版能稳定保持 150 秒。
2. **CI 检查全部通过。** Linux 30 条命令、Windows 29 条 CI 命令和 4 条 R4 审计命令的退出码都是 0。
3. **内核可用。** `clash-rs.exe` 与仓库记录的校验值一致，4 项依赖内核的测试通过。
4. **真实节点可以出网。** 经 SOCKS 代理和 TUN 隧道访问外网时，出口地址都是该节点。
5. **故障恢复符合预期。** 强制结束内核、服务进程崩溃后阻断保持；连接中用命令行卸载服务后阻断被清除。
6. **MSI 卸载的已知问题仍在。** 守卫服务运行时卸载返回 1603 / U03，先停止服务再卸载可以成功。
7. **原版打包脚本拒绝这个内核包。** 包内目录结构与脚本要求不一致，MSI 测试使用的是放宽检查后生成的测试包。
8. **部分手动测试失败。** 包括进程树停止超时、订阅原生测试和多项界面测试。

## 2. 问题清单

| 编号 | 问题 | 状态 | 影响 |
| --- | --- | --- | --- |
| P1 | 健康检查误判分流路由，TUN 会话约 30 秒后断开 | 原因已确认 | 当前版本无法持续使用 TUN，带守卫时断开后保持阻断 |
| P2 | `service check --egress` 只返回会话空闲 | P1 的连带结果 | 诊断版中该检查正常 |
| P3 | `--unlock-on-exit` 退出后阻断未解除 | 很可能是 P1 的连带结果 | 诊断版中自动解锁正常 |
| P4 | 服务运行时 MSI 卸载返回 1603 / U03 | 再次复现 | 需要先停止服务才能卸载 |
| P5 | `package.ps1` 和 `make.rs` 拒绝新内核包 | 已复现 | 无法按正式流程生成 MSI |
| P6 | 服务管道读取经常返回 Busy | 已观察到 | 状态查询需要重试 |
| P7 | 进程树、订阅原生和界面手动测试失败 | 原因未定位 | 见第 6 节 |

## 3. TUN 会话断开诊断

### 3.1 原因

连接阶段的就绪检查（`crates/nextfo-dataplane/src/tun_windows.rs` 第 679–680 行）只要求 `nextfo` 网卡上存在 `0.0.0.0/1` 和 `128.0.0.0/1` 两条路由，所以连接能够成功。

连接后的健康检查 `probe_tun_path`（同一文件第 778–779 行）额外要求这两条路由的 `NextHop` 等于 `198.18.0.1`。该检查由提交 `17a5437`（G-17）引入。

`check_health`（`crates/nextfo-session/src/windows.rs` 第 539 行起）两次探测至少间隔 5 秒，连续第 4 次失败即判定故障（`MAX_TUN_PRESENCE_MISSES = 3`）。服务端每秒触发一次检查，所以没有客户端轮询时也会断开。服务随后拆除会话并保留阻断。

### 3.2 对照结果

| 编号 | 构建 | 模式 | 结果 |
| --- | --- | --- | --- |
| D1 | 原版 | 服务模式，带守卫 | 29.4 秒后断开，`last_failure: Tun:Failed` |
| D2 | 原版 | 前台，不带守卫 | 32.8 秒后断开，报 `TUN adapter/path not observed intact while the dataplane process runs; restoring routes and DNS` |
| D3 | 诊断版 | 前台，不带守卫 | 保持 150 秒，无报错 |
| D4 | 诊断版 | 服务模式，带守卫 | 保持 150 秒，`last_failure: none` |
| D5 | 诊断版 | 前台，带守卫，`--unlock-on-exit` | 保持约 60 秒，Ctrl+C 后退出码 0，剩余 WFP 规则 0 条 |

D1 的时长从观察到 TUN 网卡起算。D1 和 D4 的连接命令分别耗时 40.9 秒和 42.0 秒。

### 3.3 断开前的现场（D1）

TUN 网卡于 00:38:07 出现，约每 6–7 秒采样一次，00:38:37 时网卡已消失。断开前的各次采样结果一致：

| 检查项 | 现场值 | 原版健康检查 |
| --- | --- | --- |
| `nextfo` 网卡 | Up，网卡标识（LUID）保持不变 | 通过 |
| 网卡地址 | `198.18.0.1/24`，Preferred | 通过 |
| `0.0.0.0/1` 路由 | 存在，下一跳 `0.0.0.0` | **不通过** |
| `128.0.0.0/1` 路由 | 存在，下一跳 `0.0.0.0` | **不通过** |
| 物理网卡 DNS 劫持 | 完整 | 通过 |

`clash-rs` 在断开前一直运行。`nextfo` 网卡上的 IPv4 路由如下：

| 目标 | 下一跳 | 跃点数 | 协议 |
| --- | --- | --- | --- |
| `0.0.0.0/1` | `0.0.0.0` | 0 | NetMgmt |
| `128.0.0.0/1` | `0.0.0.0` | 0 | NetMgmt |
| `198.18.0.0/24` | `0.0.0.0` | 256 | Local |
| `198.18.0.1/32` | `0.0.0.0` | 256 | Local |
| `198.18.0.255/32` | `0.0.0.0` | 256 | Local |
| 另外 3 条本地或组播路由 | `0.0.0.0` | 256 | Local |

断开后执行 `service diagnose`：会话 Idle，守卫 Blocking，`last_failure: Tun:Failed`。恢复时清除了 58 条规则。

D2–D4 期间单独测量网卡标识探测，耗时 486–544 毫秒，低于 2 秒上限，因此排除探测超时。

### 3.4 诊断版改动

只修改 `crates/nextfo-dataplane/src/tun_windows.rs` 第 778–779 行，让下一跳同时接受 `0.0.0.0`：

```diff
-    $lower = @($routes | Where-Object {{ $_.DestinationPrefix -eq '0.0.0.0/1' -and $_.NextHop -eq '{gateway}' }}).Count -gt 0
-    $upper = @($routes | Where-Object {{ $_.DestinationPrefix -eq '128.0.0.0/1' -and $_.NextHop -eq '{gateway}' }}).Count -gt 0
+    $lower = @($routes | Where-Object {{ $_.DestinationPrefix -eq '0.0.0.0/1' -and ($_.NextHop -eq '{gateway}' -or $_.NextHop -eq '0.0.0.0') }}).Count -gt 0
+    $upper = @($routes | Where-Object {{ $_.DestinationPrefix -eq '128.0.0.0/1' -and ($_.NextHop -eq '{gateway}' -or $_.NextHop -eq '0.0.0.0') }}).Count -gt 0
```

| 程序 | SHA-256 |
| --- | --- |
| 原版对照 `nextfo-cli.exe` | `f92bfc230638411ba7d604b1290faec26dd7fa01698b92cded3664de60bcb70a` |
| 诊断版 `nextfo-cli.exe` | `75567914c8939debebeb1b63c9fee7e014120e8f79d848ec671fe6ee69b0cf07` |

### 3.5 诊断版的其他观察

- D4：保持 150 秒后，`service check --egress` 显示会话已连接、出口为该节点。独立查询的出口地址也等于节点地址。断开连接后阻断保持，解锁清除 58 条规则。
- D5：输出 `--unlock-on-exit: deleted 58 Nextfo filter(s); sublayer deleted; provider deleted.`。代码在健康检查失败时会跳过自动解锁（`crates/nextfo-session/src/flow.rs` 第 658 行）。上一轮 L10 没有留下当时的失败输出，所以 P3 记为很可能同源。

### 3.6 测试过程说明

- D2 和 D3 由测试脚本强制结束，退出码 -1 不代表程序自身的退出结果。结束后物理网卡上残留一条主机路由，已手动删除。D2 中网卡消失后进程仍在运行，原因未查。
- 作废了 3 次测试脚本问题导致的尝试：D3 误用原版程序、D4 重复安装服务失败、D5 启动参数引号错误。
- D1 中内嵌的网卡标识计时无效，采用 D2–D4 的独立测量。

### 3.7 修复建议

1. 让 `probe_tun_path` 接受配套内核实际使用的下一跳 `0.0.0.0`，继续限定在唯一的 `nextfo` 网卡上匹配。
2. 一并评估另外两处使用相同条件的代码。它们目前看不到下一跳为 `0.0.0.0` 的分流路由，会将其视为不存在：
   - `cleanup_split_defaults`（`tun_windows.rs` 第 1905 行），负责清理分流路由，服务恢复和孤儿状态恢复也会调用它。
   - `check_splits`（`tun_windows/journal.rs` 第 596 行），在所有网卡上查找残留分流路由。

   这两处涉及删除路由和判定归属，不能直接照搬诊断版的放宽写法。其他 VPN 也可能使用下一跳为 `0.0.0.0` 的同类路由。
3. 现有单元测试只解析模拟的 JSON 结果，没有在真实路由表上执行这段 PowerShell。建议补充覆盖实际路由形态的回归测试。
4. 修复后在 Windows 上重跑第 5 节的场景，并延长保持时间。

## 4. 内核包与打包

| 项目 | 结果 |
| --- | --- |
| ZIP | 12218056 字节，472 个文件 |
| `clash-rs.exe` | 31667712 字节，SHA-256 `4c30b4cb809b03ccc7c4608acedfb84a90de08007fc0d5037ed5883c26a4dd05`，与 `tools/local-msi/sidecar.sha256` 一致 |
| `LICENSE` | 与仓库一致 |
| `licenses/` | 470 个文件，与仓库 `licenses/` 完全一致 |
| 原版 `package.ps1` | 失败：找不到 `input\licenses\runtime-NOTICE.md` |
| 测试用 MSI | 构建成功，原版 `verify.exe` 通过，475 个 CAB 成员逐一比对一致 |

`package.ps1` 要求的以下 4 个文件在内核包和仓库中都不存在：

- `licenses/runtime-NOTICE.md`
- `licenses/ui-cli-recipient-materials/NOTICE.md`
- `licenses/fix14-sidecar/NOTICE.md`
- `licenses/recipient-materials/wintun/LICENSE.txt`

`make.rs` 还要求至少 708 个文件，实际为 475 个。测试用 MSI 在仓库外的 `make.rs` 副本中把下限改为 475，并去掉其中两个必需路径（`licenses/recipient-materials/wintun/LICENSE.txt` 和 `licenses/fix14-sidecar/NOTICE.md`）。测试用 MSI 为 `Nextfo-Fix20-x64.msi`，57774080 字节，SHA-256 `fb2f2bfedcb356ec3811b87984e35b40f24e7544c0c325af658cf2f10cef434a`。

| 编号 | 测试（编译时写入内核校验值） | 结果 |
| --- | --- | --- |
| S1 | `clash_rs_binary_accepts_generated_profiles` | 通过 |
| S2 | `sidecar_listens_then_cleans_up` | 通过 |
| S3 | `plan_fixtures_pass_pinned_sidecar_offline` | 通过 |
| S4 | `embedded_sidecar_parses_all_72_synthetic_profiles` | 通过 |
| S5 | Windows 工作区测试 | 1692 通过，0 失败，57 忽略 |

## 5. 真实节点隧道测试（原版）

| 编号 | 场景 | 结果 | 观察 |
| --- | --- | --- | --- |
| L1 | SOCKS 代理出网 | 通过 | 出口地址等于节点地址。以 SYSTEM 身份的首次尝试报 `icacls` 状态 1332，改用提权管理员后通过 |
| L2 | 服务模式连接 | 失败 | 连接成功，会话存活时 DNS、HTTPS 和出口均正常，约 27–28 秒后断开，`service check --egress` 返回会话空闲。见 P1 |
| L3 | 防泄漏检查 | 通过（3 项有效） | 5 项测试通过，耗时 16.37 秒，结束后 TUN 仍在。有效项为直连 IPv4 阻断、直连 DNS 阻断、经隧道出网。IPv6 项因环境不支持直接返回；mDNS/LLMNR 在关闭守卫时也无回应 |
| L4 | 断开、重连、解锁 | 通过 | 断开后移除隧道并保持阻断；重连后隧道和出口恢复；连接中解锁被拒绝（`disconnect_first`，符合设计）；断开后解锁清除 58 条规则 |
| L5 | 强制结束内核 | 通过 | 隧道移除，阻断保持，解锁后清除 |
| L6 | 强制结束服务进程 | 通过 | 阻断保持，服务重启后未解锁，隧道已不存在 |
| L7 | 连接中命令行卸载服务 | 通过 | 清除 58 条规则，守卫干净，隧道已不存在 |
| L8 | 连接中 MSI 卸载 | 失败 | 返回 1603 / U03（`NextfoRemoveGuard`），守卫未清除。停止服务后卸载成功，退出码 0 |
| L9 | MSI 安装与文件校验 | 通过 | `clash-rs.exe`、`nextfo-cli.exe`、`nextfo-ui.exe`、`LICENSE` 的校验值与输入一致 |
| L9b | 服务运行时由提权管理员发起 MSI 卸载 | 失败 | 同样返回 1603 / U03，说明该问题在提权管理员和 SYSTEM 两种身份下都会出现。停止服务后卸载成功 |
| L10 | 前台连接加 `--unlock-on-exit` | 失败 | 退出后残留 54 条规则和一条主机路由，均已手动清理。见 P3 |
| L11 | 界面原生测试 | 未通过 | 界面提交测试失败，界面重连测试缺少前置条件。见第 6 节 |

说明：

- L4–L8 都在约 30 秒的会话窗口内执行，原始记录没有逐项确认操作发生时会话尚未被 P1 断开。
- L5–L8 的原始记录只列出隧道、守卫和规则状态，没有逐项给出路由和 DNS 的完整比对。
- L8 首次安装曾报告 I08（存在残留的 `%ProgramData%\Nextfo`），该次 MSI 日志未保留。清理后安装成功。L8 和 L9 各有一次测试脚本自身出错，表中按产品行为记录。
- L2 的一次出口比对因比对文件被脱敏脚本改写而无效，随后重测确认出口正确。
- 23:46 左右测试机控制连接短暂中断。此前一轮会话的阻断已在 23:44 清除，中断原因未确定。

## 6. Windows 其余手动测试

失败项各重试一次。下表中的 6 项失败在同日早些时候的一轮测试中也出现过。当时查明订阅原生测试失败与测试机 DNS 把目标主机解析到 `198.18.0.0/15` 有关，本轮未重新核查。

| 项目 | 结果 | 说明 |
| --- | --- | --- |
| 恢复、本地管道和服务测试 | 通过 | 含管道压力测试 |
| 数据面测试（进程树除外） | 通过 | 令牌、辅助进程、作业对象、内核、TUN 模拟、DNS |
| `native_job_tree_stop_and_retry` | 失败 | 两次退出码 101，`WaitForSingleObject` 返回 258（等待超时） |
| 图形界面测试 | 失败 | 两次退出码 101 |
| 原生布局测试 | 失败 | `egui_glow requires opengl 2.0+`，测试环境限制 |
| WFP 管理员测试 | 通过 | 6 项 |
| 服务管理员测试 | 重试通过 | 首次安装服务报 IO 错误，把构建目录放到 Program Files 下后通过 |
| 提权管道与解锁测试 | 通过 | 2 项 |
| 守卫状态耗时测试 | 通过 | 1 项 |
| 实时 WinHTTP 测试 | 通过 | 1 项 |
| 订阅原生测试 | 失败 | `subscription_native_group_failed stage=update_success cleanup_failed=false` |
| 界面提交测试 | 失败 | 0.1 秒内失败，未输出就绪信息 |
| 订阅输入测试 | 失败 | `fixed input window failed` |
| 界面重连测试 | 受阻 | 缺少已有的界面状态文件，未人为创建 |
| Phase C | 受阻 | 缺少私有准备批准文件，未伪造 |
| 仅供父测试调用的子进程测试和全量 `--ignored` | 未执行 | 不在本轮范围内 |

## 7. Windows CI 检查

29 条 CI 命令（未写入内核校验值）和 4 条 R4 审计命令全部通过。

| 编号 | 内容 | 结果 |
| --- | --- | --- |
| R4 | 材料完整性、材料样例、消费证据及其自检 | 通过 |
| CI01–CI02 | rustfmt | 通过 |
| CI03–CI11 | clippy | 通过 |
| CI12 | `cargo test --locked --workspace --all-targets` | 1692 通过，0 失败，57 忽略 |
| CI13 | 受限内核测试 | 189 通过，19 忽略 |
| CI14–CI25 | 特性组合、载荷、日志、句柄和文档测试 | 通过 |
| CI26 | 工作区构建 | 通过 |
| CI27–CI29 | 计时特性的 clippy、测试和候选构建 | 通过 |

## 8. Linux 检查

30 条命令全部通过。环境变量为 `RUSTUP_TOOLCHAIN=1.99.0`、`RUSTFLAGS="-D warnings"`、`CARGO_INCREMENTAL=0`。`<pin>` 指第 4 节的内核校验值。`<CI 11 个 crate>` 指 `-p nextfo-core -p nextfo-exitfile -p nextfo-sub -p nextfo-dataplane -p nextfo-guard -p nextfo-netwatch -p nextfo-service -p nextfo-session -p nextfo-cli -p nextfo-ui -p nextfo-installer-support`。部分耗时很短，是因为复用了已有的构建缓存。

| # | 命令 | 退出码 | 通过/失败/忽略 | 耗时(s) |
|---|---|---|---|---|
| 01 | `cargo fmt --all -- --check` | 0 | — | 4 |
| 02 | `cargo fmt --manifest-path tools/payload-manifest-contract/Cargo.toml -- --check` | 0 | — | 0 |
| 03 | `cargo clippy --locked <CI 11 个 crate> --all-targets -- -D warnings` | 0 | — | 2 |
| 04 | `cargo clippy --locked -p nextfo-installer-support --all-targets --features i2-start-barrier -- -D warnings` | 0 | — | 0 |
| 05 | `cargo clippy --locked -p nextfo-installer-support --all-targets --features i2-owner-stop -- -D warnings` | 0 | — | 0 |
| 06 | `cargo clippy --locked -p nextfo-installer-support --all-targets --features i2-image-stage -- -D warnings` | 0 | — | 1 |
| 07 | `cargo clippy --locked -p nextfo-installer-support --all-targets --features i2-image-stop -- -D warnings` | 0 | — | 0 |
| 08 | `cargo clippy --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features protected-image-staging -- -D warnings` | 0 | — | 0 |
| 09 | `cargo clippy --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets -- -D warnings` | 0 | — | 0 |
| 10 | `cargo clippy --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features fs-journal -- -D warnings` | 0 | — | 0 |
| 11 | `cargo test --locked <CI 11 个 crate> --all-targets` | 0 | 1269/0/6 | 11 |
| 12 | `cargo test --locked -p nextfo-installer-support --all-targets --features i2-start-barrier` | 0 | 26/0/0 | 0 |
| 13 | `cargo test --locked -p nextfo-installer-support --all-targets --features i2-owner-stop` | 0 | 33/0/0 | 0 |
| 14 | `cargo test --locked -p nextfo-installer-support --all-targets --features i2-image-stage` | 0 | 13/0/0 | 0 |
| 15 | `cargo test --locked -p nextfo-installer-support --all-targets --features i2-image-stop` | 0 | 80/0/0 | 1 |
| 16 | `cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features protected-image-staging` | 0 | 51/0/0 | 0 |
| 17 | `cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets` | 0 | 14/0/0 | 0 |
| 18 | `cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features fs-journal` | 0 | 42/0/0 | 1 |
| 19 | `cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features manifest-inputs` | 0 | 60/0/0 | 1 |
| 20 | `cargo clippy --locked -p nextfo-guard -p nextfo-service -p nextfo-cli --all-targets --features nextfo-service/private-native-status-timing -- -D warnings` | 0 | — | 0 |
| 21 | `cargo test --locked -p nextfo-guard -p nextfo-service --lib --features nextfo-service/private-native-status-timing -- --skip windows::` | 0 | 591/0/1 | 3 |
| 22 | `NEXTFO_SERVICE_TIMING_CANDIDATE=1 cargo build --locked --release -p nextfo-cli --bin nextfo-cli --features nextfo-service/private-native-status-timing` | 0 | — | 1 |
| 23 | `cargo test --locked --workspace --all-targets` | 0 | 1285/0/6 | 10 |
| 24 | `cargo test --locked --workspace --doc` | 0 | 0/0/0 | 3 |
| 25 | `cargo build --locked --workspace` | 0 | — | 0 |
| 26 | `cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features manifest-inputs -- --test-threads=1` | 0 | 60/0/0 | 1 |
| 27 | `python3 tools/clash-source-audit/check-consumer-evidence.py` | 0 | — | 0 |
| 28 | `python3 tools/clash-source-audit/check-consumer-evidence.py --self-test` | 0 | — | 9 |
| 29 | `NEXTFO_BUILD_CLASH_RS_SHA256=<pin> cargo test --locked --workspace --all-targets --no-fail-fast` | 0 | 1285/0/6 | 50 |
| 30 | `cargo test --locked -p nextfo-dataplane --lib clashrs_sidecar::tests::startup_readiness_failure_keeps_profile_owner_with_a_synthetic_child -- --ignored --exact` | 0 | 1/0/0 | 5 |

Linux 上其余 5 项被忽略的测试中，4 项需要内核，已在 Windows 上执行；另 1 项是仅供父测试调用的子进程。

## 9. 收尾状态

- 全量测试（00:16）：MSI 产品、安装目录、数据目录、NextfoGuard 服务、`nextfo` 网卡、相关进程和计划任务均已清除，WFP 规则 0 条。网卡、路由、DNS、NRPT、代理、防火墙和 hosts 共 46 项与基线一致。未停止 BFE，未重置防火墙。
- 诊断测试（00:58）：服务、安装目录、数据目录、网卡和计划任务均已清除，守卫干净，无多余 IPv4 路由，NRPT 规则 0 条，hosts 与基线一致。DNS 只比对了服务器数量。
- 两轮结束后都删除了测试机上的出口文件副本、已导入的节点配置和原始快照。
- 测试机上的 Git 工作区干净。

## 10. 局限

- 只在一台 Windows Server 2022 虚拟机、一个内核构建和一个节点上验证。
- 诊断版最长只保持 150 秒，未做长时间稳定性、网络切换或双跳测试。
- 测试用 MSI 放宽了打包检查，不能作为正式安装包。
- IPv6 和 mDNS/LLMNR 防泄漏没有有效证据。
- 测试机不支持 OpenGL 2.0，界面相关结果需要在普通桌面环境复测。
- Windows 侧数据来自测试机汇总的记录，原始快照已按保密要求删除。

## 11. 后续步骤

1. 按 3.7 节修复 P1，并在 Windows 上重跑隧道测试。
2. 定位并修复 U03。
3. 确定正式打包使用的许可材料目录，再统一内核包与 `package.ps1`、`make.rs`。
4. 排查进程树超时，并在支持 OpenGL 的桌面环境复测界面测试。

## 12. 交接记录

```yaml
handoff_version: 1
task_id: nextfo-full-test-and-tun-drop-diagnosis
status: PARTIAL
objective: 使用配套内核和真实节点执行全量测试，并确认 TUN 会话断开原因
repository:
  branch: main
  base_commit: 0710dd7f7ed0ead95ad23a35ee7268b67334f569
  current_commit: 0710dd7f7ed0ead95ad23a35ee7268b67334f569
  working_tree: clean
constraints:
  - 真实连接仅在独立 Windows 测试机上执行
  - 测试期间不修改仓库源码
  - 不记录节点地址和凭据
non_goals:
  - 发布验收、许可证审核或打包批准
  - 提交产品修复
facts:
  - Linux 30 条、Windows 29 条 CI 命令和 4 条 R4 审计命令全部通过
  - 分流路由下一跳为 0.0.0.0，健康检查要求 198.18.0.1，原版约 30 秒后以 Tun:Failed 断开
  - 诊断版在前台和服务模式下均保持 150 秒
  - 服务运行时 MSI 卸载返回 1603 / U03
  - 原版 package.ps1 因缺少 licenses/runtime-NOTICE.md 失败
assumptions:
  - L10 未自动解锁很可能由 P1 引起
decisions:
  - software-engineering skill 不可用，使用 AGENTS.md 中的便携工作流
  - MSI 场景使用放宽输入检查的测试包
  - 兜底清理不计入通过
changes: []
acceptance:
  - {id: CI, scenario: Linux 与 Windows CI 检查, expected: 全部通过, method: 本地执行 CI 命令, result: PASS}
  - {id: S1-S5, scenario: 内核与固定校验值构建, expected: 全部通过, method: cargo test, result: PASS}
  - {id: PKG, scenario: 原版打包流程, expected: 生成 MSI, method: package.ps1, result: FAIL}
  - {id: L1, scenario: SOCKS 出网, expected: 出口为节点, method: nextfo-cli smoke, result: PASS}
  - {id: L2, scenario: 服务模式连接, expected: 会话保持且出口检查通过, method: connect --via-service, result: FAIL}
  - {id: L3, scenario: IPv4 防泄漏, expected: 直连被阻断且隧道可用, method: leak_live, result: PASS}
  - {id: L3-weak, scenario: IPv6 与 mDNS/LLMNR 防泄漏, expected: 有基线回应且被阻断, method: leak_live, result: BLOCKED}
  - {id: L4, scenario: 断开重连解锁, expected: 按设计保持或清除阻断, method: nextfo-cli service 与 guard unlock, result: PASS}
  - {id: L5-L7, scenario: 崩溃恢复与命令行卸载, expected: 阻断行为符合设计, method: 结束进程与 service uninstall, result: PASS}
  - {id: L8, scenario: 连接中 MSI 卸载, expected: 卸载成功并恢复网络, method: msiexec, result: FAIL}
  - {id: L9, scenario: MSI 安装, expected: 文件校验一致, method: msiexec 与哈希比对, result: PASS}
  - {id: L9b, scenario: 提权管理员发起 MSI 卸载, expected: 卸载成功, method: msiexec, result: FAIL}
  - {id: L10, scenario: 前台连接并自动解锁, expected: 退出后无阻断, method: connect --unlock-on-exit, result: FAIL}
  - {id: D1-D5, scenario: 确认断开原因, expected: 对照实验给出明确结论, method: 原版与诊断版对照, result: PASS}
  - {id: IGN, scenario: 其余手动测试, expected: 全部通过, method: cargo test --ignored --exact, result: FAIL}
  - {id: PC, scenario: Phase C 与界面重连, expected: 执行并通过, method: 缺少前置条件, result: BLOCKED}
verification:
  - Linux 工作区测试 1285 通过，0 失败，6 忽略
  - Windows 工作区测试 1692 通过，0 失败，57 忽略
  - 各命令与结果见第 3–8 节，Windows 逐条命令记录保存在测试机日志中
  - 最终收尾检查通过，见第 9 节
rejected_hypotheses:
  - 网卡标识探测超过 2 秒导致断开
  - clash-rs 自行退出或 DNS 劫持失效导致断开
blockers:
  - Phase C 缺少私有准备批准文件
  - 界面重连测试缺少已有状态文件
risks:
  - 清理和恢复逻辑使用相同的下一跳条件，放宽时可能影响其他 VPN 的路由
  - 仅覆盖单一测试环境
rollback:
  - 测试机已清理，诊断副本已删除
next_actions:
  - 修复 P1 后重跑隧道测试
  - 修复 U03
  - 统一打包输入与检查规则
```
