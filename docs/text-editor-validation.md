# 综合文本编辑器验证记录

配合[操作指南](text-editor.md)和[五阶段验收计划](text-editor-roadmap.md)使用。样本均为合成数据。测试在 Linux x86-64、Rust 1.100.0、GPUI Kit 1.2.0 上执行，容器的 CPU 配额相当于 4 个核。

## 回归范围

| 阶段 | 可复现的测试 | 核对要点 |
| --- | --- | --- |
| 原文读写 | `routes_and_lossless_save`、`refuses_substitution`、`stale_snapshot_and_conflict`、`checked_source_write_keeps_a_changed_original` | BOM、中文编码、空文件、换行、只读预览、另存目标、写入期间继续输入和磁盘冲突 |
| 结构化编辑 | `exact_port_edit`、`yaml_control_undo_save_and_reopen`、`a_filtered_tree_can_edit_beyond_the_first_viewport`、`field_edits_never_substitute_empty_or_normalize_an_unchanged_escape`、`dialects`、`local_preferences_and_checked_schema_insertions` | 源码范围、同类型修改、Ctrl+Z 与 Ctrl+Y、原字节、JSON 方言、YAML 别名和本地 Schema |
| 多文件 | `graphemes_lines_and_merge`、`mirror_writes_go_through_primary_history`、`batch_replaces_an_open_buffer_and_a_closed_file_and_rolls_back` | 中文及表情的视觉列、同文件双视图、未保存的编辑与磁盘文件分别回滚 |
| 长期写作 | `notes_anchors_fences_and_attachment_repair`、`moving_a_note_rewrites_only_relative_paths_and_roundtrips_spaces_and_hashes`、`markdown_slides_reopen_with_source_lines_and_notes` | 文件头、围栏、相对链接、Wiki 开关、移动笔记、PPTX 备注来源 |
| 多格式与数据 | `symbols_and_xml_entities`、`grid_quotes_newlines_and_text_values`、`wide_grid_field_is_bound_to_the_visible_page`、`workbook_export_does_not_parse_data_as_formulas_or_dates`、`streaming_matches_across_chunks_and_counts_mixed_line_endings` | 被动解析、网格局部回写、重开 XLSX、跨块匹配与混合换行 |

