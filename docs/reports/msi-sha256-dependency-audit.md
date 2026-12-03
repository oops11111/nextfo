# MSI 合成 manifest SHA-256：扩图审计待审

基线 main `cde6ddf94956ff0ddefb6757f7d3fd8c27db6ae3`；2026-12-03（Perth）。
本阶段仅在[独立审计根](../../tools/msi-source-audit/README.md)加入 `sha2 = 0.10.9`，关闭默认 feature、显式 `std`；产品 Cargo/锁不改。
依照[已合并原型计划](../plans/offline-msi-feasibility-prototype.md)，SHA-256 不降级为 CRC 或 SHA-1，扩图未审前不使用它，也不开始原型。

审计 CI 先由 Cargo metadata 生成新增依赖的锁，再保存精确版本/checksum/source/features、normal/build 边、原始许可/NOTICE 和 feature tree。
该次生成锁必须原字节提交，再恢复 metadata/tree 双 `--locked` 并取得后继 CI；不手工编辑锁或把旧图结论套在新包上。
运行/artifact 与新旧图差异将在实际结果取得后补记；当前没有许可证兼容性结论。
Root 逐项审查所有 active 包、来源/资源与适用声明前，本阶段保持 **HOLD**。

不编译或执行第三方构建脚本，不生成 MSI，不触及真实产品二进制、Program Files、服务、WFP、网络运行、签名或 K93。
