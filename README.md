<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/banner-dark.webp">
  <img src="docs/images/banner-light.webp" alt="Kernova 文档、表格、演示文稿与文本编辑" width="100%">
</picture>

<br>
<br>

<a href="https://github.com/EggFine/Kernova/releases/latest"><img src="https://img.shields.io/github/v/release/EggFine/Kernova?display_name=release&style=flat-square&labelColor=0D2430&color=1F86AE&label=%E6%9C%80%E6%96%B0%E7%89%88%E6%9C%AC" alt="最新版本"></a>
<a href="#安装"><img src="https://img.shields.io/badge/Windows-x64-1F86AE?style=flat-square&labelColor=0D2430" alt="Windows x64"></a>
<a href="#从源码构建"><img src="https://img.shields.io/badge/Rust-1.100-2A9AA5?style=flat-square&labelColor=0D2430" alt="Rust 1.100"></a>
<a href="LICENSE"><img src="https://img.shields.io/badge/%E8%AE%B8%E5%8F%AF%E8%AF%81-GPL--3.0--only-3DB39C?style=flat-square&labelColor=0D2430" alt="GPL-3.0-only"></a>

<br>
<br>

用 Rust 和 GPUI 构建的桌面办公套件。写文档、算表格、做演示，也能编辑 Markdown 笔记、代码和配置文件。

