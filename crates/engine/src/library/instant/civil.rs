//! Civil date and wall time without zone conversion.
use super::*;
use ruvex_calendar::{Civil, PlainDate, PlainDateTime as Stamp, PlainTime as Clock};
const PENDING: Failure = Failure::Unsupported(Feature::Temporal);
#[derive(Clone, Copy)]
pub(super) struct Annotation(Option<&'static str>, bool);
impl Annotation {
    pub(super) const NONE: Self = Self(None, false);
    fn new(_date: PlainDate, display: u8) -> Self {
        #[cfg(feature = "temporal-provider")]
        let id = plain::projection::IDS[_date.calendar_key() as usize];
        #[cfg(not(feature = "temporal-provider"))]
        let id = "iso8601";
        Self(
            (display != 1 && (display != 0 || id != "iso8601")).then_some(id),
            display == 3,
        )
    }
}
impl core::fmt::Display for Annotation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if let Some(id) = self.0 {
            write!(f, "[{}u-ca={id}]", if self.1 { "!" } else { "" })?
        }
        Ok(())
    }
}
#[cfg(feature = "temporal-provider")]
fn stamp(((year, month, day), clock): crate::IsoDateTime, k: u8) -> Option<Stamp> {
    Stamp::new(
        PlainDate::new(Civil { year, month, day })?.with_calendar_key(k),
        Clock::new(clock)?,
    )
}
#[cfg(feature = "temporal-provider")]
fn iso(t: Stamp) -> crate::IsoDateTime {
    let d = t.date().civil();
    ((d.year, d.month, d.day), t.time().fields())
}
pub(super) fn make(c: &mut Invocation<'_>, t: Stamp) -> Step {
    let proto = standard::plain_date_time_prototype(c.heap)?;
    Ok(Some(Value::Object(
        c.heap.plain_date_time_object(proto, t)?,
    )))
}
pub(super) fn combine(c: &mut Invocation<'_>, d: PlainDate, arg: Slot) -> Step {
    let time = if arg == Value::Undefined {
        Clock::wrapping(0)
    } else {
        let Some(t) = clock::input(c, arg, None, false)? else {
            return Ok(None);
        };
        t
    };
    make(c, Stamp::new(d, time).ok_or(RANGE)?)
}
fn input(
    c: &mut Invocation<'_>,
    v: Slot,
    options: bool,
    base: Option<Stamp>,
) -> Result<Option<Stamp>, Failure> {
    let t = if let Value::Object(h) = v {
        if let Some(t) = c
            .heap
            .plain_date_time(h)?
            .or(c.heap.zoned_date_time(h)?.map(|z| z.local()))
        {
            if base.is_some() {
                return Err(TYPE);
            }
            t
        } else if let Some(date) = c.heap.plain_date(h)? {
            if base.is_some() {
                return Err(TYPE);
            }
            Stamp::new(date, Clock::wrapping(0)).ok_or(RANGE)?
        } else {
            let time = base.map_or(Clock::wrapping(0), Stamp::time);
            let kind = plain::FieldSet::Date;
            #[cfg(feature = "temporal-provider")]
            let kind = match base.map(|t| t.date().calendar_key()) {
                Some(k) if k != 0 => plain::FieldSet::Replacement(k),
                _ => kind,
            };
            let Some((d, t)) = plain::bag(
                c,
                h,
                options,
                base.map(|x| x.date().civil()),
                Some(time),
                kind,
            )?
            else {
                return Ok(None);
            };
            return Stamp::new(d, t).map(Some).ok_or(RANGE);
        }
    } else {
        if base.is_some() {
            return Err(TYPE);
        }
        let s = c.string_units(v).ok_or(TYPE)?;
        #[cfg(feature = "temporal-provider")]
        let parsed = if let Some(provider) = c.temporal_provider {
            if plain::calendar_support(s).is_err() {
                let (value, id) = provider.annotated_date_time(s).ok_or(RANGE)?;
                let key = plain::projection::IDS
                    .iter()
                    .position(|&v| v == id)
                    .ok_or(PENDING)?;
                stamp(value, key as u8)
            } else {
                provider.date_time(s).and_then(|value| stamp(value, 0))
            }
        } else {
            plain::calendar_support(s)?;
            Stamp::parse_iso(s)
        };
        #[cfg(not(feature = "temporal-provider"))]
        let parsed = {
            plain::calendar_support(s)?;
            Stamp::parse_iso(s)
        };
        parsed.ok_or(RANGE)?
    };
    if options && plain::overflow(c)?.is_none() {
        return Ok(None);
    }
    Ok(Some(t))
}

