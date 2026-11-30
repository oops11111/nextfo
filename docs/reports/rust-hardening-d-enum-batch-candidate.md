# D：WFP 枚举批量候选（未实测）

本候选基线 main `4b7744c167f92b3512772eb4b7b77246d4ac6cb6`，唯一产品修改为 `ENUM_BATCH` 从 256 改为 1024。
[实际服务有限诊断](rust-hardening-d-service-guard-spans.md)的两 role guard total 为 522.7975 / 528.1708ms；native leaf / cardinality 未测，不能据此认定 RPC 批次为根因。

[Microsoft FwpmFilterEnum0](https://learn.microsoft.com/en-us/windows/win32/api/fwpmu/nf-fwpmu-fwpmfilterenum0)将 requested 定义为请求数量，同 handle 续页，returned < requested 表示穷尽，返回 array 整体释放。
[CreateEnumHandle0](https://learn.microsoft.com/en-us/windows/win32/api/fwpmu/nf-fwpmu-fwpmfiltercreateenumhandle0)的 NULL template 返回全部可读 filters，枚举是 snapshot，handle 仍须销毁。
本改动保持 NULL 全枚举、循环 / 穷尽条件、错误传播、free / destroy 次序及原 snapshot 语义；provider OR sublayer OR key-prefix ownership、foreign name 投影均不变。
请求批量四倍可能减少分页调用，但增加单页 native 内存峰值；实际 bytes 取决于过滤器内容，不能把对象数量上限称为固定字节上限，也不保证延迟改善。

验证仅用既有 guard / ownership、相关 service / CLI 非 native 测试，fmt、严格 clippy 与 release 无运行构建；不增加常量镜像测试、依赖 / feature / lock 改动。
未安装候选、未运行 WFP / 管道 / GUI / 服务操作，未授权实际比较或重跑原 corpus；默认测试不执行 ignored native 入口。

合并及主代理另审实际产物 / 来源 / 恢复合同后，才可单次有限比较；两个 role 的 guard total 必须分别至少下降 20%：A ≤ 418.2380ms、B ≤ 422.53664ms，且上下文、完整记录及安全收尾均已确认。
主代理须独立复算 baseline / 新行；任一失败、unknown、未达标或收尾不完整就停止，不重复筛绿 / 调参。有限改善不等于可用性通过；原 78 / 200 与后 2 / 6 ReadTimeout 结论不变。
不改 2s 预算、Current 缓存、执行模型、权限或产品策略，不新增 native 探针。D pending，E / F 与许可证门槛保持。

离线验证（均 exit0；release CLI 未执行）：

- `cargo fmt --all -- --check`；`cargo clippy --locked --offline -p nextfo-guard -p nextfo-service -p nextfo-cli --all-targets -- -D warnings`。
- `cargo test --locked --offline -p nextfo-guard --lib`：58 passed / 1 ignored（manual native）。
- `cargo test --locked --offline -p nextfo-service --lib -- --skip windows::`：237 passed / 54 filtered；不是完整 service lib 全测声明。
- `cargo test --locked --offline -p nextfo-service --lib service_timing::`：10 passed（包含于上一套）；`... windows::service::tests`：6 passed / 1 ignored。
- `cargo test --locked --offline -p nextfo-cli --bins`：26 passed；未运行可能访问已安装 pipe 的 help 集成测试。
- `cargo build --locked --offline --release -p nextfo-cli`：通过，只编译；依赖 manifests / lock 未变，源码 diff 仅上述常量。

后继：[实际有限比较与恢复256](rust-hardening-d-enum-batch-comparison.md)记录未达预设改善门槛；本候选说明保持准备时历史，不视为性能验收。
