//! What each function Kernova evaluates is for, as Excel's 插入函数
//! dialog and its argument hints tell it: the category, the arguments in
//! Excel's own words and a line on what it gives.

/// The categories of Excel's 插入函数 dialog that Kernova's functions
/// fall in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Math,
    Statistical,
    Text,
    Logical,
    Lookup,
    DateTime,
    Information,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Math,
        Category::Statistical,
        Category::Text,
        Category::Logical,
        Category::Lookup,
        Category::DateTime,
        Category::Information,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Math => "数学与三角函数",
            Category::Statistical => "统计",
            Category::Text => "文本",
            Category::Logical => "逻辑",
            Category::Lookup => "查找与引用",
            Category::DateTime => "日期与时间",
            Category::Information => "信息",
        }
    }
}

/// One function's help.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionHelp {
    pub name: &'static str,
    pub category: Category,
    /// The arguments as Excel names them: optional ones in brackets, and
    /// `...` where more of the one before may follow.
    pub args: &'static [&'static str],
    pub summary: &'static str,
}

impl FunctionHelp {
    /// `SUM(number1, [number2], ...)`.
    pub fn syntax(&self) -> String {
        format!("{}({})", self.name, self.args.join(", "))
    }

    /// Which of [`Self::args`] the argument at `index` is: past the end
    /// of one that goes on, the one before the `...`.
    pub fn arg_at(&self, index: usize) -> Option<usize> {
        let goes_on = self.args.last() == Some(&"...");
        let named = self.args.len() - usize::from(goes_on);
        if index < named {
            Some(index)
        } else if goes_on && named > 0 {
            Some(named - 1)
        } else {
            None
        }
    }
}

use Category::*;

const fn f(
    name: &'static str,
    category: Category,
    args: &'static [&'static str],
    summary: &'static str,
) -> FunctionHelp {
    FunctionHelp {
        name,
        category,
        args,
        summary,
    }
}

