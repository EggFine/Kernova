//! 逻辑: IF and its kin, LET and LAMBDA, and the functions that call a
//! LAMBDA for the parts of an array.

use super::{Call, Category::*, Func, NEW, func};
use crate::formula::eval::{Calc, Item};
use crate::formula::node::Node;
use crate::formula::value::{Array, MAX_ARRAY, Res, Val, to_bool, zip_arrays};
use crate::{CellError, Value};
use std::sync::Arc;

pub(super) const FUNCS: &[Func] = &[
    func(
        "AND",
        Logical,
        "logical1 要检查的条件|[logical2] 更多条件|...",
        "所有参数都为 TRUE 时返回 TRUE，否则返回 FALSE。",
        Call::Mixed("r", and),
    ),
    func(
        "BYCOL",
        Logical,
        "array 要按列处理的数组|lambda 以一列为参数、返回一个值的 LAMBDA",
        "把数组的每一列交给 LAMBDA，返回由结果组成的一行。",
        Call::Mixed("r", |calc, a| by_lines(calc, a, false).into()),
    )
    .with(NEW),
    func(
        "BYROW",
        Logical,
        "array 要按行处理的数组|lambda 以一行为参数、返回一个值的 LAMBDA",
        "把数组的每一行交给 LAMBDA，返回由结果组成的一列。",
        Call::Mixed("r", |calc, a| by_lines(calc, a, true).into()),
    )
    .with(NEW),
    func(
        "FALSE",
        Logical,
        "",
        "返回逻辑值 FALSE。",
        Call::Each(|_| Ok(false.into())),
    ),
    func(
        "IF",
        Logical,
        "logical_test 要检查的条件|[value_if_true] 条件成立时的结果，省略为 TRUE|[value_if_false] 条件不成立时的结果，省略为 FALSE",
        "条件成立时返回一个值，不成立时返回另一个值。",
        Call::Lazy(if_),
    ),
    func(
        "IFERROR",
        Logical,
        "value 要检查的值|value_if_error 值是错误时的结果",
        "值是错误时返回 value_if_error，否则返回值本身。",
        Call::Lazy(|calc, args| if_caught(calc, args, |_| true)),
    ),
    func(
        "IFNA",
        Logical,
        "value 要检查的值|value_if_na 值是 #N/A 时的结果",
        "值是 #N/A 时返回 value_if_na，否则返回值本身。",
        Call::Lazy(|calc, args| if_caught(calc, args, |error| error == CellError::Na)),
    )
    .with(NEW),
    func(
        "IFS",
        Logical,
        "logical_test1 第一个条件|value_if_true1 第一个条件成立时的结果|[logical_test2] 下一个条件|[value_if_true2] 下一个条件成立时的结果|...",
        "依次检查条件，返回第一个成立的条件对应的值。",
        Call::Lazy(ifs),
    )
    .with(NEW),
    func(
        "LAMBDA",
        Logical,
        "parameter_or_calculation 参数的名称；最后一个是用这些参数的计算|[parameter_or_calculation] 参数的名称或计算|...",
        "用公式定义一个函数，可以起名后像普通函数一样调用。",
        Call::Lazy(|_, _| Val::err(CellError::Value)),
    )
    .with(NEW),
    func(
        "LET",
        Logical,
        "name1 第一个名称|name_value1 第一个名称代表的值|calculation_or_name2 用到这些名称的计算，或下一个名称|[name_value2] 下一个名称代表的值|[calculation_or_name3] 计算，或下一个名称|...",
        "在公式里给中间结果起名，后面可以反复使用。",
        Call::Lazy(|_, _| Val::err(CellError::Value)),
    )
    .with(NEW),
    func(
        "MAKEARRAY",
        Logical,
        "rows 行数|columns 列数|lambda 以行号和列号为参数、返回一个值的 LAMBDA",
        "按行号和列号逐格调用 LAMBDA，生成一个数组。",
        Call::Mixed("vvr", |calc, a| make_array(calc, a).into()),
    )
    .with(NEW),
    func(
        "MAP",
        Logical,
        "array1 要处理的数组|lambda_or_array2 LAMBDA，或下一个数组|[lambda_or_array3] LAMBDA，或下一个数组|...",
        "把数组里的每个值交给 LAMBDA，返回由结果组成的数组。",
        Call::Mixed("r", |calc, a| map(calc, a).into()),
    )
    .with(NEW),
    func(
        "NOT",
        Logical,
        "logical 要反过来的逻辑值",
        "把逻辑值反过来：TRUE 变 FALSE，FALSE 变 TRUE。",
        Call::Each(|a| Ok((!a.truth(0)?).into())),
    ),
    func(
        "OR",
        Logical,
        "logical1 要检查的条件|[logical2] 更多条件|...",
        "任一参数为 TRUE 时返回 TRUE，全部为 FALSE 时返回 FALSE。",
        Call::Mixed("r", or),
    ),
    func(
        "REDUCE",
        Logical,
        "initial_value 累计的初始值|array 要逐个处理的数组|lambda 以累计值和当前值为参数的 LAMBDA",
        "从初始值开始，用 LAMBDA 把数组里的值逐个并进去，返回最后的累计值。",
        Call::Mixed("r", |calc, a| reduce(calc, a).into()),
    )
    .with(NEW),
    func(
        "SCAN",
        Logical,
        "initial_value 累计的初始值|array 要逐个处理的数组|lambda 以累计值和当前值为参数的 LAMBDA",
        "和 REDUCE 一样逐个累计，但返回每一步的累计值。",
        Call::Mixed("r", |calc, a| scan(calc, a).into()),
    )
    .with(NEW),
    func(
        "SWITCH",
        Logical,
        "expression 要对照的值|value1 第一个对照值|result1 对上第一个时的结果|[default_or_value2] 都对不上时的结果，或下一个对照值|[result2] 对上下一个时的结果|...",
        "把一个值和一串对照值比较，返回第一个对上的结果。",
        Call::Lazy(switch),
    )
    .with(NEW),
    func(
        "TRUE",
        Logical,
        "",
        "返回逻辑值 TRUE。",
        Call::Each(|_| Ok(true.into())),
    ),
    func(
        "XOR",
        Logical,
        "logical1 要检查的条件|[logical2] 更多条件|...",
        "为 TRUE 的参数是奇数个时返回 TRUE，否则返回 FALSE。",
        Call::Mixed("r", xor),
    )
    .with(NEW),
];

