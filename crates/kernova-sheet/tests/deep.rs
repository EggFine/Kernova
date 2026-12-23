//! Formulas as long and as deep as they can be do not run out of stack,
//! whatever the thread.

use kernova_sheet::{CellRef, Origin, SheetId, Workbook};

/// What a thread of a pool has on macOS; the main thread on Windows has
/// twice that. Unoptimized code takes several times as much for a call.
const LITTLE: usize = if cfg!(debug_assertions) { 1024 } else { 512 } * 1024;

fn on_little<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let thread = std::thread::Builder::new().stack_size(LITTLE);
    thread.spawn(work).unwrap().join().unwrap()
}

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn shown(text: String) -> String {
    on_little(move || {
        let mut book = Workbook::new();
        let sheet: SheetId = book.active();
        book.edit(Origin::User, |tx| tx.set_input(sheet, at("B2"), &text))
            .unwrap();
        let cell = book.sheet(sheet).unwrap().cell(at("B2")).unwrap();
        format!("{:?}", cell.computed())
    })
}

#[test]
fn a_long_sum() {
    assert_eq!(shown(format!("={}1", "1+".repeat(4000))), "Number(4001.0)");
    let text = format!("={}\"a\"", "\"a\"&".repeat(2000));
    assert_eq!(
        shown(text),
        format!("{:?}", kernova_sheet::Value::Text("a".repeat(2001)))
    );
    assert_eq!(shown(format!("={}1", "1=".repeat(4000))), "Bool(false)");
}

/// As many levels as Excel has, each with every kind of operator in it.
#[test]
fn deep_ones() {
    let level = "ABS((0&0=1+2*3^-SUM(1%,";
    let text = format!("={}1{}", level.repeat(32), ")))".repeat(32));
    assert_eq!(shown(text), "Number(0.0)");
    // Everything else that goes through a formula.
    let text = format!("={}A1{}", "IF(TRUE,(".repeat(64), "))".repeat(64));
    on_little(move || {
        let formula = kernova_sheet::formula::parse(&text).unwrap();
        assert_eq!(format!("={formula}"), text);
        assert_eq!(formula.clone(), formula);
        assert!(format!("{formula:?}").len() > text.len());
        assert_eq!(
            kernova_sheet::formula::parse(&formula.to_file_text()).unwrap(),
            formula
        );
    });
    // A tree as high as they get.
    let high = format!(
        "={}1{}",
        "(".repeat(31),
        format!("{})", "%".repeat(15)).repeat(31)
    );
    assert_eq!(shown(high), "Number(0.0)");
    let more = format!("={}1{}", "ABS(".repeat(66), ")".repeat(66));
    assert!(kernova_sheet::formula::parse(&more).is_err());
}

#[test]
fn signs_without_end() {
    for text in [
        format!("=1{}", "%".repeat(8000)),
        format!("=A1{}", "#".repeat(8000)),
        format!("={}1", "-".repeat(8000)),
        format!("={}1{}", "(".repeat(4000), ")".repeat(4000)),
        format!("=A1{}", "()".repeat(4000)),
        format!("=SUM(1){}", "(1)".repeat(2700)),
        format!("={}1{}", "ABS(".repeat(1600), ")".repeat(1600)),
    ] {
        on_little(move || assert!(kernova_sheet::formula::parse(&text).is_err()));
    }
}

/// As many calls as Excel allows, each deep in the last.
#[test]
fn functions_that_call_themselves() {
    let sum = "=LET(f,LAMBDA(f,n,IF(n=0,0,n+f(f,n-1))),f(f,1000))";
    assert_eq!(shown(sum.into()), "Number(500500.0)");
    let deep = "(0+ABS(".repeat(20) + "f(f,n-1)" + &"))".repeat(20);
    let deep = format!("=LET(f,LAMBDA(f,n,IF(n=0,0,{deep})),f(f,1000))");
    assert_eq!(shown(deep), "Number(0.0)");
    assert_eq!(shown("=LET(f,LAMBDA(f,f(f)),f(f))".into()), "Error(Num)");
}

/// Functions that hold functions, each made of the last.
#[test]
fn functions_in_functions() {
    let nest = "=REDUCE(LAMBDA(x,x),SEQUENCE(200000),LAMBDA(f,i,LAMBDA(x,f(x)+1)))(1)";
    assert_eq!(shown(nest.into()), "Error(Num)");
}

/// A function that calls itself twice would take twice as long with every
/// level: the formula gives up.
#[test]
#[ignore = "takes ten seconds in a release build"]
fn without_end() {
    let twice = "=LET(f,LAMBDA(f,n,IF(n=0,1,f(f,n-1)+f(f,n-1))),f(f,60))";
    let start = std::time::Instant::now();
    assert_eq!(shown(twice.into()), "Error(Num)");
    println!("{:?}", start.elapsed());
}
