# macOS 学生机：隔离试验安装包

`macos-arm64-student-test.pkg`（Apple Silicon）和 `macos-x86_64-student-test.pkg`（Intel）是组网启动器，不是 `course-cli`。按测试 Mac 的芯片选包，不把 Intel 包用于 Apple Silicon。仅供一人一机的受管测试 Mac；不支持共用账户或无人值守提权。本机回环 RPC 不是用户身份验证；不要在有不受信本地用户或进程的机器上测试。包内无口令、个人激活文件、根证书、RustDesk、开机服务或安装脚本。Installer 包未作 Developer ID 签名或公证；若 Gatekeeper 或组织策略阻止，停止并联系管理员，不要移除隔离属性或关闭系统保护。正式分发另需签名、公证和真机验收。

## 教师准备（非学生操作）

1. 在独立测试 Mac 上核对可信渠道取得的同名 `.pkg.sha256`（例如 `shasum -a 256 -c macos-arm64-student-test.pkg.sha256`）。确认下面的课程目录和 `/var/root/.course-assistant-home` 未被其他部署使用。由管理员按本机正常策略使用 Installer 安装；不在个人网运行。
2. 固定目录为 `/Library/PrivilegedHelperTools/course-assistant-student`。管理员使用该生获批后下载的 `activation.course`，核对第二行是本课堂 HTTPS 地址；第三行是个人令牌。旧安装器需更新，不能把旧 JSON 改名冒充激活文件。从管理员控制的私密暂存目录复制，不把令牌写入命令、聊天或共享安装包：

   ```sh
   dir='/Library/PrivilegedHelperTools/course-assistant-student'
   sudo install -o root -g wheel -m 0600 /private/admin-staging/activation.course "$dir/activation.course"
   ```

   使用机房私有 CA 时由教师另行核对指纹并把 `course-ca.pem` 以相同所有者和模式放在该目录。不得使用申请页面提供的根或给学生写入程序目录的权限。旧的共享口令配置不予接受。
3. 在 Finder 前往固定目录，将 **Join Course.command** 添加为访达替身交给学生（不要复制脚本本身）。目录、上级目录和组件须由 root 控制，不能被组或其他人写入；启动入口保守拒绝含显式允许 ACL 的路径。如果权限与组织策略不相容，停止测试，不要放宽已有安全策略。

## 学生操作与证据边界

双击教师提供的替身，在系统终端按本机管理员策略授权；可按 Ctrl+C 取消。普通非管理员账号不能自行 `sudo`，由现场管理员协助，不改 sudoers。无需输入 IP、网名或服务器参数。`L`、`R`、`Q` 后按回车查看、重试或退出。启动器使用独立课程状态，同一机器更换学生前须先由管理员完成撤权和独立验证；不要复制状态目录。

## 维护者构建

选择 `aarch64-apple-darwin` 或 `x86_64-apple-darwin` 目标，安装对应 Rust 标准库后执行 `cargo build --locked --release --target <target> --bin join`。打包前验证 `join` 的 Mach-O 签名结构；若只是隔离测试构建，可用 `codesign --sign - /path/to/join` 为自己的构建产物生成临时签名。此操作不认证发布者，不签外来文件，也不放宽 Gatekeeper。

- [官方 arm64 EasyTier v2.7.1 ZIP](https://github.com/EasyTier/EasyTier/releases/download/v2.7.1/easytier-macos-aarch64-v2.7.1.zip)：SHA-256 `3a1f660237de475cba4a9644b95e04469c4f78c617c9a68e9cd7f41d9706f94d`。
- [官方 Intel EasyTier v2.7.1 ZIP](https://github.com/EasyTier/EasyTier/releases/download/v2.7.1/easytier-macos-x86_64-v2.7.1.zip)：SHA-256 `26693f4aa684b4420c04dccfe282120df670dcb1100ead4ad82fe09c1a93ce15`。上游 Intel 二进制无代码签名，核对固定摘要后原样打包。

从助手仓库运行 `python3 scripts/package-macos.py /absolute/path/to/join /absolute/path/to/easytier/release`。打包器拒绝混架构，核对上游摘要、系统动态库与适用的签名结构；回读架构声明、载荷、BOM 权限和位置，不安装。仅在同架构测试 Mac 运行 `sh scripts/check-macos-package.sh /path/to/student.pkg /absolute/path/to/classroom`（需要 Caddy、OpenSSL、同目录 `course-cli`）；它只使用临时目录、本机 HTTPS 和无 TUN 网络。Apple Silicon 已做该运行检查；Intel 只做了交叉构建及静态回读。

现场仍须验证系统授权取消/允许、TUN 地址和路由、双向通信、退出清理。启动器在源绑定 ping 前后均核对教师路由及租约唯一归属；单测通过不代表实际网卡已验证。另须验证 RustDesk 的拒绝/同意/断开/重连。网页或包预检都不代表以上通过。先完成 Windows 路径再开展 macOS 现场试验。
