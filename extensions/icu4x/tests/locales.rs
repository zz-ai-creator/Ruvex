#![cfg(feature = "intl-bundled")]
use ruvex_icu4x::{
    Icu4x,
    engine::{Progress, Task, Value, compile_script},
};

fn verify(source: &str) {
    let p = compile_script(source).unwrap();
    for fuel in [1, 10000] {
        let mut task = Task::start(&p, 1 << 18).unwrap();
        assert!(!task.has_locale_provider());
        task.enable_intl(&Icu4x).unwrap();
        assert!(task.has_locale_provider());
        assert!(!task.has_temporal_provider());
        assert!(task.enable_intl(&Icu4x).is_err());
        let mut done = false;
        for _ in 0..10000 {
            match task.resume(&mut { fuel }) {
                Progress::Paused => {
                    task.collect().unwrap();
                }
                Progress::Done(Value::Number(42.)) => {
                    done = true;
                    break;
                }
                x => panic!("{source}: {x:?}"),
            }
        }
        assert!(done);
    }
}

#[test]
fn gated_by_task() {
    let p = compile_script("typeof Intl==='undefined'&&42").unwrap();
    let mut task = Task::start(&p, 1 << 18).unwrap();
    assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Number(42.)));
    verify("Intl.getCanonicalLocales('EN-us')[0]==='en-US'&&42");
    verify("globalThis.Intl===Intl && Object.prototype.toString.call(Intl)==='[object Intl]'&&42");
}
#[test]
fn canonical_lists() {
    verify(
        "var f=Intl.getCanonicalLocales; f(false).length===0&&f(Symbol('foo')).length===0&&f(1).length===0&&42",
    );
    verify(
        "var f=Intl.getCanonicalLocales;Number.prototype[0]='en-US';Number.prototype.length=1;f(NaN)[0]==='en-US'&&42",
    );

    verify(
        "Number.prototype[0]='fr'; Number.prototype.length=1; Intl.getCanonicalLocales(1)[0]==='fr'&&42",
    );
    verify("Intl.getCanonicalLocales(undefined).length===0&&42");
    verify(
        "let n=0; try {Intl.getCanonicalLocales([false])} catch(e){if(e instanceof TypeError)n=42} n",
    );

    verify(
        "Intl.getCanonicalLocales(['fr-fr','EN-us','en-US','iw']).join(',')==='fr-FR,en-US,he'&&42",
    );
    verify(
        "let n=0;let x={get length(){n++;return 3},get 1(){n++;return {toString(){n++;return 'en-gb'}}}};Intl.getCanonicalLocales(x)[0]==='en-GB'&&n===3&&42",
    );
    verify(
        "let x=0;try{Intl.getCanonicalLocales('en_US')}catch(e){if(e instanceof RangeError)x=42}x",
    );
}

#[test]
fn reject_malformed_extensions_and_preserve_private_use() {
    use ruvex_icu4x::engine::LocaleProvider;
    for invalid in [
        "en-x",
        "de-a",
        "en-u-ca-gregory-U-nu-latn",
        "de-x-",
        "en-a-u-ca",
    ] {
        assert_eq!(Icu4x.canonicalize(invalid), None);
    }
    assert_eq!(Icu4x.canonicalize("en-x-a-a").as_deref(), Some("en-x-a-a"));
}

#[test]
fn aliases_respect_field_and_extension_boundaries() {
    use ruvex_icu4x::engine::LocaleProvider;
    for (input, expected) in [
        (
            "FR-u-ms-imperial-ca-islamicc",
            "fr-u-ca-islamic-civil-ms-uksystem",
        ),
        (
            "en-u-tz-eire-ks-primary-kn-yes",
            "en-u-kn-ks-level1-tz-iedub",
        ),
        ("de-u-kf-yes-x-m0-names", "de-u-kf-yes-x-m0-names"),
        ("ar-t-iw-m0-names-u-tz-uct", "ar-t-he-m0-prprname-u-tz-utc"),
        (
            "ABCDE-Latn-us-u-ca-ethiopic-amete-alem",
            "abcde-Latn-US-u-ca-ethioaa",
        ),
        ("en-x-t-root", "en-x-t-root"),
        ("es-t-en-us-d0-abc-m0-true", "es-t-en-us-d0-abc-m0-true"),
    ] {
        assert_eq!(
            Icu4x.canonicalize(input).as_deref(),
            Some(expected),
            "{input}"
        );
        assert_eq!(Icu4x.canonicalize(expected).as_deref(), Some(expected));
    }
    for bad in [
        "en-t-root",
        "en-t-en-us-latn",
        "en-t-m0-a0-abc",
        "de-t-en-d0-x-abc",
        "abcd1",
    ] {
        assert_eq!(Icu4x.canonicalize(bad), None, "{bad}");
    }
    verify("Intl.getCanonicalLocales(['de-u-kn-yes','DE-u-kn','de-u-kn-true']).length===1&&42");
}

#[test]
fn locale_instances_are_branded_and_resumable() {
    verify(
        "let l=new Intl.Locale('en-gb',{calendar:'gregory'});l instanceof Intl.Locale && l.toString()==='en-GB-u-ca-gregory'&&l.calendar==='gregory'&&l.region==='GB'&&l.language==='en'&&42",
    );
    verify(
        "let l=new Intl.Locale('de');l.toString=()=>{throw 1};Object.freeze(l);Intl.getCanonicalLocales([l,new Intl.Locale(l) ]).join()==='de'&&42",
    );
    verify(
        "let n=0;let opts={get language(){n++;return {toString(){n++;return 'fr'}}},get numeric(){n++;return true}};let l=new Intl.Locale('en-US-x-test',opts);n===3&&l.numeric&&l.baseName==='fr-US'&&l.toString()==='fr-US-u-kn-x-test'&&42",
    );
    verify(
        "let n=0;for(let x of [{},Intl.Locale.prototype,new Proxy(new Intl.Locale('en'),{})]){try{Intl.Locale.prototype.toString.call(x)}catch(e){if(e instanceof TypeError)n++}}n===3&&42",
    );
    verify(
        "class L extends Intl.Locale{}let l=new L('ja',{script:'Jpan',region:'JP'});l instanceof L&&l.script==='Jpan'&&l.toString()==='ja-Jpan-JP'&&42",
    );
}

#[test]
fn locale_options_replace_variants_without_touching_extensions() {
    verify(
        "let l=new Intl.Locale('de-Latn-DE-fonipa-u-fw-wed-x-app',{variants:'oxendict-1996',firstDayOfWeek:7});l.variants==='1996-oxendict'&&l.firstDayOfWeek==='sun'&&l.toString()==='de-Latn-DE-1996-oxendict-u-fw-sun-x-app'&&42",
    );
    verify(
        "let n=0;try{new Intl.Locale('en',{variants:'abcd'})}catch(e){if(e instanceof RangeError)n=42}n",
    );
}

#[test]
fn likely_subtags_keep_extensions_and_use_intrinsic_prototype() {
    verify(
        "new Intl.Locale('und-150').maximize().toString()==='en-Latn-150'&&new Intl.Locale('und').minimize().toString()==='en'&&42",
    );
    verify(
        "new Intl.Locale('und').getTextInfo().direction==='ltr'&&new Intl.Locale('ar-Zzzz').getTextInfo().direction===undefined&&42",
    );
    verify(
        "let l=new Intl.Locale('zh-TW-u-ca-gregory-x-app');let m=l.maximize();m!==l&&m.toString()==='zh-Hant-TW-u-ca-gregory-x-app'&&m.minimize().toString()===l.toString()&&42",
    );
    verify(
        "class L extends Intl.Locale{}let l=new L('de-1996');let p=Intl.Locale.prototype;Intl.Locale=null;let m=l.maximize();Object.getPrototypeOf(m)===p&&m.toString()==='de-Latn-DE-1996'&&42",
    );
    verify("let l=new Intl.Locale('abcdefgh');let m=l.maximize();m!==l&&m.script===undefined&&42");
    verify(
        "let n=0;for(let f of ['maximize','minimize']){try{Intl.Locale.prototype[f].call({})}catch(e){if(e instanceof TypeError)n++}}n===2&&42",
    );
}

