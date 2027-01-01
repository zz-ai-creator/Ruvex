# Optional ICU4X locale services

Enable `intl-bundled` on `ruvex-icu4x` to include ICU4X 2.4.1 locale data.
Call `task.enable_intl(&ruvex_icu4x::Icu4x)` after configuring resources
and before the first resume. See the [executable example](src/lib.rs).
The default engine and the ordinary conformance host do not bundle ICU data.

`Intl.supportedValuesOf` returns fresh arrays for calendar, collation,
currency, numberingSystem, timeZone and unit. The lists describe identifiers
for negotiation. Formatting coverage varies by locale and option.

The adapter supports locale canonicalization, likely subtags, text direction
and locale preferences. The experimental Collator and NumberFormat
constructors provide prefix-based locale negotiation, supportedLocalesOf and
partial resolvedOptions metadata. Collator.compare uses ICU4X directly on UTF-16 input. Search tailoring
is partial. NumberFormat.format supports decimal, percent, unit and
currency styles. Currency names are not yet supported. Unit inflection uses
cardinal plural rules and CLDR patterns with a fallback for compound units.
Not all grammatical cases or locale-specific spacing rules are covered.

With the provider enabled, `String.prototype.localeCompare` shares the
Collator option resolver and UTF-16 comparator. It converts both operands
before reading locales and options. Locale case conversion validates the
entire locale list and uses its first tag for Turkish, Azerbaijani and
Lithuanian special casing. Other tags use default Unicode casing.
Array and typed array locale formatting forwards both arguments to each
non-nullish element. Tasks without an enabled provider retain core behavior.

Calling `Intl.NumberFormat` with a receiver that inherits from its intrinsic
prototype installs a hidden formatter under a non-enumerable symbol.
The `format` getter and `resolvedOptions()` accept these wrappers.
Part and range methods require an initialized formatter directly.
CLDR decimal digit tables are selected independently of locale symbol fallback.

PluralRules supports cardinal and ordinal selection, selectRange,
supportedLocalesOf and resolvedOptions. It uses the same precision and
notation rules as NumberFormat. The bundled CLDR 48 supplement fills gaps
in the pinned plural data. Range selection uses ICU4X range data and its
locale fallback, which may differ from full CLDR coverage.

Standard, scientific, engineering and compact notation support fraction
and significant-digit rounding, precision priority, rounding increments,
digit padding, grouping and sign display. Compact notation uses the
experimental compact formatter in the pinned ICU4X decimal dependency.
formatToParts uses field annotations for localized digits and separators.
formatRange and formatRangeToParts use locale range and approximation patterns.
Affix sharing is partial, particularly for bidirectional text and compound units.
Numeric string inputs
are limited to 4096 UTF-16 code units.
Best-fit currently uses lookup. ECMA-402 coverage is partial.

Run from this directory with dependencies available offline:

```sh
cargo test --locked --offline --features intl-bundled
cargo check --locked --offline --no-default-features
cargo build --locked --offline --manifest-path conformance/Cargo.toml
```

The optional conformance host uses the same standard-source input protocol
as the ordinary host. Record its results separately from the default engine.

Run the pinned Intl.Locale and Intl.getCanonicalLocales suites with Python 3.12+
and a corpus directory containing `tests.tar.gz` and `cases.jsonl`:

```sh
python conformance/probe.py /path/to/ruvex-icu4x-conformance /path/to/corpus
```

Use `--services` for Collator and NumberFormat, `--plurals` for PluralRules,
`--dates` for DateTimeFormat, `--lists` for ListFormat, `--durations` for DurationFormat,
`--relative` for RelativeTimeFormat, `--names` for DisplayNames, or
`--segments` for Segmenter. Each suite reports independently.