**[下载](https://github.com/EggFine/Kernova/releases/latest)** &emsp; [功能](#功能) &emsp; [安装](#安装) &emsp; [AI 助手](#ai-助手) &emsp; [常见问题](#常见问题) &emsp; [反馈](https://github.com/EggFine/Kernova/issues)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/slides-dark.webp">
  <img src="docs/images/slides-light.webp" alt="Kernova 演示文稿窗口，左侧是四页缩略图，中间是「海边的读书会」封面，下方可填写演讲备注" width="100%">
</picture>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/document-dark.webp">
    <img src="docs/images/document-light.webp" alt="文档窗口中的经营简报，包含分级标题和门店销售表" width="47%">
  </picture>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/workbook-dark.webp">
    <img src="docs/images/workbook-light.webp" alt="表格窗口中的月度销售明细、公式合计和柱形图" width="50.7%">
  </picture>
</p>

## 0.3.6 新功能

[文本编辑指南](docs/text-editor.md)　[Markdown 写作](docs/markdown.md)　[办公文件指南](docs/office-next.md)　[下载 Windows 版](#安装)

- **配置和代码**　在开始页点「新建文本」。打开 JSON 或 YAML 后，按路径定位字段，直接修改值。用分栏比较文件，批量替换前逐个查看差异。
- **Markdown 写作**　直接编辑排版后的正文，也可以在分栏模式下同时编辑源码和正文。两边共享选区和撤销记录。移动笔记时可以一起更新相对链接。
- **保存和恢复**　恢复稿默认另存为副本。写入文档、工作簿和演示文稿前，Kernova 会再次检查原文件，发现改动或删除时先询问。
- **表格与打印**　剪切后再编辑源单元格，粘贴会保留新输入。另存 CSV 前会提示可能丢失的备注、公式和格式。窄窗口中，幻灯片打印预览移到设置上方。

在开始页点「模板中心」打开实验报告、会议纪要、月度预算或项目周报。文件打开后是未命名副本。试着把月度预算的 `C3` 改成 `480`，检查剩余金额、使用率和柱形图。

<p align="center">
  <img src="docs/images/office-outline.png" width="49%" alt="实验报告的标题大纲和中文排版工具">
  <img src="docs/images/office-budget.png" width="49%" alt="月度预算的结余、超支提醒与对比图">
</p>

## 功能

**[综合文本编辑器](docs/text-editor.md)**

- 在 JSON 或 YAML 中按路径查找配置，改一个值并保留原文件的注释和编码。用[服务配置示例](docs/examples/text/service.yaml)试试。
- 对照两份文件、按列编辑日志、预览多文件替换。CSV 可在工作簿和原文之间选择，Markdown 笔记库可检查反向链接、编辑文件属性并导出交付稿。

**文档**

- 用样式统一标题和正文，插入图片、表格和链接。给宽表格单独分一节，横向排版，其余页面仍然竖排。
- 按 `Ctrl+D` 分别设置中西文字体。缺少字体时，字体框保留文档中的名称，字体对话框会列出本机使用的替代字体。
- 拖动正文图片时，绿色辅助线帮你对齐页面、页边距、分栏和其他图片。按住 `Alt` 暂停吸附，按住 `Ctrl` 拖动可复制，`Esc` 取消拖动。用方向键每次微调 1 磅，拖角点等比缩放，拖边点改变宽或高。
- 选中图片，点旁边的「布局选项」或打开「图片格式 → 文字环绕」。可选嵌入型、四周型、紧密型、穿越型、上下型、衬于文字下方或浮于文字上方。在「文字位置」里可以让文字排在两侧、只在左侧、只在右侧或只在较宽一侧。
- 紧密型让文字沿图片外轮廓排列，穿越型还允许文字进入足够宽的透明空隙。支持读取和保留 Word 手动编辑的环绕顶点。没有自定义轮廓时，按图片透明度计算。无法提取轮廓时按矩形外框排版。
- 在「图片格式 → 与文字的距离」里按厘米分别设置四边间距，上下型只需设置上下间距。浮动图片可随文字移动或固定在页面上，从「位置」里选九个预设之一，也可以输入距纸张左边和上边的距离。
- 多张图片重叠时，用「图层顺序」逐层移动或置于顶层、底层。用「选择下一张重叠图片」选中被遮住的图片。要把图片移到文字前面或后面，请切换文字环绕方式。
- 表格单元格内的浮动图片可撑开行高，文字只在所在单元格内绕排。双击页眉或页脚可编辑其中的图片，选择「衬于文字下方」可制作重复出现的水印。右键可更换图片、复制为图片或另存原图。
- 对 PNG、JPEG、BMP 静态图片，可旋转、翻转，或选「裁剪」向内拖动黑色手柄。可用「样式和裁剪」恢复原图，保留可编辑效果请保存为 KND。执行“压缩并丢弃原图”后请保留原始文件。
- 双击页眉或页脚编辑内容，封面、奇偶页可以分别设置，页码也能从某一节重新开始。
- 在「审阅」里开启修订，查看谁改了哪些文字和格式，逐条接受或拒绝。导出 PDF 时可带上批注和修订。「比较并合并」还可把另一份文档的正文差异转成修订。

**表格**

- 跨工作表引用，按拼音排序、筛选和冻结窗格。在数据表下方继续输入，表格会自动扩展。
- 用 `XLOOKUP` 查找数据，用 `FILTER` 和 `UNIQUE` 生成动态数组。「函数参数」会同步显示公式，提示还缺哪些参数。
- 选中数据按 `Alt+F1` 插入柱形图。单击图表里的标题、图例或数据标签，可以单独调整这些元素。

**演示文稿**

- 在缩略图栏里调整顺序，套用版式和主题，给幻灯片添加表格、形状、图片、批注和备注。
- 在「图片格式」里裁剪、重新着色、调透明度和边框，也能为图片和形状添加阴影。
- 设置切换效果，按 `F5` 从头放映，`Shift+F5` 从当前页放映，`Alt+F5` 打开演示者视图。

文档、工作簿和演示文稿都支持撤销和重做、查找替换、打印、导出 PDF 与意外退出后的恢复。识别为敏感的文件会跳过最近记录、自动恢复和版本备份。按 `Ctrl+,` 打开设置，调整主题、字号和外观。[查看快捷键](docs/shortcuts.md)

## 安装

从 [GitHub Releases](https://github.com/EggFine/Kernova/releases/latest) 下载 Windows x64 版本。升级前请先关闭 Kernova。

- **[安装版](https://github.com/EggFine/Kernova/releases/download/v0.3.6/Kernova-v0.3.6-windows-x64-setup.exe)**　运行安装程序后，可从开始菜单或文件的「打开方式」启动 Kernova。安装只对当前用户生效，保留现有默认应用。
- **[便携版](https://github.com/EggFine/Kernova/releases/download/v0.3.6/Kernova-v0.3.6-windows-x64.zip)**　解压到单独的文件夹，运行 `Kernova.exe`。压缩包包含示例文件和使用指南。

程序尚未签名。若 Windows 提示未知发布者，请先核实下载来源。在「设置 → 关于」里可以检查更新，也可以关闭每日自动检查。

**试一试**　压缩包的 `docs/examples` 里有三份山海书店的示例。打开[销售明细](docs/examples/sales.kns)，把 `C10` 的六月图书销量改为 `2600`，看看合计和右侧柱形图如何变化。也可以给[经营简报](docs/examples/report.knd)加一条批注，或放映[读书会](docs/examples/reading.knp)。

## 文件格式

| 类型 | Kernova 格式 | 其他可打开的格式 |
| --- | --- | --- |
| 文本 | 原格式 | TXT、LOG、JSON、JSONC、JSONL、NDJSON、YAML、TOML、INI、CSV、TSV、[其他格式](docs/text-editor.md) |
| 文档 | `.knd` | `.doc`、`.docx`、`.docm`、`.dotx`、`.dotm`、`.md`、`.markdown`、PDF 文字 |
| 表格 | `.kns` | `.xlsx`、`.xlsm`、`.csv` |
| 演示文稿 | `.knp` | `.pptx`、`.pptm`、`.ppsx`、`.ppsm` |

可以另存为 DOC、DOCX、XLSX 或 PPTX 与他人交换。继续在 Kernova 里编辑时，建议保留一份原生格式的副本。CSV 只保存一张工作表中的显示值。

### Word 97–2003 文档

从 **0.3.2** 起，可以直接打开、编辑并保存 `.doc`，无需安装 Microsoft Word 或 LibreOffice。按 `Ctrl+S` 保存到原文件，按 `F12` 另存为 `.doc`、`.docx` 或 `.knd`。

支持等宽分栏、手动分栏符、表格、列表、内嵌图片、浮动图片、页眉页脚、单段纯文字脚注和尾注、常见文字批注和插入或删除修订。窗口能容纳两页同尺寸纸张时会并排显示，可在「视图」中选择「单页」。

```sh
kernova convert "报告.doc" "报告.docx"
kernova convert "报告.docx" "兼容版.doc"
```

保存到 `.doc` 时，PNG、JPEG、TIFF 保留原编码，静态 GIF、BMP 和 WebP 转为 PNG。遇到动图、复杂脚注、部分修订等无法完整写入的内容时，Kernova 会停止保存并提示另存。

含宏、复杂浮动对象或自定义编号的文件，建议先按 `F12` 保留副本。编辑后重写 `.doc` 会移除宏。缺少原字体时，换行和分页可能变化。暂不支持加密文档及 Word 6.0/95。

## AI 助手

在「设置 → AI 助手」里配置 Claude、OpenAI 或兼容 OpenAI 接口的服务，也可以连接本机的 Ollama 或 LM Studio。密钥保存在系统凭据管理器中。

- **选择范围**　按 `Alt+I` 打开侧栏，在输入框下方查看将发给模型的内容。可以只带选区、当前工作表或幻灯片，也可以不带文件内容。
- **检查修改**　例如选中一列销售数据，让助手写出合计公式。一次回答里的多处修改可以一起撤销。
- **外接工具**　在「设置 → 外接工具」里添加信任的本地程序或远程 MCP 服务。调用前可查看参数并决定是否允许，涉及删改等操作时会再次询问。

### 连接 Codex 或 Claude Code

在「设置 → AI 助手」里找到「让别的 AI 工具连进来」，复制对应客户端的配置。通过 `Kernova mcp` 连接窗口时，修改会直接显示，是否保存由你决定。批量处理文件时可用 `Kernova mcp --headless`，独立运行，不连接窗口。

[配置示例和 MCP 工具列表](docs/mcp.md)

## 常见问题

<details>
<summary>不配置 AI 能用吗？</summary>

可以。编辑文件、计算公式、放映和导出 PDF 都在本地完成，不需要模型账户。使用云端助手时，发送前请检查选中的内容和服务地址。

</details>

<details>
<summary>打开 Office 文件后，为什么有些内容没有显示？</summary>

部分 Office 对象（例如某些 Excel 图表）能随文件保留，但暂时无法显示或编辑。Kernova 不运行宏。遇到导入或保存提示时，请先另存副本，在原应用中核对复杂版式、图表和宏。

</details>

<details>
<summary>可以编辑 PDF 或识别扫描件吗？</summary>

打开 PDF 会提取文字并建立一份新文档。原页版式不会完整复现，扫描件需要先做 OCR。三种文件都能导出 PDF，中文排版需要系统中有相应字体。

</details>

<details>
<summary>怎么从命令行转换格式、导出 PDF？</summary>

在解压目录打开 PowerShell，以下命令使用随包提供的示例文件，无需打开窗口。

```powershell
.\Kernova.exe convert .\docs\examples\sales.kns .\sales.xlsx
.\Kernova.exe export-pdf --comments --changes .\docs\examples\report.knd .\report.pdf
.\Kernova.exe export-pdf .\docs\examples\reading.knp .\reading.pdf
```

</details>

## 从源码构建

界面使用 [GPUI Kit 1.2.0](https://gpui-kit.com) 和 [neo-ui](https://github.com/EggFine/neo-ui)。安装 [rustup](https://rustup.rs/) 后，项目会按 `rust-toolchain.toml` 选用 Rust 1.100。Linux 请先安装下方依赖。

```sh
git clone https://github.com/EggFine/Kernova.git
cd Kernova
cargo run --locked -p kernova
cargo build --release --locked -p kernova
cargo test --workspace --locked
```

### Linux 依赖

Debian / Ubuntu 可使用以下命令，中文字体也用于 PDF 导出测试。

```sh
sudo apt-get install -y pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libx11-dev libx11-xcb-dev libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxcb-render0-dev libvulkan-dev libfontconfig-dev libfreetype-dev fonts-wqy-zenhei
```

[项目结构](docs/architecture.md)　[贡献指南](CONTRIBUTING.md)　[贡献者许可协议](CLA.md)

## 许可

Kernova 提供 [GPL-3.0-only](LICENSE) 和[商业授权](COMMERCIAL.md)。用 Kernova 创作的文档、表格和演示文稿归你所有。第三方组件按各自的许可证授权，详见 [NOTICE](NOTICE)。
