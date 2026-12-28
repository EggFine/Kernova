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
| `kernova-markdown` | Markdown 导入导出、源码换行处理、大纲和语法索引 |
| `kernova-editor` | 编辑器：断行、排版分页、绘制、光标选区、输入法；文档、表格和演示文稿的 PDF 导出 |
| `kernova-ai` | 和 AI 服务商对话：Claude、OpenAI 和兼容 OpenAI 接口的地址，边生成边收，调用工具 |
| `kernova-connect` | 连接用户自己加的 MCP 服务器：网上的服务和这台电脑上的程序，检查工具说明与返回内容 |
| `kernova-mcp` | 三种文件的 AI 工具（AI 助手和 MCP 共用）、`Kernova mcp` 命令，以及它和 Kernova 窗口之间的本地通道 |
| `kernova`（根目录） | 应用窗口：工具栏、状态栏、文件操作、AI 助手，回答 MCP 智能体的调用 |

## 打开和保存

三个编辑窗口都通过 `kernova-format` 的 `open_for_editing` 打开文件。解析和计算 `FileStamp` 使用同一份字节，保存前据此检查外部修改。命令行转换仍可使用 `open`，无需计算指纹。

`src/versions.rs` 的 `save` 负责检查冲突、暂存旧版本、调用写入函数和提交历史记录。检测到冲突时不会调用写入函数。写入失败会丢弃暂存副本，保留已有历史。写入成功后若历史记录提交失败，界面会单独提示。

文档窗口在 `src/workspace/saving.rs` 中捕获保存时的内容。普通文档记住保存时的修订号。Markdown 编辑器把源码缓冲区的快照交给后台线程，写入时恢复 BOM 和原有换行方式，崩溃恢复也使用这份源码。转换为其他格式时使用分页文档生成副本，继续编辑原 Markdown 文件。保存完成时只确认已写入的内容，保存期间输入的文字仍算未保存。

## 编辑器的段落缓存

`kernova-editor/src/editor/per_block.rs` 为字数、查找、批注和修订缓存每个正文块的结果。单个区间内的等量替换只更新该区间，同时从总字数中减去旧值、加上新值。复合事务中的索引对应不同的中间状态，必须先按顺序对齐缓存，再根据最终文档补齐缺项并汇总字数。

## 正文图片排版

每张图片在正文中占一个 `U+FFFC` 字符。`InlineImage.placement` 为空时图片占据行内空间，有定位信息时该字符作为浮动图片的锚点。图片位置属于这一次引用，多处共用的图片可以分别移动。

编辑器先按原始段落定位锚点，再根据图片轮廓、文字间距和分栏计算各行能用的区间。四周型让文字绕过图片外框，上下型让受影响的行移到图片下方。屏幕和 PDF 使用同一份分页结果。

`RunProps.wrap_polygon` 保存 Word 手动编辑的环绕顶点，坐标相对于图片外框。排版时先取自定义轮廓。没有自定义轮廓时，`kernova-ooxml::wrap` 将位图的透明度采样为 128 × 128 的掩码，按图片数据缓存。没有透明通道、超出解码限制或无法解码的图片使用矩形外框。紧密型在每行只取最外侧的边界，穿越型保留内部空隙。排版时按整行高度合并遮挡区间，再根据 `wrapText` 选择可排文字的一侧或两侧。

单元格内的图片参与行高计算。表格重新分页后，图片跟随锚点所在的单元格。页眉和页脚有各自的文字坐标系，图片定位仍使用所在节的实际纸张和页边距。PDF 先绘制衬于文字下方的页眉页脚图片，再绘制正文。

浮动图片按文字前后和层级绘制，调整层级不移动正文锚点。DOCX 使用 `wp:anchor` 的 `relativeHeight` 记录层级，用 `wp:wrapTight` 或 `wp:wrapThrough` 保存轮廓。旧版 DOC 的 `PlcSpaMom` 和 `PlcSpaHdr` 分别记录正文和页眉页脚的锚点，`DggInfo` 中的形状按图层排序，通过形状标识关联。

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