/// Every function of [`super::FUNCTIONS`], in the same order.
const HELP: &[FunctionHelp] = &[
    f(
        "ABS",
        Math,
        &["number"],
        "返回数字的绝对值，即不带正负号的数。",
    ),
    f(
        "AND",
        Logical,
        &["logical1", "[logical2]", "..."],
        "所有参数都为 TRUE 时返回 TRUE，否则返回 FALSE。",
    ),
    f(
        "AVERAGE",
        Statistical,
        &["number1", "[number2]", "..."],
        "返回参数的算术平均值。",
    ),
    f(
        "AVERAGEIF",
        Statistical,
        &["range", "criteria", "[average_range]"],
        "返回区域中满足给定条件的单元格的平均值。",
    ),
    f(
        "CHOOSE",
        Lookup,
        &["index_num", "value1", "[value2]", "..."],
        "按序号从一串值中选出一个。",
    ),
    f(
        "CONCAT",
        Text,
        &["text1", "[text2]", "..."],
        "把一串文本或区域里的文本连成一个。",
    ),
    f(
        "CONCATENATE",
        Text,
        &["text1", "[text2]", "..."],
        "把几个文本字符串连成一个。",
    ),
    f(
        "COUNT",
        Statistical,
        &["value1", "[value2]", "..."],
        "计算区域中包含数字的单元格个数。",
    ),
    f(
        "COUNTA",
        Statistical,
        &["value1", "[value2]", "..."],
        "计算区域中不是空白的单元格个数。",
    ),
    f(
        "COUNTBLANK",
        Statistical,
        &["range"],
        "计算区域中空白单元格的个数。",
    ),
    f(
        "COUNTIF",
        Statistical,
        &["range", "criteria"],
        "计算区域中满足给定条件的单元格个数。",
    ),
    f(
        "COUNTIFS",
        Statistical,
        &[
            "criteria_range1",
            "criteria1",
            "[criteria_range2, criteria2]",
            "...",
        ],
        "计算同时满足多组条件的单元格个数。",
    ),
    f(
        "DATE",
        DateTime,
        &["year", "month", "day"],
        "由年、月、日返回代表这个日期的序列号。",
    ),
    f(
        "DAY",
        DateTime,
        &["serial_number"],
        "返回日期是一个月中的第几天，1 到 31。",
    ),
    f(
        "EXACT",
        Text,
        &["text1", "text2"],
        "比较两个文本是否完全相同，区分大小写。",
    ),
    f("FALSE", Logical, &[], "返回逻辑值 FALSE。"),
    f(
        "FIND",
        Text,
        &["find_text", "within_text", "[start_num]"],
        "返回一个文本在另一个文本中开始的位置，区分大小写。",
    ),
    f(
        "HLOOKUP",
        Lookup,
        &[
            "lookup_value",
            "table_array",
            "row_index_num",
            "[range_lookup]",
        ],
        "在区域的首行查找值，返回同一列中指定行的值。",
    ),
    f(
        "IF",
        Logical,
        &["logical_test", "[value_if_true]", "[value_if_false]"],
        "条件成立时返回一个值，不成立时返回另一个值。",
    ),
    f(
        "IFERROR",
        Logical,
        &["value", "value_if_error"],
        "值是错误时返回 value_if_error，否则返回值本身。",
    ),
    f(
        "IFNA",
        Logical,
        &["value", "value_if_na"],
        "值是 #N/A 时返回 value_if_na，否则返回值本身。",
    ),
    f(
        "IFS",
        Logical,
        &["logical_test1", "value_if_true1", "..."],
        "依次检查条件，返回第一个成立的条件对应的值。",
    ),
    f(
        "INDEX",
        Lookup,
        &["array", "row_num", "[column_num]"],
        "返回区域中指定行和列交叉处的值。",
    ),
    f("INT", Math, &["number"], "把数字向下取整到最接近的整数。"),
    f(
        "ISBLANK",
        Information,
        &["value"],
        "值是空白单元格时返回 TRUE。",
    ),
    f(
        "ISERR",
        Information,
        &["value"],
        "值是 #N/A 以外的错误时返回 TRUE。",
    ),
    f(
        "ISERROR",
        Information,
        &["value"],
        "值是任何错误时返回 TRUE。",
    ),
    f(
        "ISLOGICAL",
        Information,
        &["value"],
        "值是逻辑值 TRUE 或 FALSE 时返回 TRUE。",
    ),
    f("ISNA", Information, &["value"], "值是 #N/A 时返回 TRUE。"),
    f("ISNUMBER", Information, &["value"], "值是数字时返回 TRUE。"),
    f("ISTEXT", Information, &["value"], "值是文本时返回 TRUE。"),
    f(
        "LEFT",
        Text,
        &["text", "[num_chars]"],
        "从文本的第一个字符起，返回指定个数的字符。",
    ),
    f("LEN", Text, &["text"], "返回文本中的字符个数。"),
    f("LOWER", Text, &["text"], "把文本中的字母都换成小写。"),
    f(
        "MATCH",
        Lookup,
        &["lookup_value", "lookup_array", "[match_type]"],
        "返回值在区域中的相对位置。",
    ),
    f(
        "MAX",
        Statistical,
        &["number1", "[number2]", "..."],
        "返回一组数值中的最大值，不计逻辑值和文本。",
    ),
    f(
        "MID",
        Text,
        &["text", "start_num", "num_chars"],
        "从文本中指定的位置起，返回指定个数的字符。",
    ),
    f(
        "MIN",
        Statistical,
        &["number1", "[number2]", "..."],
        "返回一组数值中的最小值，不计逻辑值和文本。",
    ),
    f("MOD", Math, &["number", "divisor"], "返回两数相除的余数。"),
    f(
        "MONTH",
        DateTime,
        &["serial_number"],
        "返回日期的月份，1（一月）到 12（十二月）。",
    ),
    f("NA", Information, &[], "返回错误值 #N/A。"),
    f(
        "NOT",
        Logical,
        &["logical"],
        "把逻辑值反过来：TRUE 变 FALSE，FALSE 变 TRUE。",
    ),
    f(
        "OR",
        Logical,
        &["logical1", "[logical2]", "..."],
        "任一参数为 TRUE 时返回 TRUE，全部为 FALSE 时返回 FALSE。",
    ),
    f("PI", Math, &[], "返回圆周率 π，精确到 15 位。"),
    f("POWER", Math, &["number", "power"], "返回数字的乘幂。"),
    f(
        "PRODUCT",
        Math,
        &["number1", "[number2]", "..."],
        "返回所有参数的乘积。",
    ),
    f(
        "REPT",
        Text,
        &["text", "number_times"],
        "把文本重复指定的次数。",
    ),
    f(
        "RIGHT",
        Text,
        &["text", "[num_chars]"],
        "从文本的最后一个字符起，返回指定个数的字符。",
    ),
    f(
        "ROUND",
        Math,
        &["number", "num_digits"],
        "按指定的位数把数字四舍五入。",
    ),
    f(
        "ROUNDDOWN",
        Math,
        &["number", "num_digits"],
        "按指定的位数向零的方向舍去。",
    ),
    f(
        "ROUNDUP",
        Math,
        &["number", "num_digits"],
        "按指定的位数向远离零的方向进位。",
    ),
    f(
        "SEARCH",
        Text,
        &["find_text", "within_text", "[start_num]"],
        "返回一个文本在另一个文本中开始的位置，不区分大小写。",
    ),
    f(
        "SIGN",
        Math,
        &["number"],
        "返回数字的符号：正数为 1，零为 0，负数为 -1。",
    ),
    f("SQRT", Math, &["number"], "返回数字的平方根。"),
    f(
        "SUBSTITUTE",
        Text,
        &["text", "old_text", "new_text", "[instance_num]"],
        "把文本中的一段换成新的文本。",
    ),
    f(
        "SUM",
        Math,
        &["number1", "[number2]", "..."],
        "计算单元格区域中所有数值的和。",
    ),
    f(
        "SUMIF",
        Math,
        &["range", "criteria", "[sum_range]"],
        "对满足条件的单元格求和。",
    ),
    f(
        "SUMIFS",
        Math,
        &[
            "sum_range",
            "criteria_range1",
            "criteria1",
            "[criteria_range2, criteria2]",
            "...",
        ],
        "对同时满足多组条件的单元格求和。",
    ),
    f(
        "SUMPRODUCT",
        Math,
        &["array1", "[array2]", "[array3]", "..."],
        "返回几个区域对应数值的乘积之和。",
    ),
    f(
        "TEXT",
        Text,
        &["value", "format_text"],
        "按数字格式把值写成文本。",
    ),
    f(
        "TEXTJOIN",
        Text,
        &["delimiter", "ignore_empty", "text1", "[text2]", "..."],
        "用分隔符把一串文本或区域里的文本连起来。",
    ),
    f(
        "TRIM",
        Text,
        &["text"],
        "去掉文本前后的空格，词与词之间只留一个空格。",
    ),
    f("TRUE", Logical, &[], "返回逻辑值 TRUE。"),
    f("UPPER", Text, &["text"], "把文本中的字母都换成大写。"),
    f("VALUE", Text, &["text"], "把表示数字的文本换成数字。"),
    f(
        "VLOOKUP",
        Lookup,
        &[
            "lookup_value",
            "table_array",
            "col_index_num",
            "[range_lookup]",
        ],
        "在区域的首列查找值，返回同一行中指定列的值。",
    ),
    f(
        "XOR",
        Logical,
        &["logical1", "[logical2]", "..."],
        "返回所有参数的逻辑“异或”值。",
    ),
    f(
        "YEAR",
        DateTime,
        &["serial_number"],
        "返回日期的年份，1900 到 9999。",
    ),
];

/// The help of a function Kernova evaluates, by its name in any case.
pub fn function_help(name: &str) -> Option<&'static FunctionHelp> {
    let upper = name.to_uppercase();
    HELP.iter().find(|help| help.name == upper)
}

/// The functions of a category, or all of them, by name.
pub fn functions_in(category: Option<Category>) -> impl Iterator<Item = &'static FunctionHelp> {
    HELP.iter()
        .filter(move |help| category.is_none_or(|category| help.category == category))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_function_has_its_help_in_order() {
        let names: Vec<&str> = HELP.iter().map(|help| help.name).collect();
        assert_eq!(names, super::super::FUNCTIONS);
        let sum = function_help("sum").unwrap();
        assert_eq!(sum.syntax(), "SUM(number1, [number2], ...)");
        assert_eq!(sum.arg_at(0), Some(0));
        assert_eq!(sum.arg_at(5), Some(1), "past the end, number2 again");
        let if_ = function_help("IF").unwrap();
        assert_eq!(if_.arg_at(2), Some(2));
        assert_eq!(if_.arg_at(3), None);
        assert_eq!(function_help("PI").unwrap().syntax(), "PI()");
    }
}