/// The logical values of the arguments: among cells and arrays only
/// logical values and numbers count, and there must be at least one.
fn truths(calc: &mut Calc, args: &[Val]) -> Res<Vec<bool>> {
    let mut truths = Vec::new();
    calc.go_through(args, &mut |item| {
        match item {
            Item::Held(Value::Bool(b)) => truths.push(*b),
            Item::Held(Value::Number(n)) => truths.push(*n != 0.0),
            Item::Held(Value::Error(error)) => return Err(*error),
            Item::Held(_) => {}
            Item::Given(value) => truths.push(to_bool(value)?),
        }
        Ok(())
    })?;
    if truths.is_empty() {
        return Err(CellError::Value);
    }
    Ok(truths)
}

fn of_truths(calc: &mut Calc, args: &[Val], f: fn(&[bool]) -> bool) -> Val {
    Val::from(truths(calc, args).map(|truths| Value::Bool(f(&truths))))
}

fn and(calc: &mut Calc, args: &[Val]) -> Val {
    of_truths(calc, args, |truths| truths.iter().all(|b| *b))
}

fn or(calc: &mut Calc, args: &[Val]) -> Val {
    of_truths(calc, args, |truths| truths.iter().any(|b| *b))
}

fn xor(calc: &mut Calc, args: &[Val]) -> Val {
    of_truths(calc, args, |truths| {
        truths.iter().filter(|b| **b).count() % 2 == 1
    })
}

/// A result chosen by IF and the like: one left out is 0.
pub(super) fn chosen(calc: &mut Calc, node: &Node) -> Val {
    match calc.eval(node) {
        Val::Missing if matches!(node, Node::Missing) => Val::V(Value::Number(0.0)),
        other => other,
    }
}

