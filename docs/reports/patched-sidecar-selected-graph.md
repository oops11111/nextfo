# 固定补丁 sidecar：Windows selected 图候选

基线：Nextfo main `54f84e5c23ff0028dca0bcacc31e4b216d28fc1e`；2026-12-04。
本文件与[逐包图](../../patches/clash-rs/audit/windows-x64-selected.json)仅供审计，
不是最终NOTICE、源码许可清除、payload或发行授权。**R2/R4 HOLD保持。**

## 固定输入与执行边界

[manifest](../../patches/clash-rs/manifest.json)绑定上游
`2f62452678211746348b97e72fee0e78b8dc1b40`、
patch SHA-256 `3f4933e642c02dc2d0b73a01b0f40e1fa677b57f09d467ca5c053d74a0c4f18f`、
补丁后锁的规范LF SHA-256
`2f069fe0ac442650a4c28e10a3ce7572b407ce59e1f013ab5926e3859da346dc`。
本轮从该固定本地Git对象导出全新临时源码副本，只在副本应用固定补丁；
patch及manifest全部文件before/after规范化摘要匹配。原源checkout前后同HEAD且clean；
未读取/修改Nextfo脏分支作为源。锁的原始CRLF摘要与规范LF摘要分列于图中，
不把换行差异误作Cargo改变了锁。

Cargo 1.99.1；target x86_64-pc-windows-msvc；默认features关闭，
仅shadowsocks/aws-lc-rs/tun。以下命令均exit0，完整原始输出保留私有：

~~~text
cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun
cargo tree --locked --offline -p clash-rs --target x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun -e normal,build --prefix depth --charset ascii --format '{p}'
cargo tree --locked --offline -p clash-rs --target x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun -e normal,build --prefix depth --charset ascii --format '{p}|{f}|{l}'
~~~

没有build、测试、build.rs/宏/crate执行、二进制运行/下载、安装或网络产品操作。
Cargo仅离线解析缓存；不修改依赖、features或用户源。元数据license不等于逐文件授权。

## 提取规则与交叉核验

- 以root clash-rs的normal/build tree确定实际选中包、父子边及features；
  不把metadata全部workspace/dev节点或lock-only条目算入。
- 每个tree name/version必须唯一匹配metadata package；source/checksum与锁核对。
  Git source的URL组件、query解码值及完整commit必须一致，不能只比较仓库名；
  已观察branch中的斜杠在metadata/锁分别以原字/百分号编码表示。
- workspace package ID改为稳定name/version，manifest/license_file只保留相对名，
  去除所有本机路径。registry与Git身份保留公开source；registry checksum无缺失，
  Git/workspace无registry checksum时明确null，不虚构摘要。
- 去重后**505包、1615边**，全部可从root到达，边端点均在图内；
  505项均匹配metadata身份。tree features没有metadata缺失项；
  metadata在48包上有额外union features，故**不使用metadata union代替实际tree特性**。
  normal/build kind标签来自target-filtered metadata对应边。
- sock2proc为0；license字段为空的仅clash-lib/clash-rs，依既有同仓LICENSE/NOTICE
  证据另审，不将根许可强加外部包。上述均是图/声明事实，不是兼容放行。

## 精确公开字节与私有导出区别

拟提交JSON使用**UTF-8、无BOM、LF**，实际597305 bytes，
SHA-256 `96cb72e3944bd9c611f7427704c789115daae74dc3b5534e131b816e84bb572a`。
私有Windows原始v2导出使用CRLF，615269 bytes，
SHA-256 `a97de10edd537306ea883276257897ee809ba81dca4d79c00f1e9112c47a5d99`。
两者只差17964处CRLF→LF；JSON字段/内容相同。早期把LF内存摘要当实际落盘摘要
的报告已纠正；私有原件未覆盖。仅canonical LF文件进入待审diff。

原始metadata/tree可能含路径，不公开。派生过程还保留URL编码严格匹配失败及
路径扫描误报普通URL的失败记录；修正规则后才生成候选，没有放宽身份核对。
本轮检查包括归档/补丁/锁身份、tree与metadata/锁映射、可达性、路径/隐私及空白；
没有重做所有源码许可/NOTICE材料审查。

505包图不同于[42包MSI工具图](../../tools/msi-source-audit/expected-packages.json)，
也不同于尚缺的[最终payload manifest](release-r4-final-payload-inventory.md)。
下一门才是按此精确图逐包绑定已有材料并列缺证；不生成最终NOTICE、不推定所有
依赖实际分发。Root审候选字节/隐私/范围后才允许提交与PR，当前不宣称验收通过。
