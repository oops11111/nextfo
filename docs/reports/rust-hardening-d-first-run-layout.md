# D：首次运行英文布局修复

状态：开发验证通过，待 PR 审查、双平台 CI 及 K93 真窗复核；D 整体仍 pending。

## 依赖、范围与交付

基线为 main 425c7b0b9dd11cf24e63d8eab6b4e3d693cf2419（#53，CI 46218151207 的 Windows / Ubuntu 均成功）。验收来源为 [开发计划 D](../plans/rust-core-hardening.md)、[UI 规格](../ui/sketch.md) 和 [M6 策略](../policy/m6-ui.md)。

K93 在隔离 LOCALAPPDATA、--no-service --first-run 的已安装 UI 中确认：中文守卫步骤可见，切换英文后长标题向右越界，并使提示、正文和安装按钮随父级扩宽。隔离实例已关闭；该观察未访问服务管道、未安装守卫、未验证整个首次运行流程。

本 PR 仅修改 app.rs 的首次运行标题与守卫步骤绘制和相应几何回归。原标题和徽标处于 horizontal 布局，长标题会推高横向最小宽度。现将标题显式换行并让徽标单独一行；守卫提示和正文显式换行。生产路径与测试共享无副作用绘制函数，仍只返回用户点击，安装动作继续由原调用点处理。

五步顺序、文案、按钮行为、授权、文件对话框、marker 完成时机、协议及默认设置均不变。没有依赖、字体 feature 或规格正文变更。交付为限定布局补丁、回归测试及本报告；忽略目录中的本地测试工具和真实 receipt 不入库。

## 测试与验收

- 新增 first_run_guard_translations_wrap_without_expanding_fixed_window：通过生产标题和守卫内容函数，以 380×520、16 像素边距、预留现有窗口 / 进度空间绘制中文与英文；标题、徽标、提示框、正文、按钮均在屏幕及内容宽度内，英文标题换行，按钮保持可见。
- cargo test -p nextfo-ui --lib：95 passed，0 failed。
- cargo clippy -p nextfo-ui --all-targets -- -D warnings：通过。
- cargo fmt --all -- --check、cargo build -p nextfo-ui、git diff --check：通过。
- 两份变更文档内的相对链接检查及敏感字面量检查：通过。

离线 egui 测试使用已有系统字体加载路径及既有 fallback，未启用 default_fonts，也未加入字体包。它证明当前逻辑尺寸下的布局边界，不能替代不同 DPI、真实字体字形、原生窗口或授权 / 文件对话框体验。

主代理须在 required CI 双绿并审查后 pin 合并，再用已审构建隔离启动 UI，于 K93 复核中英标题、徽标、提示和按钮。实际授权、文件对话框、长列表、错误状态、保护 / 重试 / 断开、并发及生命周期分别保留验收门槛；睡眠 / 唤醒为硬件未覆盖。没有据此宣布 M6 或 D 完成，E / F 仍等待 D。
