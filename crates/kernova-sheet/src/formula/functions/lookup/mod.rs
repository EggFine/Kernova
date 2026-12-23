//! 查找与引用: finding values ([`find`]), working with references
//! ([`refs`]), taking arrays apart and putting them together ([`shape`]),
//! sorting and filtering them ([`sort`]) and grouping them ([`group`]).

mod find;
mod group;
mod refs;
mod shape;
mod sort;

use super::{Call, Category::*, Func, GOES_OUT, NEW, NEW_SHEET, PLACES, VOLATILE, func};
use crate::formula::eval::Calc;
use crate::formula::value::{Array, MAX_ARRAY, Res, Val, to_bool, to_number};
use crate::{CellError, CellRange, CellRef, Value};

pub(super) use refs::{each_cell, one_area};

pub(super) const FUNCS: &[Func] = &[
    func(
        "ADDRESS",
        Lookup,
        "row_num 行号|column_num 列号|[abs_num] 引用类型：1 或省略为绝对，2 行绝对列相对，3 行相对列绝对，4 相对|[a1] TRUE 或省略为 A1 样式，FALSE 为 R1C1 样式|[sheet_text] 工作表名称，写在地址前面；省略则不写",
        "按行号和列号写出单元格地址，结果是文本。",
        Call::Each(refs::address),
    ),
    func(
        "AREAS",
        Lookup,
        "reference 单元格引用；几块区域要用括号括起来，如 (A1:B2,D4)",
        "返回引用里有几块区域。",
        Call::Mixed("r", |_, a| refs::areas(a).into()),
    )
    .with(PLACES),
    func(
        "CHOOSE",
        Lookup,
        "index_num 选第几个，从 1 开始|value1 第一个值|[value2] 更多可选的值|...",
        "按序号从一串值中选出一个。",
        Call::Lazy(refs::choose),
    ),
    func(
        "CHOOSECOLS",
        Lookup,
        "array 要从中取列的数组|col_num1 第几列，负数从右边数起|[col_num2] 更多的列号|...",
        "从数组中按列号取出几列，按给出的顺序排好。",
        Call::Mixed("r", |calc, a| shape::choose_lines(calc, a, false).into()),
    )
    .with(NEW),
    func(
        "CHOOSEROWS",
        Lookup,
        "array 要从中取行的数组|row_num1 第几行，负数从下边数起|[row_num2] 更多的行号|...",
        "从数组中按行号取出几行，按给出的顺序排好。",
        Call::Mixed("r", |calc, a| shape::choose_lines(calc, a, true).into()),
    )
    .with(NEW),
    func(
        "COLUMN",
        Lookup,
        "[reference] 单元格或区域，省略为公式所在的单元格",
        "返回引用的列号；区域有几列就返回几个列号。",
        Call::Mixed("r", |calc, a| refs::places(calc, a, false).into()),
    )
    .with(PLACES),
    func(
        "COLUMNS",
        Lookup,
        "array 区域或数组",
        "返回区域或数组有几列。",
        Call::Mixed("r", |calc, a| refs::count_lines(calc, a, false).into()),
    )
    .with(PLACES),
    func(
        "DROP",
        Lookup,
        "array 要去掉一部分的数组|rows 去掉几行，负数从末尾去掉；可以留空|[columns] 去掉几列，负数从右边去掉",
        "从数组的开头或末尾去掉若干行和列，返回剩下的部分。",
        Call::Mixed("rvv", |calc, a| shape::take(calc, a, true).into()),
    )
    .with(NEW),
    func(
        "EXPAND",
        Lookup,
        "array 要扩大的数组|rows 扩大到几行，留空则不变|[columns] 扩大到几列，省略则不变|[pad_with] 用什么值补齐，省略为 #N/A",
        "把数组扩大到指定的行数和列数，空出来的地方用给定的值补齐。",
        Call::Mixed("rvvv", |calc, a| shape::expand(calc, a).into()),
    )
    .with(NEW),
    func(
        "FILTER",
        Lookup,
        "array 要筛选的数组|include 和数组一样高或一样宽的一列或一行条件，TRUE 的留下|[if_empty] 一个都不符合时返回的值，省略为 #CALC!",
        "按条件留下数组中的一些行或列。",
        Call::Mixed("r", |calc, a| sort::filter(calc, a).into()),
    )
    .with(NEW_SHEET),
    func(
        "FORMULATEXT",
        Lookup,
        "reference 有公式的单元格",
        "以文本返回单元格里的公式；没有公式时返回 #N/A。",
        Call::Mixed("r", |calc, a| refs::formula_text(calc, a).into()),
    )
    .with(NEW | PLACES),
    func(
        "GETPIVOTDATA",
        Lookup,
        "data_field 数据字段的名称|pivot_table 数据透视表中的任意单元格|[field1] 行字段或列字段的名称|[item1] 该字段中的一项|...",
        "从数据透视表中取出汇总数据。Kernova 还没有数据透视表，目前总是返回 #REF!。",
        Call::Mixed("vr|vv", |_, a| refs::get_pivot_data(a).into()),
    ),
    func(
        "GROUPBY",
        Lookup,
        "row_fields 用来分组的一列或几列|values 要汇总的一列或几列|function 汇总用的函数，如 SUM，或自己写的 LAMBDA；用 HSTACK 可以同时给几个|[field_headers] 标题：0 没有标题，1 有但不显示，2 没有但生成，3 有并显示；省略为自动判断|[total_depth] 总计：0 没有，1 总计，2 总计和小计，负数放在顶部；省略为自动|[sort_order] 按结果的第几列排序，负数为降序|[filter_array] 和数据一样高的一列条件，FALSE 的行不参加汇总|[field_relationship] 几个分组列的关系：0 或省略为层次结构，1 为各自独立的表格",
        "按一列或几列分组并汇总数据，用一条公式得到汇总表。",
        Call::Mixed("r", |calc, a| group::group_by(calc, a).into()),
    )
    .with(NEW),
    func(
        "HLOOKUP",
        Lookup,
        "lookup_value 要在首行找的值|table_array 要查找的区域|row_index_num 返回区域的第几行|[range_lookup] TRUE 或省略为近似匹配（首行要升序），FALSE 为精确匹配",
        "在区域的首行查找值，返回同一列中指定行的值。",
        Call::Mixed("vrvv", |calc, a| find::look_up(calc, a, false).into()),
    ),
    func(
        "HSTACK",
        Lookup,
        "array1 第一个数组|[array2] 放在它右边的数组|...",
        "把几个数组从左到右并排成一个；较矮的用 #N/A 补齐。",
        Call::Mixed("r", |calc, a| shape::stack(calc, a, false).into()),
    )
    .with(NEW),
    func(
        "HYPERLINK",
        Lookup,
        "link_location 要打开的网址、文件，或以 # 开头的工作簿内位置|[friendly_name] 单元格里显示的内容，省略则显示地址",
        "生成一个可以点击的链接。",
        Call::Each(refs::hyperlink),
    )
    .with(GOES_OUT),
    func(
        "IMAGE",
        Lookup,
        "source 图片的网址，要以 https:// 开头|[alt_text] 说明图片内容的文字|[sizing] 0 或省略为按比例放进单元格，1 填满单元格，2 原始大小，3 自定大小|[height] 自定的高度，单位为像素|[width] 自定的宽度，单位为像素",
        "从网址取一张图片放进单元格。Kernova 不会自己为公式上网，目前总是返回 #BLOCKED!。",
        Call::Each(refs::image),
    )
    .with(NEW | GOES_OUT),
    func(
        "INDEX",
        Lookup,
        "array 区域或数组|row_num 第几行，0 表示整列|[column_num] 第几列，0 表示整行|[area_num] 引用有几块时用第几块",
        "返回区域中指定行和列交叉处的值。",
        Call::Mixed("rvvv", |calc, a| refs::index(calc, a).into()),
    )
    .with(PLACES),
    func(
        "INDIRECT",
        Lookup,
        "ref_text 写成文本的引用，如 \"B2\"、\"表1!A1:C3\" 或定义的名称|[a1] TRUE 或省略为 A1 样式，FALSE 为 R1C1 样式",
        "把文本变成它所写的引用。",
        Call::Mixed("v", |calc, a| refs::indirect(calc, a).into()),
    )
    .with(VOLATILE),
    func(
        "LOOKUP",
        Lookup,
        "lookup_value 要找的值|lookup_vector 升序排好的一行或一列，或一个数组|[result_vector] 和它一样长的一行或一列，返回其中对应的值",
        "在一行或一列中找不大于某个值的最大值，返回另一行或一列中同一位置的值。",
        Call::Mixed("vrr", |calc, a| find::lookup(calc, a).into()),
    ),
    func(
        "MATCH",
        Lookup,
        "lookup_value 要找的值|lookup_array 在哪一行或哪一列里找|[match_type] 1 或省略：不大于它的最大值，要升序；0：完全相等；-1：不小于它的最小值，要降序",
        "返回值在区域中的相对位置。",
        Call::Mixed("vrv", |calc, a| find::match_(calc, a).into()),
    ),
    func(
        "OFFSET",
        Lookup,
        "reference 从哪个单元格或区域算起|rows 向下移几行，负数向上|cols 向右移几列，负数向左|[height] 新区域有几行，省略则不变|[width] 新区域有几列，省略则不变",
        "从一个引用移动若干行和列，返回那里的引用。",
        Call::Mixed("rv", |_, a| refs::offset(a).into()),
    )
    .with(VOLATILE | PLACES),
    func(
        "PIVOTBY",
        Lookup,
        "row_fields 用来分行的一列或几列|col_fields 用来分列的一列或几列|values 要汇总的一列或几列|function 汇总用的函数，如 SUM，或自己写的 LAMBDA；用 HSTACK 可以同时给几个|[field_headers] 标题：0 没有标题，1 有但不显示，2 没有但生成，3 有并显示；省略为自动判断|[row_total_depth] 各行的总计：0 没有，1 总计，2 总计和小计，负数放在顶部；省略为自动|[row_sort_order] 行按第几列排序，先数行字段再数值，负数为降序|[col_total_depth] 各列的总计，写法同上，负数放在左边|[col_sort_order] 列按第几列排序，先数列字段再数值，负数为降序|[filter_array] 和数据一样高的一列条件，FALSE 的行不参加汇总|[relative_to] 函数要两个参数时（如 PERCENTOF）第二个取什么：0 或省略为列总计，1 行总计，2 总计，3 上一级列总计，4 上一级行总计",
        "按行和列两个方向分组并汇总数据，用一条公式得到透视表那样的汇总表。",
        Call::Mixed("r", |calc, a| group::pivot_by(calc, a).into()),
    )
    .with(NEW),
    func(
        "ROW",
        Lookup,
        "[reference] 单元格或区域，省略为公式所在的单元格",
        "返回引用的行号；区域有几行就返回几个行号。",
        Call::Mixed("r", |calc, a| refs::places(calc, a, true).into()),
    )
    .with(PLACES),
    func(
        "ROWS",
        Lookup,
        "array 区域或数组",
        "返回区域或数组有几行。",
        Call::Mixed("r", |calc, a| refs::count_lines(calc, a, true).into()),
    )
    .with(PLACES),
    func(
        "SORT",
        Lookup,
        "array 要排序的数组|[sort_index] 按第几列（或行）排序，省略为 1；可以用数组给几个|[sort_order] 1 或省略为升序，-1 为降序|[by_col] FALSE 或省略为给各行排序，TRUE 为给各列排序",
        "把数组按其中一列或几列的值排好。",
        Call::Mixed("rrrv", |calc, a| sort::sort(calc, a).into()),
    )
    .with(NEW_SHEET),
    func(
        "SORTBY",
        Lookup,
        "array 要排序的数组|by_array1 按它的值排序，和数组一样高或一样宽|[sort_order1] 1 或省略为升序，-1 为降序|[by_array2] 前面相同时再按它排序|[sort_order2] 它的顺序|...",
        "把数组按另外一个或几个数组的值排好。",
        Call::Mixed("r", |calc, a| sort::sort_by(calc, a).into()),
    )
    .with(NEW),
    func(
        "TAKE",
        Lookup,
        "array 要从中取一部分的数组|rows 取几行，负数从末尾取；可以留空|[columns] 取几列，负数从右边取",
        "从数组的开头或末尾取若干行和列。",
        Call::Mixed("rvv", |calc, a| shape::take(calc, a, false).into()),
    )
    .with(NEW),
    func(
        "TOCOL",
        Lookup,
        "array 要排成一列的数组|[ignore] 0 或省略为全部保留，1 去掉空单元格，2 去掉错误值，3 两者都去掉|[scan_by_column] FALSE 或省略为逐行读取，TRUE 为逐列读取",
        "把数组里的值排成一列。",
        Call::Mixed("rvv", |calc, a| shape::in_line(calc, a, true).into()),
    )
    .with(NEW),
    func(
        "TOROW",
        Lookup,
        "array 要排成一行的数组|[ignore] 0 或省略为全部保留，1 去掉空单元格，2 去掉错误值，3 两者都去掉|[scan_by_column] FALSE 或省略为逐行读取，TRUE 为逐列读取",
        "把数组里的值排成一行。",
        Call::Mixed("rvv", |calc, a| shape::in_line(calc, a, false).into()),
    )
    .with(NEW),
    func(
        "TRANSPOSE",
        Lookup,
        "array 要转置的区域或数组",
        "把行变成列，列变成行。",
        Call::Mixed("r", |calc, a| {
            calc.array(&a[0]).map(|array| array.transposed()).into()
        }),
    ),
    func(
        "TRIMRANGE",
        Lookup,
        "range 要修剪的区域或数组|[trim_rows] 去掉哪些空行：0 不去，1 开头的，2 末尾的，3 或省略为两头的|[trim_cols] 去掉哪些空列：0 不去，1 左边的，2 右边的，3 或省略为两边的",
        "去掉区域四周的空行和空列。",
        Call::Mixed("rvv", |calc, a| shape::trim_range(calc, a).into()),
    )
    .with(NEW),
    func(
        "UNIQUE",
        Lookup,
        "array 要去重的数组|[by_col] FALSE 或省略为比较各行，TRUE 为比较各列|[exactly_once] FALSE 或省略为每种留一个，TRUE 为只留出现过一次的",
        "返回数组中不重复的行或列，不分大小写。",
        Call::Mixed("rvv", |calc, a| sort::unique(calc, a).into()),
    )
    .with(NEW),
    func(
        "VLOOKUP",
        Lookup,
        "lookup_value 要在首列找的值|table_array 要查找的区域|col_index_num 返回区域的第几列|[range_lookup] TRUE 或省略为近似匹配（首列要升序），FALSE 为精确匹配",
        "在区域的首列查找值，返回同一行中指定列的值。",
        Call::Mixed("vrvv", |calc, a| find::look_up(calc, a, true).into()),
    ),
    func(
        "VSTACK",
        Lookup,
        "array1 第一个数组|[array2] 接在它下面的数组|...",
        "把几个数组从上到下接成一个；较窄的用 #N/A 补齐。",
        Call::Mixed("r", |calc, a| shape::stack(calc, a, true).into()),
    )
    .with(NEW),
    func(
        "WRAPCOLS",
        Lookup,
        "vector 一行或一列数据|wrap_count 每列放几个值|[pad_with] 最后一列不满时用什么补齐，省略为 #N/A",
        "把一行或一列数据按每列若干个折成几列。",
        Call::Mixed("rvv", |calc, a| shape::wrap(calc, a, false).into()),
    )
    .with(NEW),
    func(
        "WRAPROWS",
        Lookup,
        "vector 一行或一列数据|wrap_count 每行放几个值|[pad_with] 最后一行不满时用什么补齐，省略为 #N/A",
        "把一行或一列数据按每行若干个折成几行。",
        Call::Mixed("rvv", |calc, a| shape::wrap(calc, a, true).into()),
    )
    .with(NEW),
    func(
        "XLOOKUP",
        Lookup,
        "lookup_value 要找的值|lookup_array 在哪一行或哪一列里找|return_array 返回其中对应位置的值，可以有几列|[if_not_found] 找不到时返回的值，省略为 #N/A|[match_mode] 0 或省略为精确匹配，-1 找不到时用下一个较小的，1 找不到时用下一个较大的，2 通配符，3 正则表达式|[search_mode] 1 或省略为从头找，-1 从末尾找，2 在升序数据里二分查找，-2 在降序数据里二分查找",
        "在一行或一列中查找值，返回另一个区域中对应位置的值。",
        Call::Mixed("vrrrvv", |calc, a| find::x_lookup(calc, a).into()),
    )
    .with(NEW),
    func(
        "XMATCH",
        Lookup,
        "lookup_value 要找的值|lookup_array 在哪一行或哪一列里找|[match_mode] 0 或省略为精确匹配，-1 找不到时用下一个较小的，1 找不到时用下一个较大的，2 通配符，3 正则表达式|[search_mode] 1 或省略为从头找，-1 从末尾找，2 在升序数据里二分查找，-2 在降序数据里二分查找",
        "返回值在一行或一列中的位置。",
        Call::Mixed("vrvv", |calc, a| find::x_match(calc, a).into()),
    )
    .with(NEW),
];

