# EasyTier UI

独立的 Windows / macOS 桌面客户端，不依赖课程助手或官方 GUI。桌面入口为 [`src/gui.rs`](src/gui.rs)，TOML 与 EasyTier 进程管理在库的 [`connection`](src/connection.rs) 模块。

```sh
cargo build --locked -p easytier-ui --features gui --bin easytier-ui --target-dir target
```

将可信的 EasyTier 2.7.1 `easytier-core`（Windows：`easytier-core.exe` 和官方包要求的运行组件）放在生成的 `easytier-ui` 旁边，再启动 GUI。需要 TUN 时，试用版请在有管理员权限的桌面会话启动；程序不会自动提权，也不安装系统服务。当前未提供签名安装包。

- **新建**：只填网络名称、密码和一个连接节点；虚拟 IPv4 自动分配。密码写入本地 TOML，请勿分享。
- **导入**：选择已有 EasyTier TOML，确认后连接。原文件不会被复制或重写；路由、ACL 等高级配置继续由官方 core 解释。仅覆盖管理 RPC 为本机回环，且不展开环境变量。不直接导入官方 GUI 的内部存储。
- **断开**：仅停止本窗口启动的 core；正常退出窗口也会停止它。`核心运行中` 不代表节点已连通。

库和 `easytier-ip` 不需要启用 `gui`。测试：`cargo test --locked -p easytier-ui`。
