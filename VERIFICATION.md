# 放行核对表（未完成）

完成条件：按 `PLAN.md` 完成单课程、无需学生填网络参数的入网；由教师审批并撤销实际访问；求助仅在学生逐次同意后才能操作桌面；无界面 CLI 和发行物可交付，已推送首版和标签，托管 CI／Codecov 可查。`ACCEPTANCE.md` 各门槛都需通过；以下隔离证据不替代现场结果。

| 要求 | 文件、命令或观察 | 放行差距 |
|---|---|---|
| 一期交付、A1：Windows x64 双击，无手填参数；授权允许／取消；依赖、安全提示和许可证 | `src/bin/join.rs`、`src/elevation.rs`、`join.manifest`；`deploy/windows/WINDOWS-BUILD.md`、`scripts/package-windows.py`、`scripts/check-windows.ps1 -Mode before`；`dist/windows-x64-test.zip` 从干净输出目录重建，回读 PE、UAC manifest、Wintun 官方 ZIP 摘要和包内容；`PE-IMPORTS.txt` 列出五个 PE 的依赖，普通及延迟导入缺 DLL 的测试件均被拒 | `scripts/WINDOWS-TEST.md` 要求不经 SSH 转发，学生机直接访问课堂与 EasyTier 入口；干净 Windows 上该链路、UAC、Wintun 实际加载、签名与安全提示未验 |
| 一期 IP、A2：`.1`/`.2` 保留；并发首次绑定；不启动第二个 core | `src/leases.rs` 的三项内联测试（顺序、耗尽、持久化、并发）；`src/bin/join.rs` 持设备文件锁；`scripts/check-managed.py` 核对两名学生 `.3`、`.4` 和不同凭证 | 两台干净 Windows 同时双击、重复双击及数据库对照未验 |
| A3、A4b：A 离线保留，重启后新设备不占 A 地址；快照缺失时不猜余量；明确释放才重用 | `scripts/check-systemd-vm.py`、`scripts/vm-install.sh`、`deploy/VM-TEST.md` 已用实例 UUID 绑定版复验 Debian 四次冷启动（退出码 0）；`easytier-ip --managed-local`（`src/bin/easytier-ip.rs`）在 Debian 同名错实例时不推荐地址，恢复后可读；`deploy/release-lease.py` 及 `check-managed.py` 核对实例 UUID、明确释放、审计和其他租约 | 现场 A/B/C 重连顺序未验 |
| A4、A4a：师生双向 ICMP，错路由不报已连接，入口恢复后通路正常 | `src/probe.rs`、`src/monitor.rs`、`tests/launcher.rs` 的重复租约、系统地址唯一归属及恢复测试；`check-systemd-vm.py … --kernel-tun` 验 Linux 的真实 TUN 源路由；`check-windows.ps1 -Mode during -ExpectedIp …` 与 `test-windows-check.ps1` 的路由替身测试；`check-https.py` 的入口故障与恢复 | Windows TUN、真实错路由和双向 ICMP 未验 |
| A5：学生看教师的直连／中转，均可达 | `check-managed.py` 读学生 peer 并发送 TCP：`p2p → relay(2) → p2p`；`check-resource.py` 验教师资源入口 | 不是现场 NAT、真实 TUN/ICMP 或 RustDesk |
| A6：停服、坏授权、满池、缺 core、core 启动失败，恢复能重试 | `check-https.py` 对同一原生启动器注入错误，经 R 恢复 `.3`；池满新设备 409，其他租约不变 | Windows 上的故障提示与恢复未验 |
| A7：退出、窗口关闭和重连；不影响原有网络／配置 | `src/winjob.rs`、`tests/launcher.rs`、`check-https.py` 在隔离网验证 Q、Ctrl+C、EOF、SIGHUP 及独立数据通路；`check-windows.ps1 -Mode after` 检查残留 | Windows 关闭窗口、Wintun 地址移除和原有两台 Mac 同时保持可用未验 |
| macOS 学生无需填 IP 等；Windows 优先 | `deploy/macos/MACOS-TEST.md`、`scripts/package-macos.py`、`scripts/check-macos-package.sh` 回读 arm64 与 x86_64 PKG；arm64 本机 HTTPS／无 TUN 数据通路、路由与重复地址单测已验证 | Intel 仅交叉构建和静态验包；Finder、现场管理员授权、TUN、签名公证未验 |
| B1、B2：虚拟 IP 看屏、键鼠；拒绝、断开、再次同意 | `scripts/RUSTDESK-TEST.md` 指定 RustDesk 版本、端点核对及操作；浏览器只验带请求同意的 URI；`check-teacher-profile.py` 的 21118 是 HTTP 替身 | 尚无 Windows Portable ↔ Mac 教师真实会话或键鼠证据 |
| B3：Mac 学生拒绝／授予屏幕录制和辅助功能 | `web/index.html` 指引已在 Chrome 验证可访问；`scripts/RUSTDESK-TEST.md` 将看屏和键鼠分开 | 实际权限与会话未验；待 B1/B2 |
| C1／三期 1、4：申请、筛选、批量或单独审批，原子性、教师授权、重启持久化 | `src/enrollment.rs`、`tests/{classroom,apply_once}.rs`；`node scripts/check-classroom.mjs /绝对路径/classroom` 实跑 Mac Chrome 操作并重启；错回执、重复申请、延迟回复检查；学生状态暂时失败后自动复核，凭证被拒则停 | 已配置 Windows 无头 Chrome 回归，托管运行及现场未验；静态登录页可见，名单和管理 API 要求教师凭证 |
| C2／三期 2：设备绑定审批；撤销实际资源，旧凭证和当前连接均失效 | `src/{grants,broker}.rs`；`check-managed.py` 测两种数据路径、分离教师节点和错误签发器；`check-withdrawal-path.py` 有两机现场流程及 Debian 客体的隔离中转回归；Windows ZIP 的 `scripts/check-windows-withdrawal.ps1` 已在 macOS PowerShell 用真实回环 TCP 核对原连接及新连接，未在 Windows 或现场路由上运行；`check-https.py` 经可信代理，验证撤权响应丢失后的重试及错根、错域与降级被拒 | Debian 内核 TUN 已验实际 TCP 阻断；`scripts/check-ssh-mesh.py amd <et.zip> <caddy.tgz>` 从 Mac 跨物理机复验 HTTPS、撤权、原 TCP／新连接／旧凭证重启失效和未撤权对照，详见 `deploy/VM-TEST.md`。`--partition` 在双机上模拟单学生离线并撤权，恢复通道由第三名新学生证实，旧凭证仍被拒。此路径仅 SSH 回环、无 TUN；独立部署、现场断网和现场资源验证未完成。签发 ACK 不是资源断开证明；同名不同 UUID 已拒；同 UUID 的复制或错配仍不受此检查保护 |
| C3／三期 3、5：名册在线、双人举手、正确地址、拒绝／同意／结束 | `src/{help,presence}.rs`、`web/app.js`；`check-managed.py --browser` 检验双票、陈旧票、未知在线与浏览器再核实；`check-classroom.mjs` 的 Windows 入口测试关闭一票不影响另一票，未打开 RustDesk | 与 Windows/macOS 学生及 Mac/Windows 教师浏览器的完整闭环未验 |
| 后台部署和最小访问 | `deploy/LINUX-X64.md`、`Caddyfile.managed.example`、两个 unit、`deploy/{teacher-resource,student-ingress}.toml`、`check-resource.py`、`check-teacher-profile.py`（误接同名实例不签发、不确认教师撤权）；Linux x64 包及匿名 `scripts/check-classroom-origin.py` 预检；本机 Caddy 正反例和宿主到 Debian 客体的发行包预检已跑 | 腾讯云或其他授权独立服务器的 DNS、TLS、实际防火墙和入口未验；需确认资源端口、学生互访策略 |
| 无界面 agent | `CLI.md`、`src/bin/course-cli.rs`、`check-https.py` 和 `cargo test --locked --test classroom`：12 项 JSON 操作，独立凭证、退出码、申请重试；Windows/Linux 包及 macOS arm64 CLI 包 | 已验证 macOS HTTPS 与 Linux 客体，Windows CLI 仅交叉构建；CLI 不负责桌面授权 |
| 自动验证、覆盖率、首版发布及报告 | `cargo test --locked --all-targets`、`cargo clippy --locked --all-targets -- -D warnings`；`.github/workflows/ci.yml` 配置多平台、Linux 回环 HTTPS（同版本 Caddy/EasyTier 已在 `amd` 上本地复验）和 Codecov OIDC，`README.md` 有徽章；`report/完成报告.{typ,pdf}` 和 6 张截图；`dist/` 校验 `shasum -a 256 -c *.sha256`；本地 `v0.1.0^{commit}` 为 `4c42be2` | 还未建立 GitHub remote；需本机 `gh auth login`，再核对 `kongdd/course-helper`、`main`、原标签及托管 CI／Codecov／徽章。本地 25 项 Rust 测试、行覆盖率 55.76%；报告和覆盖率不作放行依据 |

规模约束：`wc -l src/*.rs src/bin/*.rs web/* build.rs` 超出约 2,000 行目标。取舍及当前计数见 `ACCEPTANCE.md`。不得删去设备绑定、路由核验或撤权检查以凑行数。现场证据按 `ACCEPTANCE.md` 的记录格式采集，不使用个人网络或真实学生数据。
