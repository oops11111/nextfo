# D：实机验收准备与待填报告

日期：2026-11-29。状态：**仅 safe prep，现场操作未获本轮当场授权，D pending**。不得根据历史“同意”直接安装、注册任务或启用阻断；E / F 不能越过 D。准备基线为 C2 已验收的 main `9e05a8ac6cc123d466b2fecfa79f65982d34d1a9`。

## 依赖、范围、交付与验收

依赖：#48 final `b844b8f54074a09aeaea0793b1925a4368496fdb`，run `46173977021` Windows `141068411070` / Ubuntu `141068411106` 双绿，pin squash 为上述 main；主代理已接受 A / B / C 开发 gate。C2 生成语料 HTTP=0 的边界继续保留，#46 / C1 固定回归补足，不能据此宣称真实隧道通过。

safe prep 范围仅 release build CLI / UI、候选文件 SHA-256 / 工具链 / commit 映射、clash 既有产物 feature / 许可记录和现有本地脚本静态结构。交付本文清单与待填模板；本机构建 manifest 放在忽略的 `target/d-preparation/`。不启动二进制、不读真实配置或 `egress.local.txt`，不修改用户本地脚本，不注册任务，不操作 SCM / WFP / DNS / 路由 / 安装目录 / UI / Clash Verge。

准备验收仅证明构建产物可定位、哈希可复核、后续操作门槛明确。真实安装和测试均待操作员当场同意、点击管理员授权，以及**重新注册并实际验证十分钟自动解除**。真实 API、内核、驱动、网络、字体 / DPI、并发 UI 和 SCM 效果仍未验收。

## 候选构建与来源

命令：`cargo build --release -p nextfo-cli -p nextfo-ui` 通过，用时 1m21s，不启动产物。工具链 `rustc 1.98.0 (88d9e12ae 2026-08-18)` / `cargo 1.98.0 (797e8a9bc 2026-08-05)`，host `x86_64-pc-windows-msvc`。候选位于主开发工作区，**没有拷入安装目录**。

| 文件 | 构建 / 既有来源 | SHA-256 / 结果 |
| --- | --- | --- |
| `target/release/nextfo-cli.exe` | 上述 main release，3,550,720 字节 | `672c5bffe36c1da3525a3483a37c3e1c8292de397b63539902736faad1b34fb2` |
| `target/release/nextfo-ui.exe` | 上述 main release，6,588,416 字节 | `16b52a34fb425a944375b158cab82c363d41ac6c415afbab462c5978f316a0d1` |
| clash-rs `target/detailed-release/clash-rs.exe` | 既有产物，29,613,056 字节 | `35fbe68d8f0caa2fecf3a923f80c654479f5ad25b0578d36f9acdaaf23a3ffcc` |

clash-rs 本地 source HEAD `2f62452678211746348b97e72fee0e78b8dc1b40`；既有 fingerprint `clash-rs-489c939bebddb677` 的 features 为 `aws-lc-rs, shadowsocks, tun`。这只是现有 source / metadata / artifact 的只读映射，不是重新构建或可复现性证明。tun feature 增量审查与构建命令见 [许可记录](../m2-clash-rs-license.md)；没有新依赖或许可证变更，原 sock2proc 授权缺口及外置 wintun.dll 分发授权未被豁免，打包 / 分发不得据本准备记录宣称已解决。

## 本地脚本静态盘点

仅在内存读取既有 `smoke/live/` 三个脚本文本并输出固定结构类别与摘要，没有执行。未读取配置 / 出口文件或日志内容。

| 文件 | SHA-256 | 结构证据 / 尚待验证 |
| --- | --- | --- |
| common.ps1 | `48afd12ee173a3d82eaeb2bebf4929dd54e8f544e8ee6aa78330dfc2734e4519` | 含注册、十分钟表达、Once / Highest、GetScheduledTaskInfo 和清理结构；不等于任务已创建或命令可用 |
| phaseC.ps1 | `f39c6bc894c268ef5e371c093bf789f0eb6c7043ce3ff795c41d54d32e97aedb` | 含显式 StartScheduledTask / LastTaskResult 和服务 / 拷贝操作；**未运行**，先核对与当前 CLI / 授权范围相符 |
| wd.ps1 | `a14964211472dbff6cd2693e7d281ae8d16f32ab10e5963e7b827bdb48e03902` | 含 unlock / acknowledge，未见 via-service 标记；不能仅凭字符串判定可用，需现场验证实际路径、身份、参数、退出码和解除效果 |

