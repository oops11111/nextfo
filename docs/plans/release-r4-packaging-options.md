# R4：安装方案比较与审查门槛

2026-12-03（Perth）；main `ffad43fb541e95d0b04facfdec740005c50aaf38`。
**计划待审，未选定安装技术，不授权实现、依赖变更、工具安装、签名或发布。**
承接[发行计划](release-and-installer.md)；质量 P0-1/P0-2/N1–N4 为首发必需，不能靠包形式延期。
R2 的 TUN 来源与实际 DLL/声明验件继续 HOLD；下列方案都不能解除它。

## 固定候选与供应边界

| 路线 | 精确研究输入 / 一手证据 | 构建工具与被分发内容 | 结论 |
| --- | --- | --- | --- |
| Rust 自制 bootstrapper / self-extract | Nextfo 本基线 Rust 工具链与锁；尚无 installer crate 或归档格式选型 | 发行包含自制 bootstrapper/uninstaller 和 payload；Rust 编译器原则上仅构建用。若加入压缩、签名或归档库，必须重新锁定并审查完整图，不能默认零新增依赖 | 建议优先评估窄原型，能显式承载既有生命周期合同；但需自己实现 ARP、恢复与安全解包，维护成本最高，尚未证明可用 |
| Rust MSI 生成 | embala-msi **0.17.1** / [`a9da33563504e8b9848b8159d95e817aa5cb18d5`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/Cargo.toml)；[MIT](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/LICENSE) | 单用生成库是构建工具，输出 MSI；其完整 CLI/setup 路线可能嵌入 stub，不能按“工具不分发”处理。每个 custom action/stub/payload 都须单列许可和源 | [README](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/README.md)声明服务、ARP、快捷方式、major upgrade；未证明 guard-aware 升级/卸载。HOLD，不因 MSI 原生事务就直接采用 |
| WiX | **7.0.1** tag → commit `642f1a0f7c857ffa4fc9fa3f9d1433aab895dd29`；[源码许可](https://github.com/wixtoolset/wix/blob/642f1a0f7c857ffa4fc9fa3f9d1433aab895dd29/LICENSE.TXT) MS-RL | SDK/CLI/.NET 为构建工具；MSI 中若含 WiX custom action，或 EXE 中含 Burn/bootstrapper，则相关代码实际分发，须核源码/声明。不能把工具许可推成 Nextfo 全包许可 | 成熟 authoring 候选，但[官方 OSMF 条件](https://docs.firegiant.com/wix/osmf/)须由负责人确认适用性/履行方式；不能以旧版避费替代维护审查。未审完整图和扩展前 HOLD |

本轮从固定 GitHub 内容核对 embala 版本；搜索索引曾显示旧 0.15.0，不作为版本依据。
WiX 官方当前文档说明 v6 引入 OSMF、v7 增加接受机制；源码授权与工具包条件须分开处理，不作法律结论。
embala 固定[根 README](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/README.md)明确标注 v1 in progress；其 Windows 11 msiexec 验证是上游样例证据，不是 Nextfo 活动守卫验收。
MSI 服务使用原生 ServiceInstall/ServiceControl 表；setup.exe 则运行 install.lua，uninstall.lua 另行自定义。两条路线不能混称全程 Rust。
现目标要求全程 Rust，Lua 控制安装副作用不符合该约束，默认排除该脚本路线；不是因为 Rust 宿主就把 Lua 视为 Rust。
上游还说明命令 undo 的退出码忽略、等待无 timeout、进程被强杀不自动回滚；这些行为不满足本稿 bounded owner/失败补偿合同。不能因有 rollback API 就认可恢复安全。

## 完整依赖许可审查：尚未完成，不能实施

embala 固定[manifest](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/Cargo.toml)直接项为 cab 0.6、cfb 0.16、msi 0.11、thiserror 2.0.18、time 0.3、uuid 1.23.4/v5，均是约束而非全部精确解析。
其固定[锁文件](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/Cargo.lock)存在，但 workspace 全锁不等于所选包/target/feature 的 normal/build 图。
**没有逐项确认完整图的原始许可文件、构建脚本、嵌入字节及生成物，因此不报告“MIT 图已清除”。**
WiX 同样尚缺实际 SDK/扩展/.NET/NuGet 图、各许可/EULA与嵌入 custom action/Burn 来源清单；MS-RL 不等于不能使用，也不等于全包已清除。
自制路线须先固定功能最小集，复用当前依赖不代表可跳过最终产物图审计。任何新增归档/压缩方案未审即停。
下一离线审查只读固定锁、manifest、许可和资源来源，输出每项版本/source/checksum/许可文件/分发位置；未知或不兼容项 HOLD，不下载第三方二进制。

## 所有路线共用的合同（不能交给默认安装动作猜测）

| 主题 | 必须实现 / 保持 | 验证与停止条件 |
| --- | --- | --- |
| 前置与解包 | 显式提权同意、可信固定源/签名/哈希、保护目录、非 reparse 祖先、单安装租约；拒绝路径穿越/链接/任意命令；工具缺失或未知 owner 不重试 | 合成路径/篡改/竞争负例先无副作用拒绝；不能 SYSTEM 执行用户可写 workspace 产物 |
| 服务与活动 guard | 服务路径/参数/身份固定；stop 不清 WFP；活动会话先依既定合同停止并实际 Wait，失败保持阻断。卸载仅 SCM 真删除后清 guard，marked-for-deletion 保留 guard | 覆盖 Running/Stopped/marked/访问拒绝/owner未知；不可 MSI 无条件 Stop/Delete/Unlock，把服务不存在或 UI 退出当数据面已闭合 |
| 用户数据 | 原 landing、订阅/journal/next/tmp、Meta/marker 的存在性、字节与 AOG 权限按合同保持；不递归删 profile/ProgramData，不把用户秘密写日志 | 新装/升级/卸载前后精确比较；未知并发或 journal 不覆盖、不删、不降级；默认卸载保留用户数据，删除策略须另决策 |
| 升级与原子性 | 不在运行中覆盖同路径 exe；先验证新版本目录与完整 manifest，再在实际旧 owner 退出后切固定服务 image。多文件+SCM 切换不是单个原子 rename | 持久 journal 标识 intent/完成点，崩溃重启逐点恢复；原 owner/版本/数据兼容未知不盲回滚，不能把 MSI 文件事务等同 SCM/WFP/网络事务 |
| 回滚与补偿 | 记录已确认副作用与实际终态，保护恢复材料；补偿失败保持 fail-closed 并明确人工边界，不做非授权网络降级 | 每个副作用前后故障注入、重复恢复幂等/不重放未知 Start；恢复工具与旧代码/存储 schema 兼容性须证明 |
| ARP / 启动 | 固定 per-machine/per-user 范围、卸载入口/版本、Start Menu 生产 UI 路径；不自行新增开机自启或网络行为 | 安装/更新/删除入口一致，非提权 UI、提权服务分离；ARP存在不证明服务/网络健康 |
| 签名 | UI/CLI/sidecar/installer及适用DLL分别核签名/来源；最终包和 manifest 绑定，明确签名顺序与时间戳 | 发布者/证书/密钥管理未定则 HOLD；密钥不入仓库，签名后不改包，签名工具也需来源审查 |

## 推荐与拒绝依据

建议先审一个 **Rust 自制窄 bootstrapper 的离线状态/故障合同**，同时保留 embala MSI 为比较项；不是现在批准实现或决定 EXE 格式。
理由是现有 guard/服务实际 owner/journal 语义必须显式接线；不可把通用 MSI service 表/major upgrade 宣传当等价证明。
不直接采用 embala 全 CLI/self-extract 或 WiX Burn：所需 stub/扩展、完整许可证图和安全恢复行为尚未核实；不拒绝它们的技术可行性。
若原型成本/维护不适合，回到已固定 MSI 候选补齐同一合同与依赖审查；不削减质量或恢复要求来筛选工具。

## 分阶段交付与验收

1. Root/产品负责人审路线、安装范围、用户数据/ARP/签名决策；本稿只给建议，未决定项不默认 true。
2. 完成所选精确 target/features 的全 normal/build/tool/stub 图许可审查与最终 payload 清单；R2 未闭合不得分发 TUN 包。
3. 另开小 PR 实现离线 manifest/状态/journal 与 fake owner 补偿测试；fmt/strict clippy/相关测试及双平台必需 CI，未通过不接现场。
4. 另审具体干净 VM 释放：固定 OS build/架构，验证新装 M6、升级、卸载、活动阻断、中断/重启、marked deletion、数据/权限保留、ARP与实际终态/独立安全闭合；不在 K93 原状态上试安装。
5. 精确候选签名/声明验件、质量 P0/N 和 R1–R5 必需项通过后才另行审发布；任何变更回到对应门槛。

本轮只访问官方文本并检查文档，无 Cargo/锁变更、工具安装、二进制下载、代码或现场操作。
