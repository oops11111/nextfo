# R4：Deno MSI port 的固定文件状态补核

日期：2026-12-06（Perth）；Nextfo基线 `d1115a26bc2880afb2ab616033ac390c94d1a079`。
依赖[R4a索引](release-r4a-msi-tool-surface.md)、[四链报告](release-r4-four-lineage-followup.md)
及[开放来源门](release-r4-open-lineage-checkpoint.md)。只读官方GitHub记录，新增的是
精确路径状态、diff职责和六文件延续证据；**实际采用revision仍未明示，R2/R4 HOLD**。

## 范围、覆盖和接受边界

固定 embala-msi 0.17.1工具源 `a9da33563504e8b9848b8159d95e817aa5cb18d5`，
核[port提交3bf6830](https://github.com/hurricanehrndz/embala/commit/3bf6830dda4230506a8fa031730df18276198abc)
与 Deno `cli/tools/desktop.rs` 的 MSI引入至port之前历史。
3bf6830的author时间为2026-07-05T04:35:22Z，committer时间为04:35:52Z；
采用前者作保守查询截止，不混同两种时间，也不据时间顺序推实际取源。

路径历史查询固定Deno当前可达主线锚点
`2353841199ecc07fd8683da5b1619560ff04b1ac`；since=2026-06-21T00:00:00Z、
until=2026-07-05T04:35:22Z、per_page=100：[page 1](https://api.github.com/repos/denoland/deno/commits?sha=2353841199ecc07fd8683da5b1619560ff04b1ac&path=cli/tools/desktop.rs&since=2026-06-21T00%3A00%3A00Z&until=2026-07-05T04%3A35%3A22Z&per_page=100&page=1)
返回18项，page 2为空，覆盖222d30dd至1d0ea858。逐项读取该路径diff，未见rename；
这是该固定可达主线/路径/时段的覆盖，不是所有分支或作者私有工作副本的取源记录。
embala两个固定递归tree均为truncated=false。未运行源码、生成器、Cargo或构建。

## 最近文件状态与MSI相关变化

以下blob均为相应commit的 `cli/tools/desktop.rs`，不是embala文件的同一blob。

| 固定提交 / 时间UTC | Git blob | 本次可核职责与限制 |
| --- | --- | --- |
| [222d30dd / #35378](https://github.com/denoland/deno/commit/222d30dd731c14c836b453347e02587bcd9ca7d5)，2026-06-21 16:22:42 | `06c776dac42c710e55599a42b1bb4924f63a6835` | 引入Windows MSI输出、GUID/summary/表/CAB与排序修正；是来源历史起点，不证明实际port revision |
| [101ef287 / #35709](https://github.com/denoland/deno/commit/101ef2872b847ab1e1f6da06e1f2930ddef2622a)，2026-07-02 13:06:45 | `ab148e2f316ca661f66e02004e689cb4a21b1dcf` | 两个create_windows_msi hunks将shortcut目标从laufey前缀匹配改为app名EXE，去掉runtime参数、Arguments变NULL；是明确MSI行为演化，不能只比较初始222版本 |
| [1d0ea858 / #35720](https://github.com/denoland/deno/commit/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5)，2026-07-03 09:16:49 | `b5d76b5a104effea6c6fcd51545a7fc49dd481e6` | 截止前最近路径提交；desktop.rs diff仅移除CompileFlags的watch字段初始化，没有改MSI writer。它固定最近文件状态，**不是作者实际复制revision证明** |

另外15项路径提交为：`a06305e3`、`037e9302`、`99a45dbb`、`c3c632b8`、
`d3c7a73b`、`3d3dbb48`、`edbcde82`、`845e9fd8`、`2c7612dd`、`caf8824c`、
`75af3605`、`3f7e0e90`、`fd41ccca`、`a4d902c2`、`27a90a3a`。
其diff涉及编译/打包输入、启动器、deep-link注册及macOS/Linux行为，未直接改上述MSI
writer主体；不据此声称整个desktop输出或所有调用输入不变。没有重算相似度。

## embala port六文件与固定工具源

3bf6830公开subject明确标注来自Deno desktop/MIT；五模块新增，lib.rs扩充而非全新文件。
公开提交说明未提供Deno commit/blob URL；文件头也未点名采用revision。
六文件在固定a9da335均保留Deno authors/MIT归属；下表只绑定对象延续与拆分职责，
不声称这些模块与整个Deno文件逐字相同，也不把generic改写反推为101或1d的实际采用证据。

| embala-msi相对src路径 / 职责 | 3bf6830 blob | a9da335 blob |
| --- | --- | --- |
| lib.rs：writer入口/组装 | `c0cc667d7b09b4be65ac3795cdf1f5518e035a51` | `d8538ead171a968f77fa631a37aca912a31bdf96` |
| cabinet.rs：CAB写入 | `6afa35b31db7ca14c317a7a0d4df006074904662` | 同左 |
| guids.rs：确定性GUID | `442d7bd12a9e494de24f645fd4d3ee187d5957b7` | `c00f83deb0c551bb4b2148c7fa276629ff3922cf` |
| resort.rs：CFB表排序修正 | `d71a473a115c77d56c737aef1fe0d4d3a249817a` | 同左 |
| summary.rs：summary字段 | `1284729e3f6250ad74f830071bb2bef19934e1ca` | `4514226c9febed8832e293d227678a7e5799775b` |
| tables.rs：schema/表行 | `a319d605d30150c1df995986dfbb7aed95a77227` | `7dbb496613fc40868397f8abd92f1c52d36b233d` |

对象来源：[port固定tree](https://api.github.com/repos/hurricanehrndz/embala/git/trees/3bf6830dda4230506a8fa031730df18276198abc?recursive=1)、
[a9固定tree](https://api.github.com/repos/hurricanehrndz/embala/git/trees/a9da33563504e8b9848b8159d95e817aa5cb18d5?recursive=1)。
固定a9各文件的归属行分别为lib 13–14、cabinet 4–5、guids 7–8、resort 13–14、
summary 5–6、tables 4–5。两份相同blob只证明对应两tree的字节延续，其他四份已演化。

## 许可材料、验收及下一门

固定[Deno文件](https://github.com/denoland/deno/blob/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5/cli/tools/desktop.rs)
首行标注Deno authors 2018–2026/MIT；同commit的[LICENSE.md](https://github.com/denoland/deno/blob/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5/LICENSE.md)
blob为`b641c75c0b04ccfddcb1145d2554ab49b6ca9411`。已确认的归属和MIT材料不能由
embala根许可替代；具体保留版权/许可/免责声明与最终tool/payload通知映射仍需单独闭合。

本次只接受上述固定状态/diff/blob/头部范围；不证明实际复制revision、完整改写范围或
法律兼容性，不改变MSI路线。来源声明需明确revision/范围才可能关闭该缺口；
仅有最近提交、候选或相似内容仍HOLD，不联系维护者或读取私密session补证。
公开文档只含固定公共链接和摘要，不复制第三方源码/许可全文或私人提交元数据。
检查仅引用、隐私、一致性和空白；没有生成/安装/运行MSI、下载二进制或改产品依赖。
