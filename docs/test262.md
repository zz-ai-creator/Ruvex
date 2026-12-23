# Test262 results

[Documentation](README.md) · [简体中文](test262.zh-CN.md) · [Execution ledger](../tools/README.md#test262-execution-ledger)

## What the number means

The [eight-part CI comparison](https://github.com/zz-ai-creator/Ruvex/actions/runs/51213179131/job/158185876256) for `b11beae` used [Test262 revision 61dc4de](https://github.com/tc39/test262/tree/61dc4de40b466df629a796773055b825e7a9e8fe) and the [ECMAScript 2026 edition](https://262.ecma-international.org/17.0/). The comparison covered **103,864 test modes**. The ECMAScript review set is a subset of that inventory.

| ECMAScript review set | Matches | Total | Match rate |
| --- | ---: | ---: | ---: |
| [Previous accepted baseline](https://github.com/zz-ai-creator/Ruvex/actions/runs/50941831779) | 76,255 | 91,125 | 83.68% |
| [Measured revision](https://github.com/zz-ai-creator/Ruvex/actions/runs/51213179131/job/158185876256) | 90,047 | 91,125 | 98.82% |

**Acceptance failed.** In the review set, 1,078 modes did not match under default limits. Across the entire inventory, 15,098 modes gained a match, 2 lost a match and 2,459 moved into a fault category. These totals have different denominators. Gains cannot cancel regressions.

The edition report also groups outcomes by `feature_partitions`. Within each of `edition-review` and `intl`, the `-temporal` partition contains cases tagged `Temporal` and `-other` contains the remainder. These disjoint counts preserve the original totals and regression checks. The remaining review cases can still include later proposals.

## Reading the ledger

- Each row pairs a file with a mode. One file can contribute separate strict and non-strict executions.
- A match means the observed parse, module resolution or execution outcome matched the expected phase and result. Expected errors count when they occur as specified.
- A limit records an incomplete attempt. Larger-budget reruns are supplementary and do not replace the original result.
- The pinned inventory also covers internationalization, proposals, staging and other categories. An edition review can flag newer expectations while preserving the original rows.

Use the [inventory guide](../tools/README.md#test262-inventory) to reproduce the inputs. Compare only complete merged ledgers with the same pin and index. See [implementation status](roadmap.md) for engineering work beyond the suite.
