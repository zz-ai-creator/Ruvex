# Evaluation protocol

## Reproducibility

Freeze before running. Identify source and dirty inputs by content, toolchain, flags, lockfile, artifact SHA-256, target, allocator, machine and OS class, engine versions, configuration, locale, seed, harness, fixtures, expected results, metrics and stopping rules. An independent process launches each external reference. The published Boa and QuickJS-NG algorithms may be studied to explain differences. Ruvex implements its own algorithms independently. No reference engine supplies runtime code, compilation or fallback execution. Programs under test get equivalent work and host boundaries.

Use seven separate levels. L0 covers representation size, lookup, allocation and collection. L1 covers single operations and fuel. L2 combines calls, loops and lifetimes. L3 exercises JS semantics. L4 measures general-purpose JavaScript, mixed operations and separate holdout cases. L5 measures algorithms, built-ins and long runs. L6 replays representative applications. Never infer JS or frame throughput from lower levels. No literal, identifier, fixture fingerprint or source-shape exceptions for benchmark cases.

## Core optimization policy

Use this order to decide which performance changes to keep. Per-case wins
against Boa, QuickJS-NG and V8 are diagnostic. No minimum win count, win
percentage or sweep of a suite is required. Compare costs against **the
unchanged implementation** under the same workload. A tolerance describes
the cost of a simpler design, never a target slowdown.

| Priority | Decision | Evidence |
| --- | --- | --- |
| P0 | Require correct, safe and bounded execution. | Reject semantic changes, lost exceptions, invalid ownership, unsafe access, quota bypasses and unbounded retention. Preserve failure atomicity and all correctness checks. |
| P1 | Prefer one general implementation of each core operation. | Separate allocation, lifetime and accounting from computation. Prefer borrowed input and direct output, bounded scratch, constant-time indexing and removal of redundant division where exact. Compare maintainable source and machine code as well as memory. |
| P2 | Limit representative workload regressions to **5%** each for elapsed time and CPU cycles. | Measure both separately on the complete, predeclared mix. Use paired process totals with fixed repetitions. Neither metric offsets the other. |
| P3 | Limit each critical operator to **10%** regression and preserve its existing advantage over the declared reference. | Declare critical operators and the reference before measuring. For integer arithmetic use multiply, truncating divide and remainder versus QuickJS-NG. Test the whole operator across widths and signs. |
| P4 | Allow up to **15%** regression for an ordinary operator or individual workload case. | Report all slower cases. Reproduce larger changes, inspect absolute time, frequency and related cases. Review shared causes before accepting a material loss. A single outlier does not justify a new branch. |
| P5 | Record and monitor rare and extreme inputs separately. | Include high retention, cold allocation, large and sparse inputs, near-limit behavior, tails and maximum memory. Never reclassify a regression after seeing results. An unbounded or incorrect path always fails P0. |
| P6 | Keep micro-specialization off by default. | Exhaust shared algorithm and storage changes first. Require independent reproduction on several inputs, a meaningful operator or real-workload benefit, safe fallback and acceptable code and memory cost. Isolated nanosecond wins are insufficient. |

### Applying the tolerances

Freeze the previous code, comparison builds, workload weights, operator
groups, retention policy, seeds, repetitions and stop rule in advance. Report
the long-lived control separately from the immediate parent. Compare like
configurations with the same diagnostic switches, result lifetimes and validation.
Never accumulate a series of tolerated losses without checking the frozen control.

For P2 compute the median of candidate / previous ratios over paired runs
for **each** metric. For P3 and P4 take the median of paired ratios per case,
then the median of those ratios across the operator's predeclared cases.
Preserving an existing reference advantage means the operator stays below
1.0 against that reference in the same scope. Show all cases, including
losses and ties. Report subgroups and stress results separately. A missing
metric remains unassessed. Failure, missing data or skipped work cannot
count as a pass. The statistical checks below still apply to performance claims.

Exceeding a tolerance requires investigation and a documented decision.
Reject or revise a change that breaches P2 or P3 on replication. Persistent
P4 exceptions require evidence of their absolute cost, distribution, offsetting
simplification and residual risk. Maintain stricter deadlines or memory caps
where specified. A regression detector can flag a case at 5% before a policy
limit is reached. Keep its output and investigate the signal independently.

## Performance targets

Use Boa for broad comparison, QuickJS-NG for interpreter throughput and
V8 as a long-term reference under default JIT settings. Keep coverage and
stable win counts visible without turning external rankings into pass criteria.

Compare the same engine revision and workload in at least 16 rotating pairs.
Count a stable win only with a median paired time ratio below 1 and at least
12 faster pairs out of 16. Keep raw median wins separate. Report basic,
composite, external, mixed, holdout and application groups independently.
Keep failed or incomplete cases visible. No performance target overrides
correctness, isolation or resource limits.

## Hot path design

Prefer borrowing immutable inputs and transferring owned buffers. Count copies,
retained capacity and allocations separately. Copy when required for isolation,
a shorter lifetime or a measured reduction in retained memory. Bound temporary
storage and preserve fallible allocation and quota checks.

Target constant-time access for common operations. Document fallback complexity
and include sparse, adversarial and mutated inputs in the comparison. Prefer
exact operations without division in hot loops where the generated code and
measurements justify the change. Preserve JavaScript rounding, signed zero,
NaN and exceptions. Check both field layout and peak memory on each target.
A smaller structure alone does not establish a throughput improvement.