#[test]
fn text_info_uses_script_and_returns_fresh_objects() {
    verify(
        "let l=new Intl.Locale('ar');let a=l.getTextInfo();a.direction='changed';l.getTextInfo().direction==='rtl'&&new Intl.Locale('ar-Latn').getTextInfo().direction==='ltr'&&42",
    );
    verify(
        "let a=new Intl.Locale('abcdefgh').getTextInfo();Object.hasOwn(a,'direction')&&a.direction===undefined&&new Intl.Locale('abcdefgh-Arab').getTextInfo().direction==='rtl'&&42",
    );
}

#[test]
fn region_preferences_use_overrides_and_return_independent_results() {
    verify(
        "let l=new Intl.Locale('fa-JP-u-rg-thzzzz-sd-inka');let a=l.getCalendars();a[0]='x';l.getCalendars()[0]==='buddhist'&&42",
    );
    verify(
        "new Intl.Locale('fr-CA').getHourCycles()[0]==='h23'&&new Intl.Locale('en-CA').getHourCycles()[0]==='h12'&&42",
    );
    verify(
        "let l=new Intl.Locale('fa-u-sd-inka-fw-wed');let w=l.getWeekInfo();w.firstDay===3&&w.weekend.join()==='7'&&42",
    );
    verify(
        "let w=new Intl.Locale('en-US-u-rg-afzzzz').getWeekInfo();w.firstDay===6&&w.weekend.join()==='4,5'&&42",
    );
}

#[test]
fn locale_lists_use_explicit_preferences_and_return_new_arrays() {
    verify(
        "let l=new Intl.Locale('en-US-u-nu-arab-co-phonebk');l.getNumberingSystems().join()==='arab'&&l.getCollations().join()==='phonebk'&&42",
    );
    verify(
        "let l=new Intl.Locale('de-u-nu-true');l.getNumberingSystems().length===1&&l.getNumberingSystems()[0]===''&&42",
    );
    verify(
        "let l=new Intl.Locale('en-US');let z=l.getTimeZones();z.includes('America/New_York')&&z.join()===z.sort().join()&&z!==l.getTimeZones()&&new Intl.Locale('en').getTimeZones()===undefined&&42",
    );
    verify(
        "let de=new Intl.Locale('de');let c=de.getCollations();c.includes('phonebk')&&c.join()===c.sort().join()&&new Intl.Locale('hi').getNumberingSystems().includes('deva')&&42",
    );
    verify(
        "let n=0;for(let k of ['getTimeZones','getNumberingSystems','getCollations']){try{Intl.Locale.prototype[k].call({})}catch(e){if(e instanceof TypeError)n++}}n===3&&42",
    );
}

#[test]
fn locale_preferences_respect_extension_boundaries_and_prefixes() {
    verify("new Intl.Locale('de-XX-x-u-co-fake').getCollations().includes('phonebk')&&42");
    verify("new Intl.Locale('qfz-u-co-abc-def-nu-true').getCollations().join()==='abc-def'&&42");
    verify("new Intl.Locale('und-SA').getNumberingSystems().join()==='latn'&&42");
    verify("new Intl.Locale('qfz').getCollations().join()==='emoji,eor'&&42");
    verify("new Intl.Locale('ar-SA-abcde').getNumberingSystems()[0]==='arab'&&42");
}

#[test]
fn services_resolve_once_and_retain_private_state() {
    verify(
        "let n=0;let a=Intl.NumberFormat.supportedLocalesOf(['und-SA','de','DE','fr-u-nu-latn'],{get localeMatcher(){n++;return 'lookup'}});n===1&&a.join()==='de,fr-u-nu-latn'&&42",
    );
    verify(
        "let seq='';let c=new Intl.Collator(['qfz','de'],{get localeMatcher(){seq+='a';return 'lookup'},get collation(){seq+='b';return 'phonebk'}});let r=c.resolvedOptions();r.collation='x';seq==='ab'&&c.resolvedOptions().collation==='phonebk'&&r.locale==='de'&&42",
    );
    verify("let nf=Intl.NumberFormat('ar-SA'); nf.resolvedOptions().numberingSystem==='arab'&&42");
    verify(
        "let x=0;try{Intl.Collator.supportedLocalesOf('en',{get localeMatcher(){throw 42}})}catch(e){x=e}x",
    );
    verify(
        "let x=0;try{Intl.NumberFormat.prototype.resolvedOptions.call(new Intl.Collator())}catch(e){if(e instanceof TypeError)x=42}x",
    );
}

#[test]
fn collator_option_precedence_and_order() {
    verify(
        "Intl.Collator('cu').resolvedOptions().caseFirst==='upper'&&Intl.Collator('th').resolvedOptions().ignorePunctuation&&42",
    );
    verify(
        "let seen=[];let opts=new Proxy({numeric:false,caseFirst:'upper'},{get(t,k){seen.push(k);return t[k]}});let r=Intl.Collator('de-u-co-phonebk-kf-lower-kn',opts).resolvedOptions();seen.join()==='usage,localeMatcher,collation,numeric,caseFirst,sensitivity,ignorePunctuation'&&r.locale==='de-u-co-phonebk'&&!r.numeric&&r.caseFirst==='upper'&&42",
    );
    verify(
        "let r=new Intl.Collator('en-u-kf-upper-kn',{caseFirst:'upper',numeric:true}).resolvedOptions();r.locale==='en-u-kf-upper-kn'&&r.numeric&&r.caseFirst==='upper'&&42",
    );
    verify(
        "let x=0;try{Intl.Collator('en',{usage:'invalid',get localeMatcher(){throw 0}})}catch(e){if(e instanceof RangeError)x=42}x",
    );
}

#[test]
fn compare_keeps_its_record_and_converts_left_to_right() {
    verify(
        "let f=Intl.Collator('de',{usage:'search',sensitivity:'base'}).compare;f('\\u00f6','oe')===0&&f('\\u00fc','ue')===0&&42",
    );
    verify(
        "let f=Intl.Collator('en').compare;let n=0;try{f({toString(){throw 42}},{toString(){n++;return 'b'}})}catch(e){if(e===42&&n===0)n=42}n",
    );

    verify(
        "let c=new Intl.Collator('en',{numeric:true});let f=c.compare;let stable=f===c.compare;c=null;stable&&f.call(null,'2','10')<0&&f('\\u00e9','e\\u0301')===0&&42",
    );
    verify(
        "let f=Intl.Collator('en').compare;let log='';let a={toString(){log+='a';return 'a'}},b={toString(){log+='b';return 'b'}};f(a,b)<0&&log==='ab'&&42",
    );
    verify(
        "let f=Intl.Collator('de',{collation:'phonebk',sensitivity:'base'}).compare;f('\\u00c4','AE')===0&&42",
    );
    verify("let f=Intl.Collator('en',{ignorePunctuation:true}).compare;f('ab','a-b')===0&&42");
}

