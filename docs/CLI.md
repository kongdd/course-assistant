# course-cli：无界面课堂客户端

无需管理员权限或浏览器。命令行只接受一个子命令；`course-cli --help` 返回机器可读的命令、凭证变量和 JSON 输入示例。Windows 使用 `course-cli.exe`。源码构建：`cargo build --locked --release --bin course-cli`。

将 `COURSE_CLI_URL` 设为管理员提供的受信课堂 HTTPS 基地址（开发环境可用 `http://localhost:端口`）。私有 CA 由管理员放在可执行文件旁的 `course-ca.pem`；不跳过证书验证，不跟随重定向。学生凭证用 `COURSE_CLI_RECEIPT`，教师凭证用 `COURSE_CLI_TEACHER_TOKEN`。用 agent 的秘密存储注入环境，不把密钥放在参数、代码、日志或工单里。分别给学生和教师进程最小权限，不要把教师凭证交给学生 agent。

| 子命令 | 身份 | 标准输入 | 成功结果 |
|---|---|---|---|
| `course` | 无 | 无 | 课程名、是否托管 |
| `apply` | 无 | `{"course":"pilot","name":"Demo","class_name":"A","student_no":"001"}` | `receipt`、状态 |
| `apply-once` | 独立申请密钥 `COURSE_CLI_APPLY_KEY` | 同 `apply` | 首次登记，或返回原回执和当前状态 |
| `status` / `bundle` | 学生 | 无 | 状态与求助票 / 个人激活 JSON（仅供程序调用；学生页下载 `.course`） |
| `raise` / `cancel` | 学生 | `{}` 或 `{"note":"遇到的问题"}` / `{"ticket":"求助票"}` | 当前求助票或 null |
| `requests` / `queue` | 教师 | 无 | 名单 / 举手队列和设备状态 |
| `review` | 教师 | `{"ids":[1,2],"decision":"approved","class_name":"A"}` | 更新数；拒绝用 `rejected` |
| `finish` / `revoke` | 教师 | `{"ticket":"求助票"}` / `{"id":1}` | 结束求助 / 签发器撤权结果 |

```sh
export COURSE_CLI_URL=https://class-test.example.org
./course-cli course
# 教师 agent：教师凭证已由秘密存储注入；先读名单，核对编号及班级后才提交。
./course-cli requests
printf '%s\n' '{"ids":[1],"class_name":"A","decision":"approved"}' | ./course-cli review
./course-cli queue
```

**调用约定：** 成功仅在 stdout 输出一行 JSON，退出码 0。失败仅在 stderr 输出一行 JSON，退出码 2 表示命令、环境或输入错误，1 表示传输、服务或响应错误。HTTP 错误含数字 `status`，如 `{"error":"unauthorized","status":401}`。服务未返回响应时不推断写入失败；网络中断后先查询状态再决定是否重试。写请求输入仅接受 JSON 对象，最多 8192 字节，管道写完应关闭 stdin。

**申请安全重试：** agent 首次调用前生成随机 UUIDv4，作为 `COURSE_CLI_APPLY_KEY` 存入秘密存储；每个课程、每份申请独用一个。网络中断或进程重启后，用同一密钥和同一份申请数据重发 `apply-once`，不新增申请。相同密钥改资料会返回 `409 conflict`；同一学号换密钥会返回 `409 duplicate`，不会披露回执。普通 `apply` 创建的申请不能事后绑定重试密钥。重放不改变审批或撤权状态。该密钥能用于恢复个人回执，应按回执同等保护；不要记录、共享或与教师凭证混用。旧后台不支持该端点，不应自动回退到 `apply`。

**课堂求助：** 审批通过即可 `raise`，无需激活设备。`note` 选填（最多 300 字符）；`desk` 不再接受。队列不返回远程连接地址或链接，不要在问题中填写密码。

**撤权重试：** 若 `revoke` 未收到响应，用同一申请编号重试。仍等待签发器时返回 503；此前已完成的申请返回 `{"ok":true,"already_revoked":true,"resource_disconnect_verified":false}`，只读取持久记录，不重新检查签发器。待审批、已拒绝或未知编号仍返回 409。无论是否重试，都须在资源端独立确认旧连接与重连被阻断。

**复验：** `cargo test --locked --test classroom` 会启动本机课堂和真实 `course-cli`，检查全部 12 条命令的回环行为、`--help` 凭证声明、输出通道、返回码和输入上限。名单模式不签发网络凭证，`bundle`、`revoke` 应返回 503；托管成功路径另由 `scripts/check-https.py` 验证。`localhost` 和标准回环 IP 的 HTTP(S) 请求不走环境代理；外部 HTTPS 保留代理设置，不跳过证书验证。

**敏感输出：** 不记录 `apply` 的回执或 `bundle` 的激活内容。由 agent 捕获 stdout，只在成功时写入新建的私密文件；Unix 用 `0600`，Windows 用受限用户目录。设备激活和入网仍由 `join` 使用本地设备证明完成，不提供批量导出运行凭证的命令。`queue` 只是一次快照；`finish` 只关闭求助票，`revoke` 的签发确认也不证明资源已断开。
