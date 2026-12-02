# 隔离试用部署

## 托管课堂（审批与撤权）

Linux x86_64 无需 Rust：使用 `dist/linux-x64-test.tar.gz`，按 [托管服务的安装、密钥初始化与回滚](LINUX-X64.md) 操作。包中的 `classroom` 不是下面旧版的 `allocator`。维护者可在 Linux x86_64 源码目录使用 Rust 的 `x86_64-unknown-linux-musl` 目标和 musl C 工具链，执行 `cargo build --locked --release --bin classroom --bin course-cli --bin easytier-ip --target x86_64-unknown-linux-musl --target-dir target`，再执行 `python3 scripts/package-linux.py target/x86_64-unknown-linux-musl/release/classroom` 重打包。

1. 仅用独立测试主机和独立 EasyTier 签发器。按 [托管模式配置](../README.md#审批联动凭证隔离试用) 设置教师密钥、签发器回环 RPC 与持久化数据库。`classroom` 监听 `127.0.0.1:18119`；不要同时启动下面的旧 `allocator`。
2. `COURSE_CLASSROOM_URL` 必须是学生实际可达的 HTTPS 基地址，`COURSE_WEB_HOST` 是相同主机名（非默认端口则带端口）。`COURSE_PEER` 是**独立测试网**的可达 EasyTier 入口，不是课堂网页地址。只开放 HTTPS 与必要的课程网入口，不开放后台 HTTP 或管理 RPC。
3. 使用 `Caddyfile.managed.example`，替换示例域名并验证配置。教师在外部学生机浏览器检查 `/` 和 `/teacher` 无证书警告；未登录 `GET /api/requests` 应为 401，`GET /internal/leased-octets` 与 `POST /v1/lease` 均应为 404。证书问题按 README 处理，不关闭验证。
4. 学生申请并获准后，用个人激活文件运行 `join`；按 [真机验收清单](../ACCEPTANCE.md) 记录实测，不把本机 HTTPS 脚本通过算作外网部署成功。

## 旧版地址分配器（仅一期独立试验）

仅在隔离的 Linux x86_64 测试机、测试网络和一次性设备上操作；不要连接现网或正式课程。需要 Rust/Cargo、OpenSSL、systemd、Caddy 和 curl。共享 token 可被客户端提取，接口可被耗尽；本模板没有审批、撤权或限流，不适合生产。

1. 在 `course-assistant/` 目录构建并在测试机安装二进制和服务（在其他主机构建时需匹配目标 Linux 的 ABI）：

   ```sh
   cargo test --locked
   cargo build --locked --release --bin allocator --target-dir target
   sudo install -o root -g root -m 0755 target/release/allocator /usr/local/bin/course-allocator
   sudo install -o root -g root -m 0644 deploy/course-allocator.service /etc/systemd/system/course-allocator.service
   ```

2. 由 root 在测试机生成独立随机 token，直接写入 root 专用环境文件，不显示、不放入源码；勿启用 shell 跟踪或记录秘密。仅首次初始化；已有配置时命令拒绝覆盖：

   ```sh
   sudo install -d -o root -g root -m 0700 /etc/course-allocator
   sudo sh -ec 'umask 077; set -C; token=$(openssl rand -hex 32); printf "COURSE_TOKEN=%s\n" "$token" > /etc/course-allocator/allocator.env'
   sudo systemctl daemon-reload
   sudo systemctl enable --now course-allocator.service
   sudo systemctl status course-allocator.service
   ```

   环境文件应由 root 所有且模式为 0600；妥善通过安全渠道配置测试客户端，不要提交或打印 token。服务仅监听 `127.0.0.1:18119`，数据库保存在 `/var/lib/course-allocator/leases.sqlite3`，不是临时目录。限制测试机、防火墙及管理访问；systemd 环境变量不应视为对特权进程保密。

3. 将 `Caddyfile.example` 合并到测试机的 Caddy 配置，将保留示例域名换成自己控制、解析到该机的测试主机名，并配置客户端信任的 HTTPS 证书（或在隔离环境配置受信任的内部 CA）。验证 Caddy 配置后重载 Caddy；仅向测试客户端开放 HTTPS。反代只转发 `POST /v1/lease`，其他路径和方法返回 404，无管理接口。示例域名不能直接用于申请真实证书。

4. 使用全新的一次性数据库和设备 UUID 验证；下例将 `TEST_URL` 换成上述可信 HTTPS 基地址。不要开启 shell 跟踪；临时 curl 配置由 root 保存在 `/run`，退出时删除，不将 token 放到命令行参数中。返回 IP 表示分配成功；重复请求应返回相同 IP。确认未授权请求为 401，非 POST 和管理路径为 404。确保测试地址池 `10.144.77.3–254` 不与其他地址冲突。

   ```sh
   export TEST_URL='https://your-test-host.example'
   curl -i -X POST "$TEST_URL/v1/lease"
   curl -i "$TEST_URL/v1/lease"
   curl -i "$TEST_URL/admin"
   sudo TEST_URL="$TEST_URL" sh -c '
     set -eu
     umask 077
     f=$(mktemp /run/course-allocator-curl.XXXXXX)
     trap '\''rm -f "$f"'\'' EXIT HUP INT TERM
     . /etc/course-allocator/allocator.env
     printf "header = \"Authorization: Bearer %s\"\n" "$COURSE_TOKEN" > "$f"
     curl --config "$f" -i -H "Content-Type: application/json" \
       --data '\''{"device_id":"00000000-0000-4000-8000-000000000001"}'\'' "$TEST_URL/v1/lease"
   '
   ```

   重复最后一条请求，重启服务（`sudo systemctl restart course-allocator.service`）后再重复，确认同一设备的 IP 不变。若测试主机名、证书或 CA 不匹配，应修复信任配置，不要关闭 TLS 校验。结束后隔离销毁一次性设备及测试数据。

5. 停止或重启服务不会删除 `StateDirectory`；不要用 `systemctl clean` 或删除状态目录做普通回滚。升级或回滚前停止服务，备份完整数据库目录（包括可能的 SQLite 辅助文件）到受保护位置；然后替换为已验证的旧版二进制、启动服务并核对同一测试设备的地址。例：

   ```sh
   sudo systemctl stop course-allocator.service
   sudo install -d -o root -g root -m 0700 /root/course-allocator-backup
   sudo cp -a /var/lib/course-allocator/. /root/course-allocator-backup/
   # 按需安装已验证的旧版 /usr/local/bin/course-allocator；保留原数据库。
   sudo systemctl start course-allocator.service
   ```

   备份含分配记录，应限制访问。仅在确认兼容且需要恢复时停服还原完整备份；恢复旧备份会丢失备份之后的分配，可能造成地址冲突，必须先协调所有受影响设备。不要用空数据库替换已有试用数据库。