#[test]
fn bound_decimal_format_preserves_precision_and_receiver() {
    verify(
        "let n=Intl.NumberFormat('de');let f=n.format;let stable=n.format===f;n=null;stable&&f.call(null,12345.125)==='12.345,125'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en',{useGrouping:false}).format;f(9007199254740993n)==='9007199254740993'&&f('9007199254740993.125')==='9007199254740993.125'&&f(-0)==='-0'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en',{minimumIntegerDigits:3,minimumFractionDigits:2,maximumFractionDigits:2,roundingMode:'halfEven'}).format;f(2.125)==='002.12'&&f(2.135)==='002.14'&&42",
    );
    verify(
        "let n=0;let f=Intl.NumberFormat('en',{maximumFractionDigits:1}).format;f({valueOf(){n++;return -1.25}})==='-1.3'&&n===1&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en',{minimumFractionDigits:2,trailingZeroDisplay:'stripIfInteger',signDisplay:'always'}).format;f(3)==='+3'&&f(3.5)==='+3.50'&&42",
    );
}

#[test]
fn decimal_metadata_and_rounding_boundaries() {
    verify(
        "let r=new Intl.NumberFormat('ja',{style:'currency',currency:'jpy'}).resolvedOptions();r.minimumFractionDigits===0&&r.maximumFractionDigits===0&&r.currency==='JPY'&&42",
    );
    verify(
        "let r=new Intl.NumberFormat('en',{style:'currency',currency:'KWD',maximumFractionDigits:2}).resolvedOptions();r.minimumFractionDigits===2&&r.maximumFractionDigits===2&&42",
    );
    verify(
        "let x=0;try{new Intl.NumberFormat('en',{minimumFractionDigits:4,maximumFractionDigits:3})}catch(e){if(e instanceof RangeError)x=42}x",
    );
    verify(
        "let f=Intl.NumberFormat('en',{maximumFractionDigits:0,roundingMode:'halfCeil'}).format;f(-2.5)==='-2'&&f(2.5)==='3'&&42",
    );
}

#[test]
fn decimal_parts_are_fresh_and_reconstruct_the_output() {
    verify(
        "let f=Intl.NumberFormat('en');let a=f.formatToParts(-1234567.8);a.map(p=>p.type).join()==='minusSign,integer,group,integer,group,integer,decimal,fraction'&&a.map(p=>p.value).join('')==='-1,234,567.8'&&Object.keys(a[0]).join()==='type,value'&&a[0]!==f.formatToParts(-1)[0]&&42",
    );
    verify(
        "let ok=true;for(let tag of ['ar-SA','hi-IN','fr','de','en']){let f=Intl.NumberFormat(tag,{signDisplay:'always'});for(let v of [-0,NaN,Infinity,-Infinity,1234567.125,9007199254740993n]){if(f.formatToParts(v).map(p=>p.value).join('')!==f.format(v))ok=false}}ok&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en');let hits=0;try{f.formatToParts.call({},{valueOf(){hits++}})}catch(e){if(e instanceof TypeError&&hits===0)hits=42}hits",
    );
}

#[test]
fn significant_rounding_accounts_for_carry_and_priority() {
    verify(
        "let f=Intl.NumberFormat('en',{minimumSignificantDigits:3,maximumSignificantDigits:3});f.format(0)==='0.00'&&f.format(9.999)==='10.0'&&f.format(0.001)==='0.00100'&&f.formatToParts(9.999).map(p=>p.value).join('')==='10.0'&&42",
    );
    verify(
        "let f=p=>Intl.NumberFormat('en',{maximumSignificantDigits:2,maximumFractionDigits:2,roundingPriority:p}).format(123.456);f('morePrecision')==='123.46'&&f('lessPrecision')==='120'&&42",
    );
}

#[test]
fn percent_and_exponent_parts_use_locale_patterns() {
    verify(
        "let f=Intl.NumberFormat('de',{style:'percent'});f.format(0.125)==='13\\u00a0%'&&f.formatToParts(.125).map(p=>p.type).join()==='integer,literal,percentSign'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('tr',{style:'percent'});f.format(-.25)==='-%25'&&f.formatToParts(-.25).map(p=>p.type).join()==='minusSign,percentSign,integer'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en',{notation:'engineering',maximumFractionDigits:0});f.format(999.9)==='1E3'&&f.format(0.012)==='12E-3'&&f.format(0)==='0E0'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en',{notation:'scientific',style:'percent',maximumFractionDigits:2});let p=f.formatToParts(.000125);p.map(i=>i.type).join()==='integer,decimal,fraction,exponentSeparator,exponentMinusSign,exponentInteger,percentSign'&&p.map(i=>i.value).join('')==='1.25E-2%'&&42",
    );
}

#[test]
fn locale_aliases_use_localized_special_values() {
    verify(
        "let f=Intl.NumberFormat('zh-TW',{notation:'scientific'});f.format(NaN)==='\\u975e\\u6578\\u503c'&&f.formatToParts(-Infinity).map(p=>p.type).join()==='minusSign,infinity'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('de',{style:'percent'});f.formatToParts(NaN).map(p=>p.type).join()==='nan,literal,percentSign'&&42",
    );
}

#[test]
fn compact_patterns_and_increment_rounding() {
    verify(
        "let f=Intl.NumberFormat('en',{notation:'compact'});f.format(1200)==='1.2K'&&f.format(999999)==='1M'&&f.formatToParts(1200).map(p=>p.type).join()==='integer,decimal,fraction,compact'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en',{minimumFractionDigits:2,maximumFractionDigits:2,roundingIncrement:25});f.format('1.125')==='1.25'&&f.format('-1.124')==='-1.00'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en',{roundingIncrement:2500,useGrouping:false});f.format(3750)==='5000'&&42",
    );
}

#[test]
fn currency_patterns_apply_after_rounding() {
    verify(
        "let f=Intl.NumberFormat('en-US',{style:'currency',currency:'USD',currencySign:'accounting'});f.format(-0.001)==='($0.00)'&&f.formatToParts(-10).map(p=>p.type).join()==='literal,currency,integer,decimal,fraction,literal'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('de-DE',{style:'currency',currency:'EUR'});f.format(12.5)==='12,50\\u00a0\\u20ac'&&42",
    );
}

#[test]
fn unit_patterns_use_rounded_plurals_and_preserve_scale() {
    verify(
        "let f=Intl.NumberFormat('en',{style:'unit',unit:'meter',unitDisplay:'long',maximumFractionDigits:0});f.format(1.2)==='1 meter'&&f.format(2)==='2 meters'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en',{style:'unit',unit:'percent'});f.format(12)==='12%'&&f.formatToParts(12)[1].type==='unit'&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en',{style:'unit',unit:'kilometer-per-hour'});f.format(55)==='55 km/h'&&42",
    );
}

#[test]
fn ranges_keep_sources_and_resumable_coercions() {
    verify(
        "let n=Intl.NumberFormat('en',{maximumFractionDigits:0});let seq='';let a={valueOf(){seq+='a';return 2.9}},b={valueOf(){seq+='b';return 3.1}};let p=n.formatRangeToParts(a,b);seq==='ab'&&p.every(x=>x.source==='shared')&&p.map(x=>x.value).join('')===n.formatRange(3,3)&&42",
    );
    verify(
        "let n=Intl.NumberFormat('en');let p=n.formatRangeToParts(3n,1n);p.map(x=>x.source).join()==='startRange,shared,endRange'&&p.map(x=>x.value).join('')===n.formatRange(3n,1n)&&42",
    );
    verify("let x=0;try{Intl.NumberFormat().formatRange(NaN,{valueOf(){throw 42}})}catch(e){x=e}x");
    verify(
        "let x=0;try{Intl.NumberFormat().formatRange({valueOf(){x++;return 1}},undefined)}catch(e){if(e instanceof TypeError&&x===0)x=42}x",
    );
}

