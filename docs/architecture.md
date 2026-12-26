# 项目结构

| crate | 作用 |
| --- | --- |
| `kernova-document` | 文档模型：段落、样式、列表、页面设置；所有修改都通过可撤销的事务完成，并记录来源（用户、AI、MCP） |
| `kernova-format` | 自有格式 `.knd`、`.kns`、`.knp`，按扩展名或内容识别文件。Word 97–2003 读取复用 rwml 和 DOCX 导入器，写入使用本地 MS-DOC 二进制编码器 |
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
| `kernova-connect` | 连接用户自己加的 MCP 服务器：网上的服务和这台电脑上的程序，检查工具说明与返回内容 |
| `kernova-mcp` | 三种文件的 AI 工具（AI 助手和 MCP 共用）、`Kernova mcp` 命令，以及它和 Kernova 窗口之间的本地通道 |
| `kernova`（根目录） | 应用窗口：工具栏、状态栏、文件操作、AI 助手，回答 MCP 智能体的调用 |

## Word 97–2003 读写

`kernova-format/src/legacy_word` 将 `.doc` 转成内存中的 WordprocessingML，补齐原文件里的版式、图片尺寸、批注和修订，再交给 `kernova-docx` 导入。编辑器使用同一份文档模型。未经修改的文件可原样保存。部分等长文字编辑可以直接更新原文件的文字流，写入前会重新导入并比对整个模型。

重新编码时，正文和格式写入标准的 `WordDocument`、`1Table` 和 `Data` 流。可选的 `KernovaLayout1` 流保存主题关联、样式标识和精确尺寸等信息，通过偏移量引用标准流中的文字和图片。只有根据它重新编码后与全部标准流逐字节一致，才使用这些信息。其他应用的修改优先。含脚注或尾注的文档直接从标准流还原，保存前另行核对正文、引用位置和注释文字。

## 测试

```sh
cargo test --workspace --locked     # 运行全部测试
```

检查界面时，可以用 GPUI Kit 的 driver 从标准输入操作正在运行的窗口（只在调试版有效），例如：

```sh
echo "click id:assistant-toggle" | GPUI_KIT_DRIVER=stdin cargo run --features driver
```
