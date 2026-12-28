# Kernova 开发版试用指南

这份说明对应当前开发版。下文的版本号用于划分开发阶段。正式发布以 [Releases](https://github.com/EggFine/Kernova/releases) 为准。首次试用请另存副本，并保留 KND、KNS 或 KNP 以便继续编辑。

![开始页的模板中心](images/office-templates.png)

## 0.4.0　安装与文件兼容性

Windows x64 构建流程同时生成便携版和当前用户安装包。运行 `*-setup.exe` 后，可以从开始菜单打开 Kernova。安装位置为 `%LOCALAPPDATA%\Programs\Kernova`。安装程序为 KND、KNS、KNP、DOC、DOCX、XLSX、PPTX 和 Markdown 注册“打开方式”，保留系统当前默认应用。升级前请先关闭 Kernova。卸载入口在 Windows「已安装的应用」。

- Windows 工作流在空白运行器上用同一程序构建两个版本标记，依次执行静默安装、升级与卸载。它核对程序文件、版本号、打开命令、默认关联和额外文件是否保留。这项检查不能代替从已发布旧版本的升级测试。
- 兼容性检查同时覆盖从头生成文件和在原文件中保存修改。旧版 DOC 会受到格式转换限制。对带浮动图、复杂分节或修订的文档，请检查分页、斜向旋转、页眉及批注位置。

## 0.4.1　图片编辑

选中正文图片，打开「图片格式」。下图把工作簿截图裁到预算表和图表的范围。图注和后面的段落随图片一起向上移动。

![缩小裁剪范围后的预算插图和下方图注](images/office-picture.png)

| 想做的事 | 操作 |
| --- | --- |
| 裁掉多余的边缘 | 点「裁剪」后拖动黑色手柄。按 Esc 取消。也可从「样式和裁剪」选 1∶1、4∶3、16∶9 或 3∶4 |
| 改变外观 | 在「校正」里输入角度、亮度、对比度、饱和度和锐化值。可叠加椭圆、圆角矩形、菱形或相框 |
| 重新取景 | 用「取消裁剪」保留其他效果，或用「恢复原图及原始大小」全部重置 |
| 移动多幅图 | 先把图片设为浮动，按住 Ctrl 或 Shift 单击同页的其他图片。在「多选排列」中组合、取消组合、对齐或分布。三幅以上图片可等间距排列 |
| 缩小文件 | 在「样式和裁剪」里选择最长边 1920 或 960 像素的压缩命令。**压缩会丢弃保存的原图**，请先保留副本 |

KND 保存原图和编辑参数。DOCX 可用原生属性表达裁剪、旋转、翻转、部分形状、亮度和对比度。使用饱和度、锐化或相框时，导出会将效果合入图片。DOCX 中，同段相邻、锚点参考系和环绕层级一致的浮动图片可导出为 Word 原生组合。旋转、紧密环绕、穿越环绕或跨段的组合仍用 Kernova 标记保存，Word 可能把它们视为独立图片。旧版 DOC 以显示结果为主。

「插入 → 形状和图表」可添加文本框、矩形、圆角矩形、椭圆、菱形，也可插入单系列柱形图、折线图和饼图。选择对象后用同一菜单里的「编辑所选图形」改文字、颜色、字号或图表数据。图表按“项目=数值”填写，用分号隔开。KND 保存编辑数据和预览，DOCX 写入原生形状及图表。带外部数据连接、多个系列或不支持的形状效果的文件请保留原件。在“图片格式”中把特效合入像素可能使图形失去可编辑性。

## 0.4.2　中文排版与阅读

![使用实验报告模板查看文档大纲](images/office-outline.png)

- 在「开始」的字体列表里直接查看字体名称的字形。「字符间距」可输入精确磅数、字符缩放比例、加宽或紧缩量以及升降位置。屏幕与 PDF 按比例横向缩放字形，额外字距按原磅值保留。彩色表情的屏幕显示受系统字体限制。
- 选中汉字，在「拼音指南」中自动标音、手动改音或去除拼音。多音字请复核。这个菜单还提供两行首字下沉和段落竖排。复杂的混排、竖排、首字下沉请以 KND 和 PDF 预览为准。
- 打开段落对话框，用「孤行控制」「段中不分页」或「与下段同页」控制段落跨页。到「布局」选择页面颜色、边框以及草稿、机密、样本水印。
- 在「视图」选择 100%、单页、双页或页宽。双页并排适用于相同纸张尺寸的页面。

## 0.4.3　长文档与审阅

1. 按 `Ctrl+F` 或选择「视图 → 导航窗格」。查找框为空时按标题跳转，有关键字时点结果定位。列表每组展示 60 条，用「上一组」「下一组」翻页。
2. 「插入 → 公式」提供分式、根式、上下标、求和、定积分、矩阵和嵌套公式。选中公式或把光标移到公式边缘，点「编辑选中公式」可修改。输入框支持 TeX 子集，例如 `\frac{\sum_{i=1}^{n}{x_i}}{n}` 和 `\begin{bmatrix}a&b\\c&d\end{bmatrix}`，矩阵最多 16 行、16 列。DOCX 使用 Office Math 元素。复杂的外来公式请保留原件。
3. 「插入 → 引用 → 插入引文」可填写作者、标题和年份。在文末选择「生成参考文献」插入去重后的清单。清单是生成时的快照。引文使用锁定的引用域，尚未对接 Word 的源管理器。
4. 选择「脚注」或「尾注」输入注释。可以组合使用 `**粗体**`、`*斜体*`、`__下划线__`。选中编号或把光标放在编号旁，用「编辑选中注释」修改单段注释。脚注位于页底，尾注集中在末尾。超长注释的跨页排版仍有限制。包含图形、修订或多段的外来注释请保留原件。
5. 打开原稿，先处理已有修订，再选「审阅 → 比较并合并」选择修改稿。正文差异会成为可接受、拒绝或撤销的修订。提示会列出跳过的对象与结构变更数。该操作只比较正文文字，不能自动合并图片、表格结构或所有格式差异。

## 0.5.0　表格、演示与工作区

### 分析月度预算

![带条件格式和预算对比图的月度预算工作簿](images/office-budget.png)

从模板中心打开「月度预算」。把材料支出 `C3` 从 720 改成 480。`D3` 应从 −120 变成 120，标记由红转绿，使用率变为 80%，合计剩余 1340。图表跟随源数据更新。

- 选中含表头的数据，例如 `A1:C5`。在「数据 → 数据透视表」填入行字段 `A`、值字段 `C`，列字段留空，按项目求和。需要交叉统计时指定列字段。也可选计数、平均值、最大值或最小值。结果使用 `GROUPBY` 或 `PIVOTBY` 动态数组。使用 Excel 时需要支持这些函数的版本。
- 「数据 → 条件格式」用数值比较和六位十六进制颜色设置填充。例如在 `D2:D5` 对小于 0 的数值使用 `#FFD9D4`。在条件框输入“清除”可移除规则。
- `A1.:A20` 忽略起始空白，`A1:.A20` 忽略末尾空白，`A1.:.A20` 同时忽略两端空白。内部按 `TRIMRANGE` 计算。
- 「插入 → 智能选图」按选区推荐柱形图、条形图、折线图或散点图。这些常用图表可导出为 Excel 图表，使用单元格引用和数据缓存。Kernova 还会写入用于回读编辑的扩展信息。外部程序可能改写或移除扩展。外部图表、组合图、特殊效果和图片填充的可编辑性仍有限，建议保留 KNS。

### 放映项目周报

![项目周报的切换与对象动画](images/office-weekly.png)

- 在「设计 → 版式母版」将当前页设为同版式新页的样板，也可以同步已有同版式页面的背景、占位框和外观。正文保留，操作可撤销。母版身份用 Kernova 扩展记录，作用范围是同版式页面。
- 在「切换」设置换页效果、方向、时长和自动换页。在「对象动画」选单击出现、逐个淡入或逐个擦入。按对象堆叠顺序播放，标题与页脚保持可见。为已有页设置预设会替换该页原动画，建议先存副本。
- 到项目周报第二页，按 `Shift+F5` 放映。先看到标题，按空格显示正文，再前进才换页。`Alt+F5` 打开演示者视图，可看备注和下一步预览。动画按对象推进，一个文本框内的多个段落一起显示。

### 个人工作区

- 「模板中心」内置会议纪要、实验报告、月度预算、项目周报。新文件带有未保存标记，首次保存需要选择目标位置。点最近文件旁的图钉可将常用文件固定到顶部。
- 在「设置 → 常规 → 文件快捷键」改新建、保存、另存为的快捷键。留空恢复默认值，重新启动后生效。会检查这三项之间的重复和常用保留键。
- 「设置 → 常规 → 内容插件」可以安装或移除本地 JSON。试用[项目协作示例](../examples/project.json)，可从模板中心打开「迭代回顾」，也可选中文字，使用「插入 → 片段 → 添加书名号」。支持 `{{date}}` 和 `{{selection}}`。插件只含模板与片段，不能执行脚本。每个清单最多 64 KiB、32 条内容，最多启用 16 个插件。

## 验证方法

在仓库根目录使用 Rust 1.100。运行模板测试前请指定一个新的空目录，生成器会拒绝覆盖同名文件。

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked --no-fail-fast
mkdir -p /tmp/kernova-templates
KERNOVA_TEMPLATE_EXPORT=/tmp/kernova-templates cargo test --locked -p kernova --bin kernova templates::
```

安装 `python-docx`、`openpyxl` 和 `python-pptx` 后，运行 `python3 tools/office-check/templates.py /tmp/kernova-templates`，用独立读取器核对表格、图表数据、条件格式、讲者备注和动画目标。

还可以用 LibreOffice 导出预算表，再核对 PDF 中八根柱子的颜色、顺序和高度。这一步需要 PyMuPDF，适用于将图表输出为矢量图形的版本。

```sh
mkdir -p /tmp/kernova-print
soffice --headless --convert-to pdf --outdir /tmp/kernova-print /tmp/kernova-templates/月度预算.xlsx
python3 tools/office-check/templates.py /tmp/kernova-templates --budget-pdf /tmp/kernova-print/月度预算.pdf
```

[Open XML 验证脚本](../tools/office-check/validate.ps1)在 PowerShell 7.4 及以上版本中用微软 Open XML SDK 的 Office 2019 规则检查文件结构。将可信 NuGet 包内 `lib/net8.0` 下的 `DocumentFormat.OpenXml.dll`、`DocumentFormat.OpenXml.Framework.dll`（均为 3.2.0）和 `System.IO.Packaging.dll`（8.0.1）放在同一目录。这里用 `./sdk` 表示该目录。检查在本地进行，不会修改文件或启动 Office。

```powershell
$files = Get-ChildItem /tmp/kernova-templates/*.docx,/tmp/kernova-templates/*.xlsx,/tmp/kernova-templates/*.pptx
./tools/office-check/validate.ps1 -AssemblyPath ./sdk -Files $files.FullName
```

[大文档测试](../tools/office-check/large.py)需要 Python、PyMuPDF 和图形环境。它生成 5000 个带序号的段落，强制经过三轮 KND 和 DOCX 转换，每轮回读文本，最后逐页校验 PDF 的序号和顺序。Linux 无桌面环境可用 `xvfb-run -a` 运行。

```sh
cargo build --locked -p kernova
python3 tools/office-check/large.py target/debug/kernova
```

要在本机复测一份报告，运行 `python3 tools/office-check/report.py target/debug/kernova sample.doc`。需安装 PyMuPDF 与 Pillow。检查会比较每次转换前后的纸张尺寸、图片边界、文字顺序和整页与局部像素，完成后自动清除临时副本。附加 `--reference word.pdf` 可与 Word 的 PDF 比较。只比较往返结果时，初次导入已经存在的差异无法检出。运行 `python3 tools/office-check/pages.py target/debug/kernova` 可用 python-docx 生成公开的横向双栏样例并验证字形宽度。

[实验笔记示例源码](../crates/kernova-docx/examples/lab.rs)使用模拟数据。运行 `cargo run --locked -p kernova-docx --example lab -- sample.docx` 可生成带拼音、公式、脚注、引文和页框的测试文件。指定未占用的文件名。

[Word 对照脚本](../tools/office-check/roundtrip.ps1)需要 Windows、PowerShell 7 和桌面版 Word。在本机选择可信的测试文档，原件以只读方式打开。脚本会关闭宏，在临时目录为每一版文档分别保留 Word 与 Kernova 导出的 PDF 和一份汇总 CSV，比较页数、字数、分节、分栏、表格、图片数和页面尺寸。最后仍要对照每页图片分布、字体和换行。含有私人内容的测试产物请勿提交到仓库。

```powershell
./tools/office-check/roundtrip.ps1 ./Kernova.exe ./sample.doc -Cycles 3
```
