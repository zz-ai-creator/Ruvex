//! Zoned timestamps with fixed offsets and provider-backed named zones.
use super::*;
use ruvex_calendar::{PlainDateTime as Stamp, PlainTime as Clock, ZonedDateTime as Zone};
const PENDING: Failure = Failure::Unsupported(Feature::Temporal);
pub(super) fn make(c: &mut Invocation<'_>, z: Zone) -> Step {
    let proto = standard::zoned_date_time_prototype(c.heap)?;
    Ok(Some(Value::Object(
        c.heap.zoned_date_time_object(proto, z)?,
    )))
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Id {
    Fixed(Option<i16>),
    Named(u16),
}
// The transition-free subset of the IANA identifiers. As in the provider
// table, keys are sorted ignoring ASCII case. Keep links for display while
// comparing their primary identifiers for time zone equivalence.
const FIXED_NAMES: &[(&str, &str)] = &[
    ("Etc/GMT", "UTC"),
    ("Etc/GMT+0", "UTC"),
    ("Etc/GMT+1", "Etc/GMT+1"),
    ("Etc/GMT+10", "Etc/GMT+10"),
    ("Etc/GMT+11", "Etc/GMT+11"),
    ("Etc/GMT+12", "Etc/GMT+12"),
    ("Etc/GMT+2", "Etc/GMT+2"),
    ("Etc/GMT+3", "Etc/GMT+3"),
    ("Etc/GMT+4", "Etc/GMT+4"),
    ("Etc/GMT+5", "Etc/GMT+5"),
    ("Etc/GMT+6", "Etc/GMT+6"),
    ("Etc/GMT+7", "Etc/GMT+7"),
    ("Etc/GMT+8", "Etc/GMT+8"),
    ("Etc/GMT+9", "Etc/GMT+9"),
    ("Etc/GMT-0", "UTC"),
    ("Etc/GMT-1", "Etc/GMT-1"),
    ("Etc/GMT-10", "Etc/GMT-10"),
    ("Etc/GMT-11", "Etc/GMT-11"),
    ("Etc/GMT-12", "Etc/GMT-12"),
    ("Etc/GMT-13", "Etc/GMT-13"),
    ("Etc/GMT-14", "Etc/GMT-14"),
    ("Etc/GMT-2", "Etc/GMT-2"),
    ("Etc/GMT-3", "Etc/GMT-3"),
    ("Etc/GMT-4", "Etc/GMT-4"),
    ("Etc/GMT-5", "Etc/GMT-5"),
    ("Etc/GMT-6", "Etc/GMT-6"),
    ("Etc/GMT-7", "Etc/GMT-7"),
    ("Etc/GMT-8", "Etc/GMT-8"),
    ("Etc/GMT-9", "Etc/GMT-9"),
    ("Etc/GMT0", "UTC"),
    ("Etc/Greenwich", "UTC"),
    ("Etc/UCT", "UTC"),
    ("Etc/Universal", "UTC"),
    ("Etc/UTC", "UTC"),
    ("Etc/Zulu", "UTC"),
    ("GMT", "UTC"),
    ("GMT+0", "UTC"),
    ("GMT-0", "UTC"),
    ("GMT0", "UTC"),
    ("Greenwich", "UTC"),
    ("UCT", "UTC"),
    ("Universal", "UTC"),
    ("UTC", "UTC"),
    ("Zulu", "UTC"),
];

fn table(_c: &Invocation<'_>) -> &'static [(&'static str, &'static str)] {
    #[cfg(feature = "intl")]
    if let Some(provider) = _c.locale_provider {
        return provider.zone_identifiers();
    }
    FIXED_NAMES
}
impl Id {
    pub(super) fn of(z: Zone) -> Self {
        z.name_key().map_or(Self::Fixed(z.zone()), Self::Named)
    }
    fn names(self, c: &Invocation<'_>) -> Result<(&'static str, &'static str), Failure> {
        match self {
            Self::Named(key) => table(c).get(key as usize).copied().ok_or(RANGE),
            Self::Fixed(None) => Ok(("UTC", "UTC")),
            _ => Err(RANGE),
        }
    }
    fn same(self, c: &Invocation<'_>, other: Self) -> bool {
        self == other
            || self
                .names(c)
                .is_ok_and(|a| other.names(c).is_ok_and(|b| a.1 == b.1))
    }
    fn seconds(self, _c: &Invocation<'_>, _epoch: i64) -> Result<i32, Failure> {
        if let Self::Fixed(m) = self {
            return Ok(i32::from(m.unwrap_or(0)) * 60);
        }
        #[cfg(feature = "intl")]
        if let Some(provider) = _c.locale_provider {
            return provider
                .time_zone_offset(self.names(_c)?.0, _epoch)
                .filter(|n| n.unsigned_abs() < 86400)
                .ok_or(RANGE);
        }
        let primary = self.names(_c)?.1;
        if primary == "UTC" {
            return Ok(0);
        }
        // Etc/GMT follows POSIX sign conventions, negative east of UTC.
        let hours = primary
            .strip_prefix("Etc/GMT")
            .and_then(|s| s.parse::<i16>().ok())
            .ok_or(RANGE)?;
        Ok(-3600 * i32::from(hours))
    }
    pub(super) fn at(self, c: &Invocation<'_>, time: Time) -> Result<Zone, Failure> {
        match self {
            Self::Fixed(m) => Zone::new(time, m),
            Self::Named(k) => Zone::named(
                time,
                k,
                self.seconds(c, time.milliseconds().div_euclid(1000))?,
            ),
        }
        .ok_or(RANGE)
    }
    fn start(self, c: &Invocation<'_>, date: ruvex_calendar::PlainDate) -> Result<Zone, Failure> {
        let midnight = Stamp::new(date, Clock::wrapping(0)).ok_or(RANGE)?;
        let result = self.wall(c, midnight, 0)?;
        if result.local() == midnight {
            return Ok(result);
        }
        // A gap can start before midnight. Find the first valid second
        // rather than adding the full gap to a nonexistent wall clock.
        let epoch = i64::from(date.epoch_day()) * 86400;
        let mut lo = epoch - i64::from(self.seconds(c, epoch + 86400)?);
        let mut hi = result.instant().milliseconds().div_euclid(1000);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if mid + i64::from(self.seconds(c, mid)?) < epoch {
                lo = mid
            } else {
                hi = mid
            }
        }
        self.at(c, Time::from_milliseconds(hi * 1000).ok_or(RANGE)?)
    }
    fn wall(self, c: &Invocation<'_>, local: Stamp, mode: usize) -> Result<Zone, Failure> {
        if let Self::Fixed(m) = self {
            return Zone::from_local(local, m).ok_or(RANGE);
        }
        let epoch =
            i64::from(local.date().epoch_day()) * 86400 + local.time().nanos() / 1_000_000_000;
        let before = self.seconds(c, epoch - 86400)?;
        let after = self.seconds(c, epoch + 86400)?;
        let candidate = |seconds: i32| {
            let t = Time::from_civil_time(
                local.date().civil(),
                local.time().nanos(),
                i64::from(seconds) * 1_000_000_000,
            )
            .ok_or(RANGE)?;
            self.at(c, t).map(|v| v.inherit_calendar(local.date()))
        };
        let a = candidate(before)?;
        if before == after {
            return Ok(a);
        }
        let b = candidate(after)?;
        match (a.local() == local, b.local() == local) {
            (true, false) => Ok(a),
            (false, true) => Ok(b),
            _ if mode == 3 => Err(RANGE),
            (true, true) => Ok(if mode == 2 { b } else { a }),
            _ => Ok(if mode == 1 { b } else { a }),
        }
    }
}
pub(in crate::library) fn instant_offset(c: &Invocation<'_>, s: &[u16]) -> Result<i32, Failure> {
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let instant = c.heap.instant_value(h)?.ok_or(TYPE)?;
    identifier(c, s)?.seconds(c, instant.milliseconds().div_euclid(1000))
}

fn identifier(c: &Invocation<'_>, s: &[u16]) -> Result<Id, Failure> {
    if s.contains(&91) || s.first().is_some_and(|u| (48..=57).contains(u)) {
        return Err(RANGE);
    }
    if matches!(s.first(), Some(43 | 45)) {
        return offset_minutes(s).map(|v| Id::Fixed(Some(v)));
    }
    if s.len() <= 64
        && s.iter().all(|u| *u < 128)
        && let Ok(i) = table(c).binary_search_by(|(name, _)| {
            name.bytes()
                .map(|b| b.to_ascii_lowercase())
                .cmp(s.iter().map(|u| (*u as u8).to_ascii_lowercase()))
        })
    {
        if table(c)[i].0 == "UTC" {
            return Ok(Id::Fixed(None));
        }
        return Ok(Id::Named(i.try_into().map_err(|_| RANGE)?));
    }
    offset_minutes(s)?;
    Ok(Id::Fixed(None))
}
pub(super) fn zone(c: &Invocation<'_>, v: Slot) -> Result<Id, Failure> {
    if let Value::Object(h) = v {
        return Ok(Id::of(c.heap.zoned_date_time(h)?.ok_or(TYPE)?));
    }
    let s = c.string_units(v).ok_or(TYPE)?;
    let name = ruvex_calendar::iso_zone(s).unwrap_or(s);
    if matches!(name, [90] | [122]) && name.len() != s.len() {
        return Ok(Id::Fixed(None));
    }
    identifier(c, name)
}
pub(super) fn from_instant(c: &mut Invocation<'_>, t: Time, arg: Slot) -> Step {
    make(c, zone(c, arg)?.at(c, t)?)
}
pub(super) fn from_local(c: &mut Invocation<'_>, t: Stamp, arg: Slot) -> Step {
    let z = zone(c, arg)?;
    let Some(mode) = plain::option(
        c,
        c.argument(1)?,
        "disambiguation",
        &["compatible", "earlier", "later", "reject"],
    )?
    else {
        return Ok(None);
    };
    make(c, z.wall(c, t, mode)?.inherit_calendar(t.date()))
}
pub(super) fn from_date(
    c: &mut Invocation<'_>,
    date: ruvex_calendar::PlainDate,
    arg: Slot,
) -> Step {
    let (id, time) = if let Value::Object(h) = arg {
        // Keep the original zone and plainTime rooted while their getters and
        // subsequent time-field conversions can yield to guest code.
        if c.output.is_none() {
            if c.saved.is_none() {
                let Some(value) = c.descriptor_field(h, "timeZone")? else {
                    return Ok(None);
                };
                let value = value.unwrap_or(Value::Undefined);
                if value == Value::Undefined {
                    let id = zone(c, arg)?;
                    return make(c, id.start(c, date)?.inherit_calendar(date));
                }
                zone(c, value)?;
                scratch::begin(c, h)?;
                scratch::save(c, 1, value)?;
            }
            let Some(time) = c.descriptor_field(h, "plainTime")? else {
                return Ok(None);
            };
            scratch::save(c, 2, time.unwrap_or(Value::Undefined))?;
            let Some(Value::Object(record)) = c.saved.take() else {
                return Err(TYPE);
            };
            c.output = Some(record);
        }
        let record = c.output.ok_or(TYPE)?;
        let id = zone(c, c.heap.direct_index(record, 1)?.ok_or(TYPE)?)?;
        let value = c.heap.direct_index(record, 2)?.ok_or(TYPE)?;
        let time = if value == Value::Undefined {
            return make(c, id.start(c, date)?.inherit_calendar(date));
        } else {
            let Some(t) = clock::input(c, value, None, false)? else {
                return Ok(None);
            };
            t
        };
        (id, time)
    } else {
        return make(c, zone(c, arg)?.start(c, date)?.inherit_calendar(date));
    };
    let local = Stamp::new(date, time).ok_or(RANGE)?;
    make(c, id.wall(c, local, 0)?.inherit_calendar(local.date()))
}

fn transition(c: &mut Invocation<'_>, arg: Slot, _zone: Zone) -> Step {
    let direction = if let Value::Object(h) = arg {
        if c.saved.is_none() {
            let Some(field) = c.descriptor_field(h, "direction")? else {
                return Ok(None);
            };
            c.saved = Some(field.unwrap_or(Value::Undefined));
        }
        let v = c.saved.ok_or(TYPE)?;
        if v == Value::Undefined {
            return Err(RANGE);
        }
        let Some(key) = c.string_step(v)? else {
            return Ok(None);
        };
        key
    } else {
        arg
    };
    let key = c.string_units(direction).ok_or(TYPE)?;
    if !matches_text(key, "next") && !matches_text(key, "previous") {
        return Err(RANGE);
    }
    #[cfg(feature = "intl")]
    if _zone.name_key().is_some()
        && let Some(provider) = c.locale_provider
    {
        let forward = matches_text(key, "next");
        let id = Id::of(_zone);
        let ns = _zone.instant().nanoseconds();
        let bound = if forward {
            ns.div_euclid(1_000_000_000) + 1
        } else {
            (ns - 1).div_euclid(1_000_000_000)
        };
        if let Some(t) = provider.time_zone_transition(id.names(c)?.0, bound as i64, forward)
            && (if forward {
                i128::from(t) >= bound
            } else {
                i128::from(t) <= bound
            })
            && let Some(at) = Time::from_nanoseconds(i128::from(t) * 1_000_000_000)
        {
            return make(c, id.at(c, at)?.inherit_calendar(_zone.local().date()));
        }
    }
    // UTC and fixed-offset identifiers have no transition in either direction.
    Ok(Some(Value::Null))
}
fn options(c: &mut Invocation<'_>) -> Result<Option<u64>, Failure> {
    let opts = c.argument(1)?;
    while c.cursor < 3 {
        let (name, choices): (&str, &[&str]) = match c.cursor {
            0 => (
                "disambiguation",
                &["compatible", "earlier", "later", "reject"],
            ),
            1 => ("offset", &["reject", "prefer", "ignore", "use"]),
            _ => ("overflow", &["constrain", "reject"]),
        };
        let Some(index) = plain::option(c, opts, name, choices)? else {
            return Ok(None);
        };
        if c.cursor == 0 {
            c.length = (index as u64) << 2
        } else if c.cursor == 1 {
            c.length |= index as u64
        }
        c.cursor += 1;
        c.saved = None;
        c.phase = 0;
    }
    Ok(Some(c.length))
}
fn calendar_key(_c: &Invocation<'_>, name: &[u16]) -> Result<u8, Failure> {
    #[cfg(feature = "temporal-provider")]
    if _c.temporal_provider.is_some() {
        return plain::projection::key(name);
    }
    plain::calendar_support(name)?;
    ruvex_calendar::PlainDate::iso_id(name)
        .then_some(0)
        .ok_or(RANGE)
}

pub(super) fn input(c: &mut Invocation<'_>, v: Slot, opts: bool) -> Result<Option<Zone>, Failure> {
    use ruvex_calendar::ZonedInput;
    if let Value::Object(h) = v {
        let Some(z) = c.heap.zoned_date_time(h)? else {
            return bag(c, h, opts, None);
        };
        if opts && options(c)?.is_none() {
            return Ok(None);
        }
        return Ok(Some(z));
    }
    let text = c.string_units(v).ok_or(TYPE)?;
    // The parser validates the annotation grammar, but the active calendar
    // set decides which identifiers are valid. Only the first u-ca applies.
    let _key = plain::annotation(text)
        .map(|name| calendar_key(c, name))
        .transpose()?
        .unwrap_or(0);
    let ZonedInput {
        local,
        offset: explicit,
        minute_precision,
        date_only,
        identifier: name,
    } = ZonedInput::parse(text).ok_or(RANGE)?;
    let id = identifier(c, name)?;
    let policy = if opts {
        let Some(p) = options(c)? else {
            return Ok(None);
        };
        p
    } else {
        0
    };
    let result = if date_only {
        Some(id.start(c, local.date())?)
    } else if minute_precision
        && let Id::Named(_) = id
        && let ruvex_calendar::ExplicitOffset::Numeric(ns) = explicit
        && matches!(policy & 3, 0 | 1)
    {
        // Try both wall-clock candidates in chronological order. A historical
        // offset with seconds can round to the same minute as the later one.
        let mut matched = None;
        for mode in [0, 2] {
            let candidate = id.wall(c, local, mode)?;
            let offset = candidate.offset_ns();
            let minute = 60_000_000_000;
            if candidate.local() == local
                && (offset + offset.signum() * minute / 2) / minute * minute == ns
            {
                matched = Some(candidate);
                break;
            }
        }
        match matched {
            Some(v) => Some(v),
            None => resolve(c, local, id, explicit, policy)?,
        }
    } else {
        resolve(c, local, id, explicit, policy)?
    };
    #[cfg(feature = "temporal-provider")]
    let result = result.map(|v| v.with_calendar_key(_key));
    Ok(result)
}
fn bag(
    c: &mut Invocation<'_>,
    h: ruvex_heap::Handle,
    opts: bool,
    base: Option<Zone>,
) -> Result<Option<Zone>, Failure> {
    use ruvex_calendar::ExplicitOffset;
    if base.is_some()
        && (c.heap.plain_date(h)?.is_some()
            || c.heap.plain_date_time(h)?.is_some()
            || c.heap.zoned_date_time(h)?.is_some())
    {
        return Err(TYPE);
    }
    let local = base.map(Zone::local);
    let fields = plain::FieldSet::Zoned;
    #[cfg(feature = "temporal-provider")]
    let fields = match local {
        Some(t) if t.date().calendar_key() != 0 => {
            plain::FieldSet::ZonedReplacement(t.date().calendar_key())
        }
        _ => fields,
    };
    let Some((date, time)) = plain::bag(
        c,
        h,
        opts,
        local.map(|x| x.date().civil()),
        Some(local.map_or(Clock::wrapping(0), Stamp::time)),
        fields,
    )?
    else {
        return Ok(None);
    };
    let id = if let Some(z) = base {
        Id::of(z)
    } else {
        zone(c, scratch::slot(c, 14)?)?
    };
    let explicit = match scratch::slot(c, 13)? {
        Value::Number(n) => ExplicitOffset::Numeric(n as i64),
        _ => base.map_or(ExplicitOffset::Wall, |z| {
            ExplicitOffset::Numeric(z.offset_ns())
        }),
    };
    let policy = if opts && let Value::Number(n) = scratch::slot(c, 16)? {
        n as u64
    } else {
        u64::from(base.is_some())
    };
    let mode = if opts && let Value::Number(n) = scratch::slot(c, 15)? {
        n as u64
    } else {
        0
    };
    let policy = policy | (mode << 2);
    resolve(
        c,
        Stamp::new(date, time).ok_or(RANGE)?,
        id,
        explicit,
        policy,
    )
    .map(|v| v.map(|z| z.inherit_calendar(date)))
}
pub(super) fn resolve(
    c: &Invocation<'_>,
    local: Stamp,
    id: Id,
    explicit: ruvex_calendar::ExplicitOffset,
    policy: u64,
) -> Result<Option<Zone>, Failure> {
    use ruvex_calendar::ExplicitOffset;
    let mode = (policy >> 2) as usize;
    let policy = policy & 3;
    let Id::Fixed(id) = id else {
        let ns = match explicit {
            ExplicitOffset::Utc => 0,
            ExplicitOffset::Numeric(n) if policy != 2 => n,
            _ => return id.wall(c, local, mode).map(Some),
        };
        let time =
            Time::from_civil_time(local.date().civil(), local.time().nanos(), ns).ok_or(RANGE)?;
        let result = id.at(c, time)?;
        if explicit == ExplicitOffset::Utc || policy == 3 || result.offset_ns() == ns {
            return Ok(Some(result));
        }
        if policy == 1 {
            return id.wall(c, local, mode).map(Some);
        }
        return Err(RANGE);
    };
    let zone_ns = i64::from(id.unwrap_or(0)) * 60_000_000_000;
    // Matching an explicit offset against candidate instants first
    // requires the local epoch day to be in the instant search range.
    if matches!(explicit, ExplicitOffset::Numeric(_))
        && policy < 2
        && local.date().epoch_day() < -100_000_000
    {
        return Err(RANGE);
    }
    let offset = match explicit {
        ExplicitOffset::Wall => zone_ns,
        ExplicitOffset::Utc => 0,
        ExplicitOffset::Numeric(n) if policy == 3 => n,
        ExplicitOffset::Numeric(n) if policy == 0 && n != zone_ns => return Err(RANGE),
        ExplicitOffset::Numeric(_) => zone_ns,
    };
    let time =
        Time::from_civil_time(local.date().civil(), local.time().nanos(), offset).ok_or(RANGE)?;
    Zone::new(time, id).map(Some).ok_or(RANGE)
}
pub(super) struct Offset(pub(super) i16);
impl core::fmt::Display for Offset {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let sign = if self.0 < 0 { '-' } else { '+' };
        let n = self.0.unsigned_abs();
        write!(f, "{sign}{:02}:{:02}", n / 60, n % 60)
    }
}
#[cfg(feature = "intl")]
pub(in crate::library) fn display_zone(
    c: &Invocation<'_>,
    z: Zone,
) -> Result<alloc::string::String, Failure> {
    if let Some(minutes) = z.zone() {
        return Ok(alloc::format!("{}", Offset(minutes)));
    }
    Ok(alloc::string::String::from(Id::of(z).names(c)?.0))
}
pub(in crate::library) fn invoke(c: &mut Invocation<'_>, method: Method, arg: Slot) -> Step {
    use Method::*;
    if method == ZoneFrom {
        let Some(z) = input(c, arg, true)? else {
            return Ok(None);
        };
        return make(c, z);
    }
    if method == ZoneCompare {
        let a = if let Some(h) = c.output {
            c.heap.zoned_date_time(h)?.ok_or(TYPE)?
        } else {
            let Some(a) = input(c, arg, false)? else {
                return Ok(None);
            };
            let Some(Value::Object(h)) = make(c, a)? else {
                return Err(TYPE);
            };
            c.output = Some(h);
            c.saved = None;
            c.cursor = 0;
            c.phase = 0;
            c.length = 0;
            a
        };
        let Some(b) = input(c, c.argument(1)?, false)? else {
            return Ok(None);
        };
        return Ok(Some(Value::Number(
            a.instant().cmp(&b.instant()) as i8 as f64
        )));
    }
    if method == ZonedDateTime {
        if !c.construct {
            return Err(TYPE);
        }
        let Some(t) = epoch(c, arg)? else {
            return Ok(None);
        };
        let z = identifier(c, c.string_units(c.argument(1)?).ok_or(TYPE)?)?;
        let calendar = c.argument(2)?;
        if calendar != Value::Undefined {
            let name = c.string_units(calendar).ok_or(TYPE)?;
            let _key = calendar_key(c, name)?;
            #[cfg(feature = "temporal-provider")]
            return make(c, z.at(c, t)?.with_calendar_key(_key));
        }
        return make(c, z.at(c, t)?);
    }
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let z = c.heap.zoned_date_time(h)?.ok_or(TYPE)?;
    let local = z.local();
    let id = Id::of(z);
    let offset = Offset((z.offset_ns() / 60_000_000_000) as i16);
    let index = match method {
        ZoneTransition => return transition(c, arg, z),
        ZoneRound => {
            let Some((rounded, day)) = civil::round_local(c, local, arg)? else {
                return Ok(None);
            };
            let result = if let Some(mode) = day {
                let start = id.start(c, local.date())?;
                let next = id.start(c, local.date().shift(0, 1, false).ok_or(RANGE)?)?;
                let ns = start.instant().nanoseconds();
                let width = next.instant().nanoseconds() - ns;
                let position = z.instant().nanoseconds() - ns;
                if position < 0 || width <= 0 {
                    return Err(RANGE);
                }
                if mode.away(true, 0, position, width) {
                    next
                } else {
                    start
                }
            } else {
                // Prefer the original offset when rounding within a repeated hour.
                resolve(
                    c,
                    rounded,
                    id,
                    ruvex_calendar::ExplicitOffset::Numeric(z.offset_ns()),
                    1,
                )?
                .ok_or(RANGE)?
            };
            return make(c, result.inherit_calendar(local.date()));
        }
        ZoneUntil | ZoneSince => {
            let other = if let Some(h) = c.output {
                c.heap.zoned_date_time(h)?.ok_or(TYPE)?
            } else {
                let Some(other) = input(c, arg, false)? else {
                    return Ok(None);
                };
                let Some(Value::Object(handle)) = make(c, other)? else {
                    return Err(TYPE);
                };
                c.output = Some(handle);
                c.cursor = 0;
                c.phase = 0;
                c.length = 0;
                scratch::begin(c, c.callee)?;
                scratch::save(c, 1, Value::Undefined)?;
                for (i, n) in [10., 1., 4., 9.].into_iter().enumerate() {
                    scratch::save(c, i as u8 + 2, Value::Number(n))?
                }
                other
            };
            #[cfg(feature = "temporal-provider")]
            if local.date().calendar_key() != other.local().date().calendar_key() {
                return Err(RANGE);
            }
            let Some([largest, inc, mode, smallest]) = span::difference_options(c)? else {
                return Ok(None);
            };
            let largest = if largest == 10 {
                smallest.min(4)
            } else {
                largest
            };
            if largest < 4
                && (smallest >= 3 || span::iso_date(local.date()))
                && z.name_key().is_some()
            {
                if !id.same(c, Id::of(other)) {
                    return Err(RANGE);
                }
                return span::named_difference(
                    c,
                    z,
                    other,
                    [largest, inc, mode, smallest],
                    method == ZoneSince,
                );
            }
            // Calendar differences use the shared wall clock. For smaller units
            // project both instants onto UTC so offsets never affect elapsed time.
            let (start, end) = if largest < 4 {
                if !id.same(c, Id::of(other)) {
                    return Err(RANGE);
                }
                (local, other.local())
            } else {
                (
                    Zone::new(z.instant(), None).ok_or(RANGE)?.local(),
                    Zone::new(other.instant(), None).ok_or(RANGE)?.local(),
                )
            };
            #[cfg(feature = "temporal-provider")]
            if largest < 4 && start.date().calendar_key() != 0 && z.name_key().is_none() {
                return civil::calendar_difference(
                    c,
                    start,
                    end,
                    [largest, inc, mode, smallest],
                    method == ZoneSince,
                );
            }
            if largest < 4 && !(smallest == 9 && inc == 1) {
                z.rounding_bounds(other, largest, smallest, inc as u32)
                    .ok_or(RANGE)?;
            }
            let result = start
                .difference(
                    end,
                    largest,
                    smallest,
                    inc as u32,
                    MODES[mode].1,
                    method == ZoneSince,
                )
                .ok_or(RANGE)?;
            return span::make(c, result);
        }
        ZoneWith => {
            let Value::Object(handle) = arg else {
                return Err(TYPE);
            };
            let Some(result) = bag(c, handle, true, Some(z))? else {
                return Ok(None);
            };
            return make(c, result.inherit_calendar(local.date()));
        }
        ZoneEquals => {
            return Ok(input(c, arg, false)?.map(|v| {
                Value::Boolean(
                    v.instant() == z.instant()
                        && id.same(c, Id::of(v))
                        && v.local().date() == local.date(),
                )
            }));
        }
        ZoneAdd | ZoneSubtract => {
            let Some((span, reject)) = plain::shift_options(c, arg)? else {
                return Ok(None);
            };
            if z.name_key().is_some() {
                let result = shift_named(c, z, span, method == ZoneSubtract, reject)?;
                return make(c, result);
            }
            let result = civil::shift(c, local, span, method == ZoneSubtract, reject)?;
            return make(c, id.wall(c, result, 0)?.inherit_calendar(local.date()));
        }
        ZoneWithPlainTime => {
            let time = if arg == Value::Undefined {
                return make(c, id.start(c, local.date())?.inherit_calendar(local.date()));
            } else {
                let Some(t) = clock::input(c, arg, None, false)? else {
                    return Ok(None);
                };
                t
            };
            let result = Stamp::new(local.date(), time).ok_or(RANGE)?;
            return make(c, id.wall(c, result, 0)?.inherit_calendar(local.date()));
        }
        ZoneCalendarId => return plain::date_method(c, local.date(), PlainCalendarId, arg),
        ZoneEra => return plain::date_method(c, local.date(), PlainEra, arg),
        ZoneEraYear => return plain::date_method(c, local.date(), PlainEraYear, arg),
        ZoneYear => return plain::date_method(c, local.date(), PlainYear, arg),
        ZoneMonth => return plain::date_method(c, local.date(), PlainMonth, arg),
        ZoneMonthCode => return plain::date_method(c, local.date(), PlainMonthCode, arg),
        ZoneDay => return plain::date_method(c, local.date(), PlainDay, arg),
        ZoneDayOfWeek => return plain::date_method(c, local.date(), PlainDayOfWeek, arg),
        ZoneDayOfYear => return plain::date_method(c, local.date(), PlainDayOfYear, arg),
        ZoneWeekOfYear => return plain::date_method(c, local.date(), PlainWeekOfYear, arg),
        ZoneYearOfWeek => return plain::date_method(c, local.date(), PlainYearOfWeek, arg),
        ZoneDaysInWeek => return plain::date_method(c, local.date(), PlainDaysInWeek, arg),
        ZoneDaysInMonth => return plain::date_method(c, local.date(), PlainDaysInMonth, arg),
        ZoneDaysInYear => return plain::date_method(c, local.date(), PlainDaysInYear, arg),
        ZoneMonthsInYear => return plain::date_method(c, local.date(), PlainMonthsInYear, arg),
        ZoneInLeapYear => return plain::date_method(c, local.date(), PlainInLeapYear, arg),
        ZoneHour => 0,
        ZoneMinute => 1,
        ZoneSecond => 2,
        ZoneMillisecond => 3,
        ZoneMicrosecond => 4,
        ZoneNanosecond => 5,

        ZoneEpochMilliseconds => return Ok(Some(Value::Number(z.instant().milliseconds() as f64))),
        ZoneEpochNanoseconds => return as_bigint(c, z.instant()),
        ZoneOffsetNanoseconds => return Ok(Some(Value::Number(z.offset_ns() as f64))),
        ZoneHoursInDay => {
            let midnight = |date| id.start(c, date).map(Zone::instant);
            let start = midnight(local.date())?;
            let end = midnight(local.date().shift(0, 1, false).ok_or(RANGE)?)?;
            let ns = end.nanoseconds() - start.nanoseconds();
            return Ok(Some(Value::Number(ns as f64 / 3_600_000_000_000.)));
        }
        ZoneOffset => {
            let seconds = z.offset_ns() / 1_000_000_000;
            let n = seconds.unsigned_abs();
            if n % 60 != 0 {
                return plain::text(
                    c,
                    format_args!(
                        "{}{:02}:{:02}:{:02}",
                        if seconds < 0 { '-' } else { '+' },
                        n / 3600,
                        n / 60 % 60,
                        n % 60
                    ),
                );
            }
            return plain::text(c, format_args!("{offset}"));
        }
        ZoneTimeZoneId => {
            if z.name_key().is_some() {
                return plain::text(c, format_args!("{}", id.names(c)?.0));
            }
            return if z.zone().is_some() {
                plain::text(c, format_args!("{offset}"))
            } else {
                plain::text(c, format_args!("UTC"))
            };
        }
        ZoneToInstant => return create(c, z.instant()),
        ZoneToPlainTime => return clock::make(c, local.time()),
        ZoneToPlainDate => return plain::make(c, local.date()),
        ZoneToPlainDateTime => return civil::make(c, local),
        ZoneWithTimeZone => {
            return make(
                c,
                zone(c, arg)?
                    .at(c, z.instant())?
                    .inherit_calendar(local.date()),
            );
        }
        ZoneWithCalendar => {
            #[cfg(feature = "temporal-provider")]
            if c.temporal_provider.is_some() {
                if let Some(s) = c.string_units(arg) {
                    let key = plain::projection::calendar_key(c, s)?;
                    return make(c, z.with_calendar_key(key));
                }
                if let Value::Object(h) = arg
                    && let Some(d) = c
                        .heap
                        .plain_date(h)?
                        .or(c.heap.plain_date_time(h)?.map(Stamp::date))
                        .or(c.heap.zoned_date_time(h)?.map(|v| v.local().date()))
                {
                    return make(c, z.inherit_calendar(d));
                }
            }
            plain::calendar_like(c, arg)?;
            #[cfg(feature = "temporal-provider")]
            let z = z.with_calendar_key(0);
            return make(c, z);
        }
        ZoneStartOfDay => {
            return make(c, id.start(c, local.date())?.inherit_calendar(local.date()));
        }
        ZoneValueOf => return Err(TYPE),
        ZoneToString | ZoneToJSON | ZoneToLocaleString => {
            let cycle = if method == ZoneToLocaleString {
                HourCycle::requested(c)?
            } else {
                None
            };
            return format_zone(
                c,
                cycle,
                z,
                if method == ZoneToString {
                    arg
                } else {
                    Value::Undefined
                },
            );
        }
        _ => return Err(PENDING),
    };
    Ok(Some(Value::Number(local.time().fields()[index] as f64)))
}