## Entry lifecycle

The dispatch `lifecycle` example takes a script and expected numeric result.
The default measures a new task per invocation. Use `--phases` separately to
inspect setup, execution, teardown and heap counters. With `--reuse`, the first
sample includes task creation and the first execution. Timed batches include
restart and execution in the same realm. Final task teardown is outside these
batches. All modes compile once and check every result. Use repeatable inputs,
report the external engine's context policy and separate cold and hot results.

The optional `--reuse-objects` mode uses the same task lifetime as `--reuse`
and requests 256 spare records. Compare both modes on the same executable.
The harness reports retained pool capacity in bytes on stderr after the last
batch. It excludes allocator metadata and live objects. Include this additional
storage when evaluating memory. Logical allocation counts still include every
published object.

## Correctness gates

Use [ECMA-262 edition 17](https://262.ecma-international.org/17.0/) as the published language baseline. Pin a SHA and manifest of the [Test262 suite and interpretation contract](https://github.com/tc39/test262/blob/61dc4de40b466df629a796773055b825e7a9e8fe/INTERPRETING.md). Maintain an explicit edition mapping including mandatory, optional, Annex B, Intl, host-only, proposals, later revisions and unmapped cases. Never treat a skip as a pass. Keep mandatory cases in the denominator while unsupported. Unclassified cases block a complete conformance claim. Record path plus mode, feature metadata, strictness, negative phase, harness and expected type. Follow harness ordering, script/module distinction, raw mode, fresh realm per case, async completion, agent model, buffer detachment and required host hooks. Distinguish parse, early errors, linking, evaluation and unhandled jobs. Classify harness defects and unsupported host obligations separately. Report every regression by ID, including timeouts and invalid results. Full applicable tests plus a clause-level gap review are necessary for final conformance. A passing test suite alone is insufficient.

Each operation must have an independent observable oracle. Include signed zeros, NaN, infinities, symbols, invalid encodings, shape transitions, aliases, side effects, abrupt completion, pending jobs, error type and source site. Compare bit patterns where required and define any permitted implementation variation in advance. Compare candidate ordinary and optimized paths after each budget cut, including injected throws and GC. Never assume another implementation is correct by majority. Isolate unsupported language cases and environmental failures without counting them as wins.

## Performance decisions

Before measurement validate outputs on all engines and revalidate throughout. A missing result, mismatch or timeout cannot earn a win and blocks full acceptance. Separate parse/compile, first call, warm updates, host crossing, collection and process startup. Baseline is ordinary Release. Profiling counters and tuned builds get their own reports. For each case fix warmup and sample count, run at least 16 paired trials, rotate engine order and reverse every other trial. Use a new process per engine and trial for version rankings. Run serialized, each batch under five minutes including warmup and shutdown. Archive external compiler overlap and replace the full affected pair under a predeclared interference policy. Never drop samples based on latency. A timeout is reported. Start a new bounded batch for remaining work.

For each case compute the median cost within each trial and the median of the paired candidate/reference ratios. Smaller is better. Report each engine's median across trials, strict wins based on those medians, ties, losses, totals, median of per-case ratios, sample counts and confidence intervals with paired resampling. Regression criterion is ratio above 1.05 and at least 12 of 16 trials slower, or the same 75% fraction in a larger predeclared sample. Use a predeclared 95% percentile interval (10,000 bootstrap resamples with a recorded seed over whole trial pairs, retaining within-trial correlations). Strict observed win counts use the engine medians. Report a verified win only with a strict observed win, paired median below one and paired upper confidence limit below one. Uncertainty cannot count toward final verified wins. Schedule one mandatory 16-pair reverse replication and at most one predeclared additional 32-pair batch for inconclusive cases. Preserve and report every batch and the pooled result, with no further optional retesting on that revision. A final verified win also requires a strict observed win on the independent replication. Treat intervals as pointwise and report multiplicity-adjusted inference separately for suite-wide claims. Investigate any stable regression. No reweighting after seeing results. Repeated optimization against a holdout makes it a development suite. Preserve those results and arrange an untouched holdout before the next acceptance claim.

For end-to-end measurements freeze the input order, warmup length and measurement window. Report outputs, median, 95th and 99th percentile, worst time, missed deadlines, allocation rate, peak memory, steady live bytes and collection pauses. Use nearest-rank percentiles and resample whole paired processes to preserve correlations. Measure task creation, execution and release independently. Report context lifetime and isolation for every participant.

## Foundation sequence policy

- Use Sequence implementations for all dynamic vectors in Foundation runtime,
  types and operators. Only the StdVec backend may name the standard vector
  or perform a raw ownership handoff. Independent controls and test fixtures
  may use the standard type. Preserve borrowed slices and fixed arrays.
- Accept the smallest useful capability. Prefer static dispatch. Keep budgets,
  growth, reuse and fallible ownership transfer in Runtime. Reserve before
  publishing state. Do not expose mutable access to an unbounded vector.
- Select storage by measured lifetime, size distribution, access pattern,
  live owner count and retained bytes. Extend the relevant general container
  when a capability is missing. Keep controls, holdouts and regressions visible.
- Run the [sequence checks](../foundation-core/docs/SEQUENCES.md) for changes to
  storage owners, interfaces and consumer paths. Do not add VM dependencies.