fn first(c: &mut Invocation<'_>, arg: Slot) -> Result<Option<Stamp>, Failure> {
    if let Some(h) = c.output {
        return c.heap.plain_date_time(h).map_err(Into::into);
    }
    let Some(t) = input(c, arg, false, None)? else {
        return Ok(None);
    };
    let Some(Value::Object(h)) = make(c, t)? else {
        return Err(TYPE);
    };
    c.output = Some(h);
    c.saved = None;
    c.cursor = 0;
    c.length = 0;
    c.phase = 0;
    Ok(Some(t))
}
fn construct(c: &mut Invocation<'_>) -> Step {
    if !c.construct {
        return Err(TYPE);
    }
    if c.saved.is_none() {
        scratch::begin(c, c.callee)?
    }
    while c.cursor < 9 {
        let v = c.argument(c.cursor as u32)?;
        let n = if c.cursor >= 3 && v == Value::Undefined {
            0.
        } else {
            let Some(n) = c.number_step(v)? else {
                return Ok(None);
            };
            if !n.is_finite() {
                return Err(RANGE);
            }
            n
        };
        scratch::save(c, c.cursor as u8 + 1, Value::Number(n))?;
        c.cursor += 1;
    }
    let calendar = c.argument(9)?;
    #[cfg(feature = "temporal-provider")]
    let mut key = 0;
    if calendar != Value::Undefined {
        let name = c.string_units(calendar).ok_or(TYPE)?;
        if !PlainDate::iso_id(name) {
            #[cfg(feature = "temporal-provider")]
            if c.temporal_provider.is_some() {
                key = plain::projection::key(name)?;
            } else {
                plain::calendar_support(name)?;
                return Err(RANGE);
            }
            #[cfg(not(feature = "temporal-provider"))]
            {
                plain::calendar_support(name)?;
                return Err(RANGE);
            }
        }
    }
    let mut data = [0i64; 9];
    for (i, n) in data.iter_mut().enumerate() {
        let Value::Number(v) = scratch::slot(c, i as u8 + 1)? else {
            return Err(TYPE);
        };
        *n = v as i64;
    }
    let [year, m, d, h, min, s, ms, us, ns] = data;
    let day = PlainDate::new(Civil {
        year: year.try_into().map_err(|_| RANGE)?,
        month: m.try_into().map_err(|_| RANGE)?,
        day: d.try_into().map_err(|_| RANGE)?,
    })
    .ok_or(RANGE)?;
    #[cfg(feature = "temporal-provider")]
    let day = day.with_calendar_key(key);
    let time = Clock::new([h, min, s, ms, us, ns]).ok_or(RANGE)?;
    make(c, Stamp::new(day, time).ok_or(RANGE)?)
}
pub(in crate::library) fn invoke(c: &mut Invocation<'_>, method: Method, arg: Slot) -> Step {
    use Method::*;
    match method {
        PlainDateTime => return construct(c),
        CivilFrom => {
            let Some(t) = input(c, arg, true, None)? else {
                return Ok(None);
            };
            return make(c, t);
        }
        CivilCompare => {
            let Some(a) = first(c, arg)? else {
                return Ok(None);
            };
            let Some(b) = input(c, c.argument(1)?, false, None)? else {
                return Ok(None);
            };
            return Ok(Some(Value::Number(
                (a.date().epoch_day(), a.time()).cmp(&(b.date().epoch_day(), b.time())) as i8
                    as f64,
            )));
        }
        _ => {}
    }
    let Value::Object(h) = c.receiver else {
        return Err(TYPE);
    };
    let t = c.heap.plain_date_time(h)?.ok_or(TYPE)?;
    let i = match method {
        CivilCalendarId => return plain::date_method(c, t.date(), PlainCalendarId, arg),
        CivilEra => return plain::date_method(c, t.date(), PlainEra, arg),
        CivilEraYear => return plain::date_method(c, t.date(), PlainEraYear, arg),
        CivilYear => return plain::date_method(c, t.date(), PlainYear, arg),
        CivilMonth => return plain::date_method(c, t.date(), PlainMonth, arg),
        CivilMonthCode => return plain::date_method(c, t.date(), PlainMonthCode, arg),
        CivilDay => return plain::date_method(c, t.date(), PlainDay, arg),
        CivilDayOfWeek => return plain::date_method(c, t.date(), PlainDayOfWeek, arg),
        CivilDayOfYear => return plain::date_method(c, t.date(), PlainDayOfYear, arg),
        CivilWeekOfYear => return plain::date_method(c, t.date(), PlainWeekOfYear, arg),
        CivilYearOfWeek => return plain::date_method(c, t.date(), PlainYearOfWeek, arg),
        CivilDaysInWeek => return plain::date_method(c, t.date(), PlainDaysInWeek, arg),
        CivilDaysInMonth => return plain::date_method(c, t.date(), PlainDaysInMonth, arg),
        CivilDaysInYear => return plain::date_method(c, t.date(), PlainDaysInYear, arg),
        CivilMonthsInYear => return plain::date_method(c, t.date(), PlainMonthsInYear, arg),
        CivilInLeapYear => return plain::date_method(c, t.date(), PlainInLeapYear, arg),
        CivilHour => 0,
        CivilMinute => 1,
        CivilSecond => 2,
        CivilMillisecond => 3,
        CivilMicrosecond => 4,
        CivilNanosecond => 5,

        CivilUntil | CivilSince => {
            let Some(other) = first(c, arg)? else {
                return Ok(None);
            };
            #[cfg(feature = "temporal-provider")]
            if t.date().calendar_key() != other.date().calendar_key() {
                return Err(RANGE);
            }
            if c.saved.is_none() {
                scratch::begin(c, c.callee)?;
                scratch::save(c, 1, Value::Undefined)?;
                for (i, n) in [10., 1., 4., 9.].into_iter().enumerate() {
                    scratch::save(c, i as u8 + 2, Value::Number(n))?
                }
            }
            let Some([largest, inc, mode, smallest]) = span::difference_options(c)? else {
                return Ok(None);
            };
            let largest = if largest == 10 {
                smallest.min(3)
            } else {
                largest
            };
            #[cfg(feature = "temporal-provider")]
            if t.date().calendar_key() != 0 {
                return calendar_difference(
                    c,
                    t,
                    other,
                    [largest, inc, mode, smallest],
                    method == CivilSince,
                );
            }
            let result = t
                .difference(
                    other,
                    largest,
                    smallest,
                    inc as u32,
                    MODES[mode].1,
                    method == CivilSince,
                )
                .ok_or(RANGE)?;
            return span::make(c, result);
        }
        CivilAdd | CivilSubtract => {
            let Some((s, reject)) = plain::shift_options(c, arg)? else {
                return Ok(None);
            };
            return make(c, shift(c, t, s, method == CivilSubtract, reject)?);
        }
        CivilRound => {
            let Some((rounded, _)) = round_local(c, t, arg)? else {
                return Ok(None);
            };
            return make(c, rounded);
        }
        CivilZone => return zoned::from_local(c, t, arg),
        CivilWithCalendar => {
            #[cfg(feature = "temporal-provider")]
            if c.temporal_provider.is_some()
                && let Some(s) = c.string_units(arg)
            {
                let k = if ruvex_calendar::PlainDate::iso_calendar(s) {
                    0
                } else {
                    plain::projection::calendar_key(c, s)?
                };
                return make(
                    c,
                    Stamp::new(t.date().with_calendar_key(k), t.time()).ok_or(RANGE)?,
                );
            }
            plain::calendar_like(c, arg)?;
            return make(c, t);
        }
        CivilWithPlainTime => return combine(c, t.date(), arg),
        CivilToPlainDate => return plain::make(c, t.date()),
        CivilToPlainTime => return clock::make(c, t.time()),
        CivilEquals => {
            return Ok(input(c, arg, false, None)?.map(|other| Value::Boolean(t == other)));
        }
        CivilWith => {
            let Some(result) = input(c, arg, true, Some(t))? else {
                return Ok(None);
            };
            return make(c, result);
        }
        CivilValueOf => return Err(TYPE),
        CivilToJSON | CivilToString | CivilToLocaleString => {
            if method == CivilToString && arg != Value::Undefined {
                return stringify_civil(c, t, arg);
            }
            if method == CivilToLocaleString
                && let Some(cycle) = HourCycle::requested(c)?
            {
                return plain::text(
                    c,
                    format_args!(
                        "{} {}{}",
                        t.date(),
                        cycle.display(t.time()),
                        Annotation::new(t.date(), 0)
                    ),
                );
            }
            return plain::text(c, format_args!("{t}{}", Annotation::new(t.date(), 0)));
        }
        _ => return Err(PENDING),
    };
    Ok(Some(Value::Number(t.time().fields()[i] as f64)))
}