/// What `f` picks for each place of `keys`, from choices worked out as
/// arrays beside them. `f` is given the key and answers with the number of
/// a choice or a value of its own.
pub(super) fn pick_each(
    calc: &mut Calc,
    keys: &[Arc<Array>],
    choices: &[&Node],
    f: impl Fn(&[&Value]) -> Result<usize, Value>,
) -> Val {
    let mut arrays = keys.to_vec();
    for node in choices {
        let val = chosen(calc, node);
        let val = calc.settled(val);
        arrays.push(match val {
            Val::V(value) => Arc::new(Array::single(value)),
            other => match calc.array(&other) {
                Ok(array) => array,
                Err(error) => Arc::new(Array::single(Value::Error(error))),
            },
        });
    }
    let borrowed: Vec<&Array> = arrays.iter().map(|array| &**array).collect();
    Val::from(zip_arrays(&borrowed, |values| {
        match f(&values[..keys.len()]) {
            Ok(choice) => match values[keys.len() + choice] {
                // An empty cell chosen for a place of an array is 0.
                Value::Empty => Value::Number(0.0),
                value => value.clone(),
            },
            Err(value) => value,
        }
    }))
}

fn if_(calc: &mut Calc, args: &[Node]) -> Val {
    let test = calc.eval(&args[0]);
    match calc.settled(test) {
        Val::Array(array) => {
            let choices: Vec<&Node> = args[1..].iter().collect();
            pick_each(calc, &[array], &choices, |test| {
                match (to_bool(test[0]), choices.len()) {
                    (Err(error), _) => Err(Value::Error(error)),
                    (Ok(true), 0) => Err(Value::Bool(true)),
                    (Ok(true), _) => Ok(0),
                    (Ok(false), 2) => Ok(1),
                    (Ok(false), _) => Err(Value::Bool(false)),
                }
            })
        }
        test => {
            let test = match test {
                Val::V(value) => value,
                Val::Missing => Value::Empty,
                _ => return Val::err(CellError::Value),
            };
            match to_bool(&test) {
                Err(error) => Val::err(error),
                Ok(truth) => match args.get(if truth { 1 } else { 2 }) {
                    Some(node) => chosen(calc, node),
                    None => Val::V(Value::Bool(truth)),
                },
            }
        }
    }
}

/// IFERROR and IFNA: the errors `caught` takes are replaced.
fn if_caught(calc: &mut Calc, args: &[Node], caught: fn(CellError) -> bool) -> Val {
    let value = calc.eval(&args[0]);
    if value.is_many() {
        let array = match calc.array(&value) {
            Ok(array) => array,
            Err(error) => return Val::err(error),
        };
        let any = array
            .held_values()
            .iter()
            .any(|value| matches!(value, Value::Error(error) if caught(*error)))
            || matches!(array.rest(), Value::Error(error) if caught(*error));
        if !any {
            return value;
        }
        return pick_each(calc, &[array], &[&args[1]], |value| match value[0] {
            Value::Error(error) if caught(*error) => Ok(0),
            Value::Empty => Err(Value::Number(0.0)),
            other => Err(other.clone()),
        });
    }
    let error = match &value {
        Val::Area(..) => {
            let single = calc.single(value.clone());
            match single {
                Value::Error(error) => Some(error),
                _ => None,
            }
        }
        Val::Areas(_) => Some(CellError::Value),
        other => other.error(),
    };
    match error {
        Some(error) if caught(error) => match calc.eval(&args[1]) {
            // Excel gives empty text for `IFERROR(x,)`.
            Val::Missing => Val::V(Value::Text(String::new())),
            other => other,
        },
        _ => match value {
            Val::Missing => Val::V(Value::Number(0.0)),
            other => other,
        },
    }
}

