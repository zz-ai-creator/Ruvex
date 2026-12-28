# Receiver access and bound names

[Previous slot measurements](SLOT_ACCESS.md) · [Measurement options](MEASUREMENTS.md#separating-traversal-costs)

The most consistent improvement was in full Packed value replay.
Repeated edits also improved, with no increase in persistent receiver
storage. Small single scans still took about twice the QuickJS-NG time.
Retain the direct path for one traversal. Measure binding separately for
reused immutable sets.

## Ownership and lifetime

A live arena slot holds the full identity and its receiver together.
[Scan::fields](../types/object/src/flexible.rs) reuses that checked
receiver for lookup and enumeration. A caller can keep the two-reference
scan while switching between visiting slots and searching for a particular
name. The view borrows the store, so a receiver cannot move or be retired
under it. A subsequent acquisition still checks owner, generation and
position. No address is encoded in a persistent identity.

Choose the access path for the data lifetime.

- For arbitrary input order, use `scan(id)` and keep the receiver only as
  long as needed. `fields(id)` delegates to that same checked path. A
  field lookup still checks visibility, including private changes.
- For all live rows in arena order, `scans()` yields the current identity
  and scan together. This has different ordering and vacancy costs.
- A single traversal reads the full key identity from the descriptor or
  private entry. Resolve it against its registry before using its payload.
  A long-lived descriptor cannot contain an unchecked payload pointer
  because an atom can be retired independently of the receiver.
- For repeated traversals, `bind_atoms` places each resolved name reference
  beside its cell reference in a contiguous batch. `token_fields` instead
  pairs a copyable payload with the encoded cell. The batch borrows the
  roots for any escaped numbers. [BatchRow::try_for_each_ref](../types/object/src/flexible.rs)
  projects directly from these pairs, keeping the full scalar decode
  optional. Both visitors share traversal and early exit semantics.
  Binding requires linear time and extra memory. It validates the requested
  set before visiting, including duplicate IDs, and can fail on a stale
  atom or a quota violation.

On writes with no private suffix, the receiver already holds the
width of its shared prefix. A hole removes a visible key without
removing the slot. The general setter uses that span instead of
rereading the shape. With a private suffix, it probes the suffix first
and consults the descriptor width only for a prefix fallback. This
also handles fully hidden prefixes and reused cells.

The [packed decoder](../types/value/src/lib.rs) keeps the numeric and
singleton checks inline and moves the exceptional NaN payload lookup to
a cold function. Non-numeric handles still need a valid identity. A
four-entry singleton lookup was rejected after shuffled primitive and
mixed data regressed. No NaN is canonicalized to avoid the lookup.
The tests round-trip numbers with all 65,536 high words at seven payload
boundaries and compare projections with complete values.

The receiver header, stored name width, cell width and Runtime snapshot
are unchanged. An experimental simultaneous sweep of the identity list
and arena increased work on small objects. Moving order metadata ahead of
inline cells also gave inconsistent results. Neither change is included.
There is no dispatch by benchmark width, receiver count or script.

## Measurement method

Windows x86-64, Rust 1.95.0 release with `diagnostic-general`, Balanced,
four inline cells and four shared continuations. The frozen baseline
already supports direct scans. QuickJS-NG 0.18.0 used MSVC /O2. Both
programs walk ordinary properties without bytecode or call-site inline
caches. Rust validates the live name. The C adapter reads its stored
atom ID. Both check numeric values and fold the same keys and bits.
Preceding correctness reads may warm data. Processes run serially on one
logical CPU under shared background load. Seeds advance by 137132 per pair
of launches with opposite process order. The primary, reverse, alternate
distribution and 32-pass series start at 8824061, 6317099, 3065959 and
1483357 respectively.

Each result is a median of within-process sums. The primary series has
16 launches per configuration, the reversed and alternate sets have 10.
There are 17 widths up to 4096 and two key strides (1 and 7919). Small
sums the eight combinations at widths 1–4 with 128 rows each. All
receivers in the primary series are checked in the requested order.
The alternate uses 2,048 receivers and overlapping 17-key edit streams
rather than the same 512 edits. This also changes key reuse and the
working set. Treat it as a sensitivity check. It cannot isolate one cause.

## Direct access

One sums the width-one timings for both strides. Scan covers all widths.
The six phases are build, first and second edit, later edits, scan and
lookup. CPU time and cycles cover whole processes, including setup and
checks. CPU time has coarse resolution. WS and commit are process peaks.
Store bytes are the mean retained estimate per receiver after editing
across cases. They exclude registries and receiver lists. The C estimate
counts the property and hash buffers without object headers.

| Layout | Version | One µs | Small µs | Scan µs | Six phases ms | M cycles | CPU ms | Store B | WS MiB | Commit MiB |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Wide | Frozen | 1.30 | 8.20 | 1101.65 | 69.69 | 216.47 | 93.75 | 14328.18 | 8.62 | 6.25 |
| Wide | Current | 1.40 | 8.30 | 1114.40 | 67.98 | 215.88 | 93.75 | 14328.18 | 8.62 | 6.25 |
| Packed | Frozen | 1.60 | 8.90 | 1148.80 | 68.11 | 214.89 | 93.75 | 9853.82 | 7.71 | 5.47 |
| Packed | Current | 1.50 | 8.80 | 1167.95 | 67.26 | 212.84 | 93.75 | 9853.82 | 7.71 | 5.47 |
| Mixed | Frozen | 1.50 | 8.85 | 1203.05 | 68.42 | 216.39 | 93.75 | 9853.82 | 7.71 | 5.47 |
| Mixed | Current | 1.50 | 8.40 | 1185.60 | 67.72 | 213.35 | 93.75 | 9853.82 | 7.71 | 5.47 |
| NG | 0.18.0 | 0.60 | 4.00 | 791.00 | 90.11 | 255.03 | 109.38 | 18055.06 | 12.18 | 10.02 |

Paired current/frozen scan ratios with 95% bootstrap intervals.
Each resample retains both orders of a seed (1,600 resamples). These
intervals describe launch variation and do not account for binary layout.

| Layout | Primary small | Reversed small | Alternate small | Primary all |
| --- | --- | --- | --- | --- |
| Wide | 1.006 [0.989, 1.044] | 0.964 [0.927, 1.001] | 0.997 [0.966, 1.059] | 1.024 [0.993, 1.040] |
| Packed | 0.971 [0.908, 1.011] | 0.988 [0.944, 1.005] | 1.000 [0.930, 1.059] | 0.990 [0.983, 1.032] |
| Mixed | 0.933 [0.917, 0.953] | 0.983 [0.952, 1.116] | 0.959 [0.949, 0.990] | 1.015 [0.974, 1.030] |

The primary small sums were 2.08–2.19 times the C reference by
paired median. Width one alone remained slower even in the alternate
distribution, at 23.00–23.90 µs versus 11.10 µs. The alternate small
sums as a whole were faster at 123.90–129.10 µs versus 153.80 µs. A
change in receiver count and key reuse can change the ranking.

Small Mixed and Packed improved in the primary and reverse runs. Wide
was slightly slower in the primary run. For all widths combined,
single-pass Mixed and Wide were slightly slower by paired median.
A ratio of medians can have a different direction from the median
of ratios. The numeric visitor already projects numbers directly,
so these changes cannot be credited to full decoding alone.

### Continuous edits

The secondary test isolates an implementation choice. Relative to the
frozen version, moving only the conflicting NaN lookup out of line and
adding the views increased later edit time for Packed and Mixed. The
numeric scan does not use the full decoder, so a change there cannot
establish that decoding caused the regression. A separate eight-launch
comparison tested encoding into fresh cells and using the receiver
span. The latter avoids a metadata dependency and also keeps the
existing root replacement logic.

The entries below are paired ratios to the corresponding frozen build
within each series. The screening columns came from a separate run
with concurrent compilation. Only the last columns are confirmation.

| Layout | Views and decoder | Fresh cells | Receiver span | Final primary | Final reversed |
| --- | --- | --- | --- | --- | --- |
| Wide | 1.004 | 1.013 | 0.985 | 0.981 | 0.986 |
| Packed | 1.062 | 1.018 | 0.989 | 0.986 | 0.987 |
| Mixed | 1.050 | 0.988 | 0.978 | 0.982 | 0.981 |

### What the access path costs

Small object sums in µs. Each arrow compares paths within one series.
The physical walk is useful only when all live receivers are wanted
in arena order. The append-only atom registry requires stable names
and cannot replace a registry supporting deletion.

| Layout | IDs → arena order | Numeric → full scalar | Recyclable → append-only names | Alternate frozen → current |
| --- | --- | --- | --- | --- |
| Wide | 8.05 → 7.50 | 8.10 → 8.05 | 8.30 → 7.55 | 123.30 → 126.85 |
| Packed | 8.55 → 7.95 | 8.55 → 8.60 | 8.80 → 7.50 | 125.65 → 129.10 |
| Mixed | 8.15 → 7.85 | 8.40 → 8.45 | 8.40 → 7.80 | 129.35 → 123.90 |

The principal gain on the six-phase primary mix came from the
repeated edits. The paired median for that phase improved 1.4–1.9%.
Whole-process CPU time remained unchanged at the available resolution.
Relative to the frozen build, persistent storage stayed flat. The
primary probe added 2,048 bytes of linked code and the two production
files grew by 21 counted lines with no additional control keywords.

## Reuse over 32 traversals

Ordinary traversal reacquires each receiver. These results use 10
launches per arm and the same scan and process units as above.

| Layout | Version | One µs | Small µs | Scan µs | Six phases ms | M cycles | CPU ms | Store B | WS MiB | Commit MiB |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Wide | Frozen | 31.10 | 222.95 | 33860.80 | 101.22 | 293.05 | 125.00 | 14328.18 | 8.62 | 6.28 |
| Wide | Current | 31.10 | 223.50 | 34201.80 | 100.95 | 290.40 | 125.00 | 14328.18 | 8.63 | 6.27 |
| Packed | Frozen | 37.30 | 228.65 | 34053.70 | 100.50 | 292.02 | 125.00 | 9853.82 | 7.72 | 5.49 |
| Packed | Current | 35.50 | 225.20 | 35496.15 | 101.81 | 295.30 | 125.00 | 9853.82 | 7.72 | 5.50 |
| Mixed | Frozen | 37.85 | 235.15 | 35615.10 | 102.51 | 297.38 | 125.00 | 9853.82 | 7.71 | 5.50 |
| Mixed | Current | 34.85 | 230.30 | 35059.85 | 100.80 | 290.89 | 125.00 | 9853.82 | 7.72 | 5.50 |
| NG | 0.18.0 | 13.60 | 106.00 | 24083.25 | 112.26 | 306.12 | 132.81 | 18055.06 | 12.19 | 10.04 |

Paired ratios of all-width scan times to each matching frozen mode.
Direct traversal was also sampled inside the binding series. Differences
between the two direct columns indicate run sensitivity.

| Layout | Direct | Direct in binding series | Borrowed names | Copied tokens |
| --- | --- | --- | --- | --- |
| Wide | 1.025 | 1.029 | 0.992 | 0.992 |
| Packed | 1.030 | 1.005 | 0.989 | 1.006 |
| Mixed | 1.005 | 1.015 | 1.003 | 1.001 |

The unbound 32-pass scans still regressed in the all-width paired
comparison. In contrast, borrowing names or copying tokens left
all-width time within about 1.1% of the corresponding bound baseline.
The following separate series times binding, 32 traversals and release
together. Both versions support binding. Only the current visitor can
request a numeric projection directly from each bound pair. The
difference between direct and bound times includes the pre-existing
benefit of binding and cannot be credited to the new visitor. Peak
temporary bytes come from a separate capacity run.

| Layout | Names | Old small µs | New small µs | Old scan µs | New scan µs | New total ms | M cycles | CPU ms | WS MiB | Extra B |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Wide | Direct | 220.85 | 220.75 | 32809.80 | 33504.30 | 99.74 | 285.13 | 125.00 | 8.62 | 0 |
| Wide | Borrowed | 139.35 | 133.40 | 23778.80 | 23572.85 | 89.99 | 262.77 | 125.00 | 10.66 | 2097152 |
| Wide | Copied | 151.90 | 158.20 | 25798.40 | 25652.35 | 92.90 | 267.72 | 109.38 | 11.64 | 3145728 |
| Packed | Direct | 231.15 | 226.85 | 33633.55 | 33979.80 | 99.23 | 283.64 | 125.00 | 7.72 | 0 |
| Packed | Borrowed | 136.95 | 134.80 | 23897.95 | 23642.85 | 89.04 | 261.18 | 109.38 | 9.59 | 2097152 |
| Packed | Copied | 133.60 | 130.50 | 23090.30 | 23159.85 | 88.18 | 258.07 | 109.38 | 9.59 | 2097152 |
| Mixed | Direct | 229.70 | 223.90 | 33596.00 | 34088.60 | 99.41 | 285.71 | 125.00 | 7.72 | 0 |
| Mixed | Borrowed | 155.00 | 153.65 | 23744.50 | 23713.80 | 88.91 | 259.96 | 117.19 | 9.59 | 2097152 |
| Mixed | Copied | 129.55 | 128.30 | 23173.05 | 23205.75 | 88.64 | 258.62 | 109.38 | 9.59 | 2097152 |
| Ref | NG | — | 103.05 | — | 23748.05 | 111.70 | 304.78 | 125.00 | 12.18 | — |

Mixed, 32 passes total, six launches per arm. Each group constructs
a fresh binding. Total scan time includes all groups. The sampled
crossover for all widths is between eight and sixteen passes. It is
workload dependent. No fixed policy or automatic threshold is installed.

| Passes per binding | Small µs | Scan µs |
| --- | --- | --- |
| NG | 105.50 | 23862.45 |
| Direct | 226.70 | 33806.40 |
| 1 atoms | 1017.30 | 145039.20 |
| 1 tokens | 1023.80 | 152535.60 |
| 2 atoms | 562.00 | 84445.95 |
| 2 tokens | 559.80 | 88233.40 |
| 4 atoms | 336.40 | 50228.80 |
| 4 tokens | 328.90 | 50823.50 |
| 8 atoms | 222.10 | 35072.85 |
| 8 tokens | 216.55 | 36111.60 |
| 16 atoms | 164.30 | 27475.10 |
| 16 tokens | 162.30 | 27322.30 |
| 32 atoms | 153.00 | 23547.50 |
| 32 tokens | 143.20 | 23178.80 |

## Independent Rust controls

The C adapter only visits numeric fields. These Rust probes test a
different contract. They use 2,048 shuffled receivers with zero to seven
fields, including private replacements, numbers, booleans, null and
undefined. Times below are ns per receiver over 256 passes after eight
warmups. Acquisition is separate from replay. Each replay column
shows the median of 16 launches. The second run repeats that protocol.

| Layout | Full frozen | Full current | Full frozen repeat | Full current repeat | Projected frozen | Projected current |
| --- | --- | --- | --- | --- | --- | --- |
| Wide | 14.00 | 13.72 | 14.10 | 13.85 | 9.79 | 9.76 |
| Packed | 16.22 | 13.50 | 16.46 | 13.69 | 10.94 | 10.77 |
| Mixed | 12.99 | 12.91 | 13.14 | 12.99 | 10.40 | 10.41 |

Point lookups use the same receiver distribution with both hits and
misses. Each cell below shows setup and one replay in ns per receiver.
The view array uses 8 B per ID, 16 B per scan or 96 B per resolved
fields view on this build. A held fields view pays for the lookup
metadata up front.

| Layout | Frozen ID | Current ID | Current scan | Frozen fields | Current fields |
| --- | --- | --- | --- | --- | --- |
| Wide | 0.11 + 7.32 | 0.11 + 7.38 | 0.99 + 6.40 | 4.69 + 3.81 | 4.72 + 3.78 |
| Packed | 0.11 + 6.21 | 0.11 + 6.40 | 1.13 + 5.53 | 4.49 + 3.05 | 4.54 + 3.07 |
| Mixed | 0.11 + 6.23 | 0.11 + 6.23 | 1.12 + 5.48 | 4.49 + 2.95 | 4.44 + 3.01 |

A scan reduces the cost of a subsequent point read by roughly
12–14% here compared with resolving the ID again. It doubles view
storage and has a setup cost. For a single read, acquiring a view
solely to do that lookup showed no reliable advantage.

## Remaining regressions

Of 102 primary scan comparisons, 38 had a lower paired median than
the frozen version. None beat the C reference. The first width in the
process is eight, so the first width-eight result is sensitive to
startup. The following screen covers all six phases and their sum.
It retains cases more than 5% slower in both forward and reverse runs.
These are investigation candidates, without multiple-comparison
correction. Microseconds are primary medians. Ratios use paired times.

| Layout | Width | Stride | Phase | Old µs | New µs | NG µs | Paired | Reversed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| mixed | 257 | 1 | read | 146.40 | 160.70 | 164.80 | 1.097 | 1.096 |
| mixed | 512 | 1 | read | 75.40 | 81.10 | 95.30 | 1.096 | 1.094 |
| mixed | 64 | 7919 | read | 172.50 | 190.45 | 150.45 | 1.080 | 1.078 |
| mixed | 3001 | 1 | read | 41.40 | 44.10 | 81.15 | 1.069 | 1.074 |
| mixed | 13 | 7919 | read | 178.15 | 186.40 | 142.35 | 1.058 | 1.085 |
| packed | 33 | 1 | build | 66.05 | 72.75 | 148.30 | 1.057 | 1.067 |
| wide | 512 | 7919 | read | 86.80 | 96.85 | 100.35 | 1.111 | 1.050 |

Four additional workloads separate lookup order from edit order.
Times cover all reads over 34 cases in ms. The same C and Rust
binaries handled eight launches per arm with separate query keys,
per-receiver streams, scattered keys and 25% misses. The last two
use different strides. These 224 processes ran alongside a build.
All 7,616 rows across the four workloads matched the corresponding reference digest.

| Workload | Layout | Frozen ms | Current ms | NG ms | Paired |
| --- | --- | --- | --- | --- | --- |
| independent-read | Wide | 5.64 | 5.52 | 5.27 | 0.992 |
| independent-read | Packed | 5.78 | 5.28 | 5.27 | 0.926 |
| independent-read | Mixed | 5.34 | 5.56 | 5.27 | 1.041 |
| varied-read | Wide | 7.15 | 7.19 | 8.47 | 1.007 |
| varied-read | Packed | 7.32 | 7.06 | 8.47 | 0.967 |
| varied-read | Mixed | 7.34 | 7.23 | 8.47 | 0.984 |
| scatter-read | Wide | 10.61 | 10.64 | 8.54 | 1.008 |
| scatter-read | Packed | 10.68 | 10.54 | 8.54 | 0.986 |
| scatter-read | Mixed | 10.52 | 10.72 | 8.54 | 1.019 |
| scatter-miss | Wide | 11.62 | 11.98 | 9.12 | 1.029 |
| scatter-miss | Packed | 11.53 | 11.53 | 9.12 | 0.999 |
| scatter-miss | Mixed | 11.19 | 11.74 | 9.12 | 1.037 |

Mixed read time increased in three of four distributions. Packed
improved on independent and varied reads. Scattered queries remained
slower than the C adapter in every layout, including the miss test.
These results do not justify specializing on a particular key stride.
The full column read control uses 4,096 values, four warmups and
193 traversals per launch. All values are checked before replay.
Each timed traversal contributes to a rolling digest. Inputs include
random singleton values, references, and conflicting NaN payloads in
the mixed distribution. Units are ns per element across 12 launches.

| Layout | Values | Frozen | Current |
| --- | --- | --- | --- |
| Wide | numbers | 0.692 | 0.687 |
| Wide | primitive | 6.049 | 6.129 |
| Wide | reference | 6.553 | 6.712 |
| Wide | mixed | 7.266 | 7.365 |
| Packed | numbers | 0.685 | 0.691 |
| Packed | primitive | 1.187 | 1.204 |
| Packed | reference | 7.737 | 7.419 |
| Packed | mixed | 3.867 | 3.835 |

Packed replay fell from 16.22 to 13.50 ns per receiver and from
16.46 to 13.69 ns on the repeat. The mixed column test changed
by less than 1%. The receiver result does not imply a uniform
improvement in the cost of decoding individual values.

## Source and image size

Counts omit blank lines and standalone comment lines, and stop at
the local test module. Keywords count occurrences of if, for, while,
loop, match and switch. This is a source proxy, not cyclomatic
complexity. The C digest is only an adapter and excludes the engine.

| Version | Scope | Lines | Keywords |
| --- | --- | --- | --- |
| old | types/value/src/lib.rs | 166 | 14 |
| old | types/object/src/flexible.rs | 1043 | 90 |
| old | benchmarks/types/flexible.rs | 215 | 23 |
| now | types/value/src/lib.rs | 173 | 14 |
| now | types/object/src/flexible.rs | 1057 | 90 |
| now | benchmarks/types/flexible.rs | 217 | 23 |
| ng | digest | 14 | 3 |

PE code size includes all linked code in each single-pass probe. The C
probe links an engine. Neither size isolates a single function.

| Probe | Code B | Image B |
| --- | --- | --- |
| base-balanced | 345088 | 425984 |
| final-balanced | 347136 | 428032 |
| single-ng | 774144 | 968704 |

The eight primary object matrices comprised 32,588 case rows in 1,012
processes. All corresponding digests agreed. These are component
measurements. They do not establish whole-engine performance or
ECMAScript conformance.

The final sources passed 234 debug and 176 release tests across the
targeted packages, both probe configurations, 35 tooling tests, 1,248
ordered cases and 4,434 differential cases. The Runtime snapshot matched
all 64 files. The WebAssembly check was compile-only.