// Calendar conversion can invoke guest code before the shared precision
// parser. Store its result in the outer continuation across suspensions.
fn stringify_civil(c: &mut Invocation<'_>, t: Stamp, arg: Slot) -> Step {
    const OUTER: u8 = 4;
    let display = if c.phase < OUTER {
        let Some(index) = plain::option(
            c,
            arg,
            "calendarName",
            &["auto", "never", "always", "critical"],
        )?
        else {
            return Ok(None);
        };
        c.saved = None;
        c.phase = 0;
        index as u8
    } else {
        let index = c.phase / OUTER - 1;
        c.phase %= OUTER;
        index
    };
    let annotation = Annotation::new(t.date(), display);
    let result = format_options(c, IsoTarget::Civil(t, annotation), arg)?;
    if result.is_none() {
        c.phase += (display + 1) * OUTER;
    }
    Ok(result)
}

pub(super) fn round_local(
    c: &mut Invocation<'_>,
    t: Stamp,
    arg: Slot,
) -> Result<Option<(Stamp, Option<ruvex_calendar::Rounding>)>, Failure> {
    let Some((unit, inc, mode)) = round_options(c, arg)? else {
        return Ok(None);
    };
    let step = match span::unit(c.string_units(unit).ok_or(TYPE)?)? {
        3 if inc == 1 => Clock::DAY,
        n @ 4..=9 => {
            let limit = Clock::LIMIT[n - 4] as u64;
            if inc == 0 || inc >= limit || !limit.is_multiple_of(inc) {
                return Err(RANGE);
            }
            Clock::SCALE[n - 4] * inc as i64
        }
        _ => return Err(RANGE),
    };
    t.round(step, mode)
        .map(|v| Some((v, (step == Clock::DAY).then_some(mode))))
        .ok_or(RANGE)
}