fn ifs(calc: &mut Calc, args: &[Node]) -> Val {
    if !args.len().is_multiple_of(2) {
        return Val::err(CellError::Value);
    }
    for (i, pair) in args.chunks(2).enumerate() {
        let test = calc.eval(&pair[0]);
        match calc.settled(test) {
            Val::V(value) => match to_bool(&value) {
                Err(error) => return Val::err(error),
                Ok(true) => return chosen(calc, &pair[1]),
                Ok(false) => {}
            },
            Val::Missing => {}
            Val::Array(first) => {
                // From here on, place by place.
                let rest = &args[i * 2..];
                let mut tests = vec![first];
                for pair in rest.chunks(2).skip(1) {
                    let test = calc.eval(&pair[0]);
                    let test = calc.settled(test);
                    tests.push(match test {
                        Val::V(value) => Arc::new(Array::single(value)),
                        other => match calc.array(&other) {
                            Ok(array) => array,
                            Err(error) => return Val::err(error),
                        },
                    });
                }
                let choices: Vec<&Node> = rest.chunks(2).map(|pair| &pair[1]).collect();
                return pick_each(calc, &tests, &choices, |tests| {
                    for (i, test) in tests.iter().enumerate() {
                        match to_bool(test) {
                            Err(error) => return Err(Value::Error(error)),
                            Ok(true) => return Ok(i),
                            Ok(false) => {}
                        }
                    }
                    Err(Value::Error(CellError::Na))
                });
            }
            _ => return Val::err(CellError::Value),
        }
    }
    Val::err(CellError::Na)
}

/// Whether SWITCH takes two values for the same: of one kind, and equal.
fn same(a: &Value, b: &Value) -> bool {
    let kind = |v: &Value| std::mem::discriminant(v);
    (kind(a) == kind(b) || a.is_empty() || b.is_empty())
        && crate::formula::value::compare(a, b).is_eq()
}

fn switch(calc: &mut Calc, args: &[Node]) -> Val {
    let expression = calc.eval(&args[0]);
    let expression = calc.settled(expression);
    let cases = &args[1..];
    let default = (cases.len() % 2 == 1).then(|| &cases[cases.len() - 1]);
    let pairs = &cases[..cases.len() - cases.len() % 2];
    if let Val::Array(array) = &expression {
        let mut keys = vec![array.clone()];
        for pair in pairs.chunks(2) {
            let value = calc.eval(&pair[0]);
            let value = calc.settled(value);
            keys.push(match value {
                Val::V(value) => Arc::new(Array::single(value)),
                Val::Array(array) => array,
                _ => Arc::new(Array::single(Value::Empty)),
            });
        }
        let mut choices: Vec<&Node> = pairs.chunks(2).map(|pair| &pair[1]).collect();
        let count = choices.len();
        choices.extend(default);
        return pick_each(calc, &keys, &choices, |keys| {
            if let Value::Error(error) = keys[0] {
                return Err(Value::Error(*error));
            }
            match keys[1..].iter().position(|key| same(keys[0], key)) {
                Some(i) => Ok(i),
                None if default.is_some() => Ok(count),
                None => Err(Value::Error(CellError::Na)),
            }
        });
    }
    let expression = match expression {
        Val::V(Value::Error(error)) => return Val::err(error),
        Val::V(value) => value,
        _ => Value::Empty,
    };
    for pair in pairs.chunks(2) {
        let value = calc.eval(&pair[0]);
        match calc.single(value) {
            Value::Error(error) => return Val::err(error),
            value if same(&expression, &value) => return chosen(calc, &pair[1]),
            _ => {}
        }
    }
    match default {
        Some(node) => chosen(calc, node),
        None => Val::err(CellError::Na),
    }
}

/// One value a LAMBDA gave for a place of an array: Excel has no arrays
/// inside arrays.
fn one_result(calc: &mut Calc, result: Val) -> Value {
    if result.is_many() {
        return Value::Error(CellError::Calc);
    }
    match calc.single(result) {
        Value::Empty => Value::Number(0.0),
        value => value,
    }
}

/// The parts of a range stay references, so that a LAMBDA may use ROW or
/// OFFSET on them.
fn lines(val: &Val, array: &Array, rows: bool) -> Vec<Val> {
    let count = if rows { array.rows() } else { array.cols() };
    (0..count)
        .map(|i| match val {
            Val::Area(sheet, range) => {
                let mut line = *range;
                if rows {
                    line.start.row += i as u32;
                    line.end.row = line.start.row;
                } else {
                    line.start.col += i as u32;
                    line.end.col = line.start.col;
                }
                Val::Area(*sheet, line)
            }
            _ if rows => Val::from(array.row_at(i)),
            _ => Val::from(array.col_at(i)),
        })
        .collect()
}