上述均为静态 token 检查，非 PowerShell 路径 / 执行语义证明；脚本若变化，必须重新核对 hash，不能盲跑旧文件。本轮未改脚本、未创建恢复任务。十分钟任务只能在现场验证后作为测试前置，不能把“存在”或手工解锁成功当成定时动作成功。

## 现场执行顺序（等待当场授权，不是已执行命令）

1. **D0 前置与基线。** 操作员确认本次安装 / 阻断 / 测试范围并点击授权；核对候选 hash、物理出口网卡、DNS 原配置与守卫 / 服务 / 子进程 / 适配器 / 任务基线。敏感配置只用既有受保护文件；日志 / 截图不展示地址、密钥、URL 或真实出口。不得触碰 Clash Verge。
2. **D1 救援闭环。** 核对 watchdog 的绝对可信二进制路径、完整解除参数和最高权限身份；注册十分钟恢复任务。先在安全状态用该任务实际触发、核验退出结果和解除路径，再重新注册完整十分钟期限并核对 NextRunTime。每次阻断测试前核对剩余期限；UI 断开观察前重新刷新任务，避免把定时救援误当被测断开。失败就停止，不启用守卫。
3. **D2 安装。** 仅在本次明确同意内停服务、拷入匹配 hash 的 CLI 与带 tun 的 clash-rs、再启动服务；核对启动结果。UI 若需替换必须包含在本次安装授权内。不运行来源不明旧产物，不更改其他代理。
4. **D3 M3 / M4 / M5。** 按原 phaseC 的实际适用步骤逐组测 TUN 名称 / LUID、两项已约定泄漏目标、出口枚举 + 国家码、杀数据面后保持阻断与恢复 owner、服务 connect / check / disconnect。DNS listener 高端口与物理网卡选择必须有真实证据；无全局 IPv6 记 N/A。每组先确认 watchdog，失败保持 fail-closed，清理失败不得报已恢复。
5. **D4 并发与生命周期。** 两 CLI 各 100 请求 / 100ms、UI 一秒周期（独立 Diagnose / Status 连接）采实际调用区间、分类和耗时；穿插显式控制观察 busy / unknown / 不重放。换网、睡眠唤醒、会话中服务 Stop / 重启分别成组，确认 owner / DNS / 守卫真实收尾。隔离 fixture 不替代这组；若现场条件不足记未覆盖。
6. **D5 UI。** 真实首次运行授权接受 / 取消、文件对话框、五步固定顺序与 380×520；中英长名称 / 150 节点只用隔离合成资料。核对主操作、滚动与诊断固定按钮；pending 时先确认可能继承解除策略再显式清理，取消零请求。初次连接开始后仍沿原 onboarding 完成逻辑，不新增第六步；实验两跳默认关，不擅自选择真实前置。
7. **D6 退出。** 显式解除、确认 github.com:443 可达、DNS 与路由回基线；确认无 Nextfo 数据面 / 残留网卡、清掉 watchdog 和临时任务，服务可保持安装。任一恢复不确定则停止后续组，保留脱敏固定错误并向操作员报告；不把机器留在阻断状态。

## 待填验收记录

所有项目初始为 **未执行**，不得由 safe prep 自动改为通过。

| 组 | 当场授权 / 起止时间 | watchdog 实际触发 + 新期限 | 结果（通过 / 失败 / 未覆盖 / N/A） | 非敏感证据 / 清理结果 |
| --- | --- | --- | --- | --- |
| D0 基线 | 待填 | 待填 | 未执行 | 待填 |
| D1 恢复任务 | 待填 | 待填 | 未执行 | 待填 |
| D2 安装 | 待填 | 待填 | 未执行 | 待填 |
| D3 M3 / M4 / M5 | 待填 | 待填 | 未执行 | 待填 |
| D4 并发 / 换网 / Stop | 待填 | 待填 | 未执行 | 待填 |
| D5 首次运行 / 诊断 UI | 待填 | 待填 | 未执行 | 待填 |
| D6 解除与网络恢复 | 待填 | 待填 | 未执行 | 待填 |

各组末尾记录守卫枚举、DNS 是否回基线、网络探测布尔值、服务状态、数据面 / Nextfo 适配器 / watchdog 数量；出口只记录固定结果及国家码，地址统一以 `<EGRESS>` 占位。失败和未覆盖保留，不为完成 M6 删除验收项。布局缺陷另开窄修复；只有主代理复核真实报告后才能判 D / M6 收尾，E / F 另按依赖推进。
