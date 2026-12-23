//! What many formulas ask of the same cells is looked up in lists that are
//! made once. That gives the same as going through the cells, which is how
//! ranges of few cells are read.

use kernova_sheet::{CellRef, Origin, Workbook};

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % u64::from(sides)) as u32
    }
}

const CONDITIONS: [&str; 22] = [
    "5",
    "0.3",
    "\"5\"",
    "\"=5\"",
    "\"<>5\"",
    "\">5\"",
    "\">=5\"",
    "\"<5\"",
    "\"<=0.3\"",
    "\">apple\"",
    "\"apple\"",
    "\"a*\"",
    "\"=\"",
    "\"\"",
    "\"<>\"",
    "TRUE",
    "\"true\"",
    "\"#N/A\"",
    "\"50%\"",
    "\"张三\"",
    "-1",
    "Z1",
];

#[test]
fn lists_made_once_give_what_the_cells_do() {
    for seed in 1..=12u64 {
        let mut dice = Dice(seed * 104_729);
        let errors = seed % 3 == 0;
        let mut wb = Workbook::new();
        let sheet = wb.active();
        // The formulas over all 120 cells, and over 60 and 60 of them.
        let mut asked: Vec<(String, String)> = Vec::new();
        for condition in CONDITIONS {
            let both = |f: &dyn Fn(u32, u32) -> String| (f(1, 120), [f(1, 60), f(61, 120)]);
            for (whole, halves) in [
                both(&|a, b| format!("COUNTIF(A{a}:A{b},{condition})")),
                both(&|a, b| format!("SUMIF(A{a}:A{b},{condition},B{a}:B{b})")),
                both(&|a, b| format!("COUNTIFS(A{a}:A{b},{condition},C{a}:C{b},\"x\")")),
                both(&|a, b| format!("SUMIFS(B{a}:B{b},C{a}:C{b},\"y\",A{a}:A{b},{condition})")),
            ] {
                asked.push((whole, halves.join("+")));
            }
        }
        for k in 1..=130 {
            let two = "(A1:A60,A61:A120)";
            asked.push((format!("LARGE(A1:A120,{k})"), format!("LARGE({two},{k})")));
            asked.push((format!("SMALL(A1:A120,{k})"), format!("SMALL({two},{k})")));
            for up in 0..2 {
                asked.push((
                    format!("RANK(A{k},A1:A120,{up})"),
                    format!("RANK(A{k},{two},{up})"),
                ));
            }
        }
        wb.edit(Origin::User, |tx| {
            for row in 0..120 {
                let text = match dice.roll(16) {
                    0..=5 => dice.roll(9).to_string(),
                    6 => "=0.1+0.2".into(),
                    7 => "'5".into(),
                    8 => ["apple", "Apple", "APPLE2"][dice.roll(3) as usize].into(),
                    9 => "张三".into(),
                    10 => "TRUE".into(),
                    11 => "=\"\"".into(),
                    12 => "50%".into(),
                    13 if errors => "#N/A".into(),
                    14 => format!("=C{}", row + 1),
                    _ => String::new(),
                };
                tx.set_input(sheet, CellRef::new(row, 0), &text)?;
                tx.set_input(sheet, CellRef::new(row, 1), &dice.roll(100).to_string())?;
                let mark = ["x", "y", "X", ""][dice.roll(4) as usize];
                tx.set_input(sheet, CellRef::new(row, 2), mark)?;
            }
            for (row, (whole, parts)) in asked.iter().enumerate() {
                let row = row as u32;
                tx.set_formula(sheet, CellRef::new(row, 4), whole)?;
                tx.set_formula(sheet, CellRef::new(row, 5), parts)?;
            }
            Ok(())
        })
        .unwrap();
        for (row, (whole, _)) in asked.iter().enumerate() {
            let value = |col| wb.value(sheet, CellRef::new(row as u32, col));
            assert_eq!(value(4), value(5), "{whole}, seed {seed}");
        }
    }
}