fn by_lines(calc: &mut Calc, args: &[Val], rows: bool) -> Res<Array> {
    let array = calc.array(&args[0])?;
    let mut results = Vec::new();
    for line in lines(&args[0], &array, rows) {
        let result = calc.apply(&args[1], vec![line]);
        results.push(one_result(calc, result));
        if calc.stopped() {
            break;
        }
    }
    if calc.stopped() {
        return Ok(Array::single(Value::Empty));
    }
    if rows {
        Array::column(results)
    } else {
        Array::row(results)
    }
}

fn make_array(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let mut size = [0usize; 2];
    for (i, size) in size.iter_mut().enumerate() {
        let n = calc.single(args[i].clone());
        let n = crate::formula::value::to_number(&n)?.trunc();
        if !(1.0..=1_048_576.0).contains(&n) {
            return Err(CellError::Value);
        }
        *size = n as usize;
    }
    let [rows, cols] = size;
    if rows as u64 * cols as u64 > MAX_ARRAY {
        return Err(CellError::Num);
    }
    let mut data = Vec::new();
    for r in 1..=rows {
        for c in 1..=cols {
            let place = vec![
                Val::V(Value::Number(r as f64)),
                Val::V(Value::Number(c as f64)),
            ];
            let result = calc.apply(&args[2], place);
            data.push(one_result(calc, result));
            if calc.stopped() {
                return Ok(Array::single(Value::Empty));
            }
        }
    }
    Array::new(rows, cols, data)
}

fn map(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let (lambda, sources) = args.split_last().ok_or(CellError::Value)?;
    if !matches!(lambda, Val::Lambda(_)) {
        return Err(lambda.error().unwrap_or(CellError::Value));
    }
    let mut arrays = Vec::new();
    for source in sources {
        arrays.push(match source {
            Val::V(value) => Arc::new(Array::single(value.clone())),
            other => calc.array(other)?,
        });
    }
    let borrowed: Vec<&Array> = arrays.iter().map(|array| &**array).collect();
    // A single range goes to the LAMBDA cell by cell, still references.
    let cells = match sources {
        [Val::Area(sheet, range)] => Some((*sheet, *range)),
        _ => None,
    };
    if let (Some((sheet, range)), [array]) = (cells, &borrowed[..])
        && array.rest_count() == 0
    {
        return Array::build(array.rows(), array.cols(), |r, c| {
            if calc.stopped() {
                return Value::Empty;
            }
            let at = crate::CellRef::new(range.start.row + r as u32, range.start.col + c as u32);
            let cell = Val::Area(sheet, crate::CellRange::cell(at));
            let result = calc.apply(lambda, vec![cell]);
            one_result(calc, result)
        });
    }
    zip_arrays(&borrowed, |values| {
        if calc.stopped() {
            return Value::Empty;
        }
        let values = values
            .iter()
            .map(|value| Val::V((*value).clone()))
            .collect();
        let result = calc.apply(lambda, values);
        one_result(calc, result)
    })
}

fn reduce(calc: &mut Calc, args: &[Val]) -> Res<Val> {
    let array = calc.array(&args[1])?;
    let mut so_far = match &args[0] {
        Val::Missing => Val::V(Value::Empty),
        other => other.clone(),
    };
    for value in array.values() {
        so_far = calc.apply(&args[2], vec![so_far, Val::V(value.clone())]);
        if calc.stopped() {
            break;
        }
    }
    Ok(so_far)
}

fn scan(calc: &mut Calc, args: &[Val]) -> Res<Array> {
    let array = calc.array(&args[1])?;
    // Without an initial value the first value starts, untouched.
    let mut so_far = match &args[0] {
        Val::Missing => None,
        other => Some(calc.single(other.clone())),
    };
    let mut data = Vec::with_capacity(array.len());
    for value in array.values() {
        let next = match so_far {
            None => value.clone(),
            Some(before) => {
                let result = calc.apply(&args[2], vec![Val::V(before), Val::V(value.clone())]);
                one_result(calc, result)
            }
        };
        data.push(next.clone());
        so_far = Some(next);
        if calc.stopped() {
            return Ok(Array::single(Value::Empty));
        }
    }
    Array::new(array.rows(), array.cols(), data)
}
