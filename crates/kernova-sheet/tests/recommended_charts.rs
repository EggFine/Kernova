//! Tables of all sorts, and the chart that is recommended first for each.

use kernova_chart::ChartKind::{self, *};
use kernova_chart::recommend::recommend;
use kernova_sheet::{CellRange, CellRef, Origin, Workbook};

/// What is recommended for a table, whose cells are apart by spaces, an
/// empty one written as a dot; and how many series it is taken as.
fn advised(text: &str) -> (Vec<ChartKind>, usize) {
    let mut book = Workbook::new();
    let sheet = book.active();
    let mut end = CellRef::new(0, 0);
    book.edit(Origin::User, |tx| {
        for (row, line) in text.lines().enumerate() {
            for (col, cell) in line.split_whitespace().enumerate() {
                let at = CellRef::new(row as u32, col as u32);
                end = CellRef::new(end.row.max(at.row), end.col.max(at.col));
                if cell != "." {
                    tx.set_input(sheet, at, cell)?;
                }
            }
        }
        Ok(())
    })
    .unwrap();
    let range = CellRange::new(CellRef::new(0, 0), end);
    let of = book.chart_range(sheet, range, ColumnClustered).unwrap();
    let mut chart = book.new_chart(&of, ColumnClustered, 9.0).unwrap();
    book.fill_chart(&mut chart, sheet);
    let table = chart.table();
    (recommend(&table), table.series.len())
}

/// A head and rows made from numbers.
fn rows(head: &str, count: u32, row: impl Fn(u32) -> String) -> String {
    let rows: Vec<String> = (0..count).map(row).collect();
    format!("{head}\n{}", rows.join("\n"))
}

