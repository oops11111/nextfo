# D：服务相关采集首次 bootstrap 失败与安全核验

本 checkpoint 基于 main `79418e9fc7adc033bc5681f3e98d4db3e29bbec7`，事件时间均为 **2026-11-29 UTC**。唯一现场准备在注册任务前失败，没有启动候选服务或两 helper corpus。原案例保持失败；独立只读检查及网卡格式补充仅支持安全收尾，不是 S 运行、临时部署或 D 验收通过。

## 依赖、范围与来源

[离线 S 入口](rust-hardening-d-service-correlation.md)的 [#71](https://github.com/oops11111/nextfo/pull/71) final `e2812ae601d34a81e265f65522b9ec35c5d913ee` 经主审及 [CI 46287479900](https://github.com/oops11111/nextfo/actions/runs/46287479900) Windows / Ubuntu 双绿，合并为上述 main。受保护 one-shot control、两 slot 与原授权 / stop owner 边界不改变；默认构建不探测控制文件，候选入口须显式编译 opt-in。

本次固定源码离线 release 重验证记录了构建前后 rustc / cargo 版本、编译环境、输入 / 产物 hash：候选来自实际 main794，`NEXTFO_SERVICE_TIMING_CANDIDATE=1`，SHA `1E9EA93A9EA4B8C58FC124012D801C45193DA7BC94DC3FBE0DA1A77CA364C6BD`、3609088 字节；helper SHA `E15298E41829C2DF300659D89F55228D8FF968BC2FFB8836452A641F50FAA845`、721408 字节。它们不是原 e281 / 425 构建字节，也不是已安装 CLI04D；原构建证据保持不变。94 项 WinPS5 pure 断言与 Parser 通过只覆盖所列合同，未验证实际第二次文件替换。

执行资产 bundle SHA `CA83B17901257D5EDB202B37C14C4D55763A3489929E16C151CC9D41C7DACCA9` 已冻结。主代理单次通过 RunAs 发起提权，UAC 交操作员处理，父进程实际启动；不是 UI Install 按钮或 UAC 取消链的补验。此次交付只记录固定状态、时间及公开源码 / 产物 hash，不提交机器工具或原始证据。

## 首次准备失败

父进程前置快照确认原 CLI / 四文件 hash、Idle / Clean、同网卡 DHCP、全表 IPv4 路由及其他基线安全。随后出现下列固定失败：

| 字段 | 保存值 / 事实 |
| --- | --- |
| stage | first_natural_proof |
| first failure | unclassified_error，line 254，18:06:20.5597282 |
| registration_attempted / returned / unknown | false / false / false |
| candidate_started / helper corpus | false / 未启动 |
| copy / rollback | 未尝试替换安装文件 / not_needed |
| 新 SYSTEM proof | 未取得；未注册新任务 |

固定源行是 `File.Replace` 的第三个参数为 `$null` 的调用。现场未保留原始异常类型，不能把保存的 unclassified_error 改写成已证实的 ArgumentException。没有执行 S corpus，不能据此推断 pipe、服务锁或 WFP 性能，也没有新的 watchdog 恢复分支实测。

## 独立安全检查及其限制

前两次只读检查分别因普通用户无法取得 System 进程的 native StartTime、缺少 JSON 写入函数导入而失败，没有生成 receipt，也没有系统变更。它们不算有效终核。

18:13:09.8654938 的有效快照保留网卡字符串比较 false：旧值使用 D36 格式，当前值使用 N32 格式。该原始 false 没有被覆盖。18:14:51.6535996 的独立格式补充将两者规范化后确认是同一实际 GUID；不公开 GUID 内容，也不将格式差异归因网卡变化。

结合该补充，主代理确认：原 CLI04D / 四个安装文件 hash 及服务配置未变；服务仍 Running，同 PID / creation 的核对仅到 **CIM creation 精度**，不是独立 native identity / held-handle 退出证明；同网卡 DHCP、相对已接受基线的全表 IPv4 路由 hash、github.com:443 可达；CIM 与 COM 均确认本组精确任务不存在，12 类资源计数及 pending 均为 0。安装 UI 仍为实际 b8 / F1，其余 clash / Wintun 不变。只接受此有限安全核验，不倒改原失败。

## 本地复现与下一停止门槛

在全新 workspace 本地临时目录，WinPS5 执行冻结的实际 `Save-RuntimeControl` 两次：首次成功；第二次 `$null` 版本得到 ArgumentException / HResult -2147024809，目标仍为首次内容。受限环境下两个替换对照得到 AccessDenied；同源码在另一个全新本地目录、沙箱外且未使用 Windows RunAs / UAC 的文件测试中，原 `$null` 仍失败，而显式 NullString 或明确本地 backup path 均成功替换。此为本地复现与现场失败行相符的推论，不补造现场异常证据；没有访问 ProgramData、任务、SCM、token、pipe 或网络。

后继仅允许新 ignored 候选把 backup 参数改为显式 NullString，并对实际函数连续发布两次做 WinPS5 本地回归。旧 bundle、失败案例与补充核验都保持冻结；不得原目录重跑、自动重放注册 / 控制、放宽 proof 门槛或把安全检查当作部署通过。新源码 / hash / 调用合同须先由主代理审核，真实临时部署及 corpus 另经恢复与当场授权门槛；身份、时钟、所有权或恢复不明即停，不先选择缓存、加预算或架构改造。

本 docs-only 交付仅做链接、空白、隐私及差异检查，不重复产品测试或实机。原[200 请求中 78 次超时](rust-hardening-d-real-overlap.md)、[六次诊断的 2 次超时](rust-hardening-d-client-phases-live.md)和 [Medium native 拒绝](rust-hardening-d-native-status-medium.md)均不改变。完整 UI、真实 UAC 取消、订阅、控制交错、网络变化及睡眠硬件未覆盖仍保留；既有 UI 安装接受链不重新列缺口。D pending，E / F 等待 D，公开分发许可证门槛不变。
