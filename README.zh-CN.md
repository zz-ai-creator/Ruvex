# Ruvex

**用 Rust 编写的可嵌入 JavaScript 引擎，采用寄存器虚拟机，支持暂停和恢复执行。**

<sub>由 OpenAI Codex 实现。</sub>

[English](README.md) · 简体中文 · [快速开始](#快速开始) · [文档](docs/README.zh-CN.md) · [许可](LICENSE)

## Test262

[提交 `b11beae`](https://github.com/zz-ai-creator/Ruvex/actions/runs/51213179131/job/158185876256) 在 ECMAScript 2026 审查集上匹配 **90,047 / 91,125 个测试模式（98.82%）**。**完整 CI 验收未通过。**

[固定版本的 Test262](https://github.com/tc39/test262/tree/61dc4de40b466df629a796773055b825e7a9e8fe) 各分类合计 103,864 个测试模式。同一文件可能分别在严格和非严格模式下运行。符合预期的语法错误也计入匹配。这个比例反映默认预算下的测试结果，不能换算成标准实现进度。

[覆盖范围、预算和回退](docs/test262.zh-CN.md) · [实现状态](docs/roadmap.md)

## 快速开始

安装 Rust 1.95.0 和 Cargo，在仓库根目录运行脚本，读取最后一个表达式的值。

```sh
cargo rv "let price = 14; price * 3"  # 42
```

| 目标 | 入口 |
| --- | --- |
| 试用 JavaScript 特性 | [可运行示例](docs/examples.md) |
| 在 Rust 中嵌入引擎 | [编译脚本并恢复任务](docs/getting-started.zh-CN.md#在-rust-中嵌入) |
| 编译一次，脱离源文件运行 | [保存并检查 RVBC 程序](docs/getting-started.zh-CN.md#保存程序) |

## 性能对比

QuickJS-NG 0.18.0 · V8 15.8.62.23-rusty · Boa 0.22.0

Windows x86-64 下每项热执行测量 16 轮。表中记录本轮专项优化前的开发基线。 每格先列 Ruvex 耗时更低的用例数，再列逐项耗时比的中位数。比值为 Ruvex 耗时除以对照引擎耗时，低于 1× 表示 Ruvex 更快。

| 分组 | QuickJS-NG | V8 | Boa |
|---|---:|---:|---:|
| 基础用例 | 5/24 · 3.19× | 2/24 · 15.92× | 15/24 · 0.86× |
| 复合用例 | 1/12 · 4.68× | 0/12 · 28.32× | 7/12 · 0.94× |
| Boa 缩量用例 | 0/3 · 3.78× | 0/3 · 13.98× | 1/3 · 1.07× |

另做 16 轮优化前后配对，算术、函数调用、UTF-16 读取、排序的配对耗时中位数分别降低 65.7%、50.0%、18.9%、20.8%。共享负载会影响精度。

[39 项明细、版本、限制与复测方法](docs/performance.zh-CN.md)

## 执行过程

```mermaid
flowchart LR
    JS[JavaScript] --> C[Rust 编译器]
    C --> P[已验证的寄存器程序]
    F[RVBC 文件] --> D[解码与验证] --> P
    P --> T[任务]
    T --> R[结果或异常]
    T -->|执行预算耗尽| S[暂停]
    S -->|恢复| T
```

纯 Rust 解释器使用 `no_std` 和 `alloc`，由宿主提供系统服务。每个任务独立持有执行状态。宿主可以恢复暂停的任务，也可以用同一份程序创建新任务。

> [!IMPORTANT]
> 执行预算与托管存储限额无法限制实际耗时或整个进程的内存。处理不可信脚本时还需要外部隔离。RVBC 处于实验阶段，运行端需要支持相应格式和宿主能力。

## 文档与许可

[引擎指南](docs/README.zh-CN.md) · [构建与测试](docs/build.md) · [参与开发](CONTRIBUTING.md) · [MITNC-1.0](LICENSE)

[独立解析器](release/ruvex/README.md) 提供较小的表达式语法子集。需要执行 JavaScript 时，请使用工作区中的 `ruvex-engine`。
