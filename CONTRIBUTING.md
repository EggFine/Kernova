# 贡献指南

谢谢你愿意帮忙。Kernova 是用 [GPUI Kit](https://gpui-kit.com) 和 [neo-ui](https://github.com/EggFine/neo-ui) 写的文档、表格和演示文稿软件，这份指南说明怎么搭开发环境、提交前要跑哪些检查。

English speakers are welcome too: write issues and pull requests in English if that is easier for you.

## 开始之前

- 小的修复（错别字、明显的 bug）可以直接开 pull request。
- 新功能或者较大的改动，请先开 issue 说一下想法，免得做完了方向对不上。

## 开发环境

- **Rust 1.100**：装好 [rustup](https://rustup.rs/) 就行，仓库里的 `rust-toolchain.toml` 会自动选中这个版本。
- **Linux**：要装的开发库见 [README](README.md#linux-依赖)，和 [CI 配置](.github/workflows/linux.yml)里装的一样。
- 其他平台的要求见 [GPUI Kit 文档](https://gpui-kit.com)。

```sh
cargo run                 # 打开开始页
cargo run -- 报告.docx     # 打开文件
```

## 提交前要跑的检查

CI 会跑下面这些，本地先跑一遍能省不少来回：

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

改了界面的，浅色和深色各看一遍，在 pull request 里附上改动前后的截图。

## Pull request

- 一个 pull request 只做一件事，方便审阅和回退。
- 说明改了什么、为什么改、怎么验证的。

## 许可证和贡献者协议

Kernova 以 GPL-3.0 发布。提交 pull request 前，请先读一遍[贡献者许可协议](CLA.md)，并在 pull request 模板里勾选同意。

简单说：你的贡献会以 GPL-3.0 向所有人开放，同时授权给维护者 EggFine，好让项目以后能调整授权，或者另以其他条款提供。版权仍然归你自己。没有勾选同意的 pull request 不会被合并。

Kernova 同时提供商业授权（见[授权方式](COMMERCIAL.md)），给不想按 GPL-3.0 开源的闭源软件使用。按这份协议，你的贡献也会包含在商业授权里，同时始终按 GPL-3.0 向所有人公开。
