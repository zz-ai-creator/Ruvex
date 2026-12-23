# Test262 测试结果

[文档](README.zh-CN.md) · [English](test262.md) · [执行记录](../tools/README.md#test262-execution-ledger)

## 如何理解匹配率

提交 `b11beae` 的[八分片 CI 对照](https://github.com/zz-ai-creator/Ruvex/actions/runs/51213179131/job/158185876256) 使用 [Test262 修订 61dc4de](https://github.com/tc39/test262/tree/61dc4de40b466df629a796773055b825e7a9e8fe) 和 [ECMAScript 2026 标准](https://262.ecma-international.org/17.0/)。全清单共 **103,864 个测试模式**，其中一部分属于 ECMAScript 审查集。

| ECMAScript 审查集 | 匹配数 | 总数 | 匹配率 |
| --- | ---: | ---: | ---: |
| [上次通过验收的基线](https://github.com/zz-ai-creator/Ruvex/actions/runs/50941831779) | 76,255 | 91,125 | 83.68% |
| [本次测量](https://github.com/zz-ai-creator/Ruvex/actions/runs/51213179131/job/158185876256) | 90,047 | 91,125 | 98.82% |

**完整验收未通过。** 在默认限制下，审查集仍有 1,078 个模式未匹配。全清单中有 15,098 项新增匹配、2 项丢失匹配、2,459 项转入故障分类。两组统计范围不同，新增匹配无法抵消回退。

版本报告的 `feature_partitions` 按标签拆分结果。在 `edition-review` 和 `intl` 各自的范围内，`-temporal` 包含带 `Temporal` 标签的用例，`-other` 包含其余用例。分组互不重叠，原有总数和回退检查保持不变。其余审查项仍可能包含后续提案。

## 如何阅读执行记录

- 每行对应一个测试文件和一种模式。同一文件可以分别在严格和非严格模式下执行。
- 解析、模块解析或执行阶段的实际结果符合预期时记为匹配。预期报错的用例需要在指定阶段产生相应错误。
- 触及资源上限表示本次尝试未完成。扩大预算后的结果单独记录，保留默认预算的原始结果。
- 固定清单还包括国际化、提案和预备测试等分类。审查标准版本差异时保留原始记录。

参阅[清单生成方法](../tools/README.md#test262-inventory)。比较时需要使用相同修订、相同索引且已合并全部分片的记录。测试套件之外的工作见[实现状态](roadmap.md)。
