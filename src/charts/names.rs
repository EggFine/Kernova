//! What charts are called, as Chinese Excel calls them, and what each is
//! good for.

use kernova_chart::{ChartKind, Family};

/// A kind's name, as 插入图表 has it.
pub(crate) fn kind_name(kind: ChartKind) -> &'static str {
    use ChartKind::*;
    match kind {
        ColumnClustered => "簇状柱形图",
        ColumnStacked => "堆积柱形图",
        ColumnPercent => "百分比堆积柱形图",
        Column3dClustered => "三维簇状柱形图",
        Column3dStacked => "三维堆积柱形图",
        Column3dPercent => "三维百分比堆积柱形图",
        Column3d => "三维柱形图",
        Line => "折线图",
        LineStacked => "堆积折线图",
        LinePercent => "百分比堆积折线图",
        LineMarkers => "带数据标记的折线图",
        LineMarkersStacked => "带数据标记的堆积折线图",
        LineMarkersPercent => "带数据标记的百分比堆积折线图",
        Line3d => "三维折线图",
        Pie => "饼图",
        Pie3d => "三维饼图",
        PieOfPie => "子母饼图",
        BarOfPie => "复合条饼图",
        Doughnut => "圆环图",
        BarClustered => "簇状条形图",
        BarStacked => "堆积条形图",
        BarPercent => "百分比堆积条形图",
        Bar3dClustered => "三维簇状条形图",
        Bar3dStacked => "三维堆积条形图",
        Bar3dPercent => "三维百分比堆积条形图",
        Area => "面积图",
        AreaStacked => "堆积面积图",
        AreaPercent => "百分比堆积面积图",
        Area3d => "三维面积图",
        Area3dStacked => "三维堆积面积图",
        Area3dPercent => "三维百分比堆积面积图",
        Scatter => "散点图",
        ScatterSmoothMarkers => "带平滑线和数据标记的散点图",
        ScatterSmooth => "带平滑线的散点图",
        ScatterLinesMarkers => "带直线和数据标记的散点图",
        ScatterLines => "带直线的散点图",
        Bubble => "气泡图",
        Bubble3d => "三维气泡图",
        StockHighLowClose => "盘高-盘低-收盘图",
        StockOpenHighLowClose => "开盘-盘高-盘低-收盘图",
        StockVolumeHighLowClose => "成交量-盘高-盘低-收盘图",
        StockVolumeOpenHighLowClose => "成交量-开盘-盘高-盘低-收盘图",
        Surface => "三维曲面图",
        SurfaceWireframe => "三维曲面图（框架图）",
        Contour => "曲面图",
        ContourWireframe => "曲面图（俯视框架图）",
        Radar => "雷达图",
        RadarMarkers => "带数据标记的雷达图",
        RadarFilled => "填充雷达图",
        Treemap => "树状图",
        Sunburst => "旭日图",
        Histogram => "直方图",
        Pareto => "排列图",
        BoxWhisker => "箱形图",
        Waterfall => "瀑布图",
        Funnel => "漏斗图",
        ColumnLine => "簇状柱形图 - 折线图",
        ColumnLineSecondary => "簇状柱形图 - 次坐标轴上的折线图",
        AreaColumn => "堆积面积图 - 簇状柱形图",
    }
}

