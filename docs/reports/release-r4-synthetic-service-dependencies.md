# R4：合成 ServiceInstall Dependencies 更新验证

2026-12-04；基线 main `d935cdb52651f6d055cf7921004006a01eaafdd9`（PR #208）。
依赖[R4a API差额](release-r4a-msi-tool-surface.md)与[合成原型计划](../plans/offline-msi-feasibility-prototype.md)。
**仅测试专用工具路径；R2/R4 HOLD，不授权发行installer或服务操作。**

## 范围与接受合同

仅在隔离审计根的cfg(test)模块增加固定ServiceSpec：合成名称、Auto、LocalSystem、
固定参数，服务文件仍为原有fixture.txt，不含真实EXE或产品文件。
原件与编辑副本都在已有OwnedCase独占目录，由CreateNew登记所有权；
拒绝覆盖/未知文件/reparse路径，仅成功后逐个删除本例文件，无递归清理。
不修改原合成service=None测试或其无服务验收边界，不接入发行流程。

[Microsoft Dependencies格式](https://learn.microsoft.com/en-us/windows/win32/msi/serviceinstall-table#dependencies)
规定Null分隔与Formatted `[~]`语法。本测试保存`BFE[~][~]`字符串；
未验证Windows Installer展开或实际SCM依赖。

更新前要求ServiceInstall总计唯一AppService，并校验全部13列固定原值，
再核固定完整Component（3行）、File（2行）、FeatureComponents（3行）及ServiceControl关系，
逐列包括GUID/版本/属性/序号；重复、缺失、无关行或任意列变异均拒绝。仅按固定主键条件更新Dependencies。
显式flush、drop、重新打开后，全部逻辑表必须仅该列变化；比较全部表schema的
公开列属性（外键等约束亦由完整_Validation表快照覆盖）、所有公开SummaryInfo
字段及数据库codepage、所有公开binary streams字节。读取CAB并逐成员检查固定
名称、数量、长度、字节及SHA-256；确认authoring原件字节未变。

负例在独立内存快照中覆盖缺行、重复行、多服务行、每列变异及缺失关系表；
不制造“有效重复主键数据库”。另以真实数据库缺服务行验证拒绝编辑且文件不变。
内存Read/Write/Seek故障注入证明写入/flush失败传播为Err；畸形输入不能reopen。

## 实际验证与保留失败

Windows本地、现有固定缓存，所有Cargo命令使用`--locked --offline`：
`cargo test --manifest-path tools/msi-source-audit/Cargo.toml --lib`最终 **8 passed，0 failed/ignored**，
其中4项为本阶段新增；fmt/check与`clippy --all-targets -- -D warnings`最终exit0。
首次编译因Column无Debug失败，改为公开属性快照；首次strict clippy因复杂返回类型
失败，改为命名类型别名；均保留为本轮失败，未抑制lint或缩减断言。
产品/审计Cargo.toml、Cargo.lock和活动/legacy基线均无变更；新增依赖/feature为0。
既有Windows synthetic CI运行整个工具测试；标准Windows/Ubuntu CI仍须审最终head。

## 未覆盖与停止门

没有调用私有resort::finalize、没有实现替代排序器，也没有核验底层CFB/string-id排序、
完整原始summary stream字节、时间戳或编辑后的可重复文件字节。逻辑快照与CAB保持
不等于msiexec可安装、BFE生效、服务安全、回滚或guard合同通过。
未安装/运行MSI、SCM、服务、网络、WFP或真实产品；仅合成authoring/解析及独占文件I/O。
任何行/schema/payload/依赖变化或未知错误即拒绝，不自动放宽基线。
后续实际输出/生命周期与来源、许可、payload、签名、clean-VM门仍独立HOLD。

## 后续：test-only raw CFB保持断言

2026-12-04；基线 main `c2c3b89e029062036153c8a7a2d4a5ba38e923dd`。
前节是#209时点的覆盖限制；本节补raw stream/entry保持，不改其历史结果。
新增精确cfb 0.16.0直接dev edge、default-features=false，仅测试模块使用。
归档checksum `fef29b910ef2b9dbecc60168d1568d643c633b0518af970c17e83bd5f6e2c94f`
匹配；根MIT材料SHA `ebaac853b53fec0ed475796f533ce676912a4df9ad9d8a621fa76d5060591e10`。
manifest无features/build依赖，普通fnv/uuid/web-time已锁定；包自身dev依赖不传播。
未见新增不兼容事实；既有cfb/ICU来源与适用通知HOLD并未解除。

Cargo离线metadata生成的锁仅在本审计root依赖列表新增cfb；locked/offline固定tree
经现有active parser逐字段比较，41项name/version/source/checksum/features完全相同。
活动基线只机械更新lock_sha256为
`df31fc78179a726a3bd49d8fad327f8e66aea4ebf4ab08de41c729a1dc3df1c5`；
legacy expected逐字节不变。没有新增包、版本或feature，没有产品依赖变化。

公开CFB walk/open_stream读取原始entry集合和全部stream；固定允许变化名称仅为
编码后的ServiceInstall、_StringPool、_StringData。常量绑定固定MSI编码，不实现解析器。
要求原始SummaryInformation存在且字节保持，所有无关stream（含CAB/其他表）字节保持；
entry集合、类型、CLSID、state_bits、created/modified时间全部不变。只对上述三个stream
允许bytes/长度变化，不允许其类型、时间戳等变化。实际合成编辑未出现额外元数据变化。
保留重新打开后的完整逻辑表预期与CAB/payload核验，确认目标表确实变化、原件不变。
原始文件总量/每stream读取上限2MiB、最多128 entries，仅为固定fixture内存防御边界。

新增负例覆盖缺失/新增entry、缺少必需summary、无关stream字节变异、state_bits与
modified时间变异；这些是独立内存快照，不改真实系统或制造有效重复数据库。
Windows本地fmt/check、locked/offline strict clippy与全lib测试exit0，最终10 passed、
0 failed/ignored（原8+新增2）；CI需审最终head。没有安装/执行MSI、SCM或网络操作。

该结果只补充raw stream及公开entry元数据保持；没有解析MSI StringPool/表行string-id
排序、没有调用私有finalize，也未证明最终文件字节可重复、msiexec可安装或BFE生效。
任何其他原始流/元数据变化即拒绝，不扩大允许项。R2/R4及发行门继续HOLD。