#[test]
fn positive_exponents_and_early_option_errors() {
    verify(
        "let f=Intl.NumberFormat('en',{useGrouping:false});f.format(1e35)==='1'+'0'.repeat(35)&&f.format('1234567890123456789E+2')==='123456789012345678900'&&42",
    );
    verify(
        "let x=0;try{Intl.NumberFormat('en',{style:'currency',get unit(){throw 1}})}catch(e){if(e instanceof TypeError)x=42}x",
    );
    verify("Intl.NumberFormat('en',true).format(3)==='3'&&42");
}

#[test]
fn scalar_locale_formatting_uses_the_installed_provider() {
    verify(
        "let opt={numberingSystem:'arab'};let f=Intl.NumberFormat('en',opt);f.resolvedOptions().numberingSystem==='arab'&&f.format(12)==='\\u0661\\u0662'&&(12).toLocaleString('en',opt)===f.format(12)&&42",
    );
    verify(
        "let n=0;let s=Object(1234567890123456789n).toLocaleString('de',{get useGrouping(){n++;return true}});n===1&&s==='1.234.567.890.123.456.789'&&42",
    );
    verify(
        "let opts={style:'unit',unit:'meter',unitDisplay:'long'};new Number(2).toLocaleString('en',opts)==='2 meters'&&42",
    );
    verify(
        "let n=0;try{Number.prototype.toLocaleString.call(1n,'en',{get style(){n++}})}catch(e){if(e instanceof TypeError&&n===0)n=42}n",
    );
    verify(
        "let f=Intl.NumberFormat('en-u-nu-arab',{numberingSystem:'invalid'});f.resolvedOptions().locale==='en-u-nu-arab'&&Intl.NumberFormat('en-u-nu-arab',{numberingSystem:'thai'}).resolvedOptions().locale==='en'&&42",
    );
}

#[test]
fn decimal_fallback_preserves_digit_parts() {
    verify(
        "['ar-EG','fa','bn'].every(tag=>Intl.NumberFormat(tag,{numberingSystem:'fullwide'}).format(1)==='\\uff11')&&42",
    );
    verify(
        "let f=Intl.NumberFormat('en-u-nu-fullwide');let p=f.formatToParts(12.3);p[0].value==='\\uff11\\uff12'&&p[2].value==='\\uff13'&&f.format(12.3)==='\\uff11\\uff12.\\uff13'&&42",
    );
    verify(
        "Intl.NumberFormat('en',{numberingSystem:'ahom'}).format(0).codePointAt(0)===0x11730&&42",
    );
}

#[test]
fn chained_number_format_checks_prototypes_and_descriptors() {
    verify(
        "let F=Intl.NumberFormat,x=Object.create(F.prototype);let y=F.call(x,'en');let s=Object.getOwnPropertySymbols(x)[0],d=Object.getOwnPropertyDescriptor(x,s);x===y&&s.description==='IntlLegacyConstructedSymbol'&&!d.enumerable&&!d.configurable&&!d.writable&&x.format===d.value.format&&x.resolvedOptions().locale==='en'&&42",
    );
    verify(
        "let F=Intl.NumberFormat,x=Object.create(F.prototype);F.call(x);let n=0;try{F.call(x)}catch(e){if(e instanceof TypeError)n++}try{x.formatToParts(1)}catch(e){if(e instanceof TypeError)n++}n===2&&42",
    );
    verify(
        "let F=Intl.NumberFormat,n=0,x=new Proxy(Object.create(F.prototype),{defineProperty(t,k,d){n++;return Reflect.defineProperty(t,k,d)},getPrototypeOf(t){n++;return F.prototype}});F.call(x,'en')===x&&x.format(12)==='12'&&n===3&&42",
    );
}

#[test]
fn plural_rules_respect_precision_and_range_coercion() {
    verify(
        "let p=new Intl.PluralRules('en');p.select(1)==='one'&&p.select(1.1)==='other'&&p.select(Infinity)==='other'&&p.selectRange(1,1)==='one'&&p.selectRange(1,2)==='other'&&42",
    );
    verify(
        "let p=new Intl.PluralRules('en',{type:'ordinal'});p.select(22)==='two'&&p.select(13)==='other'&&p.resolvedOptions().pluralCategories.join(',')==='one,two,few,other'&&42",
    );
    verify(
        "let p=new Intl.PluralRules('en',{minimumFractionDigits:1,get style(){throw 1}});p.select(1)==='other'&&p.resolvedOptions().minimumFractionDigits===1&&42",
    );
    verify("let p=new Intl.PluralRules('ru');p.select(2)==='few'&&p.select(5)==='many'&&42");
    verify(
        "let p=new Intl.PluralRules('en'),n=0;let a={valueOf(){n++;return 1}},b={valueOf(){n++;return 2}};p.selectRange(a,b)==='other'&&n===2&&42",
    );
    verify(
        "let n=0;try{Intl.PluralRules()}catch(e){if(e instanceof TypeError)n++}try{new Intl.PluralRules('en').selectRange(NaN,2)}catch(e){if(e instanceof RangeError)n++}n===2&&42",
    );
}

#[test]
fn supplemental_plural_categories_and_compact_exponents() {
    verify(
        "let p=new Intl.PluralRules('gv-IM');p.select(11)==='one'&&p.select(22)==='two'&&p.select(40)==='few'&&p.select(1.1)==='many'&&p.select(9)==='other'&&42",
    );
    verify(
        "let p=new Intl.PluralRules('kw',{type:'ordinal'});p.select(21)==='one'&&p.select(105)==='many'&&p.select(9)==='other'&&42",
    );
    verify(
        "let p=new Intl.PluralRules('fr',{notation:'compact'});p.select(1.5e6)==='many'&&new Intl.PluralRules('fr').select(1.5e6)==='other'&&42",
    );
    verify(
        "let p=new Intl.PluralRules('en',{minimumFractionDigits:1,trailingZeroDisplay:'stripIfInteger'});p.select(1)==='one'&&42",
    );
}

#[test]
fn date_time_fields_and_transitions() {
    verify(
        "let f=new Intl.DateTimeFormat('en-US',{timeZone:'UTC'});f.format(0)==='1/1/1970'&&f.format===f.format&&f.formatToParts(0).map(x=>x.value).join('')===f.format(0)&&42",
    );
    verify(
        "let f=Intl.DateTimeFormat('en-US',{timeZone:'us/eastern',hourCycle:'h23',hour:'2-digit',minute:'2-digit'});f.resolvedOptions().timeZone==='US/Eastern'&&f.format(1710053999000)==='01:59'&&f.format(1710054000000)==='03:00'&&42",
    );
    verify(
        "let n=0;let f=new Intl.DateTimeFormat('en-US',{get timeZone(){n++;return '-05'}});f.format({valueOf(){n++;return 0}})==='12/31/1969'&&n===2&&42",
    );
    verify(
        "let n=0;try{new Intl.DateTimeFormat('en',{timeZone:'Nowhere/Zone'})}catch(e){if(e instanceof RangeError)n++}try{Intl.DateTimeFormat().format(NaN)}catch(e){if(e instanceof RangeError)n++}n===2&&42",
    );
}