struct Suffix {
    named: Option<&'static str>,
    minutes: i16,
    zone: Option<i16>,
    calendar_id: &'static str,
    calendar: usize,
    offset: bool,
    name: usize,
}
impl core::fmt::Display for Suffix {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let offset = Offset(self.minutes);
        if self.offset {
            write!(f, "{offset}")?;
        }
        if self.name != 1 {
            f.write_str(if self.name == 2 { "[!" } else { "[" })?;
            if let Some(name) = self.named {
                f.write_str(name)?
            } else if self.zone.is_none() {
                f.write_str("UTC")?
            } else {
                write!(f, "{offset}")?
            }
            f.write_str("]")?;
        }
        match self.calendar {
            3 => write!(f, "[!u-ca={}]", self.calendar_id),
            2 => write!(f, "[u-ca={}]", self.calendar_id),
            0 if self.calendar_id != "iso8601" => write!(f, "[u-ca={}]", self.calendar_id),
            _ => Ok(()),
        }
    }
}

fn format_zone(c: &mut Invocation<'_>, cycle: Option<HourCycle>, z: Zone, arg: Slot) -> Step {
    const KEYS: [&str; 6] = [
        "calendarName",
        "fractionalSecondDigits",
        "offset",
        "roundingMode",
        "smallestUnit",
        "timeZoneName",
    ];
    let mut values = [0usize, 10, 0, 4, 10, 0];
    if arg != Value::Undefined {
        let Value::Object(h) = arg else {
            return Err(TYPE);
        };
        if c.saved.is_none() {
            scratch::begin(c, h)?
        }
        while c.cursor < KEYS.len() {
            let i = c.cursor;
            if c.phase == 0 {
                let Some(field) = c.descriptor_field(h, KEYS[i])? else {
                    return Ok(None);
                };
                scratch::save(c, 1, field.unwrap_or(Value::Undefined))?;
                c.phase = 1;
            }
            let v = scratch::slot(c, 1)?;
            let n = if v == Value::Undefined {
                values[i]
            } else if let (1, Value::Number(n)) = (i, v) {
                if !(0.0..10.0).contains(&n) {
                    return Err(RANGE);
                }
                n as usize
            } else {
                let Some(text) = c.string_step(v)? else {
                    return Ok(None);
                };
                let key = c.string_units(text).ok_or(TYPE)?;
                let choice =
                    |names: &[&str]| names.iter().position(|s| matches_text(key, s)).ok_or(RANGE);
                match i {
                    0 => choice(&["auto", "never", "always", "critical"])?,
                    1 => {
                        choice(&["auto"])?;
                        10
                    }
                    2 => choice(&["auto", "never"])?,
                    3 => MODES
                        .iter()
                        .position(|(s, _)| matches_text(key, s))
                        .ok_or(RANGE)?,
                    4 => precision_for_unit(key) as usize,
                    _ => choice(&["auto", "never", "critical"])?,
                }
            };
            scratch::save(c, i as u8 + 2, Value::Number(n as f64))?;
            c.cursor += 1;
            c.phase = 0;
        }
        for (i, n) in values.iter_mut().enumerate() {
            let Value::Number(v) = scratch::slot(c, i as u8 + 2)? else {
                return Err(TYPE);
            };
            *n = v as usize;
        }
    }
    let [calendar, digits, offset, mode, unit, name] = values;
    let (precision, step) = match if unit == 10 { digits } else { unit } {
        10 => (None, 1),
        11 => (Some(-1), 60_000_000_000),
        n @ 0..=9 => (Some(n as i8), 10u64.pow(9 - n as u32)),
        _ => return Err(RANGE),
    };
    // Round the instant before applying the offset, including at midnight.
    let t = z.instant().round(step, MODES[mode].1).ok_or(RANGE)?;
    #[cfg(feature = "temporal-provider")]
    let calendar_id = *plain::projection::IDS
        .get(z.local().date().calendar_key() as usize)
        .ok_or(RANGE)?;
    #[cfg(not(feature = "temporal-provider"))]
    let calendar_id = "iso8601";
    let z = Id::of(z).at(c, t)?;
    let local = z.local();
    let date = local.date();
    let clock = ClockDisplay {
        time: local.time(),
        precision,
    };
    let suffix = Suffix {
        zone: z.zone(),
        named: if z.name_key().is_some() {
            Some(Id::of(z).names(c)?.0)
        } else {
            None
        },
        minutes: ((z.offset_ns() + z.offset_ns().signum() * 30_000_000_000) / 60_000_000_000)
            as i16,
        calendar_id,
        calendar,
        offset: offset == 0,
        name,
    };
    if let Some(cycle) = cycle {
        return plain::text(
            c,
            format_args!("{date} {} {suffix}", cycle.display(local.time())),
        );
    }
    plain::text(c, format_args!("{date}T{clock}{suffix}"))
}

/// Calendar units move the local date. Clock units move the exact instant,
/// even when the resulting wall clock is in a gap or a repeated hour.
pub(super) fn shift_named(
    c: &Invocation<'_>,
    z: Zone,
    span: ruvex_calendar::duration::Duration,
    subtract: bool,
    reject: bool,
) -> Result<Zone, Failure> {
    use ruvex_calendar::duration::Duration;
    let id = Id::of(z);
    let local = z.local();
    let mut fields = *span.fields();
    let anchor = if fields[..4].iter().any(|v| *v != 0) {
        let mut days = fields;
        days[4..].fill(0);
        let date = civil::shift(
            c,
            local,
            Duration::new(days).ok_or(RANGE)?,
            subtract,
            reject,
        )?;
        id.wall(c, date, 0)?
    } else {
        z
    };
    fields[..4].fill(0);
    let elapsed = Duration::new(fields)
        .and_then(|s| s.time_ns())
        .ok_or(RANGE)?;
    let instant = anchor
        .instant()
        .checked_add(if subtract { -elapsed } else { elapsed })
        .ok_or(RANGE)?;
    Ok(id.at(c, instant)?.inherit_calendar(local.date()))
}
