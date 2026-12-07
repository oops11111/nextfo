# R4：生成器版本与 port revision 的剩余来源门

日期：2026-12-04（Perth）；公开 main `f6c5b999bf17b9d9acb50d4cbbffa78f502c2182`。
**仅来源核查补记；R4 完整 MSI 审计继续 HOLD，R2 TUN 门不变。** 没有新的不兼容许可认定，也没有来源完整/合法独立实现结论。
依赖[先前数据 lineage 报告](release-r4-data-lineage-followup.md)；本轮只读固定历史、crate 元数据和既有归档，不下载新 archive/二进制、运行生成器/构建/脚本、联系维护者或改变依赖/dirty 工作树。

## cfb：当前公开证据仍不能唯一固定生成器

| 固定证据 | 能确定 / 不能确定 |
| --- | --- |
| [迁移 commit d48a87a](https://github.com/mdsteele/rust-cfb/commit/d48a87a0d3aad015e620f2f09c91a79d892ee372)及[父 manifest](https://github.com/mdsteele/rust-cfb/blob/26e8599a8cda92455e3038cd76727d83925f4eec/Cargo.toml) | 父版本 cfb 0.11.0 使用 icu_casemap = "1.5"，迁移改用预生成 uppercase.txt；是兼容范围，不能当精确生成包/数据版 |
| [PR #69 commits](https://github.com/mdsteele/rust-cfb/pull/69/commits)与[移除依赖评论](https://github.com/mdsteele/rust-cfb/pull/69#issuecomment-3274530767) | 五个提交涉及移除 ICU、生成测试/注释、OnceLock/MSRV，讨论没有给实际 generator lock/data manifest；[发布评论](https://github.com/mdsteele/rust-cfb/pull/69#issuecomment-3403617354)指该变化发表于 0.12.0，不把该发布号当 ICU 数据版 |
| 官方 registry 固定快照 [icu_casemap](https://github.com/rust-lang/crates.io-index/blob/e8aab19476fead14641ae22e68ded691a7a19b88/ic/u_/icu_casemap) / [icu_casemap_data](https://github.com/rust-lang/crates.io-index/blob/e8aab19476fead14641ae22e68ded691a7a19b88/ic/u_/icu_casemap_data) | 两者都存在 1.5.0、1.5.1；范围不能唯一固定具体版本。1.5.0 元数据 default→compiled_data，关联 icu_casemap_data ~1.5.0 及 properties compiled_data；这只是一个明确候选分支，不证明生成时实际选择 |
| [发布 VCS 的 path.rs](https://github.com/mdsteele/rust-cfb/blob/70992603d1c8fe34098e078ae139f68e6b69d0e9/src/internal/path.rs#L254-L296) | 该 ignored 测试默认读取现有表；注释提示切到 ICU CaseMapper 后，比较 mapping 与 Rust char::to_uppercase 并写表。这是可重生代码的输入线索，不证明当时执行过它；需固定生成器/数据及 Rust 工具链/标准库 Unicode 输入，本轮未运行 |
| 既有 0.16.0 归档及 root/fuzz 锁核查 | [前报告](release-r4-data-lineage-followup.md)已绑定表身份及无实际 generator 解析锁的缺口；本轮历史讨论未补出与该表关联的 exact crate/source/data/notice。作者/审阅者谈的 build time 或 MSRV 不等于生成时工具链凭据 |

**精确缺证：** 与这份表绑定的 resolved crate/checksum/source revision、数据版本/来源/适用 notice、实际生成工具链/输入记录。未从当前 ICU LICENSE 推定历史许可，也不从某个候选版本推定整份表授权。相同输出或新的解析锁仍不能独自证明原生成环境；没有这些证据继续 HOLD，不重生/删除/替换数据筛绿。

## Deno：明确属于 embala-msi 的 port，不误归 rust-cfb

现有明确 Deno 归属是 embala-msi，不是 rust-cfb。固定[embala port commit](https://github.com/hurricanehrndz/embala/commit/3bf6830dda4230506a8fa031730df18276198abc)和[README 归属说明](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/README.md#L519-L522)已确认作者声明的 Deno desktop/MIT 来源，仍没有点名实际 port 的 Deno commit。
本轮在 port 时间之前的该文件公开历史中，找到 [Deno 222d30dd731c14c836b453347e02587bcd9ca7d5 / #35378](https://github.com/denoland/deno/commit/222d30dd731c14c836b453347e02587bcd9ca7d5)（2026-06-21）引入 Windows MSI 输出；它是 **history candidate，不是实际 port revision**。
此前[1d0ea858 比较候选](https://github.com/denoland/deno/blob/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5/cli/tools/desktop.rs)及[同 commit MIT 文本](https://github.com/denoland/deno/blob/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5/LICENSE.md)可核，但日期/职责/代码对应不能唯一决定作者实际采用哪一 revision/改写范围；本次 20 个文件历史提交的有限查询不冒完整仓库溯源。
仍须保留 Deno 与 embala 自身的版权、MIT 许可/免责声明及适用 port 头部，不用 Carlos 根许可覆盖 Deno；实际分发对象/材料位置按最终清单核定。**attribution 已确认，actual port revision/完整 scope lineage 仍缺证，不能据此把 R4 改为通过。**
没有复制第三方源码、GUID/私人 session 元数据或许可全文入库，没有制造 rust-cfb→Deno 的来源链。

## 接受 / 阻塞 / 下一门

本报告仅接受：PR #69 更多历史语境、可选版本并非唯一的固定 registry 证据、生成输入还依赖 Rust 标准库，以及一个更早的 Deno MSI history candidate；不接受 actual generator/data 或 actual port revision 已闭合。
下一阻塞点分别是与表相连的完整生成来源材料，以及 port 的精确 upstream revision/范围与适用材料；不得用当前版本许可、MSRV 评论、元数据无 GPL 字符串或重复候选对照代替。
可继续只读核对已有固定 provenance 材料；若无新的可绑定来源，应由 Root 另审处置方案而非擅自换库/改算法。最终 tool/stub/payload 与签名/VM/安全合同仍按[已采纳规划](../plans/release-r1-adopted-planning-baseline.md)另审；任何明确不兼容许可停止 MSI 路线，未知 HOLD，不自动换安装器。
检查仅文档引用、隐私、空白及声称范围；两次 docs.rs 历史锁页面不可达，未把不可达当“该发布物不存在锁”的证明。无代码、依赖、产品/现场测试或发行授权，dirty workspace 保持。

## 2026-12-07：Deno port 公开关联与比较范围补记

依赖上述固定 port 与候选状态；本次仅追加公开 GitHub 元数据核查，不改写历史结论，不运行工具或生成物。
[port commit 的关联 PR 查询](https://api.github.com/repos/hurricanehrndz/embala/commits/3bf6830dda4230506a8fa031730df18276198abc/pulls?per_page=100&page=1)返回空数组；这仅说明该公开 API 查询没有返回关联 PR，不证明不存在其他来源记录。该 commit 自身明确声明模块 ported from Deno desktop、MIT，但没有点名实际 upstream SHA；本补记不复制提交正文或其附带链接。

[Deno Windows MSI 引入提交 222d30dd](https://github.com/denoland/deno/commit/222d30dd731c14c836b453347e02587bcd9ca7d5)日期为 2026-06-21。它与后来候选 `1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5` 的[固定比较](https://github.com/denoland/deno/compare/222d30dd731c14c836b453347e02587bcd9ca7d5...1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5)由 API 汇总为 131 个提交；`cli/tools/desktop.rs` 有 1190 行新增、199 行删除，终点 blob 为 `b5d76b5a104effea6c6fcd51545a7fc49dd481e6`。比较包含多项较新的无关功能，不能把整个后来文件当作已证明的实际 port 源快照，也不能由该汇总划定实际复制/改写范围。

本轮 compare 查询使用 `per_page=100&page=1`，返回 100 个提交；131 是 API 的 `total_commits` 汇总，不是逐个审阅全部提交的声明。上述有限公开索引结果加强了候选范围的边界，**没有唯一绑定实际采用的 Deno revision、复制范围或最终适用通知材料**。下一有效证据仍须是直接指明实际 upstream revision/范围的公开来源记录；没有该对象则保持未知。来源声明不是法律结论，R2/R4 继续 HOLD，最终 payload/NOTICE、安装运行与发行验收均未因此通过。
