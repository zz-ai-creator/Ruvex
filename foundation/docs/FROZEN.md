# Runtime snapshot and regression protocol

[Capacity profiles](PROFILES.md) · [Capacity and reuse](CAPACITY.md) · [Owner guide](SEQUENCES.md) · [Scoped writes](WRITERS.md) · [Measurements](MEASUREMENTS.md)

The frozen unit is the standalone Runtime layer, its tests, manifests and
the enclosing Cargo workspace inputs. Run `python -B foundation/tools/runtime_snapshot.py`
from the repository root to verify [the inventory](../runtime.sha256).
Names are relative and content uses LF-normalized SHA-256. A new reference
is an explicit decision after regression review. Use `--write` to regenerate
the inventory and inspect additions, removals and changed hashes. A digest
only identifies inputs. It cannot establish correctness or throughput.

## Ownership and selection

| Requirement | Choice | Where capacity returns |
| --- | --- | --- |
| Existing data | Slice, or fixed array for a static extent | Original owner |
| Contiguous growth with an external budget | StdVec | Drop or explicit transfer |
| Independent logical length cap | BoundedVec | Owner keeps capacity on clear |
| Repeated use by one owner | ReusableVec | Clear drops over-budget capacity |
| Multiple successive owners | PooledVec | Drop returns a loan unless transferred |
| Fixed maximum | FixedVec | Local storage |
| Usually short with occasional spill | InlineVec | Explicit reinline or drop |
| Stable page addresses | PagedVec | Clear releases pages, clear_retain accepts a payload ceiling |
| Independent results under one shared budget | Pool and Builder | Explicit recycle within the pool scope |
| Immutable transfer | FrozenSlice | Receiving owner |

Direct blocks minimize indirection. Compact blocks trade an additional
load for a smaller handle. Compare the actual distribution of live owners
and retained bytes before selecting one. A cache is justified by a repeatable
consumer benefit. A size hint is never permission to exceed a budget.

## Invariants

- Dynamic vectors enter through the standard storage boundary. Owners may
  preflight geometry and budget once, then borrow only the reserved range.
  Heap and local writers publish only completed elements. Contiguous
  transfers preserve the original allocation where the target accepts it.
- A builder may stage initialized spare slots. A short result publishes its
  actual prefix and default values in every unused local slot, even when
  decomposed with `into_parts`. This does not erase a private pooled block.
  Explicit disposal of sensitive data requires a separate policy.
- Reusable workspaces may retain initialized contents. The caller overwrites
  each observable word. Exact resizing can shorten the live prefix. A failed
  reservation preserves it. Grow-only initialization never shortens it.
- BigInt scratch and independently owned blocks have different lifetimes.
  The magnitude power kernel and Runtime workspace share initialized resize.
  Object layout indexes and value columns share filled allocation.
  Array, collection, identity and text owners count actual retained capacity.
  Exact text batch descriptors charge one budget at the storage boundary.
  Numeric and semantic caches stay distinct from storage reclamation.

## Evaluation

For no-IC comparisons, verify both timed paths bypass call-site inline
caches, including the QuickJS-NG driver. Record the reference version,
build configuration and entry points. Exclude an unverified path from
this series. Measure shared shapes, transition tables and other reuse
separately when they can change the outcome. See the
[cache controls](CAPACITY.md#cache-boundary).

Use locked, offline release builds with `diagnostic-general`. Run the same
drivers against immutable before and after inputs. Reverse arm order in pairs,
validate checksums, and report process cycles, CPU time and memory separately
from timed operation means. The mixed gate uses one equal weight per layout
and per seed on the system workload. The critical controls are independent
integer multiply, divide and remainder. Track the other operators, individual
widths, memory and retained results separately. Review changes above 5% on
the mixed gate, 10% on critical controls and 15% on individual rows.
No JavaScript or VM code is required. See [the results](REGRESSION.md).
