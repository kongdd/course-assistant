# Apple Silicon 学生机：隔离试验安装包

`macos-arm64-student-test.pkg` 是组网启动器，不是 `course-cli`。仅供一人一机的受管测试 Mac；不支持 Intel、共用账户或无人值守提权。本机回环 RPC 不是用户身份验证；不要在有不受信本地用户或进程的机器上测试。包内无口令、个人激活文件、根证书、RustDesk、开机服务或安装脚本。Installer 包未作 Developer ID 签名或公证；若 Gatekeeper 或组织策略阻止，停止并联系管理员，不要移除隔离属性或关闭系统保护。正式分发另需签名、公证和真机验收。

## 教师准备（非学生操作）

1. 在独立测试 Mac 上核对可信渠道取得的 `.pkg.sha256`（`shasum -a 256 -c macos-arm64-student-test.pkg.sha256`）。确认下面的课程目录和 `/var/root/.course-assistant-home` 未被其他部署使用。由管理员按本机正常策略使用 Installer 安装；不在个人网运行。
2. 固定目录为 `/Library/PrivilegedHelperTools/course-assistant-student`。管理员核对该生获批后下载的 `course.json` 只含本课堂正确的 HTTPS `api` 和个人 `activation`。从管理员控制的私密暂存目录复制，不把令牌写入命令、聊天或共享安装包：

   ```sh
   dir='/Library/PrivilegedHelperTools/course-assistant-student'
   sudo install -o root -g wheel -m 0600 /private/admin-staging/course.json "$dir/course.json"
   ```

   使用机房私有 CA 时由教师另行核对指纹并把 `course-ca.pem` 以相同所有者和模式放在该目录。不得使用申请页面提供的根或给学生写入程序目录的权限。旧的共享口令配置不予接受。
3. 在 Finder 前往固定目录，将 **Join Course.command** 添加为访达替身交给学生（不要复制脚本本身）。目录、上级目录和组件须由 root 控制，不能被组或其他人写入；启动入口保守拒绝含显式允许 ACL 的路径。如果权限与组织策略不相容，停止测试，不要放宽已有安全策略。

## 学生操作与证据边界

双击教师提供的替身，在系统终端按本机管理员策略授权；可按 Ctrl+C 取消。普通非管理员账号不能自行 `sudo`，由现场管理员协助，不改 sudoers。无需输入 IP、网名或服务器参数。`L`、`R`、`Q` 后按回车查看、重试或退出。启动器使用独立课程状态，同一机器更换学生前须先由管理员完成撤权和独立验证；不要复制状态目录。

维护者构建：在 arm64 Mac 编译 `cargo build --locked --release --bin join`。EasyTier 使用[官方 macOS arm64 v2.7.1 ZIP](https://github.com/EasyTier/EasyTier/releases/download/v2.7.1/easytier-macos-aarch64-v2.7.1.zip)，SHA-256 `3a1f660237de475cba4a9644b95e04469c4f78c617c9a68e9cd7f41d9706f94d`；解压后打包器逐一核对 core 和 CLI 摘要。从助手仓库运行 `python3 scripts/package-macos.py /absolute/path/to/join /absolute/path/to/easytier/release`。打包器仅接受 arm64、校验 Mach-O 签名结构和系统动态库依赖，回读所有载荷、BOM 权限及位置；不安装。以上检查不认证助手发布者身份。进一步用 `sh scripts/check-macos-package.sh dist/macos-arm64-student-test.pkg /absolute/path/to/classroom` 验证包内组件；需要 Caddy、OpenSSL、同目录 `course-cli`。该检查只使用临时目录、本地 HTTPS 和无 TUN 网络。

现场仍须验证系统授权取消/允许、TUN 地址和路由、双向通信、退出清理，以及 RustDesk 的拒绝/同意/断开/重连。网页或包预检都不代表以上通过。先完成 Windows 路径再开展 macOS 现场试验。
