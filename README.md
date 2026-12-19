# Kernova

Kernova 是一个使用 [GPUI Kit](https://gpui-kit.com) 开发的跨平台类 Word 软件。从开发初期起就原生支持 AI、MCP 等先进技术，并将它们深度融合进编辑体验中。

## 技术栈

- [GPUI Kit](https://gpui-kit.com) 1.0.0（GPUI 0.3.0 + GPUI Component）
- Rust 1.100（由 `rust-toolchain.toml` 固定）

## 运行

```sh
cargo run
```

### Linux 依赖

在 Debian / Ubuntu 上编译前需要安装：

```sh
sudo apt-get install -y libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libx11-xcb-dev libvulkan-dev libfontconfig-dev libfreetype-dev
```

其他平台的要求见 [GPUI Kit 文档](https://gpui-kit.com)。
