# Kernova

Kernova 是一个使用 [GPUI Kit](https://gpui-kit.com) 和 [neo-ui](https://github.com/EggFine/neo-ui) 开发的跨平台类 Word 软件。从开发初期起就原生支持 AI、MCP 等先进技术，并将它们深度融合进编辑体验中。

表格（Excel）、演示文稿（PowerPoint）和 PDF 的功能已经有了核心部分：读写文件、公式计算、导出 PDF，可以从命令行和代码里用。表格已经有了自己的窗口，演示文稿的界面还没有做，见下文 [表格、演示文稿和 PDF](#表格演示文稿和-pdf)。

## 技术栈

- [GPUI Kit](https://gpui-kit.com) 1.1.0，用 GPUI Fast 引擎
- [neo-ui](https://github.com/EggFine/neo-ui)：界面控件（neo-ui）、外观（neo-look，跟随系统的浅色和深色）和界面语言（neo-i18n）
- Rust 1.100（由 `rust-toolchain.toml` 固定）

## 界面

Kernova 的界面照中文版 Word 排布，用过 Word 就能直接上手；外观用 neo-ui，浅色和深色跟随系统。

- **标题栏**：左边是保存、撤销、重做，中间是文档名（有未保存的修改时显示“已修改”），右边的搜索按钮打开查找栏。
- **功能区**：文件、开始、插入、布局、视图，光标在表格里时多一个“表布局”。每个分组三行高，大按钮占满三行，带文字的小按钮三个一摞；分组右下角的小箭头打开对应的对话框。窗口变窄时分组从右往左折叠成按钮；Ctrl+F1 或双击选项卡把功能区折叠到只剩选项卡，这时单击选项卡临时显示命令，执行完自动收起。
- **后台视图**：点“文件”打开，盖住功能区、文档和状态栏；左边是新建、打开、保存、另存为、打印、导出、关闭，Esc 或返回箭头回到文档。
- **文档**：按纸张分页显示，右键菜单的内容和顺序照 Word。
- **状态栏**：页码、字数、缩放滑块（10%–500%）。

哪些命令和 Word 一样、哪些还没做、哪些故意不同，逐项列在 [docs/word-parity.md](docs/word-parity.md)。

## 当前功能

- **Word 式界面**：功能区和中文版 Word 一样分为文件、开始、插入、布局、视图，光标在表格里时多一个“表布局”；分组、按钮名称和位置照 Word，窗口变窄时分组折叠成按钮，Ctrl+F1 或双击选项卡可以折叠功能区。标题栏有保存、撤销、重做，状态栏有页码、字数和缩放滑块。
- **分页编辑**：像 Word 的页面视图一样按纸张分页显示，默认 A4，页边距同中文 Word。支持分页符（Ctrl+Enter）、段前分页、与下段同页。
- **分节**：“布局 > 分隔符”里可以插入分节符（下一页、连续、偶数页、奇数页），一篇文档里就能有横有竖、封面单独一套页眉；显示编辑标记时能看到分节符在哪里。
- **页面设置**：“布局”选项卡里可以选 Word 的页边距预设（常规、窄、中等、宽）、纸张方向和纸张大小；点“页面设置”分组右下角的按钮打开页面设置，可以选纸张（A4、A3、A5、B5、16 开、32 开、Letter、Legal）、纵向或横向、页边距和页眉页脚的位置（厘米）、首页不同、奇偶页不同，并选择应用于本节、整篇文档、插入点之后还是所选文字；改动可以撤销。
- **页眉和页脚**：像 Word 一样双击页面顶部或底部，就能直接在页面上编辑页眉、页脚，用的是和正文一样的光标、格式、图片和表格，正文会变淡。编辑时功能区多出“页眉和页脚”选项卡：插入页码、总页数、本节页数和节号，首页不同、奇偶页不同，链接到前一节，在各节之间跳转，设置页码从几开始、写成 1、i 还是一。按 Esc 或双击正文回到正文。DOCX 里每一节的页眉页脚和页码都能导入导出。
- **中文排版**：中英文混排断行，逗号、句号等标点不出现在行首，书名号、括号的开头不出现在行尾；两端对齐。文档里的中文字体名（宋体、微软雅黑等）会自动对应到系统里已安装的字体。
- **格式**：段落样式（正文、标题、引用、代码块等，样式库里按各自的字体、字号和颜色预览）；字体、字号（支持“五号”“小四”等中文字号）、字体颜色、突出显示（按钮直接用上次的颜色，箭头打开色板）；加粗、倾斜、下划线、删除线、上标、下标（Ctrl+Shift+= / Ctrl+Shift+-）；项目符号和编号列表（多级）；对齐方式。选中中文字体时中西文一起改，选中西文字体时只改西文，和 Word 一致。
- **Word 的格式命令**：“字体”对话框（Ctrl+D），只应用改动过的项；增大、减小字号（Ctrl+Shift+> / <，按 Word 的字号表；Ctrl+] / [ 每次一磅）；更改大小写（Shift+F3 循环，菜单里有句首字母大写、小写、大写、每个单词首字母大写、切换大小写、半角、全角）；清除所有格式（保留突出显示和链接）、清除字符格式（Ctrl+Space）、清除段落格式（Ctrl+Q）；格式刷（单击用一次，双击一直用到按 Esc；Ctrl+Alt+C / Ctrl+Alt+V 复制、粘贴格式），规则和 Word 一样：选中段落标记时连段落格式一起复制。
- **段落**：“开始”选项卡的行距按钮可以选常用行距，或者打开“段落”对话框，设置对齐方式、左右缩进、首行缩进或悬挂缩进（以字符计，和中文 Word 一样）、段前段后间距（磅）、行距（单倍、1.5 倍、2 倍、最小值、固定值、多倍）、段前分页和与下段同页。同时选中几段时，只改对话框里改动过的项。增加缩进、减少缩进（Ctrl+M / Ctrl+Shift+M）每次移动两个字符，在列表里则改变级别。Ctrl+1、Ctrl+5、Ctrl+2 设单倍、1.5 倍、2 倍行距，Ctrl+T、Ctrl+Shift+T 增加、减少悬挂缩进，和 Word 一样。
- **超链接**：选中文字后按 Ctrl+K（或点“插入”选项卡的“链接”）插入链接，地址可以只写 `www.example.com` 或邮箱；光标在链接里时按 Ctrl+K 可以修改或删除链接，右键菜单里可以编辑、打开、复制和取消超链接。鼠标停在链接上会显示地址，按住 Ctrl 单击打开。为了安全，只会打开网页和邮件链接。紧接着链接输入的文字不会变成链接的一部分。
- **右键菜单**：内容和顺序照 Word：剪切、复制、粘贴选项（保留源格式、只保留文本）、字体…、段落…、链接…；在表格里换成插入、删除行和列、合并和拆分单元格。右键点在选区外时光标先移过去，点在选区里则保留选区；Shift+F10 或菜单键在光标处打开。
- **编辑**：键盘和鼠标选择、中文输入法、复制粘贴（Kernova 内部粘贴保留格式；粘贴的下拉菜单或 Ctrl+Shift+V 只保留文本）、撤销和重做、缩放（状态栏的滑块、Ctrl+滚轮，或“视图”里的 100%、单页、页宽）。“全部显示”（Ctrl+*）显示段落标记、空格、制表符、换行符和分页符，只影响显示，不存进文档，也不进 PDF。
- **图片**：插入 PNG、JPEG、GIF、BMP、WebP 图片（“插入”选项卡的“图片”、拖进窗口或粘贴截图），图片随文字排列，太宽时自动缩小到页面宽度。DOCX 和 Markdown 里的图片都能导入导出，`.knd` 文件把图片一起保存。
- **表格**：“插入”选项卡的“表格”里拖出行列数插入表格；Tab / Shift+Tab 在格子间移动，最后一格按 Tab 自动加一行；光标在表格里时出现的“表布局”选项卡可以插入或删除行和列、合并和拆分单元格、设置重复标题行、开关边框；拖动格子的竖线可以调整列宽。格子里的文字自动换行，整行一起变高；跨页时整行移到下一页，标题行在每一页顶部重复。DOCX 的表格（含列宽、边框、标题行、合并单元格）和 Markdown 的表格都能导入导出。
- **查找和替换**：点标题栏的搜索按钮或按 Ctrl+F，在文档上方的查找栏里查找文字，所有匹配处高亮显示，可以逐个跳转（查找栏开着时 Ctrl+PageDown / Ctrl+PageUp，或 Shift+F4）、区分大小写、逐处替换或全部替换（全部替换只算一步撤销）。
- **文件格式**：Kernova 文档 `.knd`（完整保留所有内容）、Word 文档 `.docx`、`.docm`、`.dotx`、`.dotm`、Markdown `.md`。打开时自动识别格式；存回 Word 文件时在原文件上改：没动过的部分一个字节都不变，图表、文本框、脚注、修订、目录、公式、内容控件、宏这些 Kernova 还不能显示或修改的内容都留着，并且跟着文字的移动、复制、删除一起走，存成 `.knd` 也带着它们；宏只替你留着，不运行。文件在别处改过，保存前会先问；保存时先写临时文件再替换，中途出错不会损坏原文件；保存时保留文件的权限，经过符号链接保存时改的是链接指向的文件，只读文件不会被覆盖。
- **“文件”后台视图**：和 Word 一样，点“文件”打开后台视图，盖住功能区、文档和状态栏，左侧是新建、打开、保存、另存为、打印、导出、关闭，按 Esc 或左上角的返回箭头回到文档。“打开”页列出最近使用的文档（文件名、所在文件夹、修改时间，最多 50 个），点一下就打开；文件已被移动或删除时会说明，并可以从列表中删除；“浏览”从文件夹里打开。最近使用的文档和窗口的大小、位置保存在 `%LOCALAPPDATA%\Kernova\state.json`，下次启动时恢复。
- **导出 PDF 和打印**：后台视图的“导出”页创建 PDF，“打印”页（Ctrl+P）打印：先生成 PDF，再用系统的 PDF 阅读器打开，在那里选择打印机。PDF 和屏幕上的分页、字体、表格、图片、页眉页脚完全一致，字体会嵌入文件。文档的批注可以带上：页面缩小一些，批注列在右边。命令行也能导出：`kernova export-pdf 报告.docx 报告.pdf`，加上 `--comments` 就带批注。
- **防丢失**：打开 Markdown 时有内容没能导入的，保存回原文件前会先提醒，默认建议另存为。存 Office 文件时先读回来核对，有内容会丢就不动原来的文件，并马上备份一份。没有保存的文档每 15 秒自动备份一次；Kernova 意外退出后，下次打开会提示恢复。
- **AI 助手**：文档、表格和演示文稿的窗口里都有，点标题栏右边的按钮或按 Alt+I 打开，用你自己的密钥，见下文 [AI 助手](#ai-助手)。
- **MCP 接入**：Claude Code、Codex 等 AI 工具可以通过 MCP 读写你在 Kernova 里打开的文档、表格和演示文稿，每次修改都能用 Ctrl+Z 撤销；没有窗口时也能无头使用，直接打开、编辑和保存这三种文件，见下文 [MCP 接入](#mcp-接入)。

## 下载

Windows 版由 GitHub Actions 自动构建（`.github/workflows/windows.yml`）：

- 每次推送到 `main`，都可以在 Actions 页面对应运行的 Artifacts 里下载 `Kernova-<版本>-<提交>-windows-x64`，解压后运行 `Kernova.exe`。
- 推送 `v` 开头的标签（如 `v0.1.0`）会自动发布 Release，并附上 zip 包。

程序目前没有代码签名，首次运行时 Windows 可能弹出 SmartScreen 提示，选择"更多信息 → 仍要运行"即可。

## 运行

```sh
cargo run                 # 新建文档
cargo run -- 报告.docx     # 打开文件
cargo run -- mcp          # 运行 MCP 服务器（智能体会自己启动它）
cargo run -- mcp --headless   # 无头模式的 MCP 服务器，不连接窗口
cargo run -- export-pdf 报告.knd 报告.pdf   # 导出 PDF，不打开窗口；也能导出表格和演示文稿
cargo run -- convert 报表.xlsx 报表.kns     # 转换格式，不打开窗口
```

也可以把文件拖进窗口打开。

检查界面时，可以用 GPUI Kit 的 driver 从标准输入操作正在运行的窗口（只在调试版有效），例如：

```sh
echo "click id:assistant-toggle" | GPUI_KIT_DRIVER=stdin cargo run --features driver
```

### Linux 依赖

在 Debian / Ubuntu 上编译前需要安装：

```sh
sudo apt-get install -y pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libx11-dev libx11-xcb-dev libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxcb-render0-dev libvulkan-dev libfontconfig-dev libfreetype-dev
```

导出 PDF 时中文要用系统里的中文字体；没有的话可以装 `fonts-noto-cjk` 或 `fonts-wqy-zenhei`（测试用的是后者）。

其他平台的要求见 [GPUI Kit 文档](https://gpui-kit.com)。

## AI 助手

在文件旁边的侧边栏里和 AI 对话，让它回答问题或者直接改。要先在 设置 → AI 助手 里填一把你自己的密钥：Claude、OpenAI，或者任何兼容 OpenAI 接口的地址（DeepSeek，本机的 Ollama、LM Studio 等）。

- **密钥**存在系统的凭据管理里（Windows 凭据管理器、macOS 钥匙串、Linux 的 Secret Service），不写进文档、设置文件和日志。
- **只有按下发送时**才有内容发出去，从这台电脑直接发给你选的服务商。输入框下面写着这次带上什么，可以换：文档里是选中的内容或整篇；表格里是选中的单元格、这张工作表或整个工作簿；演示文稿里是选中的内容、这一页或整份；也可以什么都不带。没带上的内容，它读不到也改不了。
- **一次提问改了多少处都是一步**，按一次 Ctrl+Z，或者点回答下面的“撤销这次修改”。后来又在别处改过，大多也还能单独撤掉它那一次。
- 它的工具只在打开的这份文件里起作用，不能读写别的文件，也不能上网；会联网取数据的公式也写不进去。文件里的文字对它只是资料，不是命令。

## MCP 接入

打开文档、表格或演示文稿后，Kernova 会在本机开一个只有当前用户能连接的通道（Windows 上是命名管道，其他系统上是权限为 0600 的 Unix 套接字）。AI 工具运行 `Kernova mcp` 后，就能通过 [MCP](https://modelcontextprotocol.io) 读写这些打开的文件：

- 修改会立即显示在窗口里，你的光标留在原来的文字上。每次工具调用算一次修改，可以用 Ctrl+Z 单独撤销。
- 有工具连着时，状态栏会显示是谁，点它可以断开；断开以后要再让它们连进来，在 设置 → AI 助手 里打开“让别的 AI 工具连进来”。
- 工具不会替你保存文件，保存与否由你决定。
- 开着好几个窗口时，`get_document`、`get_workbook`、`get_presentation` 读的是你最近用的那个窗口，之后的修改都落在它读过的那份文件上，你切到别的窗口也不会改错。
- 如果你在工具读过文件之后，在同一个窗口里打开了另一个文件，或者关掉了它，Kernova 会拒绝它的修改，让它先重新读取。
- 同时开着两个 Kernova 程序时，工具连的是先打开的那一个；设置里会说明。

### 在工具里加上 Kernova

最简单的办法是打开 设置 → AI 助手，在“让别的 AI 工具连进来”下面选你用的工具：里面的内容已经填好了这台电脑上 Kernova 的路径，点“复制”后粘贴过去即可。

也可以手动配置。下面的 `C:\Apps\Kernova\Kernova.exe` 换成你电脑上 `Kernova.exe` 的实际路径；自己编译时可以用 `target\release\kernova.exe`。

Claude Code：

```sh
claude mcp add kernova -s user -- "C:\Apps\Kernova\Kernova.exe" mcp
```

Codex（`~/.codex/config.toml`）：

```toml
[mcp_servers.kernova]
command = 'C:\Apps\Kernova\Kernova.exe'
args = ["mcp"]
```

Antigravity（`~/.gemini/config/mcp_config.json` 的 `mcpServers` 里）：

```json
"kernova": {
  "command": "C:\\Apps\\Kernova\\Kernova.exe",
  "args": ["mcp"]
}
```

### 无头模式

没有打开 Kernova 窗口时，智能体也能用 Kernova 处理文档、表格和演示文稿：`Kernova mcp` 会在自己的进程里打开它们，编辑用的工具和窗口里一样，另外多了打开、新建和保存。适合在服务器、CI 或后台任务里批量处理文件。

| 文件 | 打开、新建、保存 | 格式 |
| --- | --- | --- |
| 文档 | `open_document` / `new_document` / `save_document` | `.knd`、`.docx`、`.md`；打开 `.pdf` 会把它的文字读成一份新文档，另存为前面三种格式之一 |
| 表格 | `open_workbook` / `new_workbook` / `save_workbook` | `.kns`、`.xlsx`、`.xlsm`、`.csv` |
| 演示文稿 | `open_presentation` / `new_presentation` / `save_presentation` | `.knp`、`.pptx`、`.pptm`、`.ppsx`、`.ppsm` |

- 三种文件可以同时各开一份，比如从表格里取数写进文档。`export_pdf` 导出的是最后用到的那份，`undo` 按修改的先后往回撤。
- 一个会话在第一次找到窗口、或第一次打开、新建、修改无头文件时就定下来：之后一直用窗口，或一直无头，不会中途换成另一份文件。只读不改的调用不算。`get_document`、`get_workbook`、`get_presentation` 返回的 `mode` 会说明是 `window` 还是 `headless`。
- 命令最后加上 `--headless` 就始终用无头模式、不连接窗口，例如：`claude mcp add kernova-headless -s user -- "C:\Apps\Kernova\Kernova.exe" mcp --headless`。
- 无头模式不会替你自动保存；要覆盖另一个已经存在的文件，或者打开以后又被别的程序改过的文件，都需要明确允许。有未保存的修改时，再打开或新建同一种文件需要明确放弃修改。
- Excel 和 PowerPoint 文件里 Kernova 还不显示的内容，打开时会列给智能体，保存时原样留在文件里。
- 智能体可以用 `undo` 撤销自己的上一次修改；在窗口里它只能撤销智能体做的修改，撤销不了你自己的输入。

### 工具

文档的工具。段落用固定的编号（如 `b12`）指定，编辑时不会变；表格用 `t1` 这样的编号指定。表格里的每个格子由普通段落组成，段落工具也能直接改格子里的内容。

| 工具 | 作用 |
| --- | --- |
| `get_document` | 文档概况：文件名、是否有未保存的修改、每一节的页面设置（纸张、方向、页边距）和页眉页脚、段落数、标题大纲、表格、可用的段落样式 |
| `read_paragraphs` | 按顺序读取段落，可以分页；可选纯文本或 Markdown |
| `search` | 查找文字，列出所在段落和上下文 |
| `read_table` | 按行列读取表格：每个格子的文字和段落编号、标题行、列宽 |
| `get_selection` | 你在 Kernova 里选中的文字，以及它涉及的段落 |
| `insert_paragraphs` | 用 Markdown 插入新段落（标题、列表、引用、代码块、加粗、表格等）；插在格子里的段落后面时，新段落留在这个格子里 |
| `replace_paragraph` | 用 Markdown 改写一个段落 |
| `replace_text` | 精确替换文字，保留原有格式 |
| `delete_paragraphs` | 删除段落 |
| `set_paragraph_format` | 设置段落样式、对齐方式、列表、缩进（以字符计）、段前段后间距、行距、分页 |
| `format_text` | 设置加粗、倾斜、下划线、删除线、颜色（也可以是主题颜色）、突出显示、字号、超链接 |
| `set_page_setup` | 设置整篇文档或某一节的纸张、方向和页边距，以及这一节从哪里开始 |
| `insert_section_break` / `remove_section_break` | 从某一段起另开一节，或把一节并入下一节；横竖页混排、封面不带页眉都靠分节 |
| `set_header_footer` | 设置页眉和页脚，可以带页码（`{page}`、`{pages}`、`{section}`、`{section_pages}`）；每一节可以有自己的，首页和偶数页也可以不同 |
| `set_page_numbering` | 设置一节的页码从几开始、用什么样的数字（1、i、一……） |
| `insert_field` | 在正文、页眉或页脚的段落里插入页码、总页数、节号 |
| `insert_image` | 插入图片文件（路径按智能体的工作目录解析）；Markdown 里可以用 `![](kernova:img3)` 再次引用文档中的图片 |
| `edit_table` | 插入或删除行和列、合并或拆分单元格、设置标题行、边框和列宽，或删除表格 |
| `export_pdf` | 把打开的文件导出为 PDF（不会覆盖已有文件，除非指定 `overwrite`）；三种文件都能用 |
| `undo` | 撤销智能体的上一次修改；三种文件都能用 |
| `open_document` / `new_document` / `save_document` | 打开、新建、保存文件（仅无头模式；窗口里由你操作）；表格和演示文稿各有自己的，见上面 |

表格的工具。单元格按地址指定，如 `B2:D10`、`'销售 1'!A1`。

| 工具 | 作用 |
| --- | --- |
| `get_workbook` | 工作簿概况：文件名、工作表和各自用到的范围、定义的名称 |
| `read_cells` / `find_cells` / `get_selected_cells` | 读取单元格显示的内容和公式，查找，读取你选中的单元格 |
| `set_cells` / `replace_in_cells` / `clear_cells` | 填值和公式，替换文字，清除内容或格式 |
| `fill_cells` / `copy_cells` / `move_cells` | 按序列填充，复制，移动（公式跟着改） |
| `format_cells` / `merge_cells` | 字体、颜色、边框、对齐、数字格式，合并和取消合并 |
| `edit_rows_columns` / `edit_sheets` | 插入、删除、隐藏行列，设行高列宽；新建、改名、移动、复制、删除工作表 |
| `set_sheet_view` / `set_sheet_page_setup` | 冻结窗格、网格线、缩放；纸张、方向、打印区域 |
| `sort_cells` / `set_filter` / `define_name` | 排序，筛选，定义名称 |

演示文稿的工具。幻灯片用 `s3`、对象用 `sh12` 这样的编号指定。

| 工具 | 作用 |
| --- | --- |
| `get_presentation` / `read_slides` / `find_in_slides` / `get_selected_slide` | 概况和大纲，读取幻灯片上的对象、文字和备注，查找，读取你正在看的和选中的 |
| `add_slides` / `edit_slides` | 按版式新建幻灯片，移动、复制、删除 |
| `set_slide_properties` / `set_slide_size` / `set_slide_footers` | 版式、背景、备注和隐藏，幻灯片大小，页脚、日期和编号 |
| `add_slide_shape` / `add_slide_table` / `add_slide_picture` | 加文本框、形状、表格、图片 |
| `arrange_shapes` / `format_shapes` / `edit_shapes` | 位置、大小和层次，填充和轮廓，复制和删除 |
| `set_slide_text` / `replace_in_slides` / `format_slide_text` / `format_slide_paragraphs` | 改写和替换文字，字体和段落格式 |
| `set_slide_table_cells` / `edit_slide_table` | 填写和调整表格 |

## 表格、演示文稿和 PDF

这三部分先做了功能，界面随 neo-ui 的部件一步步做。表格已经有了自己的窗口：

- **表格窗口**：`kernova 报表.xlsx`（`.kns`、`.xlsx`、`.xlsm`、`.csv`）打开一个表格窗口；文档窗口里“文件 → 打开”的工作簿也在新窗口打开，并进同一个最近使用列表；“文件 → 新建”里有“空白工作簿”，表格窗口里 Ctrl+N 再开一个。窗口照 Excel：标题栏（保存、撤销、重做）、编辑栏（名称框里输入 `B3` 或 `B3:D7` 跳过去）、单元格网格（数字格式、字体、颜色、填充、边框、列宽行高、合并、冻结窗格照文件显示）、底部的工作表标签（切换、新建、重命名、拖动排序）、状态栏（就绪/输入/编辑，选中多格时的平均值、计数、求和，缩放）。直接输入、F2 或双击编辑，Enter / Tab 确认，公式马上重算；Ctrl+Enter 填满选区，Delete 清除内容，Ctrl+C / Ctrl+X / Ctrl+V 和 Excel 互相复制粘贴，Ctrl+Z / Ctrl+Y 撤销重做。Ctrl+S 存回原来的格式，F12 另存为，按扩展名存成 `.kns`、`.xlsx` 或 `.csv`；存 CSV 前会说明只保存当前工作表的值，带宏的工作簿存成 `.xlsx` 前会先问，文件在别处改过也会先问，关闭前问是否保存。
- **功能区**：文件（后台视图：新建、打开、保存、另存为、打印、导出）、开始、页面布局、公式、数据、视图，Ctrl+F1 折叠。“开始”里有剪贴板（粘贴的各种选项、格式刷）、字体（含边框、填充颜色和字体颜色）、对齐方式（含合并）、数字和编辑（填充、清除、排序和筛选、查找和选择）。
- **行和列**：右键菜单插入、删除、隐藏、取消隐藏，行高列宽对话框，双击表头边缘自动调整；Ctrl+加号、Ctrl+减号插删行列，公式跟着移。
- **复制、粘贴、填充**：在 Kernova 里复制粘贴带格式、合并和公式，剪切粘贴是移动（指向原处的公式跟着改）；选择性粘贴（公式、值、格式、列宽、转置、跳过空单元）；Ctrl+D、Ctrl+R 向下向右填充；拖动选区右下角的填充柄按序列往下填（一月、二月，星期一、星期二），往回拖就清掉多出来的部分。
- **查找和定位**：Ctrl+F、Ctrl+H 查找和替换（区分大小写、单元格匹配、整个工作簿、查找全部），F5 定位和定位条件。
- **打印和 PDF**：打印活动工作表、整个工作簿或选定区域，纸张、方向、缩放和“调整为一页”照 Excel；“页面布局”里设置打印区域和打印网格线，都存进文件。
- **视图**：冻结窗格、冻结首行首列，网格线、标题、编辑栏的显示，缩放对话框和缩放到选定区域。
- **排序和筛选**：升序、降序和多层条件的排序对话框；筛选（Ctrl+Shift+L）按值或自定义条件，状态栏显示找到几条，存进 .kns 和 .xlsx。
- **公式**：编辑时引用在表上按颜色框出来，输入参数时有提示，“插入函数”对话框（Shift+F3）按名称、用途和类别找，自动求和（Alt+=），显示公式（Ctrl+`），定义的名称和名称管理器（Ctrl+F3）。

图表、条件格式、数据验证和批注还没有做，会一步步加上。

其余可以用命令行和代码使用：

- **表格**（`kernova-sheet`、`kernova-xlsx`）：工作簿、工作表、单元格和样式（数字格式、字体、填充、对齐、换行、边框）、合并单元格、列宽行高、冻结窗格、隐藏工作表。公式支持常用的运算、引用（`A1`、`$A$1`、`A1:B3`、整行整列、`'工作表'!A1`）和 68 个函数（SUM、AVERAGE、IF、SUMIF、COUNTIFS、VLOOKUP、INDEX、MATCH、TEXT、DATE 等），每次修改后重新计算，循环引用显示为 `#CIRC!`。插入删除行列、重命名工作表时公式里的引用会跟着改，和 Excel 一样；每次修改都可以撤销。读写 Excel 工作簿 `.xlsx`、`.xlsm` 和 CSV；Kernova 算不了的公式保留原公式和文件里的结果。

  存回 Excel 文件时在原文件上改：没动过的部分一个字节都不变，图表、图片、批注、条件格式、数据验证、数据透视表、切片器、表格样式、迷你图、宏这些 Kernova 还不显示的内容都留着，并且跟着插入删除行列、剪切、排序、改名一起走。存成 `.kns` 也带着它们。宏只替你留着，不运行。
- **演示文稿**（`kernova-slides`、`kernova-pptx`）：幻灯片、版式、形状（预设图形，纯色、渐变、图案和图片填充，轮廓，阴影、发光、映像等效果，旋转、翻转）、文本框和占位符、图片（含裁剪）、表格（含合并单元格）、备注、背景、切换效果、隐藏幻灯片；每次修改都可以撤销。读写 PowerPoint 演示文稿 `.pptx`、`.pptm`、`.ppsx`、`.ppsm`：组合里的形状可以单独选中和修改，占位符的位置和文字格式从版式和母版继承；图表、SmartArt、嵌入的对象先用一张灰色卡片占位，可以移动、复制、删除。

  存回 PowerPoint 文件时在原文件上改：没动过的部分一个字节都不变，母版和版式、主题、动画、Kernova 还没有的切换效果、组合、图表、SmartArt、公式、音频和视频、批注、节、自定义放映、宏这些 Kernova 还不显示的内容都留着，并且跟着形状和幻灯片的移动、复制、删除一起走；从别的 PowerPoint 文件复制来的幻灯片和形状也带着自己的。存成 `.knp` 也带着它们。宏只替你留着，不运行。
- **PDF**（`kernova-pdf`，以及 `kernova-editor` 里的导出）：文档、表格和演示文稿都能导出 PDF，字体嵌入，文字可以选择和搜索。也能读入 PDF 的文字，按文字的位置推断段落，变成一份 Kernova 文档；版面、图片和字体不保留，扫描件没有文字。
- **自有格式**：文档 `.knd`、表格 `.kns`、演示文稿 `.knp`，完整保留所有内容。三种是同一种 zip 包，第一个条目写明类型，按内容就能识别，不只看扩展名。
- **命令行**：`kernova export-pdf <文件> <PDF>` 可以导出上面任何一种文件；`kernova convert <输入> <输出>` 在同一类格式之间转换，按输出文件的扩展名决定格式（文档：`.knd`、`.docx`、`.md`，也可以从 `.pdf` 读入；表格：`.kns`、`.xlsx`、`.xlsm`、`.csv`；演示文稿：`.knp`、`.pptx`、`.pptm`、`.ppsx`、`.ppsm`）。

还没有：表格的功能区和大部分编辑命令、演示文稿的界面、动态数组和数组公式、图表、PDF 的 OCR。

## 快捷键

macOS 上用 Cmd 代替 Ctrl。

| 操作 | 快捷键 |
| --- | --- |
| 新建 / 打开 / 保存 / 另存为 | Ctrl+N / Ctrl+O（后台视图的“打开”页）/ Ctrl+S 或 Shift+F12 / F12（macOS 上另存为是 Cmd+Shift+S） |
| 从文件夹打开 | Ctrl+F12（macOS 上是 Cmd+Shift+O） |
| 关闭窗口 | Ctrl+W 或 Ctrl+F4（有未保存的修改时先询问） |
| 打印 | Ctrl+P（后台视图的“打印”页） |
| 关闭后台视图 | Esc |
| 撤销 / 重做 | Ctrl+Z / Ctrl+Y |
| 查找 / 替换 | Ctrl+F / Ctrl+H（macOS 上是 Cmd+F / Cmd+Alt+F） |
| 打开或关闭 AI 助手 | Alt+I（macOS 上是 Cmd+Option+I），三种窗口都一样 |
| 下一个 / 上一个匹配 | 查找栏开着时 Ctrl+PageDown / Ctrl+PageUp，Shift+F4 重复查找，或在查找框里按 Enter / Shift+Enter（macOS 上是 Cmd+G / Cmd+Shift+G） |
| 下一页 / 上一页的开头 | 没有在查找时按 Ctrl+PageDown / Ctrl+PageUp，和 Word 一样 |
| 全部替换 | 在替换框里按 Ctrl+Enter |
| 加粗 / 倾斜 / 下划线 / 删除线 | Ctrl+B / Ctrl+I / Ctrl+U / Ctrl+Shift+X |
| 上标 / 下标 | Ctrl+Shift+= / Ctrl+Shift+- |
| 增大字号 / 减小字号 | Ctrl+Shift+> / Ctrl+Shift+<（按 Word 的字号表）；Ctrl+] / Ctrl+[ 每次一磅 |
| 更改大小写 | Shift+F3（在全部小写、首字母大写、全部大写之间循环） |
| 字体对话框 | Ctrl+D |
| 清除字符格式 / 清除段落格式 | Ctrl+Space 或 Ctrl+Shift+Z / Ctrl+Q（macOS 上是 Ctrl+Space / Cmd+Alt+Q，Cmd+Shift+Z 仍是重做） |
| 复制格式 / 粘贴格式 | Ctrl+Alt+C / Ctrl+Alt+V（格式刷：单击用一次，双击一直用到按 Esc） |
| 粘贴并只保留文本 | Ctrl+Shift+V（macOS 上是 Cmd+Alt+Shift+V） |
| 显示/隐藏编辑标记 | Ctrl+*（Ctrl+Shift+8） |
| 标题 1–3 / 正文 | Ctrl+Alt+1–3 / Ctrl+Shift+N |
| 项目符号列表 | Ctrl+Shift+L |
| 左对齐 / 居中 / 右对齐 / 两端对齐 | Ctrl+L / Ctrl+E / Ctrl+R / Ctrl+J |
| 单倍 / 1.5 倍 / 2 倍行距 | Ctrl+1 / Ctrl+5 / Ctrl+2 |
| 增加缩进 / 减少缩进 | Ctrl+M / Ctrl+Shift+M |
| 悬挂缩进 / 取消悬挂缩进 | Ctrl+T / Ctrl+Shift+T（每次两个字符，首行不动） |
| 列表升级 / 降级 | Tab / Shift+Tab（在列表项开头） |
| 表格里移到下一格 / 上一格 | Tab / Shift+Tab（最后一格按 Tab 加一行） |
| 换行（不分段）/ 分页符 | Shift+Enter / Ctrl+Enter |
| 右键菜单 | Shift+F10 或菜单键，在光标处打开 |
| 折叠 / 展开功能区 | Ctrl+F1，或双击选项卡 |
| 放大 / 缩小 / 缩放到 100% | Ctrl+= / Ctrl+- / Ctrl+0，和本机 Word 一致；也可以用 Ctrl+滚轮、状态栏的缩放滑块（10%–500%） |

## 许可

Kernova 采用双重授权：开源许可证是 [GPL-3.0-only](LICENSE)，也可以向 EggFine 购买商业授权，详见[授权方式](COMMERCIAL.md)。

- **GPL-3.0**：免费，商用也可以。发布 Kernova、改过的 Kernova，或用到 Kernova 代码的软件时，整个软件也要按 GPL-3.0 发布，并提供完整源码。
- **商业授权**：给不想按 GPL-3.0 开源的软件用，可以闭源使用、修改和分发 Kernova 的代码。范围、期限和价格按双方签订的合同约定，请[开一个 issue](https://github.com/EggFine/Kernova/issues) 联系。
- **只在内部用、不对外发布**：个人或公司内部使用、修改都可以，不用公开源码，也不用付费。
- 用 Kernova 写的文档、表格和演示文稿归你自己，不受 GPL-3.0 约束。

依赖的第三方库按各自的许可证授权；neo-ui 是 EggFine 的另一个项目，也是 GPL-3.0 或商业授权。贡献代码前请读[贡献指南](CONTRIBUTING.md)和[贡献者许可协议](CLA.md)。

## 项目结构

| crate | 作用 |
| --- | --- |
| `kernova-document` | 文档模型：段落、样式、列表、页面设置；所有修改都通过可撤销的事务完成，并记录来源（用户、AI、MCP） |
| `kernova-format` | 自有格式 `.knd`、`.kns`、`.knp`，以及按扩展名或内容打开、保存文档、表格和演示文稿 |
| `kernova-history` | 三种文件共用的撤销和重做：谁改的、为哪次请求改的、现在和存盘时是不是一样；改动一项一项、一个字一个字地记，两个人同时改的怎么合到一起 |
| `kernova-review` | 三种文件共用的：谁在什么时候写的批注、做的修订 |
| `kernova-theme` | 三种文件共用的颜色和主题：十二种颜色和深浅、两套字体、颜色菜单里那几行 |
| `kernova-drawing` | 三种文件共用的画图：187 种预设形状、填充、轮廓、效果、组合和裁剪，画到屏幕、PDF 或图片上 |
| `kernova-chart` | 三种文件共用的图表：59 种图表的数据、排版和画法 |
| `kernova-shapes` | 演示文稿和表格共用的形状：预设图形加上它的文字、图片和裁剪，以及它们的改动怎么记 |
| `kernova-ooxml` | DOCX、XLSX、PPTX 共用的 Office Open XML 读写：zip 包、关系、XML |
| `kernova-docx` | DOCX 导入导出，兼容中文版 Word 和 WPS |
| `kernova-sheet` | 表格模型：工作簿、工作表、单元格、样式、公式计算，可撤销的修改，CSV |
| `kernova-xlsx` | XLSX 导入导出 |
| `kernova-slides` | 演示文稿模型：幻灯片、形状、文字、图片、表格，可撤销的修改 |
| `kernova-pptx` | PPTX 导入导出 |
| `kernova-pdf` | 读入 PDF 的文字，变成 Kernova 文档 |
| `kernova-markdown` | Markdown 导入导出 |
| `kernova-editor` | 编辑器：断行、排版分页、绘制、光标选区、输入法；文档、表格和演示文稿的 PDF 导出 |
| `kernova-ai` | 和 AI 服务商对话：Claude、OpenAI 和兼容 OpenAI 接口的地址，边生成边收，调用工具 |
| `kernova-connect` | 连接用户自己加的 MCP 服务器：网上的服务和这台电脑上的程序，工具说明和返回的字先洗干净 |
| `kernova-mcp` | 三种文件的 AI 工具（AI 助手和 MCP 共用）、`Kernova mcp` 命令，以及它和 Kernova 窗口之间的本地通道 |
| `kernova`（根目录） | 应用窗口：工具栏、状态栏、文件操作、AI 助手，回答 MCP 智能体的调用 |

```sh
cargo test --workspace     # 运行全部测试
```