/// A single argument's value; empty where it was left out.
fn value(args: &[Val], i: usize) -> Value {
    match args.get(i) {
        Some(Val::V(value)) => value.clone(),
        _ => Value::Empty,
    }
}

fn int(args: &[Val], i: usize) -> Res<f64> {
    to_number(&value(args, i)).map(f64::trunc)
}

/// Whether an argument is there and not left out between commas.
fn given(args: &[Val], i: usize) -> bool {
    args.get(i).is_some_and(|val| !val.is_missing())
}

/// A whole number, `None` for an argument left out either way.
fn opt_int(args: &[Val], i: usize) -> Res<Option<f64>> {
    given(args, i).then(|| int(args, i)).transpose()
}

/// A logical value, FALSE for an argument left out.
fn truth(args: &[Val], i: usize) -> Res<bool> {
    to_bool(&value(args, i))
}

/// Rows of an array: some by their numbers, and after them the last `tail`
/// rows, none of which it holds one by one.
struct Lines {
    at: Vec<usize>,
    tail: usize,
}

impl Lines {
    fn all(at: Vec<usize>) -> Lines {
        Lines { at, tail: 0 }
    }

    /// These rows of an array as an array; `#CALC!` if there are none.
    fn of(&self, array: &Array) -> Res<Array> {
        let rows = self.at.len() + self.tail;
        if rows == 0 {
            return Err(CellError::Calc);
        }
        let held = array.held().1;
        if self.at.len() as u64 * held as u64 > MAX_ARRAY {
            return Err(CellError::Num);
        }
        let mut data = Vec::with_capacity(self.at.len() * held);
        for &row in &self.at {
            for c in 0..held {
                data.push(array.get(row, c).clone());
            }
        }
        let size = (rows, array.cols());
        let rest = array.rest().clone();
        Ok(Array::with_rest(size, (self.at.len(), held), data, rest))
    }
}