Segmenter uses Unicode 17 default grapheme, word and sentence boundaries
([UAX #29](https://www.unicode.org/reports/tr29/tr29-47.html)). Indices count
UTF-16 code units. Views retain the original input and iterators keep independent
cursors. A backward `containing()` query may rescan from the start. Lookahead
counts against the work budget. Word classification is heuristic. Locale-specific
dictionary segmentation and sentence abbreviation tailoring remain unsupported.

To regenerate the tables and run the boundary checks, use the
[Unicode 17 UCD archive](https://www.unicode.org/Public/17.0.0/ucd/UCD.zip).
From the repository root, place the archive and its extracted `auxiliary`
directory under `target/ucd` and run

```sh
python extensions/icu4x/generate_breaks.py target/ucd/UCD.zip target/breaks.dat
rustc --edition 2024 extensions/icu4x/conformance/boundaries.rs -o target/check-boundaries
target/check-boundaries target/ucd/auxiliary
```

Compare `target/breaks.dat` byte for byte with `extensions/icu4x/src/breaks.dat`.
The checker uses the checked-in table. These vectors check default boundaries
only. Use the Segmenter suite for JS object semantics and locale negotiation.

DisplayNames supports language, region, script, currency, calendar and date-time
field codes. The bundled adapter looks up localized strings in a read-only
CLDR 48 dictionary. It uses sorted locale and code indexes, five-byte name
records and a shared UTF-8 string pool. Direct matches borrow the name from
the pool. Compound language labels may require a new string. If a localized
label cannot be resolved, the `fallback` option selects the canonical code
or `undefined`. Regional dialect and variant labels depend on available CLDR data.

RelativeTimeFormat supports seconds through years, including quarters.
It uses the bundled CLDR 48 relative terms for exact offsets with
`numeric: "auto"` and the decimal and plural services for numeric output.
Signed zero selects the past or future form when a number is displayed.
`formatToParts()` attaches the singular unit to numeric parts only.

The experimental duration formatter accepts duration records, ISO duration strings
and Temporal durations. It shares its formatting path with
`Temporal.Duration.prototype.toLocaleString`. ListFormat and DurationFormat share CLDR list patterns. Contextual
conjunction changes and locale-specific digital clock patterns remain incomplete. To compare two hosts with identical packets,
use `--durations --compare-core BASELINE`. Add `--locale-required` to run only
the explicit-locale subset after both hosts negotiate those locales. Report that
subset separately from the primary comparison.

For single-host list, duration, display-name or relative-time diagnostics, `--negotiated-locales` checks each
required tag with the selected service's `supportedLocalesOf` and the locale
base name before enabling the tag. This uses the standard source budget and
is separate from both the metadata inventory and default-budget results.

For single-host runs, add `--diagnose-fuel` to replay exhausted cases with up to seven additional
slices. The probe checks the first suspension position and records the replay
under `diagnostic`. Counts always reflect the original one-slice run.
The probe verifies the pinned corpus and emits one JSON record per mode.
It checks every required locale against CLDR main data tags and script aliases inferred from likely subtags in
`src/locales.txt`. This inventory is specific to locale metadata.
It does not establish formatter support or grant other host capabilities.

## Time zone data

The bundled provider resolves case-insensitive IANA names, CLDR aliases and
signed minute offsets through `LocaleProvider::canonical_time_zone`. Its
`time_zone_offset` method uses Unix seconds and returns seconds east of UTC.
Precompiled IANA 2025b data (`tzdb_data` with `tz-rs`) is available without
filesystem access or host time zone settings. Fixed offsets do not observe
daylight saving time. DateTimeFormat preserves the normalized spelling of IANA aliases in
resolvedOptions and uses primary rules for offset computation. UTC is
the default. With this provider, `Temporal.Instant.prototype.toString` also
accepts named time zones and ISO strings with zone annotations. It resolves
the offset at the rounded instant, preserves historical seconds in local
time and rounds the displayed offset to minutes. ZonedDateTime stores named identifiers and resolves local times across
offset changes. Transition queries search explicit TZif entries and evaluate
recurring rules after the last entry. They skip abbreviation-only changes
and exclude the input instant in both directions. The provider uses the
same tzdb table for offset queries and transitions.

For named zones, Duration comparisons and totals apply calendar fields in
local time, then advance by elapsed clock time. Fractional days use the
interval between adjacent local dates, including repeated or skipped
hours. When parsing a string, offsets without seconds can match historical
offsets rounded to minutes. Explicit seconds and property bag offsets
require exact matches. Calendar-unit rounding and differences across
offset changes remain incomplete.

Flexible day periods use CLDR format rules for standalone labels and 12-hour combinations. More complex patterns use ICU field matching.

With the locale provider enabled, Date and Temporal date and time types
share DateTimeFormat option processing and rendering. ZonedDateTime uses
its own time zone and rejects an explicit timeZone option. A non-ISO PlainDate or PlainDateTime must use a
formatter with the same calendar. The optional Temporal provider supplies
the non-ISO date fields independently of the locale data.

The experimental Intl.DateTimeFormat supports locale negotiation,
component and style selection, bound format and formatToParts. It uses
ICU4X field bags for locale-specific ordering. Field matching and inferred
resolved widths are incomplete. formatRange and formatRangeToParts use
ICU interval patterns and distinguish shared, start and end fields. Each
endpoint uses its own offset. For Gregorian and ISO years beyond ICU's date
bounds, a 400-year cycle preserves weekdays and leap days. The original
timestamp determines the zone offset and the original year supplies the
localized year field. Temporal.Instant uses the formatter time zone. PlainDate,
PlainTime and PlainDateTime preserve their wall fields. Range endpoints must
have matching input types. Direct DateTimeFormat calls reject ZonedDateTime.
PlainMonthDay and PlainYearMonth require a matching calendar and omit
reference fields.
Some calendar and field combinations remain unsupported. Omitting a timestamp requires a host wall clock.

## Locale preference data

To regenerate the numbering system, number symbol, currency, unit, plural, collation and time zone tables, use
Unicode CLDR 48 `core.zip` and IANA tzdb 2025b `zone.tab`:

```sh
python generate_lists.py core.zip zone.tab --locales src/locales.txt --affixes src/affixes.tsv > src/lists.rs
python generate_periods.py core.zip src/period_data.rs
python generate_joins.py core.zip src/joins.rs
python generate_relative.py core.zip src/relative.tsv
python generate_names.py core.zip src/names.dat
cargo fmt
```

The generated tables are built into the bundled adapter. Regeneration is
not required to build or run it. See the [Unicode license](src/UNICODE-LICENSE.txt).

## Compare default and bundled hosts

Build both conformance hosts with the same release profile. From the repository
root, provide the pinned corpus directory containing `tests.tar.gz` and
`cases.jsonl`. Use the executable suffix required by the host platform.

```sh
cargo build --release --locked --manifest-path tools/conformance/host/Cargo.toml --target-dir target
cargo build --release --locked --manifest-path extensions/icu4x/conformance/Cargo.toml --target-dir target
python -B extensions/icu4x/conformance/probe.py target/release/ruvex-icu4x-conformance CORPUS --compare-core target/release/ruvex-conformance > target/intl-pairs.jsonl
```

The paired run uses the default source and execution limits for both hosts.
It selects the full pinned Intl scope and sends identical packets without
advertising additional locales. Explicit locale requirements can therefore
produce `unsupported-host` on both sides. Each line records both statuses and
outcomes. The summary on stderr identifies the input index and host digests.
Use the separate service probes for locale-enabled tests. Neither comparison
changes the primary Test262 ledger.

## Comparing Temporal providers

Build the conformance host twice using the same release profile. Keep
the default executable and a second build with `--features temporal-provider`
at distinct paths. Both include the same ICU4X provider. Run each suite
independently with the pinned corpus and its ordinary resource limits.

```sh
python conformance/probe.py HOST_WITH_TEMPORAL CORPUS --compare-core HOST_WITH_ICU --temporal-suite built-ins
python conformance/probe.py HOST_WITH_TEMPORAL CORPUS --compare-core HOST_WITH_ICU --temporal-suite intl402
```

For a separate replay of every Temporal mode that declares a locale, use

```sh
python conformance/probe.py HOST_WITH_TEMPORAL CORPUS --compare-core HOST_WITH_ICU --temporal-suite intl402 --locale-required
```

This profile probes both hosts before enabling a tag. It checks the base
locale, supported locale list, calendar negotiation for `ca`, and tag
round-tripping for `tz`. A time zone tag check does not establish that the
formatter uses the requested zone. Tags outside the shared set remain in
the inventory as unavailable. Keep this replay separate from the primary
counts because the same modes occur in both runs.

The two partitions cover the Temporal directories only. Other cases with
Temporal feature tags remain part of the full inventory.

## Provider CI comparison

The provider comparison pairs the ordinary conformance executable with
the ICU4X executable built with `temporal-provider`. It covers the union
of the pinned Intl inventory, the built-in Temporal directory and every
case carrying the Temporal feature tag. A case in multiple groups still
runs once per mode. Both executables receive the same bytes, without
advertising extra locales.

Run from the repository root with Python 3.12 or later. Set `CORE` and
`FULL` to the two executables and `CORPUS` to the directory containing
the archive and index. The commands below use a fresh output directory.

```sh
set -e
for i in 0 1 2 3; do
  part="target/work/provider-part-$i"
  mkdir -p "$part"
  python -B extensions/icu4x/conformance/probe.py "$FULL" "$CORPUS" --compare-core "$CORE" --providers "$i" 4 > "$part/ledger.jsonl" 2> "$part/summary.json"
done
python -B extensions/icu4x/conformance/merge_providers.py "$CORPUS/cases.jsonl" "$CORE" "$FULL" target/work/provider-part-*
```

The full host also runs a separate check for every mode with explicit
locale requirements. It verifies locale negotiation, including requested
numbering systems, before executing the original packets.

```sh
python -B extensions/icu4x/conformance/locale_inventory.py "$FULL" "$CORPUS" target/work/locale-modes.jsonl
```

The pinned inventory contains 688 such modes. At most six may exhaust the
initial one-million-unit fuel budget. Each must reproduce its first suspension
offset and match within seven resumes. The ledger retains first-pass results
and records resumed outcomes separately. Missing modes, unavailable locales,
additional fuel limits and semantic failures fail this check.

If either host reaches `limit-helper`, both replay the unchanged packet
under two source profiles. The `source_only` field records the result with
a 256 KiB per-unit source limit, the embedded 64 KiB function limit and a
1 MiB aggregate limit. The `standard_source` field retains the wider
control. The merge requires matching statuses for each host and the same
bundled offset across profiles. The separate explicit-locale check also
compares both profiles after locale negotiation. These checks preserve the
original results and do not change the embedded limits.

When the bundled host exhausts fuel, the same packet runs again with
bounded resumes. This uses the primary profile for ordinary packets and
the standard source profile for helper replays. The merge checks the
initial suspension offset and requires a matching result. It reports
these matches separately from first-pass counts. It also checks binary
hashes, partition membership, full mode coverage and classification.
Lost matches, newly exposed faults and transport failures fail the
comparison. The original eight-part core regression gate remains separate.

### Complete Intl inventory under Test262 limits

Run the full provider host with the pinned archive and case index.
The input directory must contain `tests.tar.gz` and `cases.jsonl`.

```sh
python -B extensions/icu4x/conformance/locale_inventory.py "$FULL" "$CORPUS" target/work/intl-modes.jsonl --all-intl > target/work/intl-summary.json
```

This pass selects all modes in the `intl` scope, including cases without
locale metadata. It verifies the requested locales before starting.
The primary pass runs the ICU4X host without switches on every selected
mode, using the core source, heap and single-slice fuel limits. Each row
retains the primary status, offset and outcome. The summary reports raw
primary statuses separately. The primary Test262 hosts allow 4 MiB per source unit and 5 MiB
in aggregate, retaining the 64 KiB function limit. The pinned helpers fit
without splitting. A primary helper limit fails the CI comparison for
either host, even if a replay succeeds.
A fuel pause must recur at the same instruction in the diagnostic pass.
Neither kind of limit counts as a primary match. The eight core partitions
continue to run and gate independently without loading ICU4X.
The CI comparison joins both ledgers by path and mode, reports core
regressions separately and rejects any primary match lost under ICU4X.
A successful diagnostic replay cannot recover a lost primary match.

The `bounded` entry records a second execution for each primary helper or
fuel limit. With older 64 KiB hosts only the reviewed,
digest-checked `testIntl.js` helper can be packaged as two consecutive
Scripts. Its first 41,448 bytes contain comments and function declarations.
The remaining 31,176 bytes include the initializers. Both pieces run in
the same task, in order, before the test. No bytes are dropped or added
to the JavaScript source. The extra Script boundary can change instruction
offsets and fuel consumption. A changed helper requires fresh review.
No guest source, module graph or other helper is split.

A fuel pause uses `--resume` with the same packet and the original
one-million-unit slices. The first paused instruction must match the one
observed with that packet. A segmented helper may need fewer slices than
the unsplit control, never more. An unchanged packet must reproduce the
control's total fuel, pause count and final offset. The summary distinguishes
segmented modes, continued modes and total extra slices. A mode may need
both segmentation and continuation. These results never replace the
original single-slice outcomes.

The diagnostic `--helper-source` host profile allows up to 128 KiB per standalone
Script helper. The guest script and individual functions retain the 64 KiB
limits. The combined source budget stays at 1 MiB. Module graphs retain
their embedded limits. These diagnostic limits are independent of the 4 MiB primary profile.

The pinned suite permits up to eight initial fuel pauses across the full
Intl inventory. Each affected mode must reproduce its first suspension
offset and match within seven additional slices of one million fuel units
under `--helper-source-resume`. The ledger keeps each initial result and
its replay separate. This pass supplements the explicit-locale check,
which retains its own six-mode cap.