#[test]
fn date_intervals_tag_parts_and_resume_coercions() {
    verify(
        "let f=Intl.DateTimeFormat('en-US',{timeZone:'UTC'}),p=f.formatRangeToParts(0,86400000);p.map(x=>x.value).join('')===f.formatRange(0,86400000)&&p.some(x=>x.source==='startRange')&&p.some(x=>x.source==='endRange')&&p.some(x=>x.source==='shared')&&42",
    );
    verify(
        "let f=Intl.DateTimeFormat('de');f.formatRange(0,0)===f.format(0)&&f.formatRangeToParts(0,0).every(x=>x.source==='shared')&&42",
    );
    verify(
        "let f=Intl.DateTimeFormat('en-US',{hour:'2-digit',minute:'2-digit',hourCycle:'h23',timeZone:'America/New_York'});let p=f.formatRangeToParts(1710053999000,1710054000000);p.some(x=>x.type==='hour'&&x.source==='startRange'&&x.value==='01')&&p.some(x=>x.type==='hour'&&x.source==='endRange'&&x.value==='03')&&42",
    );
    verify(
        "let f=new Intl.DateTimeFormat(),n='';let a={valueOf(){n+='a';return 0}},b={valueOf(){n+='b';return 86400000}};f.formatRange(a,b);n==='ab'&&42",
    );
    verify(
        "let f=Intl.DateTimeFormat(),n=0;try{f.formatRange(0)}catch(e){if(e instanceof TypeError)n++}try{f.formatRangeToParts(NaN,0)}catch(e){if(e instanceof RangeError)n++}n===2&&42",
    );
}

#[test]
fn interval_precision_uses_visible_fields() {
    verify(
        "let f=Intl.DateTimeFormat('en',{minute:'numeric',second:'numeric',fractionalSecondDigits:2});f.format(3723234)==='02:03.23'&&f.formatRange(3723234,3723239)===f.format(3723234)&&f.formatRangeToParts(3723234,3723239).every(x=>x.source==='shared')&&42",
    );
    verify(
        "let f=Intl.DateTimeFormat('en',{minute:'numeric',second:'numeric',fractionalSecondDigits:2});let p=f.formatRangeToParts(3723234,3723567);p.filter(x=>x.source==='startRange').map(x=>x.value).join('')==='02:03.23'&&p.filter(x=>x.source==='endRange').map(x=>x.value).join('')==='02:03.56'&&42",
    );
}

#[test]
fn temporal_inputs_preserve_wall_time_and_instant_precision() {
    verify(
        r#"let f=new Intl.DateTimeFormat("en-GB",{timeZone:"+03:00",hour:"2-digit",minute:"2-digit"});
    let t=new Temporal.PlainTime(12,34);
    t.valueOf=()=>{throw 1};
    let dt=new Temporal.PlainDateTime(2020,1,1,12,34);
    let mixed=false;
    try { f.formatRange(t,dt) } catch(e) { mixed=e instanceof TypeError }
    mixed && f.format(t)==="12:34" && f.format(dt)==="12:34" &&
    f.formatRange(t,t)===f.format(t) && f.format(new Temporal.Instant(-1n))==="02:59" && 42"#,
    );
    verify(
        r#"let f=new Intl.DateTimeFormat("en-GB",{timeZone:"-08:00",day:"2-digit",month:"2-digit",year:"numeric"});
    f.format(new Temporal.PlainDate(2024,2,29))==="29/02/2024" && 42"#,
    );
}

#[test]
fn extended_gregorian_years() {
    verify(
        r#"let f=new Intl.DateTimeFormat("en-US",{year:"numeric",timeZone:"UTC"});
 let a=-8640000000000000, b=8640000000000000;
 let s=f.formatRange(a,b);
 f.format(a).includes("271822") && f.format(b).includes("275760") &&
 s.includes("271822") && s.includes("275760") &&
 f.formatToParts(b).some(p=>p.type==="year" && p.value==="275760") && 42"#,
    );
}

#[test]
fn flexible_day_periods_follow_local_time() {
    verify(
        r#"let f=new Intl.DateTimeFormat("en-US",{dayPeriod:"narrow", timeZone:"+02:00"});
 let noon=36000000;
 let parts=f.formatRangeToParts(noon,noon+60000);
 f.format(noon)==="n" && f.format(noon+60000)==="in the afternoon" &&
 f.formatRange(0,60000)===f.format(0) &&
 parts[0].source==="startRange" && parts[2].source==="endRange" && 42"#,
    );
    verify(
        r#"let f=new Intl.DateTimeFormat("zh-CN",{dayPeriod:"long",hour:"2-digit",hour12:true,timeZone:"UTC"});
 let p=f.formatToParts(50400000);
 p[0].type==="dayPeriod" && p[0].value==="下午" && p[1].value==="02" && 42"#,
    );
}

#[test]
fn partial_dates_keep_reference_fields_private() {
    verify(
        r#"let f=new Intl.DateTimeFormat("en",{calendar:"iso8601",timeZone:"-08:00"});
 let ym=new Temporal.PlainYearMonth(2024,2), md=new Temporal.PlainMonthDay(2,29);
 let a=f.formatToParts(ym), b=f.formatToParts(md);
 a.some(p=>p.type==="year") && !a.some(p=>p.type==="day") &&
 b.some(p=>p.type==="day" && p.value==="29") && !b.some(p=>p.type==="year") && 42"#,
    );
    verify(
        r#"let f=new Intl.DateTimeFormat("en");
 let n=0, ok=false;
 try {f.formatRange(new Temporal.ZonedDateTime(0n,"UTC"),{valueOf(){n++;return NaN}})}
 catch(e){ok=e instanceof TypeError}
 ok && n===1 && 42"#,
    );
}

#[test]
fn array_locale_forwards_element_arguments_across_suspensions() {
    verify(
        r#"let opts={minimumFractionDigits:3}, tag='th-u-nu-thai';
        let expected=(0).toLocaleString(tag,opts);
        [0].toLocaleString(tag,opts)===expected &&
        new Float32Array([0]).toLocaleString(tag,opts)===expected ? 42 : 0"#,
    );
    verify(
        r#"let opts={}, locales=['fr'], total=0;
        Number.prototype.toLocaleString=function(a,b){
            if(arguments.length===2 && a===locales && b===opts)total+=this;
            return 'x';
        };
        [20,null,undefined].toLocaleString(locales,opts,0);
        new Uint8Array([22]).toLocaleString(locales,opts,0);
        total"#,
    );
    verify(
        r#"[{toLocaleString(a,b){return arguments.length===2 &&
        a===undefined && b===undefined ? 'ok' : 'bad'}}].toLocaleString()==='ok'?42:0"#,
    );
}

#[test]
fn localized_case_context_and_observable_order() {
    verify(
        r#"let seen='';
        let text={toString(){seen+='t';return 'IİΣ'}};
        let tags={get length(){seen+='l';return 2},
          get 0(){seen+='a';return 'tr-TR'},get 1(){seen+='b';return 'en'}};
        String.prototype.toLocaleLowerCase.call(text,tags)==='ıiς' && seen==='tlab'?42:0"#,
    );
    verify(
        r#"'I\u0323\u0307I\u0301\u0307'.toLocaleLowerCase('az')==='i\u0323ı\u0301\u0307' &&
        'i\u0323\u0307'.toLocaleUpperCase('lt')==='I\u0323' &&
        'ÌĮ\u0301'.toLocaleLowerCase('lt')==='i\u0307\u0300į\u0307\u0301' ?42:0"#,
    );
    verify(
        r#"let ok=false;try {'i'.toLocaleUpperCase(['tr','bad_tag'])}
        catch(e){ok=e instanceof RangeError}
        ok && 'i'.toUpperCase()==='I' && 'i'.toLocaleUpperCase(new Intl.Locale('tr'))==='İ' ?42:0"#,
    );
    verify(
        r#"'I\ud800\u0307'.toLocaleLowerCase('tr')==='ı\ud800\u0307' &&
        'i\u{101fd}\u0307'.toLocaleUpperCase('lt')==='I\u{101fd}'?42:0"#,
    );
}

