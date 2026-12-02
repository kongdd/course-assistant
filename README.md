# 单课程助手 · Course Helper

[![CI](https://github.com/kongdd/course-helper/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/kongdd/course-helper/actions/workflows/ci.yml)
[![codecov](https://codecov.io/gh/kongdd/course-helper/branch/main/graph/badge.svg)](https://codecov.io/gh/kongdd/course-helper)

无界面客户端：[course-cli 调用约定与示例](CLI.md)。`course-cli --help` 返回 JSON 命令清单。

`classroom` 管理审批、设备激活与租约，`join` 领取凭证并启动 EasyTier。`allocator` 仅用于旧版独立分配试验。教师预配，学生无需输入 IP 或密码；尚未通过整体验收。

## macOS 学生测试包

`dist/macos-arm64-student-test.pkg`（Apple Silicon）和 `dist/macos-x86_64-student-test.pkg`（Intel）提供教师预装后的 Finder 双击入口，学生无需填写网络参数。仅限一人一机的受管试验 Mac，需现场系统授权；未作发布者签名和公证，不绕过 Gatekeeper。Intel 仅交叉构建和静态验包。见[预装、构建和验收](deploy/macos/MACOS-TEST.md)。此包不同于无界面的 macOS agent CLI。

## 课程申请与审批 UI（Windows / Mac 浏览器）

在 `course-assistant/` 内运行，使用单独的教师密钥，不要使用 EasyTier 密码或地址服务的 token：

```sh
umask 077
export COURSE_NAME='试用课程'
export COURSE_TEACHER_TOKEN="$(openssl rand -hex 32)"
cargo run --locked --bin classroom
```

学生页 <http://127.0.0.1:18120/>：提交姓名、班级、学号，凭回执查询。若响应丢失，在**原标签页**重填原信息可取回同一回执，刷新后仍可重试。网页只在该标签页保存随机重试密钥，不保存重试表单；关闭标签页或点击“忘记回执”后，请勿依赖学号找回。教师页 <http://127.0.0.1:18120/teacher>：使用 `COURSE_TEACHER_TOKEN` 登录，选择准确班名（例如 A 不包含 A2），批量通过或拒绝可见的待审学生。切换筛选会清空选择；跨班操作需再确认。Mac 可在启动服务的同一 shell 中先运行 `printf %s "$COURSE_TEACHER_TOKEN" | pbcopy` 复制密钥。申请和决定保存在 `classroom.sqlite3`；不要使用真实学生资料做试验。

提交申请或主动查询后，学生页约每 4 秒同步审批和求助状态。教师结束求助后可再次举手；撤权后收起激活和求助入口。查询失败会收起入口，需重新查询；忘记或更换回执后不再显示旧结果。托管模式先用 `join` 激活，服务端直接使用设备租约，不允许学生指定目标。仅旧名单模式需要手填课程虚拟 IP 或 RustDesk 数字 ID。教师页约每 4 秒更新名单和队列中的设备状态。托管课使用签发器 `easytier-cli credential peers` 和 `peer` 两份快照核对凭证、节点 ID 与租约 IP；不是单纯按 IP 或举手判断在线。教师点「核实并请求协助」会重新核对，再由教师点「打开 RustDesk 请求学生同意」。核实结果最多保留 8 秒。签发器不可用、CLI 不支持或身份不一致时，不提供入口；「未见连接」不能排除通过其他中转路径在线。局域网验收须使用虚拟 IP，见 [双机操作与取证](scripts/RUSTDESK-TEST.md)。**举手不是远程控制授权**，结束请求也不替代断开 RustDesk 会话。在线只代表签发节点观察到已认证连接，不证明教师可达、RustDesk 正在运行或学生已同意。不收集远程控制密码。

默认只在本机运行；远端学生不能使用老师的 `127.0.0.1`。远端试用需单独配置可信 HTTPS 反代并将 `COURSE_WEB_HOST` 设为外部 Host。默认只管理名单；启用下述托管模式后，批准的学生才能领取个人入网配置。远程协助仍须教师发起、学生确认。

## CI 与覆盖率

CI 配置在 Ubuntu、macOS 和 Windows 执行格式检查、Clippy 和 Rust 测试；Ubuntu 另外校验 EasyTier 和 Caddy 发布包摘要，在回环网络验证双人求助、TLS 激活、启动器恢复与实际撤权；macOS、Windows 作业配置无头 Chrome 的申请、审批和双人队列回归。均无需 TUN 或管理员权限。推送到 `main` 后，Linux 作业通过 OIDC 将 `lcov.info` 上传到 Codecov；需先在 Codecov 授权仓库。私有仓库如需专用徽章地址，请从 Codecov 仓库设置复制，不要提交上传密钥。

本地复验：安装 `llvm-tools-preview` 和 `cargo-llvm-cov 0.9.2` 后，执行 `cargo llvm-cov --locked --all-targets --lcov --output-path lcov.info`。macOS arm64 本地：v0.1.0 为 20 项 Rust 测试、行覆盖率 53.56%（1,037 / 1,936）；当前为 26 项、57.53%（1,276 / 2,218）。仅计算该平台可插桩的 Rust 行；不含另行运行的 EasyTier 和浏览器集成脚本，也不等于托管 Codecov 或现场验收。见[放行核对表](VERIFICATION.md)。

## 本地验证

```sh
cargo test --locked
export COURSE_TOKEN="$(openssl rand -hex 32)"
COURSE_DB=./leases.sqlite3 cargo run --locked --bin allocator
```

服务默认监听 `127.0.0.1:18119`。从另一终端向 `POST /v1/lease` 发送 `Authorization: Bearer <COURSE_TOKEN>` 和 JSON `{"device_id":"<UUID>"}`，得到 `{"ip":"10.144.77.3"}`。401 表示未授权，400 表示非法请求，409 表示地址耗尽。

SQLite 是唯一的发放记录：`.1`、`.2` 保留，`.3–.254` 专供分配。同一用户配置目录中的设备 ID 重连复用地址；删除本地状态、换账号或重装可能领取新地址。不要复制学生端的设备状态。部署前确认池内没有其他手工分配或 DHCP 地址，不依据在线列表回收。备份数据库。独立课堂管理员在测试服务器运行 `easytier-ip --managed-local`（包含于 Linux 发行包）；该工具只查询本机签发器和后台，不连接个人网络。它查询在线节点与地址服务的回环接口 `GET /internal/leased-octets`（只返回已租用尾号）。此接口不要通过反代公开。若服务未部署、不可达或查询失败，工具仍显示已查到的节点，但不报告剩余 IP。

隔离 Linux 测试机部署见 [systemd + HTTPS 反代说明](deploy/README.md)。教师可在受信环境中预设 `COURSE_TOKEN`、`ET_NETWORK_NAME`、`ET_NETWORK_SECRET`，然后生成配置（不会覆盖已有文件）：

```sh
cargo run --locked --bin course-config -- https://allocator.example.com tcp://relay.example.com:11010 ./course.json
```

替换为测试域名。`COURSE_TOKEN` 必须对应分配服务；网络名和口令必须对应 EasyTier 中转节点。生成的文件含密钥，不要上传。

## Windows 试用包（教师准备）

1. 在 Windows x64 安装 Rust MSVC 工具链、Visual Studio C++ Build Tools，运行 `cargo build --locked --release --bin join`。
2. 准备教师管理的受信目录（正式安装时普通用户不应能替换其中的 EXE/DLL）。使用 `dist/windows-x64-test.zip` 中的 `join.exe`、课程版 EasyTier v2.7.1 core/CLI 和原版 `wintun.dll`；不要混用官方全功能 EXE 或另加 `Packet.dll`。来源、改动和构建步骤见 `deploy/windows/WINDOWS-BUILD.md`（压缩包内同名文件）。
3. 托管课程用学生审批后下载的个人 `course.json`，不填网络参数；仅旧版分配试验才由教师按 `course.example.json` 配置。不要提交、上传或记录个人配置。
4. 学生双击 `join.exe`，按 Windows 的 UAC 对话框授权。只有已获管理员权限的进程才会申请地址。取消 UAC 时，普通启动器会提示未入网、可重新双击，不自动再弹授权。若系统在启动器运行前已拦截程序，请联系教师，不要关闭系统保护。控制台自动申请 IP，并核对教师 `10.144.77.1` 的 EasyTier 路由、课程网卡和租用源 IP，再探测该网卡到教师的通信；教师须允许测试网 ICMP。若持续约 15 秒未能核实教师链路，窗口会区分本机状态不可读、未发现节点、无唯一教师路由和课程网卡探测未通过，并继续检测，不会自动重领地址。输入 `L` 查看设备、`R` 重连、`Q` 退出，均需回车。Windows Job Object 在关闭窗口时回收本程序的子进程。

`dist/windows-x64-test.zip` 为未签名教师测试包；没有生产口令。教师须先部署隔离服务；托管模式只需把审批后下载的个人 `course.json` 放到 `join.exe` 同目录再双击；不需要 SSH，也不手填网络参数。EXE 已交叉编译并检查 UAC manifest，包内 `PE-IMPORTS.txt` 记录普通与延迟导入；Windows 双击、驱动、杀进程及真实网络验收仍需在 Windows 上完成。

### 审批联动凭证（隔离试用）

Linux x86_64 后台交付物：`dist/linux-x64-test.tar.gz`（校验值在同名 `.sha256` 文件）。包含静态 `classroom`、两个 systemd unit、回环初始配置生成器和反代模板；不含个人配置。见 [隔离 Linux 安装步骤](deploy/LINUX-X64.md)。

在**独立课程网**启动唯一的 EasyTier 管理节点，启用 `--secure-mode --private-mode --instance-name "$ET_NETWORK_NAME" --credential-file <持久化文件>`，RPC 仅监听可信单用户服务器的回环地址。勿指向既有共享密码网；切勿对不受信本地用户或公网开放管理 RPC。课堂数据库与签发库应一起保护、备份；不要将旧数据库指向另一签发器。已有数据库还绑定了 `COURSE_NAME`；切换课程须用独立数据库和签发器。

启动 `classroom` 前设置以下环境：

| 变量 | 含义 |
|---|---|
| `COURSE_ISSUER_INSTANCE_ID` | 与签发器 `--config-file` 中的 `instance_id` 一致的持久 UUIDv4；不要复制给其他实例 |
| `COURSE_ADMIN_RPC`、`COURSE_EASYTIER_CLI` | 专用管理节点的 `127.0.0.1:端口` 和可信 CLI 绝对路径；未设置 RPC 时维持原名单模式 |
| `ET_NETWORK_NAME`、`COURSE_PEER` | 独立课程网名和学生能连接的 EasyTier 入口 |
| `COURSE_CLASSROOM_URL`、`COURSE_WEB_HOST` | 学生能访问的课堂 HTTPS 基地址与对应外部 Host；托管模式不使用共享 `COURSE_TOKEN` |

教师设备按[部署说明第 4 节](deploy/LINUX-X64.md)签发个人 `teacher.toml`，文件已包含 `.1` 和 `teacher-resource.toml` 的白名单，不需手工复制网络口令。换机前撤销原设备凭证；这不注销教师网页登录密钥。教师模板保护 `.1`。托管学生启动器另加载随包 `student-ingress.toml`：只有 `.1` 且持签发器授予的 `course-teacher` 角色才能请求学生 TCP 21118。旧无角色教师凭证应先撤销再签发；学生仍须逐次点击同意。两份规则都不是物理接口防火墙。

独立测试主机只运行一个地址权威：由 `classroom` 使用 `COURSE_WEB_DB` 保存名单、绑定和租约，**不要同时运行旧 allocator**。要沿用运维快照端口，设置 `COURSE_WEB_LISTEN=127.0.0.1:18119`，在独立主机使用 [托管反代示例](deploy/Caddyfile.managed.example)，不转发 `/internal/`。旧试用班升级前先在旧版撤销所有已签发凭证、停服并备份；若旧共享 token 或口令曾分发，改用全新隔离网及签发器，确认没有遗留设备占用池内地址。

**HTTPS 信任：** 优先使用有效的公开 CA 证书，启动器默认使用内置公共根。隔离机房若使用私有 CA，由教师核对指纹后把**根证书公钥文件** `course-ca.pem` 放入受保护的启动器目录（不是从申请页下载，不含私钥）。此时 `join` 只信该根、仍校验服务器域名，不会修改系统信任。浏览器仍须独立信任课堂站点；不可点击跳过证书警告。

教师先核实学生身份，再审批。学生凭保密回执查询结果，点击下载个人 `course.json`，放在 `join.exe` 旁。文件只含课堂地址与个人激活令牌，不含组网凭证。首次启动用本地设备 UUID 和独立随机密钥绑定租约；随后才签发 EasyTier 凭证。重复激活复用租约和签发 ID，文件单独复制到另一台机器不能再次激活。首次激活是先到先绑定，密钥在用户目录而非硬件；取得完整本地状态或运行时组网凭证仍可能冒用。换机、丢失设备密钥请联系教师，不能自行解绑。撤课时教师点对应学生的「撤销凭证」：先阻止继续领取，再让 EasyTier 撤销实际凭证；RPC 失败显示「已禁止激活，等待签发器确认」，应恢复同一签发器后重试。「凭证已撤销（签发端）」不是所有资源已断开的证明：直连也有撤销传播窗口。教师须断开 RustDesk 会话，并在受保护资源端验证旧连接和重连均无法访问；若签发器与资源节点失联，不得宣布撤权验收通过。学生配置、回执勿转发。管理员密钥和网络总密码不能进入学生包。

复验：`cargo build --locked --bins --target-dir target`，再运行 `python3 scripts/check-managed.py target/debug/classroom --browser`（PATH 需有 EasyTier 2.7.1）。测试只创建临时节点和数据库，不连接现网。另在 PATH 提供 Caddy 2、OpenSSL 3，运行 `python3 scripts/check-https.py target/debug/classroom`：验证真实 HTTPS 反代、私有根/域名校验与原生 `join` 到隔离课程资源的数据通路。

### 独立凭证的手动试用方式

管理员使用支持 secure mode 的课程节点，为每台设备单独签发有限 TTL、`--reusable false` 的 EasyTier credential。为获准设备生成配置时，向 `course-config` 提供 `ET_CREDENTIAL` **而不是** `ET_NETWORK_SECRET`。两者同时存在会报错；`join` 使用 `--secure-mode`，不会继承管理员的网络口令。每份含凭证的 `course.json` 只交对应学生，不要打进通用下载包；保存 credential ID 以便管理员撤销。凭证是可复制的持有者凭证，并非硬件绑定。此模式不兼容未启用 secure mode 的旧教学网，勿直接改现网。

运行 `python3 scripts/check-credentials.py` 可用 PATH 中的 EasyTier CLI/core 在临时网络复测：访问课程 HTTP 资源 → 保持 TCP 会话 → 撤销一名学生 → 旧会话和旧凭证均失效 → 另一名学生及新签发凭证仍可访问。脚本仅用回环监听和 `--no-tun`，不修改系统路由。此项不替代 Windows 真机、多跳网络或审批 UI 验收。

对外部署前用受信任证书的 HTTPS 反代连接回环服务。旧独立分配器的地址 API 仍用共享 token，不能替代托管激活；旧口令模式不能单独撤销学生。不要向正式班级发放试用包。

## 后续验收（[逐项检查清单](ACCEPTANCE.md) · [Windows 双机操作步骤](scripts/WINDOWS-TEST.md)）

1. Windows 真机：权限、驱动、双击、断网重试、关闭窗口不残留进程、已连通状态、双机互 ping。
2. Windows Portable + Mac 教师端：RustDesk 经虚拟 IP 远程协助，拒绝与断开生效。
3. 学生申请、教师批量审批、设备凭证与撤权、举手队列。完整需求见 [PLAN.md](PLAN.md)。
