# D：订阅失败保留状态的离线修复

基线 main `60b1bb190323ea6d1043855bba9e8c96af1c128a`。本项修复两处真实源码缺陷并补隔离回归；不是WinHTTP、生产配置ACL或新的D实机验收。此前[BlockedNoSession有限组](rust-hardening-d-blocked-no-session-live.md)及[本机确认有限组](rust-hardening-d-ui-confirmation-live.md)不变，D pending / E-F等待。

## 两个先失败的回归

原订阅保存先替换copy，再写新URL；第二次写失败会返回Failed，但旧节点副本已变。一次生产framing → Core → ServiceSession回归注入仅URL写失败，实际在“必须保留旧copy”断言失败，原URL / 无start / 无pin / 无unlock前置检查通过，后续list/ref断言尚未执行。首个red保留，不改成通过记录。

UI原先将所有ListFronts的Failed当作“没有旧副本”，清空列表与front_ref并返回SetFront(None)。独立UI red实际返回Some(None)，而读取故障应不发选择变更。修复后所有读取错误均保留已知列表 / 选择；面板仍显示固定错误。首用None和成功新列表确实缺少旧ref时清None的行为不变，不自动连接或改变默认加速选择。

## 订阅专用受保护journal

WindowsHost的一次pair保存调用委托ConfigStore实际算法；无新依赖、协议枚举、IPC字段、WFP例外或HTTP支持范围。HTTPS要求、原URL / host错误脱敏仍保留。正常legacy文件仍为subscription.yaml / subscription.url；无journal旧配置继续读取。

1. 固定per-caller journal保存旧copy / URL（含不存在）和新pair摘要；严格大小限制、schema / SID绑定与hash校验。它含机密，不派生Debug、不回显serde / I/O原文，沿原受保护目录与reparse约束；读取先检查长度，再有界分配。
2. Prepared经过Flush、原子发布和与本次record摘要完全相等的读回后，才允许写新URL与copy。Prepared期间读取只提供旧snapshot视图，不退回partial canonical。
3. 只有两项新文件读回匹配后才发布Committed，这是单一逻辑提交点。Committed读取返回同一对已校验字节，不再次读取未校验数据；front_ref仍只由有效copy字节生成。
4. 写失败可恢复旧canonical；写 / 删除再次失败仍保留journal。必须读回完整旧pair相等（包括None）才清理恢复依据。新进程先读可信旧视图，后续新更新先完成恢复，不新增后台恢复controller。
5. 确认提交后的cleanup失败仍是成功提交，不能返回普通Failed并声称旧值保留。提交结果未知或记录损坏时使用固定不承诺文本，外发既有Failed；UI不解析文字或清选择。孤立.next且无final保守拒绝，不算自动恢复成功。

这不是跨文件物理原子性、磁盘 / 断电ACID或任意并发writer协议；写操作沿既有Core串行边界。旧二进制不认识journal；任何journal或.next残留（含Committed cleanup失败）都须由新版安全确认并清理后才能降级，否则旧版继续写canonical可能破坏新版期望摘要；不能拿未更新的旧UI产物宣称本修复已部署。

## 验证范围

新测试用唯一普通临时目录执行真实ConfigStore算法，HTTP / guard / 会话运行仍为fake，绝不读取真实订阅或触及已安装pipe / SCM / WFP。覆盖journal发布前后、两项写、commit不确定、恢复写 / None删除二次失败、实际record读回、pending重建ConfigStore、损坏 / 超限 / caller隔离、成功更新使旧ref过期。每次被测save / read后检查故障队列耗尽，避免未进入目标分支也绿；framed FakeHost也委托同一真实算法，不用fake原子pair证明修复。

本机验证：订阅定向24通过；service默认263（原工具终态尾部转录，全输出当时截断，未独立完整落盘）/ 显式私有feature266通过（各排除54项Windows组），UI两配置均105通过 / 1手动native忽略。故障消费断言已包含在默认 / feature运行中；两项等价clippy写法调整后，实际journal12项再次通过；最后收紧失败证据后，受影响订阅24项在默认 / feature两配置均再次通过。默认及显式feature的两crate all-target严格clippy、fmt / diff检查通过；首轮两项lint失败与修正后的通过分开，未加allow。两项red与之后的通过分开。未执行真实WinHTTP / TLS、生产protected-store ACL或本轮native订阅成功 / 失败组；这些仍须单独现场门槛与安全闭合，未推进整体D或E/F。