#[test]
fn locale_compare_coerces_before_negotiation_and_keeps_operands() {
    verify(
        r#"let log='';
        let a={toString(){log+='a';return 'item2'}};
        let b={toString(){log+='b';return 'item10'}};
        let tags={get length(){log+='l';return 1},get 0(){log+='t';return 'en'}};
        let options={get numeric(){log+='n';return true}};
        String.prototype.localeCompare.call(a,b,tags,options)<0 && log==='abltn'?42:0"#,
    );
    verify(
        r#"let tag='de-u-kn', options={sensitivity:'base',ignorePunctuation:true};
        let compare=new Intl.Collator(tag,options).compare;
        Intl.Collator=function(){throw 1};
        'a-2'.localeCompare('A10',tag,options)===compare('a-2','A10') &&
        'é'.localeCompare('E','fr',options)===0?42:0"#,
    );
    verify(
        r#"let calls=0, ok=0;
        let opts={get numeric(){++calls;throw 7}};
        try {'a'.localeCompare('a','bad_tag',opts)}catch(e){if(e instanceof RangeError)ok++}
        try {'a'.localeCompare('a','en',opts)}catch(e){if(e===7)ok++}
        try {'a'.localeCompare({toString(){throw 3}},'bad_tag',opts)}catch(e){if(e===3)ok++}
        ok===3 && calls===1?42:0"#,
    );
}

#[test]
fn supported_values() {
    use ruvex_icu4x::engine::LocaleProvider;
    for key in [
        "calendar",
        "collation",
        "currency",
        "numberingSystem",
        "timeZone",
        "unit",
    ] {
        let list = Icu4x.supported_values(key);
        assert!(!list.is_empty() && list.windows(2).all(|pair| pair[0] < pair[1]));
        verify(&format!(
            "let a=Intl.supportedValuesOf('{key}'); Array.isArray(a) && a.length==={} && a[0]==='{}' && a[a.length-1]==='{}' ? 42 : 0",
            list.len(),
            list[0],
            list.last().unwrap()
        ));
    }
    verify(
        "let n=0,f=Intl.supportedValuesOf,a=f({toString(){n++;return 'unit'}});a[0]='x'; n===1 && f('unit')[0]==='acre' ? 42 : 0",
    );
    verify(
        "let n=0;try{Intl.supportedValuesOf('Unit')}catch(e){if(e instanceof RangeError)n++}try{Intl.supportedValuesOf(Symbol())}catch(e){if(e instanceof TypeError)n++}n===2?42:0",
    );
}

#[test]
fn named_zone_rounding_and_differences() {
    verify(
        "let z=Temporal.ZonedDateTime.from('2024-03-10T00:00[America/New_York]');let d=Temporal.Duration.from({hours:13}).round({relativeTo:z,largestUnit:'year',smallestUnit:'hour',roundingIncrement:12,roundingMode:'ceil'});d.days===1&&d.hours===12&&42",
    );
    verify(
        "let z=new Temporal.ZonedDateTime(950868000000000000n,'America/Vancouver');let d=new Temporal.Duration(0,1,0,15,11,30);d.round({smallestUnit:'month',relativeTo:z}).months===2&&d.round({smallestUnit:'month',roundingMode:'halfTrunc',relativeTo:z}).months===1&&42",
    );
    verify(
        "let z=Temporal.ZonedDateTime.from('2010-03-04T23:10+08:00[Antarctica/Casey]');z.round('day').day===5&&z.round({smallestUnit:'day',roundingMode:'floor'}).day===4&&42",
    );
    verify(
        "let a=Temporal.ZonedDateTime.from('2025-11-02T01:01-07:00[America/Vancouver]');let b=a.add({minutes:59});let opts={largestUnit:'day'};a.until(b,opts).minutes===59&&b.since(a,opts).minutes===59&&b.round('minute').equals(b)&&42",
    );
    verify(
        "let z=Temporal.ZonedDateTime.from('1919-03-31[America/Toronto]');z.hour===0&&z.minute===30&&z.add({hours:11,minutes:45}).round('day').day===1&&42",
    );
    verify(
        "let z=Temporal.ZonedDateTime.from('2024-03-10T00:00[America/New_York]');let d=Temporal.Duration.from({hours:11,minutes:30});d.round({smallestUnit:'day',relativeTo:z}).days===1&&d.round({smallestUnit:'day',roundingMode:'halfTrunc',relativeTo:z}).days===0&&42",
    );
}
#[test]
fn historical_offset_precision_is_observable() {
    verify(
        "let d=Temporal.Duration.from({days:1});let seconds=relativeTo=>d.total({unit:'seconds',relativeTo});seconds('1952-10-15T23:59:59-11:20[Pacific/Niue]')===86420&&seconds('1952-10-15T23:59:59-11:20:00[Pacific/Niue]')===86400&&42",
    );
    verify(
        "let n=0;try{Temporal.ZonedDateTime.from({year:1970,month:1,day:1,offset:'-00:45',timeZone:'Africa/Monrovia'})}catch(e){if(e instanceof RangeError)n++}n===1&&42",
    );
}
#[test]
fn zoned_duration_uses_actual_elapsed_time() {
    verify(
        "let relativeTo='2024-03-10T00:00[America/New_York]';let d=Temporal.Duration.from({days:1});d.total({unit:'hours',relativeTo})===23 && Temporal.Duration.compare(d,{hours:24},{relativeTo})===-1 && d.round({largestUnit:'hours',relativeTo}).hours===23 &&42",
    );
    verify(
        "let relativeTo='2025-11-02T01:01:00-07:00[America/Vancouver]';Temporal.Duration.from({minutes:59}).total({unit:'days',relativeTo})===59/1500&&42",
    );
    verify(
        "let relativeTo='2024-11-04T00:00[America/New_York]';Temporal.Duration.from({hours:-12}).total({unit:'days',relativeTo})===-12/25&&42",
    );
}
#[test]
fn transition_boundaries_and_future_rules() {
    verify(
        "let t=Temporal.ZonedDateTime.from('2024-03-10T03:00-04:00[America/New_York]');t.subtract({nanoseconds:1}).getTimeZoneTransition('next').equals(t)&&t.add({nanoseconds:1}).getTimeZoneTransition('previous').equals(t)&&t.getTimeZoneTransition('next').month===11&&42",
    );
    verify(
        "let t=Temporal.ZonedDateTime.from('2100-01-01T12:00[Australia/Sydney]');let next=t.getTimeZoneTransition('next');next.year===2100&&next.month===4&&next.getTimeZoneTransition('previous').month===10&&42",
    );
}
#[test]
fn fixed_offsets_preserve_localized_parts() {
    verify(
        "let z=new Temporal.ZonedDateTime(0n,'+00:00');let f=new Intl.DateTimeFormat('en',{timeZone:'+00:00',timeZoneName:'short'});let s=z.toLocaleString('en');s.includes('GMT')&&!s.includes('+')&&f.formatToParts(0).map(p=>p.value).join('')===f.format(0)&&42",
    );
    verify(
        "let z=new Temporal.ZonedDateTime(0n,'+00:30');z.toLocaleString('en').includes('GMT+0:30')&&42",
    );
}
#[test]
fn legacy_date_methods_share_intl_options() {
    verify(
        "let d=new Date(0);let o={dateStyle:'full',timeZone:'UTC'};d.toLocaleString('ja',o)===new Temporal.PlainDate(1970,1,1).toLocaleString('ja',o)&&42",
    );
    verify("let d=new Date(NaN);d.toLocaleString('invalid_locale')==='Invalid Date'&&42");
    verify(
        "let d=new Date(0);let n=0;try{d.toLocaleTimeString('en',{dateStyle:'short'})}catch(e){if(e instanceof TypeError)n++}try{d.toLocaleDateString('en',{timeStyle:'short'})}catch(e){if(e instanceof TypeError)n++}n===2&&42",
    );
}
#[test]
fn temporal_locale_methods_use_date_time_format() {
    verify(
        "let z=new Temporal.ZonedDateTime(0n,'+01:00');let n=0;try{z.toLocaleString('en',{timeZone:'UTC'})}catch(e){if(e instanceof TypeError)n++}try{new Intl.DateTimeFormat('en').format(z)}catch(e){if(e instanceof TypeError)n++}n===2&&42",
    );
    verify(
        "let z=new Temporal.ZonedDateTime(0n,'Europe/Vienna');z.toLocaleString('en',{hour:'numeric'})===new Intl.DateTimeFormat('en',{hour:'numeric',timeZone:'Europe/Vienna'}).format(0)&&42",
    );
    verify(
        "let n=0;for(let t of [new Temporal.PlainYearMonth(2020,1),new Temporal.PlainMonthDay(1,2)]){try{t.toLocaleString('en-US')}catch(e){if(e instanceof RangeError)n++}}n===2&&42",
    );
    verify(
        "let n=0;for(let t of [new Temporal.PlainYearMonth(2020,1),new Temporal.PlainMonthDay(1,2)]){try{t.toLocaleString('en-US',{timeStyle:'long'})}catch(e){if(e instanceof TypeError)n++}}n===2&&42",
    );
    verify(
        "let n=0;for(let t of [new Temporal.PlainDate(2020,1,2),new Temporal.PlainTime()]){try{t.toLocaleString('en',{dateStyle:'full',timeStyle:'short'})}catch(e){if(e instanceof TypeError)n++}}n===2&&42",
    );
    verify(
        "let d=Temporal.PlainDate.from('2024-05-17');d.toLocaleString('en-US')===new Intl.DateTimeFormat('en-US').format(d) && 42",
    );
    verify(
        "let t=Temporal.PlainDateTime.from('2024-05-17T23:01');let count=0;let s=t.toLocaleString('en-US',{get hourCycle(){count++;return 'h23'}});count===1 && s===new Intl.DateTimeFormat('en-US',{hourCycle:'h23'}).format(t) && 42",
    );
    verify(
        "let t=Temporal.PlainTime.from('16:10');t.toLocaleString('en-US')===new Intl.DateTimeFormat('en-US').format(t) && 42",
    );
    verify(
        "let d=new Temporal.Instant(0n),o={timeZone:'Asia/Tokyo'};d.toLocaleString('en-US',o)===new Intl.DateTimeFormat('en-US',o).format(d) && 42",
    );
    verify(
        "let n=0;try{Temporal.PlainDate.prototype.toLocaleString.call({}, {get length(){n++}})}catch(e){if(e instanceof TypeError && n===0)n=42}n",
    );
}

