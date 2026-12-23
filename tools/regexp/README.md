# Regular expression comparison

[Recorded comparison by case and build](BASELINE.md)

This independent Cargo workspace keeps the comparison engines out of the runtime.
Run from the repository root with a release build and a shared target directory.

```sh
cargo build --release --locked --manifest-path tools/regexp/Cargo.toml --target-dir target
target/release/ruvex-regexp-compare > target/regexp.csv
```

Use the platform executable suffix where required. To compare two revisions, save
the first executable before rebuilding with the same harness, profile and toolchain.
Run the following command with Python 3.10 or newer.

```sh
python tools/regexp/compare.py target/before target/release/ruvex-regexp-compare > target/paired.csv
```

The driver alternates launch order across 16 pairs. Each binary rotates engine order,
discards one warmup round, then records 18 rounds per case. Each round measures
pattern compilation, the first search with that compiled pattern, then 32 searches
with reused scratch where supported. The summary on stderr reports median warm
nanoseconds per search across rounds, then across process launches. Wins count
pairs with lower Ruvex time after the change. Reference columns use the second
revision's harness. Raw CSV includes compilation and first-search times.

The `groups-*` cases return and check the whole match and both subgroup spans.
ASCII inputs keep byte and UTF-16 offsets identical. The fixtures exercise late
starts, empty captures, unmatched groups and the last capture of a repeated
group. The repeated fixtures cover a literal run, a character class with
a disjoint suffix, and failed runs followed by a successful restart.
Ruvex reuses its group vector and scratch. The other two libraries use
their standard match objects. These timings include API allocation costs.
The `captures` case checks only the full span and serves as a separate search
control. Global iteration, replacement and copying matched text are excluded.
Ruvex and regress use Unicode mode on UTF-16 input. Rust regex
uses pre-encoded UTF-8 and byte offsets. UTF-16 conversion is timed separately
and excluded from searches. Only valid Unicode inputs are used. Backreferences,
lookahead and lookbehind are excluded from the Rust regex comparison. Most inputs have
long homogeneous regions. These results do not predict general JavaScript speed.

## Alternation workloads

- `short-alternatives` matches at offset zero in a four-character input. It
  includes per-search setup even when there is no useful scanning to do.
- `short-miss` and `short-late` use the same pattern on short inputs with no
  match and a match after an initial run of unrelated characters.
- `shared-prefix` skips a long region without any candidate first character,
  then resolves alternatives sharing a prefix in their original order.
- `near-misses` repeatedly matches the first six characters of a branch before
  failing on the seventh. The last alternative succeeds at the end.
- `branches` repeatedly encounters the first two characters of an alternative
  across adjacent repetitions, with a required digit suffix on the final match.

Compare revisions with the same workload definitions. Report short inputs and
long scans separately since their setup costs differ substantially.

## Assertion workloads

The assertion cases use two engines and Unicode mode. The long positive
lookahead and lookbehind cases have a single candidate near the end.
The retry case contains hundreds of partial matches before the final
success. The supplementary character case reports UTF-16 indices.

## Independent holdout

Run the 16 fixed holdout cases separately from the 24 development cases.
One binary measures a snapshot. Two binaries alternate before and after
launches using the same inputs. In single-binary mode the first column and
paired wins are unavailable.

```sh
python tools/regexp/compare.py --holdout target/release/ruvex-regexp-compare > target/holdout.csv
python tools/regexp/compare.py --holdout target/before target/release/ruvex-regexp-compare > target/holdout-pairs.csv
```

The holdout uses common syntax, UTF-16 positions computed from fixture
boundaries and independently checked UTF-8 offsets. It covers structured
records, text with mixed scripts, paths, partial matches and invalid inputs.
Do not pool the two suites. A holdout that guides tuning becomes a development
set and needs an independent replacement for future generalization claims.
