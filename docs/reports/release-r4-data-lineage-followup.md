# R4：cfb 生成数据与 Deno port 来源追踪

日期：2026-12-04（Perth）；依赖 main `df5429b874a23fcf4b6880cf0e2c48272446537b` / [#154 归档审查](release-r4-published-source-followup.md)。
**结论：生成数据迁移及第三方归属链得到补充，但精确 origin/version 仍不足，完整 MSI/发行继续 HOLD。**
本轮只读已校验归档、公开固定提交/PR及源码文本；没有运行生成器、脚本、Cargo、构建/测试、安装或现场动作，没有联系维护者或改变依赖/算法。

## cfb：能固定的链与不能固定的版本

| 证据 | 实际核对 | 证据结论 / 限制 |
| --- | --- | --- |
| 精确发布输入 | cfb 0.16.0 归档仍匹配[锁定 checksum](../../tools/msi-source-audit/expected-packages.json) `fef29b910ef2b9dbecc60168d1568d643c633b0518af970c17e83bd5f6e2c94f`；.cargo_vcs_info.json 指 `70992603d1c8fe34098e078ae139f68e6b69d0e9` | 包身份已固定，不等于其中每项生成数据的来源许可已证明 |
| 迁移提交 | [d48a87a0d3aad015e620f2f09c91a79d892ee372](https://github.com/mdsteele/rust-cfb/commit/d48a87a0d3aad015e620f2f09c91a79d892ee372)将 Cargo.toml 的 icu_casemap = "1.5" 改为 once_cell，并新增 uppercase.txt；path.rs 改成 include 数据，附 ignored 生成测试 | 确认从依赖到预生成表的迁移；"1.5" 是兼容范围，不是锁定的具体 1.5.x crate、revision 或数据版本 |
| PR 说明 | [PR #69](https://github.com/mdsteele/rust-cfb/pull/69)说明小表替代原依赖，重生需人工重新加入依赖 | 是上游解释，不是生成时实际 lock/toolchain/data manifest |
| 表身份 | 发布 uppercase.txt 为 2092 bytes，SHA-256 `80cf923668b40ea692322624619b47d778075cef526fa6904f0e347a5afbd9e8`；其 UTF-8 文本与 d48 新增的表逐字相同 | 绑定发布资源到引入内容；没有执行生成器，也不从相同输出倒推唯一上游版本 |
| 锁的缺口 | d48 及父提交 `26e8599a8cda92455e3038cd76727d83925f4eec` 的完整 tree 没有 root Cargo.lock；仅有 fuzz/Cargo.lock，不含 icu_casemap。0.16.0 发布 Cargo.lock 也无 icu_casemap / icu_casemap_data | 没有取得可绑定“生成时解析版本”的锁，不能用当前解析结果补历史事实 |
| 实际数据注释 | 发布 path.rs:13 写 extracted exceptional uppercase characters from icu_casemap；:14 include!("uppercase.txt")；生成测试注释/代码说明可重生，表无独立数据 notice/版本 | 精确 ICU4X crate、数据源/版本及适用 source/notice **未建立，HOLD**；不引用当前 ICU LICENSE 来猜历史版本/法律兼容性 |

下一门是可核验、与这份表相连的生成来源记录（exact crate/data/source revision 与适用 notice），不能仅补当前 ICU 许可、运行新 generator 得到相同表或把版本范围当精确身份。未取得这些材料不声称表已授权清除；也未据此证明不兼容许可或替换/删除数据。

## Deno：归属确认与 lineage 限制

1. [embala 引入提交 3bf6830dda4230506a8fa031730df18276198abc](https://github.com/hurricanehrndz/embala/commit/3bf6830dda4230506a8fa031730df18276198abc)明确称 MSI 组件 ported from Deno desktop / MIT；固定 [README:519–522](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/README.md#L519-L522)具体列 summary、table shapes、embedded CAB 与 sort fix，六个 port 文件保留 Deno authors/MIT 头。这能确认上游声明的归属与组件范围，不能自动清除完整 audit。
2. 只读历史查询找到 port 日期之前的一个候选：[Deno desktop.rs @ 1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5](https://github.com/denoland/deno/blob/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5/cli/tools/desktop.rs#L3995-L4960)具有 MSI GUID、authoring、排序和 CAB 职责；文件首行为 Deno authors/MIT，[同 commit LICENSE.md](https://github.com/denoland/deno/blob/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5/LICENSE.md)给出 MIT 正文。**这是可核对的比较候选，不是 embala 实际 port revision 的证明**；不能从日期邻近/职责相似推定逐段 lineage。
3. 声明材料应保留 embala 自身 Carlos Hernandez MIT，并保留 Deno 版权、MIT grant/disclaimer 与 port 源头头部；不能只复制 Carlos 根许可而删除 Deno 归属。MIT 文本要求保留其版权/许可通知，具体分发材料仍须绑定实际对象及来源，不以本段取代完整 NOTICE 清单。
4. 已确认 attribution 不等于已固定 Deno 原 revision/完整改写范围；这个证据限制仍保留。没有复述 upstream 提交的私人 session URL/元数据、复制第三方源码进仓库、联系上游或作法律分类。

## 最终 installer / tool / stub / payload 清单门（只列要求）

按[已采纳基线](../plans/release-r1-adopted-planning-baseline.md)及[总发行计划 R4](../plans/release-and-installer.md#r4包形态签名与产物方案)，后续清单必须逐对象记录：
- 精确 source/revision、发布 archive checksum、target/features、normal/build/proc-macro/tool 闭包、工具链/环境输入；tool-only 与实际随包对象分列，不能拿 42 包工具图替代发行全图。
- 每项原始 license/版权/NOTICE/修改声明、生成代码和数据资源的 origin/version、适用条款与材料摘要；cfb 数据/Deno lineage 等未知字段明确缺证，不填推测值。
- 每个生成/嵌入对象的 producer、输入/输出摘要、是否 stub/custom action/图标/字体/文本/产品 EXE/DLL、是否实际分发及材料位置；此处不选择或加入任何新 payload/stub。
- 若路线仍只用 MSI library，不自动纳入 embala CLI/setup/Lua；未来若选入任何工具或 stub，先形成独立 exact graph/源/许可审查，不能继承当前范围。具体生命周期/API 不足或任何不兼容许可停止 MSI，未知继续 HOLD，不自动换路线。
- 签名身份/实际候选/VM/guard-aware 升级卸载与独立收尾仍有各自门；清单或文档 CI 通过不是实施/安装/发布授权，R2 TUN 来源 HOLD 保持。

## 本阶段接受与下一步

本次只接受可复核的迁移 diff、发布资源身份、锁证据缺口、Deno 归属及比较来源；**没有关闭精确 ICU 数据源/版本/notice、Deno 完整 lineage 或最终 payload 许可门**。
检查：五包/八 build target 不重跑；仅读既有 cfb 归档和公开文本，核 commit/tree/PR、数据摘要/文本相等、文档引用/隐私/空白。首次 Deno LICENSE 路径不存在后核对到 LICENSE.md，未把错误路径算成功。
下一小步只可继续寻找绑定此资源的已发布固定来源材料，或单独审查未知来源的处置方案；不默认重生/删除/替换数据，不实现 installer。来源未明保持 HOLD，明确不兼容则停止该路线；所有历史失败不改。