/// Does `f` on the rows of an array, or on its columns as if they were
/// rows.
fn by_lines(array: &Array, rows: bool, f: impl FnOnce(&Array) -> Res<Lines>) -> Res<Array> {
    if rows {
        return f(array)?.of(array);
    }
    let turned = array.transposed();
    Ok(f(&turned)?.of(&turned)?.transposed())
}

/// The rows held one by one, and one more if there are any past them: it
/// is like all the others there.
fn rows_apart(array: &Array) -> (usize, Option<usize>) {
    let held = array.held().0;
    (held, (held < array.rows()).then_some(held))
}

/// A whole number from `least` to `most`, or `default` for an argument left
/// out; `#VALUE!` for any other.
fn choice(args: &[Val], i: usize, default: i8, (least, most): (i8, i8)) -> Res<i8> {
    let n = opt_int(args, i)?.unwrap_or(f64::from(default));
    if (f64::from(least)..=f64::from(most)).contains(&n) {
        Ok(n as i8)
    } else {
        Err(CellError::Value)
    }
}

/// The rows and columns of a value, without reading any cell.
fn size(calc: &mut Calc, val: &Val) -> Res<(usize, usize)> {
    match val {
        Val::Area(_, range) => Ok((range.rows() as usize, range.cols() as usize)),
        other => calc.array(other).map(|array| (array.rows(), array.cols())),
    }
}

