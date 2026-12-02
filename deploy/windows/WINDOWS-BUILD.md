# Windows x64 课程构建（未签名、仅限隔离验收）

旧测试包不再使用。EasyTier 官方 v2.7.1 Windows x64 core 和 CLI 的 PE 导入表均需要 `Packet.dll`；其版本资源标明是 Npcap。[Npcap 普通许可](https://npcap.com/license) 不授予打包再分发的权利。仅删除 DLL 会导致加载失败。本包改为从源码构建，不带 Npcap、WinDivert 或其驱动；不用安装抓包软件。请解压到新目录，不要覆盖旧包。

- [EasyTier v2.7.1 源码](https://github.com/EasyTier/EasyTier/tree/0d9c52b169dc2112687ddefcf571cd01d383193c)，LGPLv3；附 LGPLv3、GPLv3 正文。`easytier-v2.7.1.patch` 是本课程对上游所作的修改：将 WinDivert 依赖和 Windows 广播转发按 feature 编译；不启用 FakeTCP、Npcap 或 Windows 物理网卡广播转发。保留课程使用的 TCP/UDP、TUN、加密、管理 RPC 和打洞。此构建不是官方预编译版。
- [Wintun 0.14.1 官方 ZIP](https://www.wintun.net/builds/wintun-0.14.1.zip)，SHA-256 `07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51`。原样使用 `wintun/bin/amd64/wintun.dll`，随附其二进制许可。不修改或提取其中驱动。现场须由 Windows 核实签名及驱动加载，不能关闭驱动签名强制。
- 本包不含 RustDesk、课程口令、个人激活文件、证书私钥。生产发布前仍需复核依赖许可、代码签名与终端策略。

## 重建 EasyTier

在 v2.7.1 源码根目录，核对提交后应用随包补丁。需 Rust、目标 C 工具链、protoc。下面为 Windows x64 MSVC 构建命令；本轮实际使用 macOS、Rust 1.100.1、llvm-mingw UCRT 和 Windows GNU 目标交叉编译。

```sh
git rev-parse HEAD   # 必须为上列完整提交
git apply /path/to/easytier-v2.7.1.patch
export RUSTFLAGS='-C target-feature=+crt-static'  # MSVC: no separately installed VC runtime
cargo build --locked --release --target x86_64-pc-windows-msvc -p easytier --no-default-features --features cli,tun,socks5,aes-gcm,ring-crypto,tcp-hole-punch --bin easytier-core --bin easytier-cli
```

macOS 交叉编译时将 llvm-mingw `bin` 加入 `PATH`，设置 `CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-clang`、`AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar` 和 `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-clang`。将上述目标改为 `x86_64-pc-windows-gnu`；无预装目标标准库的本机还使用 `RUSTC_BOOTSTRAP=1`、`-Z build-std=std,panic_abort` 和 rust-src。

在本仓库也用同一 MSVC 静态运行库设置和目标构建 `cargo build --locked --release --target x86_64-pc-windows-msvc --bin join --bin course-cli`（使用 GNU 时替换目标，沿用对应交叉参数）。然后提供两个 release 目录及未修改的官方 Wintun ZIP；无需复制文件到暂存目录。`PATH` 需有 `llvm-readobj`：

```sh
python3 scripts/package-windows.py /path/to/course/release /path/to/easytier/release /path/to/wintun-0.14.1.zip
```

输出 `dist/windows-x64-test.zip` 和 `.sha256`。打包器只读取明确列出的二进制和仓库文档、许可证；核对 Wintun 来源及 `join.exe` 内嵌 `asInvoker`／`uiAccess=false` 清单，不读取目录中的学生配置。普通和延迟导入只允许已核对的 Windows 10/11 x64 系统 DLL 与随包 Wintun，不允许要求另装运行库。`PE-IMPORTS.txt` 列出实际导入，和二进制一起受包内 `SHA256SUMS` 校验。静态核对不覆盖运行时动态加载或系统策略。摘要必须通过可信渠道取得，不是代码签名。

## 已验证与未验证

实际交叉构建并检查过 PE 架构和导入；另用两个 x64 测试 EXE 分别普通、延迟导入未打包的 `missing-fixture.dll`，两者均拒绝且未替换原 ZIP。用同源码、同 features 的 **macOS** core/CLI 作为学生端，与独立的 EasyTier 2.7.1 签发器做隔离授权/撤销试验：`python3 scripts/check-credentials.py --student-bin /path/to/native/release`。这不证明 Windows 程序能加载驱动。Windows 安全提示、UAC、Wintun 建卡、师生通信、退出清理必须按 `scripts/WINDOWS-TEST.md` 现场记录。未知发布者或组织策略拦截时请停止并联系管理员，不要关闭保护。
