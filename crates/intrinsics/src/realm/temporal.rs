//! Private realm roots survive guest replacement of Temporal.Instant.
use super::*;

pub(super) fn namespace(heap: &mut Heap) -> Result<Handle, StorageError> {
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    if let Some(data) = heap.own(registry, &text("Temporal")?)? {
        let Value::Object(ns) = data.value else {
            return Err(StorageError::Kind);
        };
        return Ok(ns);
    }
    symbols::install_family(heap)?;
    let ns = heap.object()?;
    let now = heap.object()?;
    symbols::tag(heap, registry, now, "Temporal.Now")?;
    put(heap, ns, "Now", Value::Object(now), METHOD)?;
    for (name, method) in [
        ("instant", Method::NowInstant),
        ("timeZoneId", Method::NowZoneId),
        ("plainDateISO", Method::NowDate),
        ("plainTimeISO", Method::NowTime),
        ("plainDateTimeISO", Method::NowDateTime),
        ("zonedDateTimeISO", Method::NowZoned),
    ] {
        declare(heap, now, name, 0, method)?;
    }
    let ctor = callable(heap, "Instant", 1, Method::Instant)?;
    let proto = heap.object()?;
    symbols::tag(heap, registry, ns, "Temporal")?;
    symbols::tag(heap, registry, proto, "Temporal.Instant")?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    for (name, arity, method) in [
        ("fromEpochMilliseconds", 1, Method::InstantMs),
        ("fromEpochNanoseconds", 1, Method::InstantNs),
        ("from", 1, Method::InstantFrom),
        ("compare", 2, Method::InstantCompare),
    ] {
        declare(heap, ctor, name, arity, method)?;
    }
    for (name, arity, method) in [
        ("toZonedDateTimeISO", 1, Method::InstantZone),
        ("add", 1, Method::InstantAdd),
        ("subtract", 1, Method::InstantSubtract),
        ("toLocaleString", 0, Method::InstantLocale),
        ("until", 1, Method::InstantUntil),
        ("since", 1, Method::InstantSince),
        ("round", 1, Method::InstantRound),
        ("equals", 1, Method::InstantEquals),
        ("toString", 0, Method::InstantString),
        ("toJSON", 0, Method::InstantJSON),
        ("valueOf", 0, Method::InstantValue),
    ] {
        declare(heap, proto, name, arity, method)?;
    }
    binary::getter(heap, proto, "epochMilliseconds", Method::InstantGetMs)?;
    binary::getter(heap, proto, "epochNanoseconds", Method::InstantGetNs)?;
    put(heap, ns, "Instant", Value::Object(ctor), METHOD)?;
    put(
        heap,
        registry,
        "Temporal.Instant.prototype",
        Value::Object(proto),
        FIXED,
    )?;
    let ctor = callable(heap, "Duration", 0, Method::Duration)?;
    let proto = heap.object()?;
    symbols::tag(heap, registry, proto, "Temporal.Duration")?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    declare(heap, ctor, "from", 1, Method::DurationFrom)?;
    declare(heap, ctor, "compare", 2, Method::DurationCompare)?;
    for (name, m) in [
        ("round", Method::DurationRound),
        ("total", Method::DurationTotal),
        ("with", Method::DurationWith),
        ("add", Method::DurationAdd),
        ("subtract", Method::DurationSubtract),
    ] {
        declare(heap, proto, name, 1, m)?;
    }
    for (name, method) in [
        ("years", Method::DurationYears),
        ("months", Method::DurationMonths),
        ("weeks", Method::DurationWeeks),
        ("days", Method::DurationDays),
        ("hours", Method::DurationHours),
        ("minutes", Method::DurationMinutes),
        ("seconds", Method::DurationSeconds),
        ("milliseconds", Method::DurationMilliseconds),
        ("microseconds", Method::DurationMicroseconds),
        ("nanoseconds", Method::DurationNanoseconds),
        ("sign", Method::DurationSign),
        ("blank", Method::DurationBlank),
    ] {
        binary::getter(heap, proto, name, method)?;
    }
    for (name, method) in [
        ("toLocaleString", Method::DurationLocale),
        ("abs", Method::DurationAbs),
        ("negated", Method::DurationNegated),
        ("valueOf", Method::DurationValue),
        ("toJSON", Method::DurationJSON),
        ("toString", Method::DurationString),
    ] {
        declare(heap, proto, name, 0, method)?;
    }
    put(heap, ns, "Duration", Value::Object(ctor), METHOD)?;
    put(
        heap,
        registry,
        "Temporal.Duration.prototype",
        Value::Object(proto),
        FIXED,
    )?;
    let ctor = callable(heap, "PlainTime", 0, Method::PlainTime)?;
    let proto = heap.object()?;
    symbols::tag(heap, registry, proto, "Temporal.PlainTime")?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    declare(heap, ctor, "from", 1, Method::ClockFrom)?;
    declare(heap, ctor, "compare", 2, Method::ClockCompare)?;
    binary::getter(heap, proto, "hour", Method::ClockHour)?;
    binary::getter(heap, proto, "minute", Method::ClockMinute)?;
    binary::getter(heap, proto, "second", Method::ClockSecond)?;
    binary::getter(heap, proto, "millisecond", Method::ClockMillisecond)?;
    binary::getter(heap, proto, "microsecond", Method::ClockMicrosecond)?;
    binary::getter(heap, proto, "nanosecond", Method::ClockNanosecond)?;
    declare(heap, proto, "with", 1, Method::ClockWith)?;
    declare(heap, proto, "add", 1, Method::ClockAdd)?;
    declare(heap, proto, "subtract", 1, Method::ClockSubtract)?;
    declare(heap, proto, "until", 1, Method::ClockUntil)?;
    declare(heap, proto, "since", 1, Method::ClockSince)?;
    declare(heap, proto, "round", 1, Method::ClockRound)?;
    declare(heap, proto, "equals", 1, Method::ClockEquals)?;
    declare(heap, proto, "toString", 0, Method::ClockToString)?;
    declare(
        heap,
        proto,
        "toLocaleString",
        0,
        Method::ClockToLocaleString,
    )?;
    declare(heap, proto, "toJSON", 0, Method::ClockToJSON)?;
    declare(heap, proto, "valueOf", 0, Method::ClockValueOf)?;
    put(heap, ns, "PlainTime", Value::Object(ctor), METHOD)?;
    put(
        heap,
        registry,
        "Temporal.PlainTime.prototype",
        Value::Object(proto),
        FIXED,
    )?;
    let ctor = callable(heap, "ZonedDateTime", 2, Method::ZonedDateTime)?;
    let proto = heap.object()?;
    symbols::tag(heap, registry, proto, "Temporal.ZonedDateTime")?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    binary::getter(heap, proto, "calendarId", Method::ZoneCalendarId)?;
    binary::getter(heap, proto, "era", Method::ZoneEra)?;
    binary::getter(heap, proto, "eraYear", Method::ZoneEraYear)?;
    binary::getter(heap, proto, "year", Method::ZoneYear)?;
    binary::getter(heap, proto, "month", Method::ZoneMonth)?;
    binary::getter(heap, proto, "monthCode", Method::ZoneMonthCode)?;
    binary::getter(heap, proto, "day", Method::ZoneDay)?;
    binary::getter(heap, proto, "dayOfWeek", Method::ZoneDayOfWeek)?;
    binary::getter(heap, proto, "dayOfYear", Method::ZoneDayOfYear)?;
    binary::getter(heap, proto, "weekOfYear", Method::ZoneWeekOfYear)?;
    binary::getter(heap, proto, "yearOfWeek", Method::ZoneYearOfWeek)?;
    binary::getter(heap, proto, "daysInWeek", Method::ZoneDaysInWeek)?;
    binary::getter(heap, proto, "daysInMonth", Method::ZoneDaysInMonth)?;
    binary::getter(heap, proto, "daysInYear", Method::ZoneDaysInYear)?;
    binary::getter(heap, proto, "monthsInYear", Method::ZoneMonthsInYear)?;
    binary::getter(heap, proto, "inLeapYear", Method::ZoneInLeapYear)?;
    binary::getter(heap, proto, "hour", Method::ZoneHour)?;
    binary::getter(heap, proto, "minute", Method::ZoneMinute)?;
    binary::getter(heap, proto, "second", Method::ZoneSecond)?;
    binary::getter(heap, proto, "millisecond", Method::ZoneMillisecond)?;
    binary::getter(heap, proto, "microsecond", Method::ZoneMicrosecond)?;
    binary::getter(heap, proto, "nanosecond", Method::ZoneNanosecond)?;
    binary::getter(heap, proto, "timeZoneId", Method::ZoneTimeZoneId)?;
    binary::getter(heap, proto, "offset", Method::ZoneOffset)?;
    binary::getter(
        heap,
        proto,
        "offsetNanoseconds",
        Method::ZoneOffsetNanoseconds,
    )?;
    binary::getter(
        heap,
        proto,
        "epochMilliseconds",
        Method::ZoneEpochMilliseconds,
    )?;
    binary::getter(
        heap,
        proto,
        "epochNanoseconds",
        Method::ZoneEpochNanoseconds,
    )?;
    binary::getter(heap, proto, "hoursInDay", Method::ZoneHoursInDay)?;
    declare(heap, proto, "toPlainDate", 0, Method::ZoneToPlainDate)?;
    declare(heap, proto, "toPlainTime", 0, Method::ZoneToPlainTime)?;
    declare(
        heap,
        proto,
        "toPlainDateTime",
        0,
        Method::ZoneToPlainDateTime,
    )?;
    declare(heap, proto, "toInstant", 0, Method::ZoneToInstant)?;
    declare(heap, proto, "withTimeZone", 1, Method::ZoneWithTimeZone)?;
    declare(heap, proto, "withCalendar", 1, Method::ZoneWithCalendar)?;
    declare(heap, proto, "toString", 0, Method::ZoneToString)?;
    declare(heap, proto, "toJSON", 0, Method::ZoneToJSON)?;
    declare(heap, proto, "toLocaleString", 0, Method::ZoneToLocaleString)?;
    declare(heap, proto, "valueOf", 0, Method::ZoneValueOf)?;
    declare(heap, proto, "startOfDay", 0, Method::ZoneStartOfDay)?;
    declare(heap, proto, "with", 1, Method::ZoneWith)?;
    declare(heap, proto, "add", 1, Method::ZoneAdd)?;
    declare(heap, proto, "subtract", 1, Method::ZoneSubtract)?;
    declare(heap, proto, "until", 1, Method::ZoneUntil)?;
    declare(heap, proto, "since", 1, Method::ZoneSince)?;
    declare(heap, proto, "round", 1, Method::ZoneRound)?;
    declare(heap, proto, "withPlainTime", 0, Method::ZoneWithPlainTime)?;
    declare(heap, proto, "equals", 1, Method::ZoneEquals)?;
    declare(
        heap,
        proto,
        "getTimeZoneTransition",
        1,
        Method::ZoneTransition,
    )?;
    declare(heap, ctor, "from", 1, Method::ZoneFrom)?;
    declare(heap, ctor, "compare", 2, Method::ZoneCompare)?;
    put(heap, ns, "ZonedDateTime", Value::Object(ctor), METHOD)?;
    put(
        heap,
        registry,
        "Temporal.ZonedDateTime.prototype",
        Value::Object(proto),
        FIXED,
    )?;
    let ctor = callable(heap, "PlainDateTime", 3, Method::PlainDateTime)?;
    let proto = heap.object()?;
    symbols::tag(heap, registry, proto, "Temporal.PlainDateTime")?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    binary::getter(heap, proto, "calendarId", Method::CivilCalendarId)?;
    binary::getter(heap, proto, "era", Method::CivilEra)?;
    binary::getter(heap, proto, "eraYear", Method::CivilEraYear)?;
    binary::getter(heap, proto, "year", Method::CivilYear)?;
    binary::getter(heap, proto, "month", Method::CivilMonth)?;
    binary::getter(heap, proto, "monthCode", Method::CivilMonthCode)?;
    binary::getter(heap, proto, "day", Method::CivilDay)?;
    binary::getter(heap, proto, "dayOfWeek", Method::CivilDayOfWeek)?;
    binary::getter(heap, proto, "dayOfYear", Method::CivilDayOfYear)?;
    binary::getter(heap, proto, "weekOfYear", Method::CivilWeekOfYear)?;
    binary::getter(heap, proto, "yearOfWeek", Method::CivilYearOfWeek)?;
    binary::getter(heap, proto, "daysInWeek", Method::CivilDaysInWeek)?;
    binary::getter(heap, proto, "daysInMonth", Method::CivilDaysInMonth)?;
    binary::getter(heap, proto, "daysInYear", Method::CivilDaysInYear)?;
    binary::getter(heap, proto, "monthsInYear", Method::CivilMonthsInYear)?;
    binary::getter(heap, proto, "inLeapYear", Method::CivilInLeapYear)?;
    binary::getter(heap, proto, "hour", Method::CivilHour)?;
    binary::getter(heap, proto, "minute", Method::CivilMinute)?;
    binary::getter(heap, proto, "second", Method::CivilSecond)?;
    binary::getter(heap, proto, "millisecond", Method::CivilMillisecond)?;
    binary::getter(heap, proto, "microsecond", Method::CivilMicrosecond)?;
    binary::getter(heap, proto, "nanosecond", Method::CivilNanosecond)?;
    declare(heap, ctor, "from", 1, Method::CivilFrom)?;
    declare(heap, ctor, "compare", 2, Method::CivilCompare)?;
    declare(heap, proto, "withCalendar", 1, Method::CivilWithCalendar)?;
    declare(heap, proto, "withPlainTime", 0, Method::CivilWithPlainTime)?;
    declare(heap, proto, "equals", 1, Method::CivilEquals)?;
    declare(heap, proto, "toString", 0, Method::CivilToString)?;
    declare(
        heap,
        proto,
        "toLocaleString",
        0,
        Method::CivilToLocaleString,
    )?;
    declare(heap, proto, "toJSON", 0, Method::CivilToJSON)?;
    declare(heap, proto, "valueOf", 0, Method::CivilValueOf)?;
    declare(heap, proto, "toPlainDate", 0, Method::CivilToPlainDate)?;
    declare(heap, proto, "toPlainTime", 0, Method::CivilToPlainTime)?;
    declare(heap, proto, "with", 1, Method::CivilWith)?;
    declare(heap, proto, "add", 1, Method::CivilAdd)?;
    declare(heap, proto, "subtract", 1, Method::CivilSubtract)?;
    declare(heap, proto, "until", 1, Method::CivilUntil)?;
    declare(heap, proto, "since", 1, Method::CivilSince)?;
    declare(heap, proto, "round", 1, Method::CivilRound)?;
    declare(heap, proto, "toZonedDateTime", 1, Method::CivilZone)?;
    put(heap, ns, "PlainDateTime", Value::Object(ctor), METHOD)?;
    put(
        heap,
        registry,
        "Temporal.PlainDateTime.prototype",
        Value::Object(proto),
        FIXED,
    )?;
    let ctor = callable(heap, "PlainYearMonth", 2, Method::PlainYearMonth)?;
    let proto = heap.object()?;
    symbols::tag(heap, registry, proto, "Temporal.PlainYearMonth")?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    put(heap, ns, "PlainYearMonth", Value::Object(ctor), METHOD)?;
    put(
        heap,
        registry,
        "Temporal.PlainYearMonth.prototype",
        Value::Object(proto),
        FIXED,
    )?;
    binary::getter(heap, proto, "calendarId", Method::YmCalendarId)?;
    binary::getter(heap, proto, "era", Method::YmEra)?;
    binary::getter(heap, proto, "eraYear", Method::YmEraYear)?;
    binary::getter(heap, proto, "year", Method::YmYear)?;
    binary::getter(heap, proto, "month", Method::YmMonth)?;
    binary::getter(heap, proto, "monthCode", Method::YmMonthCode)?;
    binary::getter(heap, proto, "daysInMonth", Method::YmDaysInMonth)?;
    binary::getter(heap, proto, "daysInYear", Method::YmDaysInYear)?;
    binary::getter(heap, proto, "monthsInYear", Method::YmMonthsInYear)?;
    binary::getter(heap, proto, "inLeapYear", Method::YmInLeapYear)?;
    declare(heap, ctor, "from", 1, Method::YmFrom)?;
    declare(heap, proto, "equals", 1, Method::YmEquals)?;
    declare(heap, proto, "toString", 0, Method::YmToString)?;
    declare(heap, proto, "toJSON", 0, Method::YmToJSON)?;
    declare(heap, proto, "toLocaleString", 0, Method::YmToLocaleString)?;
    declare(heap, proto, "valueOf", 0, Method::YmValueOf)?;
    declare(heap, proto, "toPlainDate", 1, Method::YmToPlainDate)?;
    declare(heap, ctor, "compare", 2, Method::YmCompare)?;
    declare(heap, proto, "with", 1, Method::YmWith)?;
    declare(heap, proto, "add", 1, Method::YmAdd)?;
    declare(heap, proto, "subtract", 1, Method::YmSubtract)?;
    declare(heap, proto, "until", 1, Method::YmUntil)?;
    declare(heap, proto, "since", 1, Method::YmSince)?;
    let ctor = callable(heap, "PlainMonthDay", 2, Method::PlainMonthDay)?;
    let proto = heap.object()?;
    symbols::tag(heap, registry, proto, "Temporal.PlainMonthDay")?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    put(heap, ns, "PlainMonthDay", Value::Object(ctor), METHOD)?;
    put(
        heap,
        registry,
        "Temporal.PlainMonthDay.prototype",
        Value::Object(proto),
        FIXED,
    )?;
    binary::getter(heap, proto, "calendarId", Method::MdCalendarId)?;
    binary::getter(heap, proto, "monthCode", Method::MdMonthCode)?;
    binary::getter(heap, proto, "day", Method::MdDay)?;
    declare(heap, ctor, "from", 1, Method::MdFrom)?;
    declare(heap, proto, "equals", 1, Method::MdEquals)?;
    declare(heap, proto, "toString", 0, Method::MdToString)?;
    declare(heap, proto, "toJSON", 0, Method::MdToJSON)?;
    declare(heap, proto, "toLocaleString", 0, Method::MdToLocaleString)?;
    declare(heap, proto, "valueOf", 0, Method::MdValueOf)?;
    declare(heap, proto, "toPlainDate", 1, Method::MdToPlainDate)?;
    declare(heap, proto, "with", 1, Method::MdWith)?;
    let ctor = callable(heap, "PlainDate", 3, Method::PlainDate)?;
    let proto = heap.object()?;
    symbols::tag(heap, registry, proto, "Temporal.PlainDate")?;
    put(heap, ctor, "prototype", Value::Object(proto), FIXED)?;
    put(heap, proto, "constructor", Value::Object(ctor), METHOD)?;
    declare(heap, ctor, "from", 1, Method::PlainFrom)?;
    declare(heap, ctor, "compare", 2, Method::PlainCompare)?;
    for (name, m) in [
        ("calendarId", Method::PlainCalendarId),
        ("era", Method::PlainEra),
        ("eraYear", Method::PlainEraYear),
        ("year", Method::PlainYear),
        ("month", Method::PlainMonth),
        ("monthCode", Method::PlainMonthCode),
        ("day", Method::PlainDay),
        ("dayOfWeek", Method::PlainDayOfWeek),
        ("dayOfYear", Method::PlainDayOfYear),
        ("weekOfYear", Method::PlainWeekOfYear),
        ("yearOfWeek", Method::PlainYearOfWeek),
        ("daysInWeek", Method::PlainDaysInWeek),
        ("daysInMonth", Method::PlainDaysInMonth),
        ("daysInYear", Method::PlainDaysInYear),
        ("monthsInYear", Method::PlainMonthsInYear),
        ("inLeapYear", Method::PlainInLeapYear),
    ] {
        binary::getter(heap, proto, name, m)?;
    }
    for (name, len, m) in [
        ("withCalendar", 1, Method::PlainWithCalendar),
        ("toPlainDateTime", 0, Method::PlainCombine),
        ("with", 1, Method::PlainWith),
        ("equals", 1, Method::PlainEquals),
        ("add", 1, Method::PlainAdd),
        ("subtract", 1, Method::PlainSubtract),
        ("until", 1, Method::PlainUntil),
        ("since", 1, Method::PlainSince),
        ("toString", 0, Method::PlainToString),
        ("toJSON", 0, Method::PlainToJSON),
        ("toLocaleString", 0, Method::PlainToLocaleString),
        ("valueOf", 0, Method::PlainValueOf),
    ] {
        declare(heap, proto, name, len, m)?;
    }
    declare(heap, proto, "toZonedDateTime", 1, Method::PlainZone)?;
    declare(heap, proto, "toPlainYearMonth", 0, Method::PlainToYearMonth)?;
    declare(heap, proto, "toPlainMonthDay", 0, Method::PlainToMonthDay)?;
    put(heap, ns, "PlainDate", Value::Object(ctor), METHOD)?;
    put(
        heap,
        registry,
        "Temporal.PlainDate.prototype",
        Value::Object(proto),
        FIXED,
    )?;
    put(heap, registry, "Temporal", Value::Object(ns), FIXED)?;
    Ok(ns)
}
pub fn instant_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    namespace(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let Some(data) = heap.own(registry, &text("Temporal.Instant.prototype")?)? else {
        return Err(StorageError::Kind);
    };
    let Value::Object(proto) = data.value else {
        return Err(StorageError::Kind);
    };
    Ok(proto)
}
pub fn duration_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    namespace(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let Some(data) = heap.own(registry, &text("Temporal.Duration.prototype")?)? else {
        return Err(StorageError::Kind);
    };
    let Value::Object(proto) = data.value else {
        return Err(StorageError::Kind);
    };
    Ok(proto)
}
pub fn plain_date_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    namespace(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let Some(data) = heap.own(registry, &text("Temporal.PlainDate.prototype")?)? else {
        return Err(StorageError::Kind);
    };
    let Value::Object(proto) = data.value else {
        return Err(StorageError::Kind);
    };
    Ok(proto)
}
pub fn plain_time_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    namespace(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let Some(data) = heap.own(registry, &text("Temporal.PlainTime.prototype")?)? else {
        return Err(StorageError::Kind);
    };
    let Value::Object(proto) = data.value else {
        return Err(StorageError::Kind);
    };
    Ok(proto)
}
pub fn plain_date_time_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    namespace(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let Some(data) = heap.own(registry, &text("Temporal.PlainDateTime.prototype")?)? else {
        return Err(StorageError::Kind);
    };
    let Value::Object(proto) = data.value else {
        return Err(StorageError::Kind);
    };
    Ok(proto)
}
pub fn zoned_date_time_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    namespace(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let Some(data) = heap.own(registry, &text("Temporal.ZonedDateTime.prototype")?)? else {
        return Err(StorageError::Kind);
    };
    let Value::Object(proto) = data.value else {
        return Err(StorageError::Kind);
    };
    Ok(proto)
}
pub fn year_month_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    namespace(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let Some(data) = heap.own(registry, &text("Temporal.PlainYearMonth.prototype")?)? else {
        return Err(StorageError::Kind);
    };
    let Value::Object(proto) = data.value else {
        return Err(StorageError::Kind);
    };
    Ok(proto)
}
pub fn month_day_prototype(heap: &mut Heap) -> Result<Handle, StorageError> {
    namespace(heap)?;
    let registry = heap.realm().ok_or(StorageError::Kind)?.registry;
    let Some(data) = heap.own(registry, &text("Temporal.PlainMonthDay.prototype")?)? else {
        return Err(StorageError::Kind);
    };
    let Value::Object(proto) = data.value else {
        return Err(StorageError::Kind);
    };
    Ok(proto)
}