pub(super) fn shift(
    _c: &Invocation<'_>,
    t: Stamp,
    s: ruvex_calendar::duration::Duration,
    subtract: bool,
    reject: bool,
) -> Result<Stamp, Failure> {
    #[cfg(feature = "temporal-provider")]
    if t.date().calendar_key() != 0 {
        let k = t.date().calendar_key();
        let id = plain::projection::IDS[k as usize];
        let result = _c
            .temporal_provider
            .ok_or(PENDING)?
            .shift_date_time(iso(t), id, s.fields(), subtract, reject)
            .ok_or(RANGE)?;
        return stamp(result, k).ok_or(RANGE);
    }
    t.shift(s, subtract, reject).ok_or(RANGE)
}

#[cfg(feature = "temporal-provider")]
pub(super) fn calendar_difference(
    c: &mut Invocation<'_>,
    t: Stamp,
    other: Stamp,
    [largest, inc, mode, smallest]: [usize; 4],
    since: bool,
) -> Step {
    let id = plain::projection::IDS[t.date().calendar_key() as usize];
    let units = ruvex_calendar::duration::UNITS;
    let opts = crate::DateDifference {
        largest: units[largest],
        smallest: units[smallest],
        increment: inc as u32,
        rounding: MODES[mode].0,
        since,
    };
    let fields = c
        .temporal_provider
        .ok_or(PENDING)?
        .date_time_difference(iso(t), iso(other), id, opts)
        .ok_or(RANGE)?;
    span::make(
        c,
        ruvex_calendar::duration::Duration::new(fields).ok_or(RANGE)?,
    )
}
