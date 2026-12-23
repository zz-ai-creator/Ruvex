# Optional ICU4X locale services

Enable `intl-bundled` on `ruvex-icu4x` to include ICU4X 2.4.1 locale data.
Call `task.enable_intl(&ruvex_icu4x::Icu4x)` after configuring resources
and before the first resume. See the [executable example](src/lib.rs).
The default engine and the ordinary conformance host do not bundle ICU data.

The adapter supports locale canonicalization, likely subtags, text direction
and locale preferences. The experimental Collator and NumberFormat
constructors provide prefix-based locale negotiation, supportedLocalesOf and
partial resolvedOptions metadata. Collator.compare uses ICU4X directly on UTF-16 input. Search tailoring
is partial. NumberFormat.format supports decimal, percent, unit and
currency styles. Currency names are not yet supported. Unit inflection uses
cardinal plural rules and CLDR patterns with a fallback for compound units.
Not all grammatical cases or locale-specific spacing rules are covered.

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
or `--dates` for DateTimeFormat. Each suite reports independently.
Add `--diagnose-fuel` to replay exhausted cases with up to seven additional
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
the default. Temporal behavior is unchanged.

Flexible day periods use CLDR format rules for standalone labels and 12-hour combinations. More complex patterns use ICU field matching.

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
have matching input types. ZonedDateTime is rejected. PlainMonthDay and
PlainYearMonth require the ISO calendar and omit reference fields.
Some calendar and field combinations remain unsupported. Omitting a timestamp requires a host wall clock.

## Locale preference data

To regenerate the numbering system, number symbol, currency, unit, plural, collation and time zone tables, use
Unicode CLDR 48 `core.zip` and IANA tzdb 2025b `zone.tab`:

```sh
python generate_lists.py core.zip zone.tab --locales src/locales.txt --affixes src/affixes.tsv > src/lists.rs
python generate_periods.py core.zip src/period_data.rs
cargo fmt
```

The generated tables are built into the bundled adapter. Regeneration is
not required to build or run it. See the [Unicode license](src/UNICODE-LICENSE.txt).
