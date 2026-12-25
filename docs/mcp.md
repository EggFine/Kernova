# 用 MCP 连接 Kernova

本指南介绍如何让其他应用通过 MCP 操作 Kernova。若要让内置 AI 助手调用其他应用提供的工具，请打开「设置 → 外接工具」。

## 连接正在编辑的窗口

允许连接后，Kernova 在本机为当前用户开一个通道（Windows 上是命名管道，其他系统上是权限为 0600 的 Unix 套接字）。AI 工具运行 `Kernova mcp` 后，就能通过 [MCP](https://modelcontextprotocol.io) 读写这些打开的文件：

- 修改会立即显示在窗口里，你的光标留在原来的文字上。每次工具调用算一次修改，可以用 Ctrl+Z 单独撤销。
- 有工具连着时，状态栏会显示是谁，点它可以断开；断开以后要再让它们连进来，在 设置 → AI 助手 里打开“让别的 AI 工具连进来”。
- 工具不会替你保存文件，保存与否由你决定。
- 开着好几个窗口时，`get_document`、`get_workbook`、`get_presentation` 读的是你最近用的那个窗口，之后的修改都落在它读过的那份文件上，你切到别的窗口也不会改错。
- 如果你在工具读过文件之后，在同一个窗口里打开了另一个文件，或者关掉了它，Kernova 会拒绝它的修改，让它先重新读取。
- 同时开着两个 Kernova 程序时，工具连的是先打开的那一个；设置里会说明。

## 在工具里加上 Kernova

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

Antigravity（`~/.gemini/config/mcp_config.json`，已有配置时将 `kernova` 合并到 `mcpServers`）：

```json
{
  "mcpServers": {
    "kernova": {
      "command": "C:\\Apps\\Kernova\\Kernova.exe",
      "args": [
        "mcp"
      ]
    }
  }
}
```

## 无头模式

没有打开 Kernova 窗口时，智能体也能用 Kernova 处理文档、表格和演示文稿：`Kernova mcp` 会在自己的进程里打开它们，编辑用的工具和窗口里一样，另外多了打开、新建和保存。适合在服务器、CI 或后台任务里批量处理文件。

| 文件 | 打开、新建、保存 | 格式 |
| --- | --- | --- |
| 文档 | `open_document` / `new_document` / `save_document` | `.knd`、`.docx`、`.docm`、`.dotx`、`.dotm`、`.md`、`.markdown`。可导入 Word 97–2003 文档（`.doc`）或提取 PDF 文字，生成的新文档需另存为 `.knd`、`.docx` 或 `.md` |
| 表格 | `open_workbook` / `new_workbook` / `save_workbook` | `.kns`、`.xlsx`、`.xlsm`、`.csv` |
| 演示文稿 | `open_presentation` / `new_presentation` / `save_presentation` | `.knp`、`.pptx`、`.pptm`、`.ppsx`、`.ppsm` |

- 三种文件可以同时各开一份，比如从表格里取数写进文档。`export_pdf` 导出的是最后用到的那份，`undo` 按修改的先后往回撤。
- 一个会话在第一次找到窗口、或第一次打开、新建、修改无头文件时就定下来：之后一直用窗口，或一直无头，不会中途换成另一份文件。只读不改的调用不算。`get_document`、`get_workbook`、`get_presentation` 返回的 `mode` 会说明是 `window` 还是 `headless`。
- 命令最后加上 `--headless` 就始终用无头模式、不连接窗口，例如：`claude mcp add kernova-headless -s user -- "C:\Apps\Kernova\Kernova.exe" mcp --headless`。
- 无头模式不会替你自动保存；要覆盖另一个已经存在的文件，或者打开以后又被别的程序改过的文件，都需要明确允许。有未保存的修改时，再打开或新建同一种文件需要明确放弃修改。
- 打开 Office 文件时请留意导入提示。部分内容可以随原文件保留，但无法在 Kernova 中显示或修改。编辑复杂文件时建议先保存副本。
- 智能体可以用 `undo` 撤销自己的上一次修改；在窗口里它只能撤销智能体做的修改，撤销不了你自己的输入。

## 工具

以下工具按文件类型列出。可用参数以当前版本返回的 `tools/list` 为准。

文档的工具。段落用固定的编号（如 `b12`）指定，编辑时不会变；表格用 `t1` 这样的编号指定。表格里的每个格子由普通段落组成，段落工具也能直接改格子里的内容。

| 工具 | 作用 |
| --- | --- |
| `get_document` | 文档概况：文件名、是否有未保存的修改、每一节的页面设置（纸张、方向、页边距）和页眉页脚、段落数、标题大纲、表格、可用的段落样式 |
| `read_paragraphs` | 按顺序读取段落，可以分页；可选纯文本或 Markdown |
| `search` | 查找文字，列出所在段落和上下文 |
| `get_styles` / `set_style` | 查看、创建或修改样式，使用该样式的内容一起更新 |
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
| `get_comments` / `add_comment` / `update_comment` / `delete_comment` | 读取、添加、更新和删除文档批注 |
| `track_changes` / `get_changes` / `resolve_changes` | 开关修订、查看更改、接受或拒绝修订 |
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
