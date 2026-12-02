# Linux x86_64 托管课堂试用包

仅供**独立测试主机**：Linux x86_64、systemd、OpenSSL、curl、unzip；对外 HTTPS 另需 Caddy。不要安装在个人组网中转机或已有同名服务的机器上。不需要 Rust。此包不含教师密钥、EasyTier 总密码或学生配置。

### 1. 安装前核对

从可信渠道取得 `linux-x64-test.tar.gz`、发行方提供的归档 SHA-256。核对归档后解压，进入 `linux-x64/`，执行 `sha256sum -c SHA256SUMS`。包内清单仅用于完整性检查，不是数字签名。

另外取得 [EasyTier v2.7.1 官方 Linux x86_64 发布包](https://github.com/EasyTier/EasyTier/releases/tag/v2.7.1)，放在独立临时目录；用官方发布摘要核对后提取两件程序：

```sh
echo '8dc4f8576c7a4978c1f000630014b75ec88d172f6cb10935e72092ddd5ec7a9a  easytier-linux-x86_64-v2.7.1.zip' | sha256sum -c -
unzip -q easytier-linux-x86_64-v2.7.1.zip '*/easytier-core' '*/easytier-cli'
```

下面的命令在解压后的 `linux-x64/` 内执行，修改 `ET` 指向上述两件二进制所在的绝对路径。操作前确认 `/etc/course-assistant`、两个 unit、两个状态目录和安装目录均为本次新建，不覆盖其他部署。

```sh
ET=/absolute/path/to/easytier-linux-x86_64
sudo install -d -m 0755 /usr/local/lib/course-assistant
sudo install -m 0755 classroom easytier-ip "$ET/easytier-core" "$ET/easytier-cli" /usr/local/lib/course-assistant/
sudo install -m 0644 course-issuer.service course-classroom.service /etc/systemd/system/
sudo sh init-managed-env.sh /etc/course-assistant
sudo systemd-analyze verify /etc/systemd/system/course-issuer.service /etc/systemd/system/course-classroom.service
sudo systemctl daemon-reload
sudo systemctl start course-issuer course-classroom
```

初始化需 OpenSSL 和 Python 3，拒绝覆盖目录。三个 root 专用 `0600` 文件分离签发密码、教师密钥并保存配套实例 ID；`issuer-instance.toml` 只含随机 UUID，课堂配置仅用于回环管理选择，不发给学生。初次试验只启动，不设为开机自启。独立目标机预检通过且已决定保留试用服务后，管理员可执行 `sudo systemctl enable course-issuer course-classroom`，另行确认 HTTPS 反代也会自启；重启后重新检查监听、旧租约和撤权状态。`course-issuer` 使用 `.2`，不创建 TUN；教师 `.1` 单独配置已授权教师设备。两个服务用不同的 systemd 动态用户和持久化 `StateDirectory`。本机管理端口没有面向多租户用户的登录隔离，**不可与不受信本地用户共用主机**。

包内还有独立验收脚本。在源码构建机以外也可运行：在空闲的 Linux 测试机解压后，普通用户执行 `PATH="$ET:$PATH" python3 scripts/check-managed.py ./classroom`（需 Python 3）。脚本使用临时数据库、临时凭证及随机回环端口，不使用 systemd 服务、实际班级或系统 TUN。

### 2. 本机预检（不开放端口）

```sh
systemctl is-active course-issuer course-classroom
curl --noproxy '*' -fsS http://127.0.0.1:18119/api/course
curl --noproxy '*' -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:18119/api/requests
/usr/local/lib/course-assistant/easytier-cli -p 127.0.0.1:18121 -o json credential peers
ss -lnt
/usr/local/lib/course-assistant/easytier-ip --managed-local
```

最后一条供运维只读查询：从托管后台的回环维护快照同时取得租约和已绑定实例 UUID，再按该 UUID 查询签发节点（`course-issuer`、`.2`），不需要教师令牌。签发器不匹配时不建议地址；无法读取维护快照时，只显示未核实的本机诊断。只在独立课堂 Linux 主机运行，需要 `/usr/bin/curl`、`/usr/bin/timeout`。从教师机可用 `ssh <测试机别名> /usr/local/lib/course-assistant/easytier-ip --managed-local`；此仓库的工具只接受 `--managed-local`，不连接个人网络。快照不可用则不推荐任何地址，候选也不代表已预留。

课程须为 `pilot`、`managed:true`，无凭证请求名单应为 `401`。明确核对后台 HTTP `18119`、管理 RPC `18121`、试用中转 `18122` 均只绑定回环。不要把签发器配置、教师密钥、原始授权响应粘贴进验收记录。

**升级既有课堂：** 停止试用并成套备份数据库、签发状态及环境文件。保持原网名、密码和签发文件不变。若以前未配置实例 UUID，由管理员在停服时生成一个随机 UUIDv4（`python3 -c 'from uuid import uuid4; print(uuid4())'`），新建 root 专用 `0600` 的 `/etc/course-assistant/issuer-instance.toml`，唯一一行 `instance_id = "该UUID"`；在 `classroom.env` 添加唯一一行 `COURSE_ISSUER_INSTANCE_ID=该UUID`。已有此文件和绑定时不得重新生成。替换程序和 `course-issuer.service`、`systemctl daemon-reload`，先启动签发器再启动课堂。首次绑定必须能按网名和 UUID 分别访问同一专用 RPC 上的签发器；以后后台只向该 UUID 发命令。课堂在监听前把 `COURSE_NAME` 与网名、实例 UUID 一起绑定到数据库。升级时保留原课名；同名旧库会就地绑定，不改申请、凭证或租约；错课名、已混入多门课、换网名、换 UUID 或退回非托管模式均拒绝。另开课程须使用独立数据库和签发器，不删绑定表。保持数据库、签发库和配置成套备份；UUID 不认证持有完整副本的克隆，也不能识别同一 UUID 搭配错误的签发库。不要靠删除绑定表解决配置不匹配。

### 3. 准备 Windows / Mac 跨机试验

1. 使用自己的测试域名及受信证书；检查测试机系统时间。在 `classroom.env` 修改 `COURSE_WEB_HOST`、`COURSE_CLASSROOM_URL=https://...`、`COURSE_PEER=tcp://测试入口:18122`；在 `issuer.env` 仅修改 `COURSE_RELAY_LISTEN` 为受控测试网卡地址。不要更换持久化网名、签发密码或数据库。
2. 将 `Caddyfile.managed.example` 合并到**测试机** Caddy 配置并替换示例域名；验证后由管理员重载。防火墙仅允许试验终端访问 HTTPS 与必要的 EasyTier 入口。绝不公开 `18119`、`18121`、`/internal/` 或 RustDesk 的 21118 端口。
3. 重启两个课程服务。任选一台获准的外部测试机，用 Python 运行包内 `python3 scripts/check-classroom-origin.py https://classroom.example.com --course pilot`，将 URL、课名换为本次测试配置。私有 CA 由管理员另行核对指纹，可传 `--ca /path/to/course-ca.pem`。工具只访问指定 HTTPS，使用 Python 的根信任（或指定 CA），不跟随跳转、不使用代理、不读取凭证；输出 JSON，成功退出 0，检查失败 1，输入错误 2。它核对匿名名单和队列返回 401、两条内部租约路由与旧接口返回 404（旧接口仅发空 JSON），不提交申请，不验证入口防火墙或 VPN。仍须从学生机访问 `/`、教师机访问 `/teacher`，在浏览器中确认无证书警告；随后做 `ACCEPTANCE.md` 的 Windows A1–A7、RustDesk B1–B3、C1–C3。
4. 教师与签发器密钥只由管理员安全分发给相应角色。为教师单独发放限期设备凭证，**不要**把 issuer.env 发给教师设备或学生。

### 4. 限制教师节点的入站课程资源

**签发（在独立课堂服务器）：** 以可信运维账号在解压目录执行以下命令（Python 3.11+）；把示例入口换为教师可达的测试域名。请管理员从受保护的 `issuer-instance.toml` 单独提供 `instance_id`，将在下面用作 `ISSUER_ID`，不传环境文件或密钥。工具只调用这个 UUID 对应的 `.2` 回环 RPC，核对节点身份和安全模式，签发默认两小时、不可同时复用的教师设备凭证。生成的 `0600` 文件自带教师 `.1`、入口与资源白名单，不包含教师网页登录密钥或共享网密。目标目录须为操作者所有且不对其他用户开放；不会覆盖旧文件。重复签发到新文件会复用尚有效的同一授权，不适合多人共享。

```sh
mkdir -m 700 "$HOME/course-teacher-delivery"
python3 teacher-profile.py --instance-id "${ISSUER_ID:?请设置签发器 UUID}" issue tcp://class-test.example.org:18122 "$HOME/course-teacher-delivery/teacher.toml"
```

经私密渠道**只交给指定教师设备**，将文件保存在受保护的课程目录；不要上传到网页、学生包或聊天群。网页审批登录仍用独立教师密钥。教师在课程目录启动可信 EasyTier core；预设 `ET_CORE` 为可信绝对路径，`TEACHER_STATE` 为教师私密状态目录。以下为 macOS/Linux 示例，TUN 权限由管理员按系统策略准备；不继承个人 EasyTier 配置：

```sh
(
  set -eu
  : "${ET_CORE:?}" "${TEACHER_STATE:?}"
  exec env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin HOME="$HOME" "$ET_CORE" \
    -c "$PWD/teacher.toml" --state-dir "$TEACHER_STATE" --rpc-portal 127.0.0.1:18131
)
```

**学生激活持续返回 503：** 核对课堂与签发器的配套备份、系统时间及签发器可用性。后台会核实同 ID 的实际记录：只接受不可同时复用、无组、无中转或子网代理权限、剩余有效期不超过两小时的学生授权。不要给学生增加教师组或删除租约来解决报错；怀疑旧凭证已外发时，按撤权流程处置并在资源端验证失效。

**撤销或换机：** 先结束实际远程会话，在同一签发主机运行 `python3 teacher-profile.py --instance-id "${ISSUER_ID:?}" revoke`。仅在该签发器列表确认不再有旧授权后才报告成功；这不证明资源已断开，须验证旧文件不能重新加入；再按需签发新文件。若签发时连接中断或落盘失败，可在同一签发器重试或撤销，不要换网或手工删除学生租约。工具管理的是这一课程的单个教师设备授权，不处理旧版手工签发的其他凭证。

模板默认拒绝未列出的入站流量与子网转发；只对发往 `.1` 的课程网 IPv4 放行 ICMP 和 TCP 18080。TCP 18080 是试验用课程资源端口，不是课堂后台、RPC 或 RustDesk 端口；不需要该资源就移除对应规则。不要叠加 `--tcp-whitelist`、`--udp-whitelist`、其他配置或 GUI 自动规则，它们可能额外放行端口。模板不启动资源服务，也不拦截物理网卡上的访问；真实服务仍需限定监听和主机防火墙。不要在公网开放 18080。此处不按源 IP 认定学生身份：入网身份仍由凭证校验。

普通用户可在隔离机用 `PATH="$ET:$PATH" python3 scripts/check-resource.py` 复验。脚本需要空闲回环 TCP 18080、EasyTier 2.7.1 和 Python 3；比较同一学生启用规则前后的访问，同时检查教师端丢包计数和反向连接。学生间直连不经过教师节点。新版托管启动器在学生接收端校验并加载包内 `student-ingress.toml`：允许课网 ICMP；新入站 TCP 仅准 `.1` 且具有签发器授予的 `course-teacher` 组访问 21118。升级时先撤销旧教师凭证再签发，不向普通学生授予该组。用 `python3 scripts/check-teacher-profile.py` 验证（需空闲回环 18080、21118）。这不是全面的学生隔离；不限制物理接口、对方自行更换的客户端或课外网络。RustDesk 仍须开启每次点击同意、另设主机防火墙。

#### C2 现场资源取证（仅隔离测试）

在已通过 A4 的独立教师 `.1` 运行 `python3 scripts/check-withdrawal-path.py serve`，只在 `10.144.77.1:18080` 提供试验回显，不提供文件。确认没有公网上的 18080 转发；若不能绑定 `.1`，停止，不监听其他地址。工具来自 Linux 包 `scripts/`，也可复制到有 Python 3 的验收机。Windows ZIP 自带 `scripts/check-windows-withdrawal.ps1`，学生机验收不需要 Python 或 SSH，按 `scripts/WINDOWS-TEST.md` 使用。

1. 待审、已拒绝学生分别 `python3 scripts/check-withdrawal-path.py read`，预期 `no_reply`；异常 HTTP 响应不是权限验证通过。已批学生 A/B 先分别加 `--source` 指定自己的实际租约，确认 `reply`。
2. A 运行 `python3 scripts/check-withdrawal-path.py observe --source 10.144.77.3`（换成实际租约）。工具确认原连接与新请求均可读后，教师才撤销 A。签发端确认后，A 在原终端按回车；`existing` 和 `fresh` 都应为 `no_reply`。探针不重连原套接字。记录签发时刻和结果；`elapsed_ms` 从按回车开始，不是签发传播延迟。
3. 保持教师资源和 B 在线，B 再用 `read --source` 必须仍能读。另在隔离机验证持旧凭证重连仍不可读。A 无响应若也可能是资源停机、地址错误或测试网络故障，不能判定撤权通过。完成后用 Ctrl+C 关闭试验资源。工具不读取或撤销凭证，不验证 RustDesk 会话状态。

### 5. 管理员显式释放一条已撤销租约（可选）

离线、撤权或重启都不会自动回收地址。仅适用于原样安装的单课堂部署与成套数据库，在维护窗口按**申请编号**操作，不是按学号或地址批量清理。先断开会话，在独立资源端实测旧连接和持旧配置重连均失败；确认所有设备退出、无失联分区和手工占用，清除保存的旧协助地址。不能确认就保留租约。停止课堂后台，妥善备份成套状态，保留签发器运行；维护期间不要重启课堂或调整签发器。

```sh
sudo systemctl stop course-classroom
sudo python3 release-lease.py 17                 # 只核对；示例申请编号
# 仅在核对返回的地址且完成上述独立验证后，显式传入该地址：
sudo python3 release-lease.py 17 --release 10.144.77.3 --verified-disconnected
sudo systemctl start course-classroom
```

工具先核对配置与 SQLite 绑定的课名、网名和实例 UUID；任一不符、混课或未通过新版课堂绑定均不查询签发器。`classroom.env` 使用部署生成的不加引号、无续行的单行 `键=值` 格式，显式保留 `COURSE_NAME`。工具只查匹配实例，并核对其实际 UUID、原设备绑定、已完成撤权、旧授权不存在且仅见本节点，再在同一事务记录申请编号、地址与 UTC 时间并删除**一条**租约。不删除原设备绑定或撤权记录，不覆盖新占用者。无外部 HTTP 入口。签发器只见本机不是全网失效证明，`--verified-disconnected` 是管理员的现场确认，不是自动探测。释放后由下一次正常激活重新分配；教师须从当前求助队列重新核实身份，不能用旧地址认人。

停试：先断开 RustDesk、撤销试用凭证并验证旧连接失效，撤回测试机入口，然后 `sudo systemctl stop course-classroom course-issuer`。保留 `/var/lib/course-classroom/`、`/var/lib/course-issuer/` 和 `/etc/course-assistant/`，停服后成套安全备份；不能只还原旧名单或签发库。
