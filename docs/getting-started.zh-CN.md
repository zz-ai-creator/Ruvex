# 运行与嵌入 Ruvex

[文档](README.zh-CN.md) · [JavaScript 示例](examples.md) · [English](getting-started.md)

安装 Rust 1.95.0 和 Cargo，在仓库根目录运行下列命令。命令行程序会输出脚本的完成值，无需调用控制台接口。

```sh
cargo rv "let price = 14; price * 3"  # 42
```

## 在 Rust 中嵌入

假设宿主项目与名为 `Ruvex` 的仓库目录同级，在宿主的 Cargo.toml 中添加路径依赖。独立的 `ruvex` 解析器使用另一套 API。

```toml
[dependencies]
ruvex-engine = { path = "../Ruvex/crates/engine" }
```

将下列内容保存为 `src/main.rs`，运行 `cargo run --offline`。

```rust
use ruvex_engine::{compile_script, Progress, Task, Value};

fn main() {
    let program = compile_script("let price = 14; price * 3").unwrap();
    let mut task = Task::start(&program, 65_536).unwrap();
    let mut fuel = 1_000;
    assert_eq!(task.resume(&mut fuel), Progress::Done(Value::Number(42.0)));
}
```

程序保存经过验证的指令，任务持有运行状态。`Task::start` 的第二个参数以字节为单位限制寄存器存储。`resume` 通过可变引用接收剩余执行预算。

| 需求 | 入口 |
| --- | --- |
| 一次执行并返回基本类型 | `evaluate_script(source, fuel, frame_bytes)` |
| 计算单个表达式 | `evaluate(source, fuel, frame_bytes)` |
| 收到 `Progress::Paused` 后继续 | 为同一任务补充预算，再调用 `resume` |
| 多次运行并保留环境 | [重启已完成的任务](scripts.md#repeating-an-entry-in-one-task) |
| 多次独立执行 | 从同一份程序创建新任务 |

宿主应限制多次恢复的累计预算。执行预算不能保证实际耗时。任务可以保留对象结果，一次性接口只返回基本类型。参阅[内存限制](memory.md)和[宿主服务](native-modules.md)。

## 协作式中断

调用 `task.resume_interruptible(&mut fuel, interval, || stop_requested())`，传入非零的执行预算间隔和同步回调。宿主可以在每个非空执行片段开始前检查截止时间或读取原子标志。回调返回真时，任务返回 `ControlFlow::Break(())`，保留未消费的预算。宿主可以恢复同一任务，或释放任务来放弃执行。释放任务不会运行脚本中的清理代码，也不会撤销已经发生的宿主调用。

`ControlFlow::Continue(progress)` 携带正常的 `Progress` 结果。等待计时器、预算为零或任务已经结束时不会调用回调。原生操作和垃圾回收可能延迟下一次检查。

## 保存程序

把 `let price = 14; price * 3` 保存为 `main.js`，选择尚不存在的输出文件。

```sh
cargo rv compile main.js -o main.rvbc
cargo rv disasm main.rvbc
cargo rv run main.rvbc
```

最后一条命令输出 `42`。编译后，反汇编和运行都无需原始文件。镜像可能为函数自省保留源码，使用 `--strip-source` 前请阅读[源码元数据说明](bytecode-files.md#function-text-metadata)。

CLI 默认执行预算为 1,000,000 单位。`cargo rv --fuel 10000000 run main.rvbc` 可为单次运行增加预算，耗尽后退出码为 1。CLI 默认允许输入和映射脚本各 16 MiB，单个函数或类的源码上限为 4 MiB。使用 `compile --embedded` 可将两类上限设为 64 KiB，`--large-source` 显式选择标准配置。UTF-16 输入须包含字节序标记。

RVBC 仍在实验阶段，读取端需要支持相应的版本、功能及宿主服务。参阅[格式与校验](bytecode-files.md)及[跨平台测试](bytecode-files.md#cross-platform-gate)。
