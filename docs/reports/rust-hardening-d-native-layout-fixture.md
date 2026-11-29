# D：隔离原生布局 fixture

日期：2026-11-29。依赖 [#58](https://github.com/oops11111/nextfo/pull/58) 双绿合并的 main 7abcfa071cdfd76edf9e5b6747cdafa2b8afbcf4。交付为测试工具，不是布局验收通过；D pending，E / F 继续等待。

## 范围与安全边界

生产 `run` 与测试复用同一 viewport builder：380×520 logical、相同 min/max、不可调整大小。原 `App::ui` 的 body 原样提为私有 `draw_ui`，普通应用及 fixture 均调用它；没有复制一套 UI。测试导航用 F6 / F7 和原生标题，不占生产内容空间。

fixture 只存在于 Windows 的 cfg(test) 私有模块。它手工构造合成 ViewModel / FirstRun，不调用生产 constructor、App::logic，不建立 worker、服务连接、tray 或全局 tray callback；meta_path / marker 为 None。test-only effects guard 在 queue、first-run perform、文件选择、元数据持久化、LogDir → explorer 入口先计数并返回；因此 Install / Pick / Import / Subscribe / Connect、面板直接文件选择、控制及日志入口都不能发起真实动作。普通应用的该测试字段为 None，release 不编译这些 guard。

默认测试调用上述入口并断言 suppressed 次数、空 job queue 和缺失 metadata / marker / tray；26 个合成视图通过完整生产 draw_ui 做无窗口绘制。它证明测试接线与入口拒绝，不证明 native 排版。允许的本地读取是既有有界系统字体加载，以及图形 / 窗口运行库；没有启用 default_fonts，没有用户配置读写、file dialog、UAC、真实 pipe、SCM、WFP、DNS、路由或网络操作。

## 固定场景

13 个子场景各有中文 / 英文，共 26 个视图。顺序 index 为下表行号从零起，每行先中文、后英文：

| Scene 固定枚举 | 内容 |
| --- | --- |
| AccelEmpty | 首次运行未订阅空页，默认不选加速 |
| AccelFirst150 | 首次运行加速页，150 项、每项 48 字符，保留该页可用高度 |
| AccelResident150 | 常驻加速面板，相同列表、不同可用高度 |
| ExitFirstLong | 首次运行出口页，120 字符合成文件名 |
| ReadyLong | 首次运行 Ready，长文件名摘要、跳过加速 |
| ExitResidentLong | 常驻出口面板，相同长文件名 |
| FirstError | 首次运行订阅失败固定提示 |
| BlockStartup | FoundAtStartup 阻断主窗 |
| BlockUnreadable | GuardUnreadable 阻断主窗 |
| BlockSubscription | 阻断主窗的订阅失败提示 |
| Unlock | 原生产解除确认 overlay |
| Cleanup | 原生产清理确认 overlay |
| Diagnostics | 原生产多行诊断及清理内容 |

所有名称 / 文件 / ID 都为合成值；订阅字符串只输入纯状态方法，不传给 worker。未使用真实秘密、真实节点或配置。

## API、许可证与依赖核验

Cargo.lock 已有 winit 0.30.13；本地 manifest 与根 LICENSE 确认 Apache-2.0。本次仅添加 Windows-only 精确 dev-dependency `=0.30.13` / default-features=false，用其 `EventLoopBuilderExtWindows::with_any_thread(true)` 在 libtest 线程创建窗口。eframe 0.37.0 的 NativeOptions 提供 event_loop_builder 和 run_and_return；没有假定不存在的 re-export。

前后 cargo tree 的 winit feature 均只有既有 rwh_06（eframe / glutin-winit 所需）；仅增加 UI 到既有 winit 的 dev 边。lock 仅新增该直接边，没有新增 package、版本、checksum 或 feature。没有生产依赖或许可证范围扩大。

## 验证与手动调用

默认 `cargo test -p nextfo-ui --lib --offline`：98 passed、1 ignored、0 failed。ignored 项已经编译，没有开启窗口。UI all-target clippy（-D warnings）、cargo fmt --all -- --check 和普通 UI build 通过。初次编译的私有方法可见域错误及 clippy 的 is_multiple_of 提示已修复；没有降低检查门槛。

仅在主代理审查并批准后手动运行：

```text
cargo test -p nextfo-ui --lib app::native_layout_fixture::native_layout_fixture -- --ignored --exact --test-threads=1 --nocapture
```

F7 下一视图、F6 上一视图，可按生产控件滚动 / 点击；副作用被测试 guard 拒绝。点击原生关闭按钮会真正关闭窗口，run_native 返回；没有 tray 隐藏、后台 worker 或恢复任务。CI 默认不运行 ignored 项，Ubuntu 不编译 Windows GUI；Windows CI 编译该入口。

窗口只自报固定 scene / lang 与 viewport.inner_rect 的 logical 宽高（四舍五入为整数），effective pixels_per_point 和 native_pixels_per_point（千分之一量化，后者缺失为 null）。index = scene_index × 2 + language_index；它不是截图像素尺寸，也不输出原始模型。没有实际 native 运行前，这些字段均不是测量结果。

## 验收与停止条件

初始提交时手动窗口未运行。随后主代理独立完成下述手动工具验收；工具质量及双 CI 决定 fixture PR 是否合并，产品布局缺陷仍保留为 D 失败并另提窄修复，不在本工具 PR 顺带改布局。合成布局不代替真实 UAC、首次运行服务流程、控制交错或并发验收。

若发现 real-I/O 入口未封口、需要大量生产架构搬迁、新 package / feature 或产品行为变更，停止并重新限定 Plan。本轮没有安装、连接、启用守卫、启动 Task 或修改冻结现场工具。

## 主代理手动工具验收与实际布局缺陷

冻结源码 head 5b6633b9327344d2c2d022c91e7578400c3bcab6、libtest 产物 SHA 764F3675DE04B0092CF38C0081952BE73B18C0A97358991ED075E199B09171D6。主代理独立运行 ignored 项、查看全部 26 视图并以 Alt+F4 关闭窗口；libtest 1 passed / 98 filtered、进程 exit 0，用时约 625 秒。09:13:58.682 UTC 再核 fixture 窗口零。工具的打开 / 导航 / 测量 / 关闭有限 gate 已接受；没有把测试退出成功误记为产品布局通过。

26 项自报 metric 全部为 rounded logical 380×520，effective / native scale 均为 1250（即 1.25）；这是本次窗口自身的量化值，不是截图像素估算，也不推广到其他 DPI。F7 逐页导航与列表滚动实测可用；F6 反向导航本轮未实点。150 项尾部 149 可到达；部分跨场景 scroll 位置被 egui 保留，未称每个场景都从顶部开始。

| index / 场景 | 实际观察 |
| --- | --- |
| 2 / AccelFirst150 zh | 跳过加速按钮在固定窗口底部被裁 |
| 3 / AccelFirst150 en | 继续与跳过加速均在底部被裁 |
| 5 / AccelResident150 en | 更新订阅行按钮与后续内容向右越界 |
| 6–11 / ExitFirstLong、ReadyLong、ExitResidentLong，双语 | 120 字符文件名撑宽横向布局，左标签 / 主按钮文字不可见 |
| 其余 17 视图 | 本轮未见 principal actions 裁切；不据此宣布完整 D 通过 |

Unlock 中文场景默认 Cancel、未勾选 disabled、Escape 可取消；英文默认 Cancel、未勾选 disabled、勾选后 enabled、Cancel 可关闭。Cleanup 双语均见 Cancel 焦点和未勾选 disabled。这些仅为合成确认接线，不是实际 UAC 接受 / 取消或真实解锁。

上述 9 个缺陷视图使产品 layout / D gate 仍未通过。原 fixture 源码与产物保持冻结，只有本节追加事实；#59 初始 head 的 [CI 46245597583](https://github.com/oops11111/nextfo/actions/runs/46245597583) Windows / Ubuntu 均成功，文档追加 head 仍须重新双绿并 pin 审查。

### 下一窄修复 Plan，待本 fixture PR 合并后实施

依赖本 fixture 工具审查 / CI / 合并，限定 app.rs 的布局 helper、相邻 headless 几何回归及本计划 / 报告。优先修三个已证实的触发点：首次运行加速页预留实际按钮区高度；常驻英文订阅操作行按内容宽度换行；长文件名的 key/value 行约束值宽并换行，保留完整合成文字与动作入口。不改 viewport、字号规格、五步顺序、动作语义、协议、guard 或服务行为，不增加依赖。

交付须把失败的 9 个视图映射到生产绘制几何断言，中文 / 英文均验证主动作与标签在 380×520 内容边界内，150 列表仍可滚动到尾部；运行 UI tests / fmt / clippy / build，主代理再用同一隔离 native fixture 复核。若修复需更改产品流程或扩大到其他布局，先停止并收窄 Plan；不能靠放大窗口或隐藏按钮消除失败。真实布局复核结果与工具 PR 质量分开记录，D 其他余项及 E / F gate 不变。
