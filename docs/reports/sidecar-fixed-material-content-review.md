# R2/R4：八包固定许可材料正文核对

日期：2026-12-04；基线 main `bca6552542fa4701f1e52e4199298fe8e4dd3dde`。
依赖[505包材料映射](../../patches/clash-rs/audit/windows-x64-material-availability.json)
（Git blob `d3307e92fb6076f7018e99206f38eb17d84bfa24`）中已记录的完整commit/blob；
仅审下表八包，不扩大到505包完整源码或实际payload。**R2/R4 HOLD不变。**

## 方法与实际材料

只读固定GitHub text/blob；每份返回文本按UTF-8重新计算Git blob identity，
与已记录blob逐一吻合后才计算SHA-256。未用tag/当前分支替代commit，
未复制许可全文/第三方源码到本仓；只列简短标识、归属及条件摘要。
14项包/材料关联对应11个唯一blob：四个Apache材料关联共用同一blob，
分别在三个russh相关固定commit和trait-variant固定commit中绑定，不能据此
把这些仓库/包的全部版权或来源视为相同。

| 包 / 固定源材料 | 已记录scope | 正文标识 / 简短归属 | 原始Git blob文本 SHA-256 |
| --- | --- | --- | --- |
| delegate 0.13.5 / [LICENSE-APACHE](https://github.com/kobzol/rust-delegate/blob/b129d4cbf4cc499eff7743365dcb0fe5d8d2e820/LICENSE-APACHE) | package | Apache-2.0标准条款；未据模板附录虚构包特定署名 | `b40930bbcf80744c86c46a12bc9da056641d722716c378f5659b9e555ef833e1` |
| delegate 0.13.5 / [LICENSE-MIT](https://github.com/kobzol/rust-delegate/blob/b129d4cbf4cc499eff7743365dcb0fe5d8d2e820/LICENSE-MIT) | package | MIT；Rust Delegate Crate Developers，2018 | `be7ee8aa49dc586023669a0c600a0536fce6a9f61264a53a67cdd842564ed899` |
| etherparse 0.21.0 / [LICENSE-APACHE](https://github.com/JulianSchmid/etherparse/blob/70f72bee542ae49efebb8d2106bde64f84f02a43/LICENSE-APACHE) | repository-root | Apache-2.0；Julian Schmid，2024 | `affcd3a3acd2a70d6405c6a5088413da8f97b91f5074ae313fbaa2ec4b45b19f` |
| etherparse 0.21.0 / [LICENSE-MIT](https://github.com/JulianSchmid/etherparse/blob/70f72bee542ae49efebb8d2106bde64f84f02a43/LICENSE-MIT) | repository-root | MIT；Julian Schmid，2024 | `4be7e6a9b3e7293807bbebfd081941c2d87fa445733e1ad0a9fc6efbc4f3029a` |
| pageant 0.2.5 / [LICENSE.txt](https://github.com/Eugeny/russh/blob/183a22e8f8f490fa09b6eb7bd044ef99d8c4414f/LICENSE.txt) | repository-root | Apache-2.0标准条款；未据模板附录虚构包特定署名 | `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30` |
| public-suffix 0.1.3 / [LICENSE-APACHE](https://github.com/1Password/passkey-rs/blob/9c2497dcca8184f04b9bd9f5b5c422e3e5466179/LICENSE-APACHE) | repository-root | Apache-2.0标准条款；未据模板附录虚构包特定署名 | `c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4` |
| public-suffix 0.1.3 / [LICENSE-MIT](https://github.com/1Password/passkey-rs/blob/9c2497dcca8184f04b9bd9f5b5c422e3e5466179/LICENSE-MIT) | repository-root | MIT；1Password，2022 | `6205904d553962d42fd62764787a5b635a1416d4b3794f4fc465ec36bfbf7ceb` |
| public-suffix 0.1.3 / [generator/AUTHORS](https://github.com/1Password/passkey-rs/blob/9c2497dcca8184f04b9bd9f5b5c422e3e5466179/public-suffix/generator/AUTHORS) | package-subdirectory-context | AUTHORS归属说明；指向Go Authors及未固定master名单，非独立许可 | `b82446c166daa6932dc33418961ed7a7f06c5a9fee17e9d214e16079e3442757` |
| public-suffix 0.1.3 / [generator/LICENSE](https://github.com/1Password/passkey-rs/blob/9c2497dcca8184f04b9bd9f5b5c422e3e5466179/public-suffix/generator/LICENSE) | package-subdirectory-context | BSD-3-Clause文本；The Go Authors，2009 | `2d36597f7117c38b006835ae7f537487207d8ec407aa9d9980794b2030cbc067` |
| russh-cryptovec 0.61.0 / [LICENSE.txt](https://github.com/Eugeny/russh/blob/1947d6b1bb3a9d79840b5adf7eb9b33df2c6e4a7/LICENSE.txt) | repository-root | Apache-2.0标准条款；未据模板附录虚构包特定署名 | `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30` |
| russh 0.61.1 / [LICENSE.txt](https://github.com/Eugeny/russh/blob/a2ffd0fafd2522793761b12ebc9496007e4b287a/LICENSE.txt) | repository-root | Apache-2.0标准条款；未据模板附录虚构包特定署名 | `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30` |
| tonic-prost 0.14.6 / [LICENSE](https://github.com/grpc/grpc-rust/blob/6cb6056b5a748bc5a29bd48f4602dbc4e552bb7d/LICENSE) | repository-root | MIT；Lucio Franco，2025 | `e24a56698aa6feaf3a02272b3624f9dc255d982970c5ed97ac4525a95056a5b3` |
| trait-variant 0.1.2 / [LICENSE-APACHE](https://github.com/rust-lang/impl-trait-utils/blob/a9bea3f025b2474c60b508408b09324642978e5a/LICENSE-APACHE) | repository-root | Apache-2.0标准条款；未据模板附录虚构包特定署名 | `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30` |
| trait-variant 0.1.2 / [LICENSE-MIT](https://github.com/rust-lang/impl-trait-utils/blob/a9bea3f025b2474c60b508408b09324642978e5a/LICENSE-MIT) | repository-root | MIT文本；本文件无具名版权行，不能补猜版权人 | `23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3` |

表中的package为delegate包根；repository-root仍仅表示相应固定仓库根上下文。
public-suffix的generator两项是package-subdirectory-context，不能升级为库或其
生成数据的全面许可。Git blob可读不等于发布归档已携带该材料；
原归档no-name filename scan状态不因此改变。

## 保留条件与适用边界

- **Apache-2.0**：被分发的适用Work/派生物须附许可；修改文件的显著修改声明、
  适用源码版权/专利/商标/归属保留，以及Work含NOTICE时的相应通知要求须分别映射。
  不能把标准附录中的填写模板当真实版权人；没有额外具名行也不证明没有版权。
  本轮未确认所有被分发源码及其NOTICE范围，未选择最终包的许可路径。
- **MIT**：适用版权及许可通知保留条件须覆盖副本/实质部分，免责声明随对应材料保留。
  表中具名版权须与材料一起映射；trait-variant MIT文件只有许可条款、没有具名
  版权行，本轮不借仓库owner补造署名，实际来源/版权映射仍待核。
- **generator BSD-3-Clause**：源码保留版权、条件和免责声明；二进制的相应材料保留，
  以及不得未经许可使用作者/贡献者名称背书的条件须独立处理。
  这是一份Go Authors归属文本，不是新增Go依赖、生成器执行或语言实现审定。
  AUTHORS指向未固定的Go主发行名单；本轮没有访问该移动目标，也不声称已绑定完整名单。
- **scope不能替代授权链**：pageant/russh-cryptovec/russh的相同Apache根文本、
  etherparse/public-suffix/trait-variant的根材料、tonic-prost的MIT根文本，
  均未自动证明对每个crate/子目录/历史片段的具体适用性。manifest/README
  声明、源材料存在、完整来源权利和实际发行通知是不同证据。
- **保留已有缺口**：public-suffix generator与库/生成数据的关系、其他第三方来源、
  原始包通知缺失及最终payload仍须逐项核对；russh-util的dirty=true未纳入，
  原封保留。未发现本轮材料中明确的GPL授权文本，但不以该有限阅读认定
  这些包或整个图兼容，不清除TUN/helper等R2来源门。

## 验证与接受范围

实际完成：固定main/映射blob核对；11个唯一正文Git blob复算匹配及SHA-256；
固定源链接读取、scope对照、隐私/相对链接/空白检查。未运行Cargo、crate、
构建脚本、测试、生成器、产品或现场；未下载发布包/二进制、联系维护者、
改代码/依赖/锁或用户脏工作区。

本阶段仅材料正文/归属/保留条件的有限审阅，**不是法律意见、最终NOTICE、
清权或发行许可**。后继仍须精确源码适用性、修改/通知映射和最终payload绑定；
未知HOLD，发现明确不兼容来源停止对应路线。PR必须Root固定head审查及双CI后才可合并。
