# Kernova

Kernova 是一个使用 [GPUI Kit](https://gpui-kit.com) 开发的跨平台类 Word 软件。从开发初期起就原生支持 AI、MCP 等先进技术，并将它们深度融合进编辑体验中。

## 技术栈

- [GPUI Kit](https://gpui-kit.com) 1.0.0（GPUI 0.3.0 + GPUI Component）
- Rust 1.100（由 `rust-toolchain.toml` 固定）

## 当前功能

- **分页编辑**：像 Word 的页面视图一样按纸张分页显示，默认 A4，页边距同中文 Word。支持分页符（Ctrl+Enter）、段前分页、与下段同页。
- **中文排版**：中英文混排断行，逗号、句号等标点不出现在行首，书名号、括号的开头不出现在行尾；两端对齐。文档里的中文字体名（宋体、微软雅黑等）会自动对应到系统里已安装的字体。
- **格式**：标题、正文、引用、代码块；加粗、倾斜、下划线、删除线；项目符号和编号列表（多级）；对齐方式。
- **编辑**：键盘和鼠标选择、中文输入法、复制粘贴（Kernova 内部粘贴保留格式）、撤销和重做、缩放。
- **文件格式**：Kernova 文档 `.kn`（完整保留所有内容）、Word 文档 `.docx`、Markdown `.md`。打开时自动识别格式；保存时先写临时文件再替换，中途出错不会损坏原文件。

## 下载

Windows 版由 GitHub Actions 自动构建（`.github/workflows/windows.yml`）：

- 每次推送到 `main`，都可以在 Actions 页面对应运行的 Artifacts 里下载 `Kernova-<版本>-<提交>-windows-x64`，解压后运行 `Kernova.exe`。
- 推送 `v` 开头的标签（如 `v0.1.0`）会自动发布 Release，并附上 zip 包。

程序目前没有代码签名，首次运行时 Windows 可能弹出 SmartScreen 提示，选择"更多信息 → 仍要运行"即可。

## 运行

```sh
cargo run                 # 新建文档
cargo run -- 报告.docx     # 打开文件
```

也可以把文件拖进窗口打开。

### Linux 依赖

在 Debian / Ubuntu 上编译前需要安装：

```sh
sudo apt-get install -y libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libx11-xcb-dev libvulkan-dev libfontconfig-dev libfreetype-dev
```

其他平台的要求见 [GPUI Kit 文档](https://gpui-kit.com)。

## 快捷键

macOS 上用 Cmd 代替 Ctrl。

| 操作 | 快捷键 |
| --- | --- |
| 新建 / 打开 / 保存 / 另存为 | Ctrl+N / Ctrl+O / Ctrl+S / Ctrl+Shift+S |
| 撤销 / 重做 | Ctrl+Z / Ctrl+Y |
| 加粗 / 倾斜 / 下划线 / 删除线 | Ctrl+B / Ctrl+I / Ctrl+U / Ctrl+Shift+X |
| 标题 1–3 / 正文 | Ctrl+Alt+1–3 / Ctrl+Shift+N |
| 项目符号列表 | Ctrl+Shift+L |
| 左对齐 / 居中 / 右对齐 / 两端对齐 | Ctrl+L / Ctrl+E / Ctrl+R / Ctrl+J |
| 列表升级 / 降级 | Tab / Shift+Tab（在列表项开头） |
| 换行（不分段）/ 分页符 | Shift+Enter / Ctrl+Enter |
| 放大 / 缩小 / 还原 | Ctrl+= / Ctrl+- / Ctrl+0 |

## 项目结构

| crate | 作用 |
| --- | --- |
| `kernova-document` | 文档模型：段落、样式、列表、页面设置；所有修改都通过可撤销的事务完成，并记录来源（用户、AI、MCP） |
| `kernova-format` | 原生 `.kn` 格式，以及按扩展名或内容打开、保存文件 |
| `kernova-docx` | DOCX 导入导出，兼容中文版 Word 和 WPS |
| `kernova-markdown` | Markdown 导入导出 |
| `kernova-editor` | 编辑器：断行、排版分页、绘制、光标选区、输入法 |
| `kernova`（根目录） | 应用窗口：工具栏、状态栏、文件操作 |

```sh
cargo test --workspace     # 运行全部测试
```
