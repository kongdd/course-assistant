# Debian x86_64 整机验收（维护者）

在 `course-assistant/` 源码目录，准备已构建的 `dist/linux-x64-test.tar.gz`、QEMU x86_64、支持写 ISO9660 的 `bsdtar`、OpenSSL 3、Python 3.11+。以下三个输入来自官方发布，脚本会核对固定摘要；不要换成自己的系统盘。

- [Debian 12 genericcloud 20261130-2678 qcow2](https://cloud.debian.org/images/cloud/bookworm/20261130-2678/debian-12-genericcloud-amd64-20261130-2678.qcow2)
- [EasyTier 2.7.1 Linux x86_64 zip](https://github.com/EasyTier/EasyTier/releases/download/v2.7.1/easytier-linux-x86_64-v2.7.1.zip)
- [Caddy 2.11.9 Linux amd64 tar.gz](https://github.com/caddyserver/caddy/releases/download/v2.11.9/caddy_2.11.9_linux_amd64.tar.gz)

```sh
python3 scripts/check-systemd-vm.py /path/to/debian.qcow2 /path/to/easytier.zip /path/to/caddy.tar.gz
```

只复验当前发行包和 HTTPS 时，可在命令末尾加 `--first-boot`；不运行第二至第四次冷启动，不作为状态持久化证据。已用 `--first-boot` 复验 Linux 包 `bd6300331d37ea7361f31710688d9905ca6774c11c8f1be66627a0dd82635e24`（SHA-256，退出码 0）：Debian 客体以非 root 运行随包撤权探针，确认中转旧连接和新请求均失效；宿主从同包取出匿名 HTTPS 预检，跨虚拟机核对证书及状态码 `200/401/401/404/404`。随后验证首次审批、`.3` 激活和举手并正常关机。它仍只用宿主回环转发，没有验证独立域名、防火墙、系统 TUN 或实际桌面。

实例 UUID 绑定版 Linux 包 `7ceb25da5a60229a9d9c10ccc855e1676004154490bc6531099faab9868cb41a`（SHA-256）通过完整四次冷启动（退出码 0）。每次均按同一持久 UUID 查询实际签发器；客体的同名错接回归、宿主 HTTPS 预检及显式租约释放均通过。

不需要 sudo。脚本只写入一次性磁盘副本；不挂载宿主目录，不安装系统根证书。仅将宿主随机回环端口转发到客体 HTTPS，QEMU 使用 `restrict=on`；没有 SSH 或管理 RPC 转发。可选 `QEMU` 指定可执行文件，`QEMU_FIRMWARE` 指定其固件目录。

首次安装时，客体使用包内 `course-cli` 与 `classroom`、官方 Linux EasyTier，非 root 执行 `check-managed.py`：两个学生同时求助，核对队列目标，验证旧票及跨学生取消被拒，撤权不清除另一张票。全程不打开 RustDesk。另以同地址、不同实例名的第二个签发器验证误接不会确认撤权；模拟签发端已撤销但凭证列表暂不可读，须重试核实。TCG 客体中一次读取两类在线快照分别耗时 1.57 秒和 1.81 秒，原 1 秒超时只能报告状态未知；现并行读取、各限 3.5 秒，两份均可核实才提供协助入口。签发器错接保护版已用官方 Linux 二进制复验四次冷启动，退出码 0：签发器记录数 `0 → 1 → 0 → 1`，离线地址和显式释放均按预期。首轮调试也出现过客体 RPC 测试超时；串口只导出异常类型、脚本行号和耗时等脱敏摘要。模拟旧架构迁移的新增断言另在同版本 macOS 隔离环境通过。

只读地址查询版已用 `--first-boot` 复验通过：仅在一次性客体内临时以同名 `.2` 替换签发器，`easytier-ip` 拒绝错误 UUID，恢复正确实例后输出候选；两条内部租约路由从宿主 HTTPS 均不可见。

**真实 Linux TUN：** 同一命令可改用 `--kernel-tun`（单独一轮开机）。一次性 Debian 客体在四个独立网络命名空间建立仅有 veth 的隔离网，不接外部网卡。测试取证看到师生选路实际经过内核 TUN、源地址为各自的课程 IP。在签发器所在命名空间运行发行包的 `classroom` 和 `course-cli`：待审、拒绝不能领取，批准后绑定 `.3`／`.4`，以所得凭证建立 TUN。教师通过课堂 API 撤权，签发确认仍明确不代表资源断开；独立探针随后确认原 TCP 和新请求均不能读 `.1:18080`，未撤权学生仍可读。原激活再次请求被拒；结束学生进程后 TUN 消失，以保存的旧凭证新启 core 也不能访问。此次复验退出码 0。此阶段控制面仅用命名空间回环 HTTP；宿主到客体的 HTTPS 是随后单独验证，均不等同于跨物理主机或 Windows/macOS 启动器验收。

## 物理双机（SSH 回环，无 TUN）

准备同版本原生 `easytier-core` / `easytier-cli`、OpenSSL、Python 3.11+，以及上文固定摘要的 Linux EasyTier 和 Caddy。远端须是明确授权的 Linux x86_64 非 root SSH 别名，允许 TCP 转发并能执行 `/tmp` 中的程序。

```sh
python3 scripts/check-ssh-mesh.py amd /path/to/easytier.zip /path/to/caddy.tar.gz
```

已在 Apple Silicon → `amd`（Ubuntu 26.04 x86_64）运行，退出码 0；测试使用 Linux 包 SHA-256 `6c3523f4cd7c1e6f5ab72db738d6a5168d417e804e606a342e8b9821a10ea7ce`。远端只使用一次性目录，新建私有网，由 Caddy、包内 `classroom`、独立签发器和带教师配置的资源节点提供服务。SSH 只转发两个回环端口（HTTPS 与网状网络入口），不转发管理 RPC。两个本机学生经远端审批、激活后均能读远端资源；撤权 ACK 之后，原 TCP 与新连接都无回复，旧激活被拒，保存凭证重启的学生连续观察 15 秒仍不能访问，未撤权学生始终可读。退出后确认远端临时目录已清理。

追加 `--partition` 分开两条学生组网通道（同一签发器）。已在相同双机和发行包上运行，退出码 0：只关闭 A 的 SSH 通道，B 仍能访问；课堂在 A 离线时确认撤权。恢复 A 的入口后，第三名新批准学生经该入口成功读取，证明通道确实恢复；A 的原连接、新连接和保存凭证重启均遭阻断，旧激活返回 403，两个对照均可读取。该故障注入只模拟一名学生的传输中断，不是校园网络断网测试。

两种模式均不验公网 DNS／TLS、防火墙、TUN 或真实桌面，也不要求学生在现场使用 SSH。

另在 `amd` 原生运行 Linux x86_64 的 `classroom`、`join`、`course-cli` 和上述固定版本的 EasyTier/Caddy，`python3 scripts/check-https.py /path/to/classroom` 退出码 0。此轮所有业务连接都在 `amd` 的回环地址，SSH 只用于启动和收集结果。已把相同回归接入 Linux CI 配置；尚无托管运行记录。

## 客体冷启动细节

客体还以非 root 身份用发行包的 `check-teacher-profile.py` 验证教师签发、访问白名单、撤权和换发。宿主在首次启动后审批、激活，在第二次开机后比较授权并撤销，第三次开机后验证旧授权仍被拒且新设备不能占用旧租约。第四次开机在停服窗口以随包命令显式释放 `.3`，确认 `.4` 不变、旧绑定仍被拒、下一新设备才能取 `.3`。课名核验已在 `amd` 的 Debian x86_64 KVM 客体复验：Linux 包 SHA-256 `03be5c98cc870bb24bf2656c6adb9c7c3e8a9e9be1c4b37f12d120266101227d` 四次冷启动均通过（退出码 0）。第四次在课堂已停止时改错 `COURSE_NAME`，随包工具拒绝释放；恢复原配置后预检与精确释放均成功。这次确认是测试输入，不是对现场资源断开的自动认证。成功时分别输出四个 `PASS boot` 和 API 检查结果。测试临时根、教师密钥、种子镜像和磁盘均不应保留或分享；若进程被强杀，只清理本次产生的 `/tmp/course-vm-*` 目录。第二次启动由一次性 fw_cfg 传入该测试学生自己的凭证；无 TUN 学生加入、退出后仍保留 `.3`。每次启动仅在此客体内短暂停止课堂服务，检查运维命令在租约缺失时拒绝推荐地址，再恢复服务。此检查覆盖虚拟机边界上的 HTTPS 和 systemd 自启，不覆盖校网、防火墙、Windows TUN 或 RustDesk。