/// The part of `val` from `(row, col)`, `rows` by `cols`: still a reference
/// if `val` is one.
fn part(
    calc: &mut Calc,
    val: &Val,
    (row, col): (usize, usize),
    (rows, cols): (usize, usize),
) -> Res<Val> {
    let (all_rows, all_cols) = size(calc, val)?;
    if rows == 0 || cols == 0 || row + rows > all_rows || col + cols > all_cols {
        return Err(CellError::Ref);
    }
    if let Val::Area(sheet, range) = val {
        let start = CellRef::new(range.start.row + row as u32, range.start.col + col as u32);
        let end = CellRef::new(start.row + rows as u32 - 1, start.col + cols as u32 - 1);
        return Ok(Val::Area(*sheet, CellRange { start, end }));
    }
    let array = calc.array(val)?;
    if rows == 1 && cols == 1 {
        return Ok(Val::V(array.get(row, col).clone()));
    }
    let held = array.held();
    let held = (
        held.0.saturating_sub(row).min(rows),
        held.1.saturating_sub(col).min(cols),
    );
    let mut data = Vec::with_capacity(held.0 * held.1);
    for r in 0..held.0 {
        for c in 0..held.1 {
            data.push(array.get(row + r, col + c).clone());
        }
    }
    let rest = array.rest().clone();
    Ok(Array::with_rest((rows, cols), held, data, rest).into())
}