#[test]
fn instant_named_zone_output() {
    verify(
        "new Temporal.Instant(123n).toString({timeZone:'africa/monrovia'})==='1969-12-31T23:15:30.000000123-00:45'?42:0",
    );
    verify(
        "new Temporal.Instant(-1n).toString({timeZone:'2020-07-01T12:00Z[Europe/Paris]'})==='1970-01-01T00:59:59.999999999+01:00'?42:0",
    );
    verify(
        "let t=Temporal.Instant.from('2024-03-10T06:59:59.999Z');t.toString({timeZone:'America/New_York',smallestUnit:'second',roundingMode:'ceil'})==='2024-03-10T03:00:00-04:00'?42:0",
    );
}

#[test]
fn named_zone_arithmetic() {
    verify(
        "let d=Temporal.PlainDate.from('1919-03-31'),z=d.toZonedDateTime('America/Toronto'); z.hour===0 && z.minute===30 && z.hoursInDay===23.5 && z.startOfDay().equals(z) && z.withPlainTime().equals(z) && z.withPlainTime('00:00').hour===1 && 42",
    );
    verify(
        "let z=Temporal.PlainDate.from('2011-12-30').toZonedDateTime('Pacific/Apia');z.day===31 && z.hour===0 && 42",
    );
    verify(
        "let z=Temporal.ZonedDateTime.from('2024-03-09T12:00[America/New_York]');z.add({days:1}).hour===12&&z.add({hours:24}).hour===13&&z.add({days:1}).hoursInDay===23?42:0",
    );
    verify(
        "let s='2024-11-03T01:30[America/New_York]',f=Temporal.ZonedDateTime.from;f(s,{disambiguation:'later'}).epochMilliseconds-f(s).epochMilliseconds===3600000?42:0",
    );
    verify(
        "let z=new Temporal.ZonedDateTime(0n,'africa/monrovia'); z.offset==='-00:44:30'&&z.timeZoneId==='Africa/Monrovia'&&z.toString()==='1969-12-31T23:15:30-00:45[Africa/Monrovia]'?42:0",
    );
}

#[test]
fn localized_hours_and_short_calendar_fields() {
    verify(
        "let z=new Temporal.Instant(0n); z.toLocaleString('en',{hourCycle:'h24',timeZone:'UTC'}).includes('24:00:00')&&z.toLocaleString('en',{hourCycle:'h11',timeZone:'UTC'}).includes('0:00:00')&&42",
    );
    verify(
        "let f=new Intl.DateTimeFormat('en',{numberingSystem:'arab',hourCycle:'h24',hour:'numeric',minute:'numeric',timeZone:'UTC'});let p=f.formatToParts(0);p[0].type==='hour'&&p[0].value==='٢٤'&&f.formatToParts(46800000)[0].value==='١٣'&&42",
    );
    verify(
        "let d=new Temporal.PlainDate(1970,1,1);d.toLocaleString('en',{weekday:'short'})==='Thu'&&d.toLocaleString('en',{era:'short'}).includes('AD')&&42",
    );
}

#[test]
fn duration_formatter_records_and_parts() {
    verify(
        "let f=new Intl.DurationFormat('en',{hours:'numeric',minutesDisplay:'auto',secondsDisplay:'auto',fractionalDigits:0});f.format({hours:1,nanoseconds:1})==='1:00:00'&&f.format({hours:1})==='1'&&42",
    );
    verify(
        "let f=new Intl.DurationFormat('en',{style:'digital',fractionalDigits:3});let r=f.resolvedOptions();r.minutes==='2-digit'&&r.millisecondsDisplay==='auto'&&f.format('PT1H2M3.4567S')==='1:02:03.456'&&42",
    );
    verify(
        "let f=new Intl.DurationFormat('en',{style:'long'});let d=Temporal.Duration.from('P2DT3H');let p=f.formatToParts(d);p[0].unit==='day'&&p.map(x=>x.value).join('')===d.toLocaleString('en',{style:'long'})&&42",
    );
    verify(
        "let f=new Intl.DurationFormat('en');let d=Temporal.Duration.from('PT1M');Object.defineProperty(Temporal.Duration.prototype,'minutes',{get(){throw 1}});f.format(d)===f.format({minutes:1})&&42",
    );
    verify(
        "let a=[];try{new Intl.DurationFormat('en',{hours:'numeric',minutes:'long',get minutesDisplay(){a.push(1)},get seconds(){throw 2}})}catch(e){if(!(e instanceof RangeError))throw e}a.length===1&&42",
    );
}

