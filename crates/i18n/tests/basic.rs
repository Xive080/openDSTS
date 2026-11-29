use i18n::*;

const EN: &str = "strings 1\n@lang en\n@name English\n@font latin\n@plural one: 1 ; other: *\n# c\nhello = Hello, {name}!\nitems[one] = {n} item\nitems[other] = {n} items\nonly.en = fallback text\nbraces = {{x}} and \\\"q\\\"\nlong = \"\"\"\nline1\n  line2 {name}\n\"\"\"\n";
const ES: &str = "strings 1\n@lang es\n@fallback en\n@font latin_ext\n@plural one: 1 ; other: *\nhello = Hola, {name}!\nitems[one] = {n} objeto\nitems[other] = {n} objetos\nextra.es = x\n";

fn cat() -> Catalog { let mut c = Catalog::new(); c.load_str(EN).unwrap(); c.load_str(ES).unwrap(); c }

#[test] fn interpolates_and_switches() {
    let mut c = cat();
    assert_eq!(c.text("hello", &[("name", "Ana")]), "Hello, Ana!");
    c.set_language("es").unwrap();
    assert_eq!(c.text("hello", &[("name", "Ana")]), "Hola, Ana!");
    assert!(c.set_language("zz").is_err());
}
#[test] fn fallback_chain_and_missing() {
    let mut c = cat(); c.set_language("es").unwrap();
    assert_eq!(c.text("only.en", &[]), "fallback text");
    assert_eq!(c.text("nope", &[]), "[nope]");
    assert!(c.has("only.en") && !c.has("nope"));
}
#[test] fn plurals() {
    let mut c = cat(); c.set_language("es").unwrap();
    assert_eq!(c.plural("items", 1, &[]), "1 objeto");
    assert_eq!(c.plural("items", 0, &[]), "0 objetos");
    assert_eq!(c.plural("items", 5, &[]), "5 objetos");
}
#[test] fn plural_rules_modulo() {
    let r = PluralRules::parse("many: %100=11..14, %10=0, %10=5..9 ; one: %10=1 ; few: %10=2..4 ; other: *").unwrap();
    assert_eq!(r.category(21), "one"); assert_eq!(r.category(11), "many");
    assert_eq!(r.category(23), "few"); assert_eq!(r.category(25), "many"); assert_eq!(r.category(1000), "many");
    assert_eq!(PluralRules::default().category(1), "other");
}
#[test] fn plural_rule_errors() {
    for bad in ["one 1", "one: x", "one: 5..2", "one: %0=1", "a: 1 ; a: 2", "one: %3"] { assert!(PluralRules::parse(bad).is_err(), "{bad}"); }
}
#[test] fn escapes_braces_multiline() {
    let c = cat();
    assert_eq!(c.text("braces", &[]), "{x} and \"q\"");
    assert_eq!(c.text("long", &[("name", "Z")]), "line1\n  line2 Z");
}
#[test] fn unknown_var_kept() { assert_eq!(cat().text("hello", &[]), "Hello, {name}!"); }
#[test] fn resolve_prefix() {
    let c = cat();
    assert_eq!(c.resolve("$hello"), "Hello, {name}!");
    assert_eq!(c.resolve("$$5"), "$5");
    assert_eq!(c.resolve("plain"), "plain");
}
#[test] fn font_hint() { let mut c = cat(); assert_eq!(c.font_hint(), Some("latin")); c.set_language("es").unwrap(); assert_eq!(c.font_hint(), Some("latin_ext")); }
#[test] fn roundtrip() {
    let t = Table::parse(EN).unwrap();
    let t2 = Table::parse(&t.to_text()).unwrap();
    let f=|t:&Table|t.entries.iter().map(|(k,e)|(k.clone(),e.forms.clone())).collect::<Vec<_>>(); assert_eq!(f(&t), f(&t2)); assert_eq!(t.rules, t2.rules);
}
#[test] fn parse_errors_have_lines() {
    let cases: &[(&str, usize)] = &[
        ("hello = x\n", 1), ("strings 2\n", 1), ("strings 1\n@lang en\nbad line\n", 3),
        ("strings 1\n@lang en\na = {x\n", 3), ("strings 1\n@lang en\na = \\q\n", 3),
        ("strings 1\n@lang en\na = 1\na = 2\n", 4), ("strings 1\n@lang en\n@zzz v\n", 3),
        ("strings 1\n@lang en\na = \"\"\"\nabc\n", 3), ("strings 1\n@lang en\na[one] = 1\n", 3),
        ("strings 1\n@lang en\na = 1\na[other] = 2\n", 3), ("strings 1\n@lang en\n@plural one: 1\na[few] = 1\na[other] = 2\n", 4),
        ("strings 1\n@lang en\nb a = 1\n", 3), ("strings 1\n@lang en\na = }\n", 3),
    ];
    for (s, l) in cases { let e = Table::parse(s).unwrap_err(); assert_eq!(e.line, *l, "{s:?} -> {e}"); }
    assert!(Table::parse("").is_err()); assert!(Table::parse("strings 1\na = b\n").is_err());
}
#[test] fn garbage_never_panics() {
    for s in ["\u{0}\u{1}", "strings 1\n=\n", "strings 1\n@lang\n", "strings 1\n[=\n", "strings 1\n@lang en\n]=x\n", "strings 1\n@lang en\na = \\"] { let _ = Table::parse(s); }
}
#[test] fn fallback_cycle_terminates() {
    let mut c = Catalog::new();
    c.load_str("strings 1\n@lang a\n@fallback b\nk = A\n").unwrap();
    c.load_str("strings 1\n@lang b\n@fallback a\nj = B\n").unwrap();
    assert_eq!(c.text("j", &[]), "B"); assert_eq!(c.text("zz", &[]), "[zz]");
}
#[test] fn default_fallback() {
    let mut c = Catalog::new();
    c.load_str("strings 1\n@lang a\nk = A\n").unwrap();
    c.load_str("strings 1\n@lang b\nj = B\n").unwrap();
    c.set_language("a").unwrap(); assert_eq!(c.text("j", &[]), "[j]");
    c.set_default_fallback(Some("b")); assert_eq!(c.text("j", &[]), "B");
}
#[test] fn check_reports() {
    let mut c = cat();
    c.load_str("strings 1\n@lang fr\n@fallback xx\n@plural one: 0..1 ; few: 2 ; other: *\nhello = Salut {nom}\nitems[other] = {n}\nextra = e\n").unwrap();
    let r = check(&c, "en").unwrap();
    let has = |l: &str, k: &str, f: fn(&IssueKind) -> bool| r.issues.iter().any(|i| i.lang == l && i.key == k && f(&i.kind));
    assert!(has("es", "only.en", |k| *k == IssueKind::Missing));
    assert!(has("es", "extra.es", |k| *k == IssueKind::Extra));
    assert!(has("fr", "hello", |k| matches!(k, IssueKind::Placeholders { .. })));
    assert!(has("fr", "items", |k| matches!(k, IssueKind::PluralForm(c) if c == "one")));
    assert!(has("fr", "", |k| matches!(k, IssueKind::FallbackUnknown(_))));
    assert!(!r.is_clean() && check(&c, "zz").is_err());
}
#[test] fn check_clean() {
    let mut c = Catalog::new();
    c.load_str(EN).unwrap();
    c.load_str(&EN.replace("lang en", "lang en2")).unwrap();
    assert!(check(&c, "en").unwrap().is_clean());
}
#[test] fn hot_reload() {
    let d = std::env::temp_dir().join(format!("i18n_t_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("en.strings"), EN).unwrap();
    let x = I18n::new();
    x.load_dir(&d).unwrap();
    assert_eq!(x.reload_if_changed(), Ok(false));
    assert_eq!(x.text("hello", &[("name", "A")]), "Hello, A!");
    std::fs::write(d.join("en.strings"), EN.replace("Hello", "Howdy partner")).unwrap();
    assert_eq!(x.reload_if_changed(), Ok(true));
    assert_eq!(x.text("hello", &[("name", "A")]), "Howdy partner, A!");
    // roto: conserva lo anterior
    std::fs::write(d.join("en.strings"), "strings 1\n@lang en\nbroken\n").unwrap();
    assert!(x.reload_if_changed().is_err());
    assert_eq!(x.text("hello", &[("name", "A")]), "Howdy partner, A!");
    // nuevo idioma aparece y el activo se conserva
    std::fs::write(d.join("en.strings"), EN).unwrap();
    std::fs::write(d.join("es.strings"), ES).unwrap();
    assert_eq!(x.reload_if_changed(), Ok(true));
    assert_eq!(x.languages(), vec!["en", "es"]); assert_eq!(x.active(), "en");
    x.set_language("es").unwrap(); assert_eq!(x.text("hello", &[("name", "A")]), "Hola, A!");
    let _ = std::fs::remove_dir_all(&d);
}
#[test] fn usable_as_trait_object() {
    let c = cat(); let t: &dyn Translate = &c; assert_eq!(t.text("hello", &[("name", "B")]), "Hello, B!");
    let x = I18n::new(); x.insert_str(EN).unwrap(); let t: &dyn Translate = &x; assert!(t.has("hello"));
}

#[test]
fn catalogo_del_motor_es_en_misma_claves_y_respaldo() {
    use i18n::{Catalog, Translate};
    let c = Catalog::new();
    let (es, en) = (c.engine_table("es").unwrap(), c.engine_table("en").unwrap());
    let ke: Vec<_> = es.entries.keys().collect();
    let kn: Vec<_> = en.entries.keys().collect();
    assert_eq!(ke, kn, "es y en deben tener las mismas claves");
    assert!(ke.iter().all(|k| k.starts_with("engine.")));
    assert_eq!(c.active(), "es");
    assert_eq!(c.text("engine.yes", &[]), "Si");
    let mut c = c;
    c.set_language("en").unwrap();
    assert_eq!(c.text("engine.yes", &[]), "Yes");
    // un juego solo en frances cae al idioma por defecto del motor
    let mut g = Catalog::new();
    g.load_str("strings 1\n@lang fr\nengine.yes = Oui\n").unwrap();
    assert_eq!(g.languages(), vec!["fr"]);
    assert_eq!(g.text("engine.yes", &[]), "Oui");
    assert_eq!(g.text("engine.no", &[]), "No");
}
