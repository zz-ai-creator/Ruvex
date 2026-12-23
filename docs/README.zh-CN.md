# Ruvex 文档

[首页](../README.zh-CN.md) · [English](README.md) · 简体中文

## 从这里开始

- [运行与嵌入](getting-started.zh-CN.md) 介绍脚本执行、Rust 宿主和独立字节码。
- [JavaScript 示例](examples.md) 列出可运行的命令和预期结果。
- [Test262](test262.zh-CN.md) 解释测试范围、资源上限和失败项目。
- [性能对比](performance.zh-CN.md) 区分热执行与新建任务的成本。

## 技术参考

| 任务 | 参考文档 |
| --- | --- |
| 在同一环境运行多个脚本 | [脚本组与任务重启](scripts.md) · [内存](memory.md) · [宿主服务](native-modules.md) |
| 检查编译结果 | [RVBC 格式](bytecode-files.md) · [指令](instructions.md) · [控制流](control.md) |
| 理解编译器 | [架构](architecture.md) · [JIT 架构与开发规范](jit-general.md) · [数据流分析](flow.md) · [函数与闭包](calls.md) |
| 查阅内置对象 | [内置能力](intrinsics.md) · [数组和二进制数据](arrays.md) · [迭代](iteration.md) |
| 了解特定操作 | [Proxy](proxy.md) · [JSON](json.md) · [模板字符串](templates.md) |
| 构建与评估 | [模块化构建](build.md) · [评估方法](evaluation.md) · [工具](../tools/README.md) |
| 核对实现范围 | [实现状态](roadmap.md) · [原生编译候选方案](native-tier.md) · [实验](../research/README.md) |

[参与开发](../CONTRIBUTING.md) · [许可](../LICENSE)
