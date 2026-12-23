#![cfg(feature = "intl-bundled")]
use ruvex_icu4x::{
    Icu4x,
    engine::{Progress, Task, Value, compile_script},
};

fn verify(source: &str) {
    let p = compile_script(source).unwrap();
    for fuel in [1, 10000] {
        let mut task = Task::start(&p, 1 << 18).unwrap();
        task.enable_intl(&Icu4x).unwrap();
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