常规开发检查可以按下列命令重跑。整套测试需安装系统字体及 GPUI 的构建依赖，参见 [Linux 工作流](../.github/workflows/linux.yml)。

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked --no-fail-fast
cargo test --release --locked -p kernova-text -- --include-ignored
cargo build --locked -p kernova
xvfb-run -a python3 -B tools/office-check/pages.py target/debug/kernova --soffice soffice
```

## 本轮结果

工作区其他包第一次回归通过 1,658 项，跳过 11 项。主程序第一次回归通过 454 项，跳过 4 项。最后针对文本、Markdown、保存、开始页和恢复的复测通过 68 项，单独运行了默认跳过的 Markdown 压力测试。3 项无界面转换测试全部通过。各轮有重叠，未合计。文本核心的 Release 测试包含一万文件目录遍历，中途取消后重新扫描，确认 10,000 个文件均可见，22 项全部通过。额外验证了带转义的字符串、超长字段和不能直接转为 JSON 字符串的 YAML 键。

### 大文件定位和局部回写

`tree-sitter-yaml` 0.7.2 发布包使用有符号 16 位行号。相同结构的合法文件在 32,766 行时能解析，32,770 行时会误报语法错误。结构索引和 GPUI 统一使用[上游的 32 位扫描器](https://github.com/tree-sitter-grammars/tree-sitter-yaml/commit/aac6d687dae4391131dfb1cc5eb002c21bb34a44)，首次构建需要下载这个 Git 依赖。`yaml_beyond_signed_row_limit_can_edit_the_last_field` 检查第 32,772 行的单值编辑。

另用键入脚本生成两份约 10 MiB 的样本，通过 `Index::find` 和 `Index::edit` 修改最后一个端口。写入副本后逐字节比较并重新解析。两份文件都只改变了 `8080` 的最后一位，重开后同一路径为数字 `8081`。还在 Linux Release 窗口里[定位到 YAML 的最后一项](images/text-editor-large.png)，在属性框修改端口并按 `Ctrl+S`。[界面保存结果](images/text-editor-saved.png)与核心测试生成的副本逐字节相同，原文件的换行和其他所有字段均保留。

| 文件 | 字节 | 结构项 | 字段路径 | 行号 |
| --- | ---: | ---: | --- | ---: |
| YAML | 10,486,166 | 53,822 | `/services/service_13454/port` | 53,822 |
| JSON | 10,486,284 | 55,035 | `/services/13757/port` | 13,760 |

[页面检查脚本](../tools/office-check/pages.py) 通过。合成的横向双栏文档经过三次 DOCX 往返，每次均为两页，第一页 3 张图，第二页 1 张图，页图、图片边界和字母数字顺序在脚本容差内。LibreOffice 生成的 DOC 保留了中西文混排字宽、字距和基线。这仅涵盖合成样本。

### 导出示例笔记

[项目笔记](examples/text/项目.md) 导出 DOCX，再从 DOCX 导出 PDF。读回 OOXML 后确认有 1 张表、2 个超链接和 1 个嵌入图片，笔记链接仍是相对路径。直接导出与经过 DOCX 的两份 PDF 都是两页，图片在第一页。两份都包含标题、`8080`、`8081` 和脚注内容。DOCX 里的脚注是普通文字，没有生成 Word 脚注部件，围栏的语言标记未保留，Mermaid 以源码交付。XLSX 回读检查了前导零、长数字、日期字符串和公式样式文本，PPTX 回读检查了分张和备注中的来源行号。

## 后台性能

`cargo run --locked --release -p kernova-text --example text_probe` 对每个规模跑三次。下表给出各步骤耗时的中位数，单位为毫秒。程序按整行生成接近目标大小的中文、英文与表情混合样本，每次都核对重新编码后的字节。Markdown 一行测量的是原文模式的标题索引，写作区完整排版需另测。

| 类型 | 样本 | 解码与换行 | 索引 | 重新编码 |
| --- | ---: | ---: | ---: | ---: |
| JSON | 10 KiB | 0.056 | 0.269 | 0.026 |
| YAML | 10 KiB | 0.052 | 0.127 | 0.004 |
| Markdown | 10 KiB | 0.033 | 0.216 | 0.001 |
| JSON | 1 MiB | 3.430 | 14.198 | 3.748 |
| YAML | 1 MiB | 3.118 | 15.445 | 2.030 |
| Markdown | 1 MiB | 2.716 | 2.018 | 0.426 |
| JSON | 10 MiB | 41.404 | 163.518 | 30.283 |
| YAML | 10 MiB | 32.151 | 195.074 | 21.413 |
| Markdown | 10 MiB | 42.229 | 21.859 | 6.241 |

100 MiB 与 1 GiB 使用临时稀疏文件。首次请求的块为 131,072 字节，读取与解码中位数分别为 0.171 ms 和 0.164 ms。该测试进程在 Linux 上的峰值常驻内存为 85,972 KiB。计时范围不含 GPUI、首屏绘制或完整磁盘扫描。文件缓存、机器负载和样本形状都会影响结果。

## Markdown 分栏压力测试

单独运行 `KERNOVA_MD_TRACE=1 cargo test --locked -p kernova --bin kernova -- workspace::markdown::tests::markdown_latency_samples --ignored --nocapture`。自动化在 GPUI 测试窗口的文档中段连续插入 20 个汉字，逐次检查编辑后的画面，最后核对完整源码、标题和任务数量以及保存的文本。三个规模均通过，每次最多只有一个后续索引请求等待处理。

| Linux 调试版 | 正文覆盖 | 输入到正文绘制 P95 | 停笔后全文提交到绘制 |
| --- | ---: | ---: | ---: |
| 10 KiB | 20 / 20 | 139.88 ms | 0.17 秒 |
| 1 MiB | 20 / 20 | 123.43 ms | 4.92 秒 |
| 10 MiB | 20 / 20 | 411.03 ms | 121.66 秒 |

这些数据来自同时编译其他目标的调试环境，仅用于诊断。10 MiB 样本由约 40 次后台追加调整到最多 8 次，仍在段落边界分割。改动前一次全文排版耗时 247.19 秒。两轮 CPU 负载不同，不能据此估算提速比例。全文核对耗时仍明显，输入期间优先显示光标附近的段落。含脚注或引用定义的长文使用完整解析。

## 桌面与交付检查

在 Linux 的独立 X11 显示器打开 [service.yaml](examples/text/service.yaml)。点 `PORT` 后显示 `8080`、类型为字符串、行号为 6。窗口从 [1100 像素](examples/text/端口配置.png) 缩到 [620 像素](images/text-editor-narrow.png) 时结构栏收起，源码、选区和属性值保留。恢复宽度后结构栏重新出现，前后窗口截图逐字节一致。

在 1100 × 820 窗口中打开 10,451 字节的 YAML，结构栏开启。用 XTest 在第一行注释末尾每 100 ms 输入一个 `x`，连续 10 秒。首次编译和输入测试同时运行时有一轮只采到 87 次事件。下表的三轮复测使用各自独立的状态目录，期间没有编译任务。三份崩溃恢复稿均与预期的 10,551 字节正文一致。

| Linux 调试版 | 绘制覆盖 | 中位数 | P95 | 最长绘制间隔 |
| --- | ---: | ---: | ---: | ---: |
| 第 1 轮 | 100 / 100 | 81.24 ms | 115.82 ms | 175.73 ms |
| 第 2 轮 | 100 / 100 | 86.64 ms | 132.75 ms | 267.82 ms |
| 第 3 轮 | 100 / 100 | 86.22 ms | 132.37 ms | 270.31 ms |

[键入脚本](../tools/text-typing.py) 还会按 `Ctrl+S`，将磁盘文件和预期字节逐一比对。需安装 Xvfb、xwininfo、libXtst 和中文字体。脚本会启动独立显示器，使用临时配置目录和合成文件，结束时清理。可改用 `--language json` 或 `--language md`，也可以指定 `--kib 1024`、`--kib 10240`。测试时先确认每轮都打印了字节校验结果，再看延迟分布。

```sh
cargo build --release --locked -p kernova
python3 tools/text-typing.py target/release/kernova --language yaml > yaml.trace
python3 tools/markdown-trace.py < yaml.trace
```

### Linux 桌面 Release

最终构建在独立 Xvfb 窗口跑了 27 轮。每个格式与规模各三轮，每轮发出 100 次按键，间隔 100 ms。2,700 次输入均在原文侧绘制。Markdown 的 900 次输入也都绘制了对应的正文，随后逐轮等到完整预览重绘。每一轮按 `Ctrl+S` 后均与预先生成的目标文件逐字节相符。

表中各组 P95 按运行顺序列出，延迟与绘制间隔单位均为毫秒。最长间隔取三轮中相邻输入对应画面之间的最大间隔，包括按键本身的时间间隔。峰值为 Linux `ru_maxrss` 记录的测试子进程最高常驻内存，单位 MiB。样本按整行生成，约 1 MiB 的配置样本比着色阈值略大，原文工作区暂停语法着色。10 MiB 的配置默认不自动换行。Markdown 始终用分栏模式。

| 格式 | 大小 | 原文 P95 | 正文 P95 | 最长间隔 | 峰值 MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| YAML | 10 KiB | 58.42 / 59.22 / 11.90 | — | 397.13 | 190.3 |
| JSON | 10 KiB | 30.54 / 12.56 / 9.26 | — | 268.68 | 192.9 |
| Markdown | 10 KiB | 12.31 / 14.20 / 18.45 | 12.55 / 14.74 / 18.95 | 237.83 | 196.6 |
| YAML | 1 MiB | 26.09 / 24.14 / 21.96 | — | 234.75 | 442.6 |
| JSON | 1 MiB | 22.40 / 21.89 / 21.32 | — | 196.37 | 372.3 |
| Markdown | 1 MiB | 15.46 / 17.89 / 12.95 | 15.96 / 18.28 / 14.04 | 174.94 | 553.5 |
| YAML | 10 MiB | 6.97 / 9.39 / 19.77 | — | 153.65 | 613.3 |
| JSON | 10 MiB | 17.04 / 13.51 / 10.65 | — | 149.88 | 494.2 |
| Markdown | 10 MiB | 34.21 / 40.46 / 27.83 | 34.77 / 41.10 / 28.22 | 365.85 | 3657.5 |

**仍未达标的项目**　10 KiB YAML 前两轮超过 33 ms。1 MiB 所有原文栏的 P95 均在 50 ms 以内，但三种格式的最长绘制间隔都超过了 150 ms。10 MiB Markdown 停笔后从提交全文到完成绘制分别为 11.94、13.47、10.57 秒，完整排版的时间和内存占用仍需优化。这里的测试不能替代 Windows 实机验收。

### Windows 实机复核

在 Windows x64 上还需用 Release 构建分别检查 100%、125%、150% 缩放。用中文输入法连续输入 10 秒，记录候选窗位置、提交、撤销、切换视图、长行滚动、保存再打开。每个场景记录三轮，测试期间关闭其他编译与基准任务。

```powershell
$env:KERNOVA_MD_TRACE = '1'
cargo run --release --locked -p kernova -- docs/examples/text/service.yaml 2>&1 | python tools/markdown-trace.py
Remove-Item Env:KERNOVA_MD_TRACE
```

计时从编辑器发出正文修改事件开始，到 GPUI 绘制回调为止。原文窗口看 `source`，Markdown 分栏另看 `paint`。还需检查记录覆盖的输入次数、P95 和最长绘制间隔。输入法组合阶段、硬件显示延迟、Office 真实播放与打印效果需要单独检查。

[Windows 安装脚本测试](../tools/windows/package.ps1) 在一次性 Windows runner 中检查安装、升级、卸载、用户自建文件和每个扩展名的默认程序。本地只用既有安装载荷验证了 NSIS 脚本编译。未执行 Windows 安装，也没有生成可供发布的新 Windows 版。
