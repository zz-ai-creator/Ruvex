# Evaluation protocol

## Reproducibility

Freeze before running. Identify source and dirty inputs by content, toolchain, flags, lockfile, artifact SHA-256, target, allocator, machine and OS class, engine versions, configuration, locale, seed, harness, fixtures, expected results, metrics and stopping rules. An independent process launches each external reference. The published Boa and QuickJS-NG algorithms may be studied to explain differences. Ruvex implements its own algorithms independently. No reference engine supplies runtime code, compilation or fallback execution. Programs under test get equivalent work and host boundaries.

Use seven separate levels. L0 covers representation size, lookup, allocation and collection. L1 covers single operations and fuel. L2 combines calls, loops and lifetimes. L3 exercises JS semantics. L4 measures general-purpose JavaScript, mixed operations and separate holdout cases. L5 measures algorithms, built-ins and long runs. L6 replays representative applications. Never infer JS or frame throughput from lower levels. No literal, identifier, fixture fingerprint or source-shape exceptions for benchmark cases.

## Performance targets

1. **Boa** is the first per-case target. Aim to beat it on every workload.
   Rank slower cases by time ratio and absolute time spent. A faster aggregate
   never offsets a slower case.
2. **QuickJS-NG** is the next target across every group. Track the share at
   parity or faster, the median time ratio and the remaining gaps. The interim
   target is at least 80% faster cases and a median ratio at most 1.0.
3. **V8** is the long-term reference. Publish the gap under default JIT
   settings. Outperforming V8 on every workload is optional.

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