#[test]
fn twenty_five_tables_and_their_charts() {
    let months = |count: u32| {
        rows("月份 销量", count, |i| {
            format!("{}月 {}", i + 1, 100 + i * 17 % 60)
        })
    };
    let spread = rows("", 40, |i| (i * i * 31 % 97).to_string());
    let tables: Vec<(&str, String, ChartKind, usize)> = vec![
        ("a few months", months(6), ColumnClustered, 1),
        ("a year of months", months(12), Line, 1),
        (
            "months written out, two years",
            rows("月份 去年 今年", 12, |i| {
                let names = [
                    "一月", "二月", "三月", "四月", "五月", "六月", "七月", "八月", "九月", "十月",
                    "十一月", "十二月",
                ];
                format!("{} {} {}", names[i as usize], 50 + i * 3, 61 + i * 2)
            }),
            Line,
            2,
        ),
        (
            "days",
            rows("日期 访客", 15, |i| format!("2026/3/{} {}", i + 1, 300 + i * i)),
            Line,
            1,
        ),
        (
            "a few days",
            rows("日期 访客", 4, |i| format!("2026/3/{} {}", i + 1, 300 + i)),
            Line,
            1,
        ),
        (
            "products",
            "产品 销量\n茶 30\n米 52\n面 41".into(),
            ColumnClustered,
            1,
        ),
        (
            "names that are long",
            "门店 销量\n北京市海淀区中关村大街店 30\n上海市浦东新区陆家嘴环路店 52\n广州市天河区体育西路店 41"
                .into(),
            BarClustered,
            1,
        ),
        (
            "many names",
            rows("城市 人数", 14, |i| {
                let names: Vec<char> = "京沪津渝穗深杭宁蓉汉长沙郑青".chars().collect();
                format!("{} {}", names[i as usize], 90 + i * 37 % 50)
            }),
            BarClustered,
            1,
        ),
        (
            "two levels of names",
            "区 店 额\n东 甲 10\n. 乙 25\n西 丙 31\n. 丁 14".into(),
            Treemap,
            1,
        ),
        (
            "what a balance goes through",
            "项目 金额\n年初 5200\n收入 3100\n服务 1450\n退款 -620\n人工 -2300\n营销 -900\n年末 5930"
                .into(),
            Waterfall,
            1,
        ),
        (
            "two measures of the same things",
            "广告费 销量\n12.5 340\n18 410\n9 260\n25 560\n31 640".into(),
            Scatter,
            2,
        ),
        (
            "three measures",
            "长 宽 重\n12.5 3 8\n18 4 9\n9 2 5\n25 5 13\n31 9 20".into(),
            Scatter,
            3,
        ),
        ("one long column", format!("分数{spread}"), Histogram, 1),
        (
            "amounts and a rate",
            "产品 销售额 增长率\n茶 1250 12%\n米 680 8%\n面 320 25%".into(),
            ColumnLineSecondary,
            2,
        ),
        (
            "more columns than rows, one a rate",
            "产品 一季度 二季度 三季度 四季度 增长率\n茶 1250 1460 1380 1720 12%\n米 680 720 810 940 8%"
                .into(),
            ColumnLineSecondary,
            5,
        ),
        (
            "of another size altogether",
            "月份 销售额 订单\n一月 125000 82\n二月 98000 64\n三月 143000 91".into(),
            ColumnLineSecondary,
            2,
        ),
        (
            "years",
            "年份 产量\n2023 40\n2024 46\n2025 51\n2026 58".into(),
            Line,
            1,
        ),
        (
            "several series",
            "产品 京 沪 穗\n茶 3 4 5\n米 5 2 6\n面 4 4 3\n油 6 5 4".into(),
            ColumnClustered,
            3,
        ),
        (
            "quarters",
            "季度 京 沪\n第一季度 3 4\n第二季度 5 2\n第三季度 4 4\n第四季度 6 5".into(),
            ColumnClustered,
            2,
        ),
        (
            "gains and losses",
            "地区 利润\n东 30\n西 -12\n南 21\n北 -5".into(),
            ColumnClustered,
            1,
        ),
        ("nothing yet", "地区 利润\n东 0\n西 0\n南 0".into(), ColumnClustered, 1),
        (
            "shares of a whole",
            "渠道 占比\n门店 45%\n网店 35%\n批发 20%".into(),
            Pie,
            1,
        ),
        (
            "prices of a share",
            "日期 开盘 最高 最低 收盘\n2026/3/2 10 12 9 11\n2026/3/3 11 13 10 12\n2026/3/4 12 12 8 9"
                .into(),
            StockOpenHighLowClose,
            4,
        ),
        (
            "with the volume",
            "日期 成交量 盘高 盘低 收盘\n2026/3/2 9000 12 9 11\n2026/3/3 8000 13 10 12\n2026/3/4 9900 12 8 9"
                .into(),
            StockVolumeHighLowClose,
            4,
        ),
        (
            "days of the week",
            "星期 人数\n周一 30\n周二 28\n周三 35\n周四 31\n周五 44\n周六 60\n周日 57".into(),
            ColumnClustered,
            1,
        ),
    ];
    assert_eq!(tables.len(), 25);
    for (what, text, first, series) in &tables {
        let (kinds, count) = advised(text);
        assert_eq!(
            (kinds.first(), count),
            (Some(first), *series),
            "{what}: {kinds:?}"
        );
    }
}

#[test]
fn what_would_say_something_wrong_is_left_out() {
    let none_of = |text: &str, wrong: &[ChartKind]| {
        let (kinds, _) = advised(text);
        for kind in wrong {
            assert!(!kinds.contains(kind), "{text}: {kinds:?}");
        }
    };
    let whole = [Pie, Doughnut, Treemap, Sunburst];
    none_of("地区 利润\n东 30\n西 -12\n南 21", &whole);
    none_of("地区 利润\n东 0\n西 0\n南 0", &whole);
    none_of(
        "地区 甲 乙\n东 3 -1\n西 -2 4",
        &[ColumnStacked, ColumnPercent],
    );
    // Steps that lose some at each are a funnel too.
    let (steps, _) = advised("步骤 人数\n访问 900\n注册 420\n试用 210\n付款 60");
    assert!(steps.contains(&Funnel), "{steps:?}");
}