#[test]
fn list_formatter_and_string_iterators() {
    verify(
        "let f=new Intl.ListFormat('en');f.format(['x','y','z'])==='x, y, and z'&&f.format('ab')==='a and b'&&f.format()===''&&42",
    );
    verify(
        "let f=new Intl.ListFormat('en',{type:'disjunction'});let p=f.formatToParts(['x','y']);p.length===3&&p[0].type==='element'&&p[1].value===' or '&&p[2].value==='y'&&42",
    );
    verify(
        "let log=[];function* g(){try{yield 'first';yield 3;yield 'never'}finally{log.push('closed')}}try{new Intl.ListFormat().format(g())}catch(e){if(!(e instanceof TypeError))throw e}log[0]==='closed'&&42",
    );
    verify("let f=new Intl.ListFormat('en');f.format(['\\uD800','x']).charCodeAt(0)===55296&&42");
}

#[test]
fn relative_time_literals_numeric_parts_and_conversion_order() {
    verify(
        "let f=new Intl.RelativeTimeFormat('zh',{numeric:'auto'}); let p=f.formatToParts(-2,'days'); p.length===1&&p[0].type==='literal'&&p[0].value==='前天'&&f.format(1,'day')==='明天'&&42",
    );
    verify(
        "let f=new Intl.RelativeTimeFormat('pl');f.format(2,'days')==='za 2 dni'&&f.format(-1,'day')==='1 dzień temu'&&42",
    );
    verify(
        "let f=new Intl.RelativeTimeFormat('en');let p=f.formatToParts(1.25,'hours');p.map(x=>x.value).join('')===f.format(1.25,'hour')&&p[1].unit==='hour'&&f.format(-0,'second')==='0 seconds ago'&&42",
    );
    verify(
        "let f=new Intl.RelativeTimeFormat('en');let a=[];let n={valueOf(){a.push(1);return 1}};let u={toString(){a.push(2);return 'day'}};f.format(n,u)==='in 1 day'&&a.join('')==='12'&&42",
    );
}

#[test]
fn localized_names_and_code_fallbacks() {
    verify(
        "let n=new Intl.DisplayNames('zh-CN',{type:'region'});n.of('cn')==='中国'&&n.of('US')==='美国'&&42",
    );
    verify(
        "let n=new Intl.DisplayNames('en',{type:'language'});let s=new Intl.DisplayNames('en',{type:'language',languageDisplay:'standard'});n.of('en-gb')==='British English'&&s.of('en-GB')==='English (United Kingdom)'&&42",
    );
    verify(
        "let f=(type,code)=>new Intl.DisplayNames('en',{type}).of(code);f('script','latn')==='Latin'&&f('currency','usd')==='US Dollar'&&f('calendar','GREGORY')==='Gregorian'&&f('dateTimeField','month')==='month'&&42",
    );
    verify(
        "let n=new Intl.DisplayNames('en',{type:'region',fallback:'none'});n.of('QZ')===undefined&&new Intl.DisplayNames('en',{type:'region'}).of('qz')==='QZ'&&42",
    );
    verify(
        "let a=[];let n=new Intl.DisplayNames('en',{get type(){a.push(1);return 'region'}});n.of({toString(){a.push(2);return 'CA'}})==='Canada'&&a.join('')==='12'&&42",
    );
}

#[test]
fn segment_views_and_cursors_remain_independent() {
    verify(
        r#"class Custom extends Intl.Segmenter {}
        const s = new Custom("de").segment("a\u0301\u{1f600}\ud800");
        const all = [...s];
        const a = s[Symbol.iterator](), b = s[Symbol.iterator]();
        all.length === 3 && all[2].index === 4 && all[2].segment === "\ud800" &&
        a.next().value.index === 0 && s.containing(3).index === 2 &&
        s.containing(1).index === 0 && b.next().value.index === 0 &&
        a.next().value.index === 2 && s.containing(5) === undefined && 42"#,
    );
    verify(
        r#"const v = [...new Intl.Segmenter("en",{granularity:"word"}).segment("hi!")];
        v[0].isWordLike && !v[1].isWordLike && v[1].input === "hi!" && 42"#,
    );
}

#[test]
fn two_digit_years_outside_the_default_century() {
    verify(
        r#"
        const date = Date.UTC(1807, 4, 1);
        const short = new Intl.DateTimeFormat("en-US", { dateStyle: "short", timeZone: "UTC" });
        const arab = new Intl.DateTimeFormat("en-US-u-nu-arab", { year: "2-digit", timeZone: "UTC" });
        const full = new Intl.DateTimeFormat("en-US", { year: "numeric", timeZone: "UTC" });
        short.format(date) === "5/1/07" &&
        arab.formatToParts(date).find(p => p.type === "year").value === "٠٧" &&
        full.format(date) === "1807" && 42
        "#,
    );
}

#[test]
fn localized_range_boundaries_and_sources() {
    verify(
        r#"
        const fmt = new Intl.DateTimeFormat("en-US-u-nu-arab", {
            month: "long", day: "numeric", year: "numeric", timeZone: "UTC"
        });
        const start = Date.UTC(2025, 1, 2);
        function check(end, months, years) {
            const parts = fmt.formatRangeToParts(start, end);
            return parts.map(p => p.value).join("") === fmt.formatRange(start, end)
                && parts.filter(p => p.type === "month").map(p => p.source).join() === months
                && parts.filter(p => p.type === "year").map(p => p.source).join() === years;
        }
        const pair = "startRange,endRange";
        check(Date.UTC(2025, 1, 17), "shared", "shared") &&
        check(Date.UTC(2025, 2, 17), pair, "shared") &&
        check(Date.UTC(2026, 1, 17), pair, pair) && 42
        "#,
    );
}

#[test]
fn date_field_width_and_numbering_system() {
    verify(
        r#"
        const instant = Date.UTC(2025, 0, 1, 9, 14, 3, 127);
        const day = new Intl.DateTimeFormat("de-DE", {
            weekday: "short", month: "long", day: "numeric", timeZone: "UTC"
        });
        const time = new Intl.DateTimeFormat("en-US-u-nu-arab", {
            hour: "numeric", minute: "numeric", second: "numeric",
            fractionalSecondDigits: 3, timeZone: "UTC"
        });
        const parts = time.formatToParts(instant);
        day.formatToParts(instant).find(p => p.type === "weekday").value === "Mi." &&
        time.format(instant).includes("٠٣٫١٢٧ AM") &&
        parts.map(p => p.value).join("") === time.format(instant) &&
        parts.find(p => p.type === "fractionalSecond").value === "١٢٧" && 42
        "#,
    );
}

#[test]
fn currency_inventory_includes_historical_display_names() {
    verify(
        r#"
        const codes = Intl.supportedValuesOf("currency");
        const display = new Intl.DisplayNames("en", {type: "currency", fallback: "none"});
        codes.includes("DEM") && codes.includes("XAU") &&
        codes.every(code => typeof display.of(code) === "string") &&
        new Intl.NumberFormat("en", {style: "currency", currency: "DEM"})
            .resolvedOptions().currency === "DEM" && 42
        "#,
    );
}

#[test]
fn collations_require_registered_unicode_keywords() {
    verify(
        r#"
        const types = Intl.supportedValuesOf("collation");
        const cs = new Intl.Collator("cs", {collation: "digits-after"});
        const es = new Intl.Collator("es", {collation: "trad"});
        !types.includes("digits-after") && types.includes("trad") &&
        cs.resolvedOptions().collation === "default" &&
        cs.compare("1", "a") < 0 && es.resolvedOptions().collation === "trad" && 42
        "#,
    );
}
