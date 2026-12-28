# Signed BigInt storage and arithmetic

This standalone experiment compares three independently built integer paths against the
native BigInt operations of QuickJS-NG 0.18.0. It does not change the default kernel or
the VM. It covers addition, subtraction, multiplication, truncating quotient and
remainder, negation, AND, OR, XOR, complement and signed shifts. It does not cover
powers, parsing JavaScript, coercion, GC or bytecode execution.

| Build | Native representation | Cargo features |
| --- | --- | --- |
| A | Existing sign and u32 magnitude | `baseline,diagnostic-general` |
| B | Minimal little-endian u32 two's complement | `diagnostic-general` with `--no-default-features` |
| C | Minimal little-endian u64 two's complement (default) | `diagnostic-general` |

C is the primary implementation for this experiment. B remains a control
built from the same kernels. See the [current comparison](WORD-OPERATIONS.md),
[previous comparison](RESULTS.md) and
[core optimization policy](../../../docs/evaluation.md#core-optimization-policy).
The baseline feature selects the original library only in the driver. Both candidates
use [shared typed blocks](../../runtime/memory/src/lib.rs) in safe Rust with `no_std` and `alloc`. Each builds the same source
with a different native word type. All three result objects occupy 32 bytes on x64.
Input and result limits always count **32-bit magnitude words**, including on C.

## Boundaries

* [Storage](../../runtime/memory/src/owned.rs) owns inline words, boxed slices, bounded idle bins and
  temporary division space. Only a released block enters a bin. A result may outlive
  the allocating thread. Each acquisition checks capacity and binds the new callback.
  The default `Blocks` alias retains at most 24, 12, 8 and 3 free blocks of
  32, 64, 128 and 256 bytes, respectively (3,328 payload bytes). A host can
  choose other limits through `BlockCache`, including zero. The optional
  `batch-cache` driver feature selects 64 slots per bin for B or C (30,720
  bytes maximum). Slot metadata and independently live results are separate.
  The optional [adaptive-cache driver](../../docs/REUSE.md) uses a 32 KiB shared
  idle budget including dynamic metadata. It takes precedence over batch-cache
  for the signed candidates. The baseline keeps its own fixed policy.
  Both candidates inline up to 16 bytes of signed words. A inlines 8 magnitude bytes.
* [Signed operations](src/words.rs) write to caller-owned slices. Sign extension,
  arithmetic right shift and the sign bit of a left shift are explicit. After the
  first nonzero word, negation needs only a complement. Whole-word shifts copy a slice.
* [Products and division](src/magnitude.rs) allocate nothing. Multiplication applies
  signed corrections to the upper part of an unsigned product. B can multiply pairs
  of u32 words on 64-bit hosts. Division borrows positive magnitudes and temporarily
  negates negative inputs. A remainder can occupy its final result buffer. Quotient
  calculation needs temporary storage proportional to the divisor width.
* [Value operations](src/lib.rs) enforce budgets, choose widths and normalize results.
  Sign extension does not consume the caller's magnitude budget. Large cancellations
  move back inline. Output sign and magnitude conversion is outside the timed loop,
  except for the low-magnitude checksum shared by all probes.
* [Contracts](tests/contracts.rs) cover width, sign, budget and ownership boundaries.
  The [driver](../../benchmarks/types/complement/src/main.rs) is a separate executable with a host-side thread-local
  cache. No speculative type feedback or workload-specific operation is used.

## Reproduction

Use an offline Cargo environment with independent target directories per build. Build
from this directory with `cargo build --release --locked --offline -p complement --features FEATURES`
using each row above. Add `--no-default-features` for B. Keep the three resulting `complement` executables separately.
For semantic checks run `cargo test --locked --offline` with and without `--no-default-features`,
then repeat with the general diagnostic feature and in release mode.

Build [the C reference](../../benchmarks/reference/integers.c) against the QuickJS-NG 0.18.0
sources with `MEASURE_SHIFT_COUNT` defined. The driver includes `quickjs.c` directly.
Link `dtoa.c`, `libregexp.c` and `libunicode.c`. The measured build used MSVC x64
`/O2 /DNDEBUG /MD /std:c11 /experimental:c11atomics /DWIN32_LEAN_AND_MEAN` and
`/OPT:REF /OPT:ICF`. The Rust builds used rustc 1.95.0 and the standard release profile.

[signed_compare.py](../../tools/signed_compare.py) takes four executable paths in table order, with NG last.
It validates every output against Python integer arithmetic and writes CSV to stdout.
For timing, pin the parent to one logical CPU with inherited affinity. Each command
runs serially with a 235-second limit. Use `--control LABEL EXE` once per
additional Rust driver. Labels must be unique. Keep the signed-count C
driver last among positional arguments. For the separate smaller-numerator
matrix the quotient is zero and the remainder has the dividend's sign.
Example arguments follow.

```text
python -B ../../tools/signed_compare.py A B C NG --check --seed 194735
python -B ../../tools/signed_compare.py A B C NG --rounds 24 --scale 3 --seed 74461
python -B ../../tools/signed_compare.py A B C NG --control previous-u64 OLD_C --control previous-u32 OLD_B --rounds 16 --scale 3 --seed 391889
python -B ../../tools/signed_compare.py A B C NG --control batch BATCH_C --rounds 16 --scale 2 --live 64 --seed 74461
python -B ../../tools/signed_compare.py A B C NG --control previous-u64 OLD_C --smaller-numerators --rounds 16 --scale 1 --seed 528199
python -B ../../tools/signed_compare.py A B C NG --word-boundaries --rounds 16 --scale 1 --seed 517331
python -B ../../tools/signed_compare.py A B C NG --rounds 10 --scale 2 --live 8
python -B ../../tools/signed_compare.py A B C NG --rounds 10 --scale 2 --live 64
```

The [initial comparison](MEASUREMENTS.md) distinguishes equal-weight case ratios from
repetition-weighted process totals and includes a cache capacity control.
