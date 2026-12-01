# D 固定 HTTPS / TEMP 订阅有限实测

基线 main `44b572c7927f7067d2213f0c48224d4ee6999791`。本组仅执行一次[PR96 隔离入口](../subscription-native-isolation.md)：真实生产 NO_PROXY WinHTTP worker、Core / framing及普通 TEMP ConfigStore，synthetic caller / FakeGuard；不连接安装 pipe，不读真实用户订阅，不安装或替换产品。**有限订阅组功能与独立最终安全复核通过，D 整体 pending，E / F 仍等待 D。**

## 来源与唯一执行

- 测试源码 `8fe0a334610df48739f2f40b0f928c2ee4bdd78c`；至本轮 main 的相关 Rust / Cargo.lock无变化。实际 exe SHA-256 `5A68A8B8DE85DE4A3E561A29592E69579618F7D6CC6C3D0B477A2F9E6DAF6980`，8885248 B；不重标为新构建。安装基线仍原04D / source425服务及F1 UI，本组没有部署 journal / UI修复到安装目录。
- 普通权限唯一 native执行：2026-12-01 13:48:32.3425674–13:48:35.7362605 UTC，actual exit0，工具elapsed3377.7235 ms，stderr0；1 passed / 0 failed。结果收据 SHA-256 `DB7290BFCB6EB4107638341D3C858A8021161B22C8D245BCA3F30DE8E00FE958`。
- 固定公开样本来自 main60b1；seed仅本地固定注释派生，不称网络取得。test-only RequestReady hook拒绝重定向，production默认选项未改；HTTP200分类依据生产执行路径，不是额外HTTP状态探针。

| GET | 固定 corpus | 字节 / SHA-256 | elapsed µs |
| --- | --- | --- | --- |
| 1 | anytls | 1533 / `FA77E590989DE0125060B5266B51F55808EA55C50EFD053744675337DD64E4F5` | 1386851 |
| 2 | broken | 51 / `6FC565F16CCCC4085E45DA1A769F5E7E3C56BC0B3EA0BB87646C3AEE0DF6B6C2` | 476368 |
| 3 | anytls | 1533 / `FA77E590989DE0125060B5266B51F55808EA55C50EFD053744675337DD64E4F5` | 1162310 |

三次均http200 / hash_match=true。真实成功更新→HTTP200无效内容解析失败后保留copy / URL / 列表 / ref→None重新拉取同字节保持ID稳定；旧seed ref在独立synthetic landing路径拒绝，未进入pin / start。accepted=true、usable4 / skipped5、denied0、temp_cleanup=true；deny计数不是生产所有I/O的通用计数。TEMP实际清理与各断言由真实测试路径核验。

## 恢复门与工具失败保留

既有 SYSTEM任务首次自然触发：LastRunUTC13:42:42，proofUTC13:42:43.4119942，Ready / result0及安全谓词由独立检查接受。随后同一任务仅一次新nonce rearm未来10分钟；不重复首次自然等待，也没有第二自然成功声明。

- CE9首次Arm在baseline误用SCM `service status`，未创建task或执行native；后续改为被动会话查询。
- v2已注册任务，但NextRun较请求due晚2.9294 s触发新增±2 s过窄检查；不是原9–11分钟恢复门失败。原失败不覆写、不重新注册首任务。
- Root只读observer因UTC解析错误未正常接受proof；退役记录的actual_exit=null保留，父执行终态另证exit−1，不把两者混写。自然proof由另一独立检查接受，不能把observer算通过。
- v3原source `14659246118E28EF8F04BC1377BE215DD50BC99541D2929263E5D1C0FEBF6B19`未执行；三处UTC比较修正后source `6F10C74EEA9FAB4158E4536ECCD2AA01DCDD9A10687D86CE730DD9C914CEA747`执行Resume / Retire。
- 首次native前的PS7日期自动反序列化造成margin拒绝，未写intent / 未spawn；不是一次native失败或重跑。固定3GET本体只执行一次。

13:49:08.0111388 UTC正常Retire收据记录safety / functional / task_absent / first_natural=true，two_natural=false，SHA-256 `74C833FB7399085BBF1B6B26DF8C46F49C1F8291EBAB4BDE37E971CD5238657E`。这是driver收尾结果，独立验证另列。

13:50:35.295864 UTC独立管理员verifier实际exit0，收据SHA-256 `363EB14CF4D5B33A328331AC220B211A2895CCFBF6E228B379DA30BE82F33001`：safety=true；GuardClean / DHCP / 同NIC / 全IPv4路由hash（InterfaceIndex / DestinationPrefix / NextHop / RouteMetric四字段）、同Running服务身份及SCM二进制路径 / 启动方式 / 服务账户、Idle / cleanup_pending=false、四项安装产物hash和Github443均通过；未读取或hash真实用户配置。watchdog / limited task零及COM精确absence、UI / sidecar / guardian / TUN / native owner / extra CLI / 已知owned actor均零。system_changes=false只指这次独立只读验证未改系统，不表示整个组没有注册 / rearm / 退役任务。

## 接受边界

本组补足固定匿名HTTPS成功、HTTP200解析失败保留、None稳定刷新及旧ref拒绝的有限证据；不是传输失败、生产protected ACL / SYSTEM配置身份、实际pipe传输身份、UI选择反映或150节点实机验收。普通TEMP不能替代生产保密权限。Rust订阅入口未调用WFP / SCM，未改变默认加速选择或产品支持范围；恢复脚手架确实执行guard unlock与任务注册 / rearm / 退役操作，不称整个组没有这些动作。

[历史78+2超时及其他D边界](rust-hardening-d-acceptance-index.md)不改，UAC关闭真实No、网络 / 睡眠等缺口仍在；不宣称整个D、E / F或A–F完成。
