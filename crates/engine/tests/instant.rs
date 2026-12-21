#[path = "support/stepped.rs"]
mod stepped;

#[test]
fn pending_family_is_explicit() {
    use ruvex_engine::{Error, Feature, evaluate_script};
    assert_eq!(
        evaluate_script("Temporal.PlainDate", 10000, 1 << 18),
        Err(Error::Unsupported(Feature::Temporal))
    );
}

#[test]
fn epoch_conversions() {
    for src in [
        "new Temporal.Instant(-1500n).round('microseconds').epochNanoseconds===-1000n&&42",
        "new Temporal.Instant(-2500n).round({smallestUnit:'microsecond',roundingMode:'halfEven'}).epochNanoseconds===-2000n&&42",
        "let n='';let r=new Temporal.Instant(41n).round({get roundingIncrement(){n+='i';return {valueOf(){n+='v';return 2}}},get roundingMode(){n+='m';return 'ceil'},get smallestUnit(){n+='u';return 'nanosecond'}});n==='ivmu'&&r.epochNanoseconds===42n&&42",
        "new Date(42).toTemporalInstant().epochMilliseconds",
        "new Temporal.Instant(-1n).epochMilliseconds===-1&&42",
        "new Temporal.Instant(8640000000000000000000n).epochNanoseconds===8640000000000000000000n&&42",
        "new Temporal.Instant(-8640000000000000000000n).epochNanoseconds===-8640000000000000000000n&&42",
        "Temporal.Instant.fromEpochMilliseconds(42).epochNanoseconds===42000000n&&42",
        "Temporal.Instant.fromEpochNanoseconds('42').epochNanoseconds===42n&&42",
        "Temporal.Instant.from('1970-01-01T01:00:00.000000042+01:00').epochNanoseconds===42n&&42",
        "new Temporal.Instant(0n).toJSON()==='1970-01-01T00:00:00Z'&&42",
        "new Temporal.Instant(42n).equals('1970-01-01T00:00:00.000000042Z')&&42",
        "let I=Temporal.Instant;I.compare(new I(1n),new I(2n))===-1&&42",
        "let I=Temporal.Instant;Temporal.Instant=null;new Date(42).toTemporalInstant() instanceof I&&42",
        "class T extends Temporal.Instant{}let x=new T(42n);x instanceof T&&x.epochNanoseconds===42n&&42",
        "try{new Temporal.Instant(8640000000000000000001n)}catch(e){e instanceof RangeError&&42}",
        "try{new Temporal.Instant(1)}catch(e){e instanceof TypeError&&42}",
        "try{new Date(NaN).toTemporalInstant()}catch(e){e instanceof RangeError&&42}",
        "try{Temporal.Instant(1n)}catch(e){e instanceof TypeError&&42}",
    ] {
        stepped::check(src)
    }
}
