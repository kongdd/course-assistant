# Windows 双击验收（教师在场）

两台 Windows 客户端分别使用教师准备的受信测试包和各自设备状态；教师保持原有中转服务运行，不要关闭旧中转。教师端允许测试网 ICMP，教师地址为 `10.144.77.1`。不要分享配置文件、口令或截图中的敏感信息。

## 验收入口：不用 SSH

学生机无需安装 SSH、Python 或手填任何网络参数。验收时也不要经 SSH 转发课堂或 EasyTier 端口。教师先从学生机网络用自带 PowerShell 检查部署文档中的 **TCP** 入口（替换示例域名、端口）：

```powershell
Test-NetConnection -ComputerName 'mesh.example.org' -Port 18122 -InformationLevel Quiet
```

这只检查 TCP 端口能否连通，不证明 EasyTier 认证、虚拟网卡或教师资源可用。返回 `False` 时由教师核对入口及防火墙，不让学生开启 SSH、修改配置或关闭保护。教师选用 UDP 入口时，此命令不适用，应以实际 EasyTier 入网检验。

托管试验先在两台学生机浏览器分别打开独立课堂 HTTPS 地址，确认证书无警告、`/internal/leased-octets` 对外返回 404。各自申请，教师审批后各自下载激活文件。若用机房私有 CA，由教师预配 `course-ca.pem` 并核对指纹；浏览器无警告不代表 `join.exe` 一定信任，双击后须实际领到租约。激活文件 `activation.course` 可留在下载目录，不用改名或编辑，两机不得共用。课堂后台与客户端均须使用支持 `.course` 的新构建。不要让学生输入课堂服务地址、端口或虚拟 IP，也不要跳过证书验证。

## 本机检查与双击

在每台客户端打开 Windows PowerShell 5.1，进入本项目目录；将下面的路径替换为该机实际测试包的**完整路径**。脚本只读检查，不启动程序、不修改网络。若提示进程路径不可读，请在该机手动打开管理员 PowerShell 再检查；不要为此关闭其他程序。

```powershell
.\scripts\check-windows.ps1 -Mode before -BundlePath 'C:\trusted\course-bundle'
# 双击该包的 join.exe，按 Windows 提示授权，选择已下载的 .course 激活文件
# 将示例 .3 换为本次 join 窗口显示的实际租约（教师验收输入，非学生联网参数）
.\scripts\check-windows.ps1 -Mode during -ExpectedIp '10.144.77.3' -BundlePath 'C:\trusted\course-bundle'
# 退出或关闭窗口后
.\scripts\check-windows.ps1 -Mode after -BundlePath 'C:\trusted\course-bundle'
```

每次运行后用 `$LASTEXITCODE` 查看结果：非零表示发现失败或无法确认；零只表示该阶段可检查的项目正常，**不是完整验收通过**。脚本不读取个人配置；除文件存在性外，还排除旧包抓包组件，核对 Wintun 摘要和 Windows 签名状态。进程按可见的完整路径精确匹配；不同路径别名、不可见路径、检查间隙内离线启动或已关闭的进程均无法排除。其他目录的同名进程不算成功，也不会被操作。`during` 要求该租约只出现在 `CourseAssistant` 网卡，且地址状态为 Preferred；系统到教师的首选源地址和路由接口不一致时不发送 ping。收到回复后重新核对租约的唯一归属、Preferred 状态和接口编号，再复查路由；前后均匹配才记录观察结果。`before/after` 若该网卡仍配置课程段地址则非零退出，不会因为另一张网卡单独占用该段而误报残留。两次选路采样不等于源绑定探测，也不证明 P2P。

人工操作并记录结果（不要记录秘密）：

1. 首次用普通权限双击，在系统 UAC 选择“否”。须出现“已取消管理员授权，未启动课程网络”的提示；关闭后检查没有本包 core，教师核对未新增设备绑定、租约或凭证。再双击选择同意（已提升权限的终端不能用于验证拒绝路径）。取消一次文件选择，确认未入网，再按 `R`，从下载目录选择本人文件；另核对浏览器另存为 `activation (1).course` 也能选择。两台各自观察连接提示和各自 `10.144.77.3–254` 地址。互相执行 `ping 对方地址`，记录双向结果；失败时请教师排查，不要自行更改网络或防火墙。
2. 在 join 窗口输入 `L` 回车查看设备，`R` 回车重连；观察重连后地址及双向 ping。再输入 `Q` 回车退出，运行 `after`。
3. A7 使用另一个**隔离测试网**（不同网段、独立配置，不用个人网）保持一条可重复请求的测试资源。在课程连接前、连接中、退出后分别确认该资源可读。分别重新双击启动，用 Ctrl+C、关闭窗口退出，每次都运行 `after`，从教师端确认本包课程地址已不可达，其他网资源仍可读。最后再次双击应无需重新选择文件，并取回原租约。单看瞬时进程列表不能证明子进程已回收、其他网未受影响。

A4a：按 `ACCEPTANCE.md` 在隔离机由管理员准备路由冲突条件。普通 ping 即使能经另一接口成功，启动器也不应报「已连接」；此时上述 `during` 检查须非零退出。恢复后再核对租约、选路和双向探测。另在隔离机验证系统上另一网卡也配置同一租约时，启动器不报已连接。设备列表若出现本机租约被另一节点占用，启动器须提示冲突而不是已连接；记录脱敏的两行设备信息，不自行改 IP。不在个人网更改路由。

A4b：学生取得租约后退出，教师在独立课堂服务器运行 `/usr/local/lib/course-assistant/easytier-ip --managed-local`，核对离线学生仍列为已租用。租约快照停服注入仅限一次性测试机，不要停正式服务。

## C2：撤权后验证资源访问

教师先在已验证的课程网 `.1` 运行 Linux 包的 `python3 scripts/check-withdrawal-path.py serve`，只向课网提供隔离回显，不开放公网端口。学生机只需现有 PowerShell；待审和已拒学生先用 `-Mode read`（不传 `-Source`），预期 `no_reply`。两名获批学生均按自己的实际租约验证 `reply`：

```powershell
.\scripts\check-windows-withdrawal.ps1 -Mode read -Source 10.144.77.3
.\scripts\check-windows-withdrawal.ps1 -Mode observe -Source 10.144.77.3  # 仅被撤权者 A
```

等 A 的原连接和新连接均有回复后，教师才撤 A。签发端确认后，A 按回车；`existing` 和 `fresh` 都为 `no_reply` 且退出码为 0 才计入证据。原连接不会自动重连；错回复、源地址绑定失败或基线不足不是阻断证据。B 须仍能读，A 用保存的旧凭证重连仍不能读，不能用关闭窗口代替撤权。`-LoopbackPort` 仅供脚本自测，禁止用于现场证据。

未授权、断网启动、驱动安装、路径别名、虚拟路由、P2P 和所有手工操作结果须由教师另行确认；本脚本不执行这些测试，也不自动操作授权或远程桌面。