/// When a kind is the one to take, in a sentence.
pub(crate) fn kind_use(kind: ChartKind) -> &'static str {
    use ChartKind::*;
    match kind {
        ColumnClustered => "比较几个类别的大小，类别不多、名字不长时最清楚。",
        ColumnStacked => "看每个类别的总量，以及总量由哪几部分组成。",
        ColumnPercent => "比较各部分在每个类别里占的比例，不看总量。",
        Column3dClustered | Column3dStacked | Column3dPercent => {
            "和平面的柱形图说的一样，多了厚度；要读准数值，平面的更好。"
        }
        Column3d => "同时按类别和系列比较，前面的柱子可能挡住后面的。",
        Line => "看数值随时间怎么变，点很多时也清楚。",
        LineStacked => "看几个部分加起来的总量随时间怎么变。",
        LinePercent => "看每一部分占的比例随时间怎么变。",
        LineMarkers => "看数值随时间怎么变，点不多、想看清每一个点时用。",
        LineMarkersStacked => "看总量随时间怎么变，并标出每一个点。",
        LineMarkersPercent => "看比例随时间怎么变，并标出每一个点。",
        Line3d => "把每条线画成带子，适合看大致走势，不适合读数。",
        Pie => "看一个整体由哪几部分组成，最好不超过七块。",
        Pie3d => "带厚度的饼图；靠前的扇区会显得更大，要读准请用平面的。",
        PieOfPie => "有几块特别小的时候，把它们放到旁边的小饼里看清楚。",
        BarOfPie => "有几块特别小的时候，把它们放到旁边的条里看清楚。",
        Doughnut => "和饼图一样看组成，中间空出来，也能并排放几个系列。",
        BarClustered => "比较几个类别的大小，名字长或者类别多时比柱形图好读。",
        BarStacked => "看总量和它的组成，类别的名字比较长时用。",
        BarPercent => "比较各部分占的比例，类别的名字比较长时用。",
        Bar3dClustered | Bar3dStacked | Bar3dPercent => {
            "和平面的条形图说的一样，多了厚度；要读准数值，平面的更好。"
        }
        Area => "强调数量随时间变化的幅度，系列多时后面的会被挡住。",
        AreaStacked => "看总量随时间怎么变，以及各部分各占多少。",
        AreaPercent => "看各部分占的比例随时间怎么变。",
        Area3d => "把每个系列画成一片，适合看大致走势，不适合读数。",
        Area3dStacked | Area3dPercent => {
            "和平面的面积图说的一样，多了厚度；要读准数值，平面的更好。"
        }
        Scatter => "看两组数之间有没有关系，比如广告费和销量。",
        ScatterSmoothMarkers => "点按顺序连成平滑的线，适合测量出来的曲线，并标出每个点。",
        ScatterSmooth => "点按顺序连成平滑的线，点很多的曲线用这种。",
        ScatterLinesMarkers => "点按顺序用直线连起来，并标出每个点。",
        ScatterLines => "点按顺序用直线连起来，点很多时用这种。",
        Bubble => "在散点图上再多说一个量：气泡越大，数值越大。",
        Bubble3d => "和气泡图一样，气泡画成球。",
        StockHighLowClose => "要三个系列，依次是最高价、最低价、收盘价。",
        StockOpenHighLowClose => "要四个系列，依次是开盘价、最高价、最低价、收盘价。",
        StockVolumeHighLowClose => "要四个系列，依次是成交量、最高价、最低价、收盘价。",
        StockVolumeOpenHighLowClose => "要五个系列，依次是成交量、开盘价、最高价、最低价、收盘价。",
        Surface => "两组条件配出的结果像地形一样画出来，看哪里最高。",
        SurfaceWireframe => "只画曲面的框架，能看见后面。",
        Contour => "从正上方看曲面，像地图上的等高线。",
        ContourWireframe => "从正上方看曲面，只画等高线。",
        Radar => "比较几样东西在好几个方面的长处和短处。",
        RadarMarkers => "比较几样东西在好几个方面的长处和短处，并标出每个点。",
        RadarFilled => "把雷达图围住的地方填上颜色，更看得出哪个整体更强。",
        Treemap => "用方块的大小看分了好几层的组成，类别多时也放得下。",
        Sunburst => "一圈套一圈地看分了好几层的组成，看得出谁属于谁。",
        Histogram => "看一组数大多落在哪一段。",
        Pareto => "从大到小排好，再看前几项加起来占了多少。",
        BoxWhisker => "比较几组数的中间值、散得多开，以及有没有特别的点。",
        Waterfall => "看开头的数经过哪些增减，变成了最后的数。",
        Funnel => "看一步一步往下，每一步还剩多少。",
        ColumnLine => "几个系列单位相同、性质不同时用，比如各月销量和平均值。",
        ColumnLineSecondary => "几个系列的单位或者大小差得很远时用，比如销售额和增长率。",
        AreaColumn => "前一半系列叠成背景，后一半画成柱子拿来和它比。",
    }
}

/// A family's name, as the list in 插入图表 has it.
pub(crate) fn family_name(family: Family) -> &'static str {
    match family {
        Family::Column => "柱形图",
        Family::Line => "折线图",
        Family::Pie => "饼图",
        Family::Bar => "条形图",
        Family::Area => "面积图",
        Family::Scatter => "XY 散点图",
        Family::Stock => "股价图",
        Family::Surface => "曲面图",
        Family::Radar => "雷达图",
        Family::Treemap => "树状图",
        Family::Sunburst => "旭日图",
        Family::Histogram => "直方图",
        Family::BoxWhisker => "箱形图",
        Family::Waterfall => "瀑布图",
        Family::Funnel => "漏斗图",
        Family::Combo => "组合图",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_kind_has_a_name_of_its_own() {
        let names: HashSet<&str> = ChartKind::ALL.iter().map(|kind| kind_name(*kind)).collect();
        assert_eq!(names.len(), ChartKind::ALL.len());
        for kind in ChartKind::ALL {
            assert!(kind_use(*kind).ends_with('。'), "{kind:?}");
        }
    }
}
