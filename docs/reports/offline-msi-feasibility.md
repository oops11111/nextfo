# 合成 MSI：离线 authoring / 解析可行性

基线 main `27fd5573f26bd973a26374d3ea8b2643c349ad74`；按[合并计划](../plans/offline-msi-feasibility-prototype.md)实施。
这是独立工具根的开发验证，**不是发行安装器、安装验收或最终包格式决定**。没有真实产品二进制、配置、秘密或安装行为。

## 实现范围

- 固定两个合成 TXT payload，文件数/名称/长度与 SHA-256 写死；没有任意文件、目标目录或命令入口。
- 所有源与输出位于工具 target 下新建自有 case；CreateNew 拒绝未知输出，检查路径/祖先与 reparse；只清精确自有文件及空目录，未知项保留并失败，不递归删除。
- `service=None`、无 PATH 或配置 registry 动作；实际 writer 会产生固定快捷方式关联组，因此全字段/唯一性/外部引用校验后删除 Shortcut、FeatureComponents 关联、Registry marker、Component 四项，先删依赖再删组件。
- 重开最终 MSI 比较全部表行与仅删四项的预期；保留文件组件、ARP 和 ProgramMenuFolder，核对文件映射/ProgramFiles/feature 关系，无孤立 KeyPath；Registry/Shortcut 零行，无服务、custom action、Binary、Environment 表及对应动作。
- 实际读 Media 引用的嵌入 CAB，经 MSZIP 解压比对两个原字节及 SHA-256；正向连续两次最终 MSI 摘要一致。无 msiexec 或 MSI 运行。

## 来源与依赖门

固定 embala commit、sha2 与[已审工具锁](../../tools/msi-source-audit/README.md)不换版本；新增 direct `msi=0.11.1` / `cab=0.6.0` 只重用原 active 包。
CI 编译前比较完整 42 外部包的 name/version/source/checksum/features；基线来自 Root 已审 artifact `15742939826`。
第一次原型 run `47151407955` / artifact `15750515056` 已通过该比较。其 Cargo 生成锁已原字节提交，SHA-256 `5EFEAFFFEA3BF242879B3C9EB4237C43D7BDB6E417556FDCF3D387BA5322A71F`；TOML 逐包比较只改审计根依赖列表，新增 cab/msi 两条直接边，无其它包字段变化。全部流程已恢复 `--locked`，仍须后继成功验证，不能手编或忽略审计失败。

## 实际检查与失败保留

| 检查 | 当前真实证据 |
| --- | --- |
| 本地格式 / 源图基线比较 | exit 0；没有本地编译成功声明 |
| 本地 locked offline test | exit 101：固定 embala Git 源不在 Cargo 离线缓存；未换源或改 TLS 绕行 |
| 首次 Windows 原型 CI `47151407955` | graph guard、fmt、strict clippy 均 exit 0；**4 tests passed / 0 failed / 0 ignored**；实际合成 MSI authoring/edit/reopen/CAB 与精确 owned cleanup 通过 |
| 补断言后的锁定原型 CI `47152806973` / artifact `15749977864` | graph guard、fmt、strict clippy 及实际 **4 tests passed / 0 failed / 0 ignored**；same-length digest/已有输出 sentinel 负例包含在该轮。独立 locked resolve `47152806839` / artifact `15750116208` 也通过 |
| 负例边界 | manifest 数量/重复/路径/hash/长度拒绝，四项缺失/重复/篡改/外部引用的实际 guard 拒绝；另对实际缺 Shortcut 的 MSI 证明编辑前失败且文件字节未变。重复等不合法数据库形状以真实快照投影测试，不伪称 writer 能插入重复主键 |
| 首次独立 resolve run `47151407698` | metadata locked exit 101；失败 artifact `15748079159` 的 metadata.stderr 明确为工具 Cargo.lock 需要更新而 `--locked` 禁止。提交锁尚无新增 direct root 边，不能据原型成功跳过本门；后继已固化 Cargo 原锁并检查工具与产品 Cargo 文件均无运行期改写 |

Windows CI 是指定 hosted runner 的工具测试，不是用户机器或目标 OS 支持承诺。原生 Windows junction 创建/提升未尝试；仅纯 reparse/symlink 标志拒绝测试，不伪称原生链接覆盖。
首轮 pass 仅作历史证据；最终 head `6430b5983e12bd44b8452bf13cba9b3de82ce34e` 的原型 `47153389790` / artifact `15749897070`、locked resolve `47153389706` / artifact `15749547040` 及标准 CI `47153389891`（Windows/Ubuntu）均已 success，实际 4 tests passed / 0 failed / 0 ignored；#140 已合并为 `cdc0947a40c98b6a8e165833ff8d0c1524083b7b`。该结果仅闭合离线原型，不是发行安装验收。
不证明 SCM/WFP 生命周期、配置保留、活动 guard 升级卸载、journal/回滚或干净 VM；R2 TUN 许可 HOLD 与质量 P0/N 必需验收继续保留。
