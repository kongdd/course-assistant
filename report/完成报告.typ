#set document(title: "单课程助手｜开发完成报告（评审稿）", author: "单课程助手项目")
#set page(paper: "a4", margin: (x: 18mm, top: 18mm, bottom: 20mm), footer: context [#text(size: 8pt, fill: rgb("496273"))[单课程助手　/　隔离试用版] #h(1fr) #text(size: 8pt)[#counter(page).display("1 / 1", both: true)]])
#let ink = rgb("193345")
#let muted = rgb("496273")
#let teal = rgb("126457")
#set text(font: ("PingFang SC", "Arial"), lang: "zh", size: 10pt, fill: ink)
#set par(leading: 0.65em, justify: false)
#show raw: set text(font: "Menlo", size: 0.89em)
#let eyebrow(s) = text(size: 9pt, fill: teal, weight: "bold", s)
#let title(s) = block(above: 3pt, below: 8pt, text(size: 21pt, weight: "bold", s))
#let shot(file, caption) = block(above: 7pt, below: 8pt, breakable: false)[
  #block(width: 100%, stroke: 0.5pt + rgb("cbd9de"), inset: 3pt, image("screenshots/"+file, width: 100%))
  #text(size: 9pt, fill: muted, caption)
]
#let note(body) = block(width: 100%, inset: 9pt, radius: 3pt, fill: rgb("edf5f2"), body)

#eyebrow[开发完成报告　/　评审稿　·　2026-12-02]
#title[单课程助手：从申请到入网]
#note[*结论：可以开始现场验收，尚不能正式开课。* 学生申请、教师批量审批、设备绑定、举手与撤权已在隔离环境跑通。Windows 双击入网和学生同意后的实际远程操作仍须实测。]

#shot("01-apply.png", [图 1　学生在指定课程下提交姓名、班级和学号，不填 IP、服务器或网络密码。申请成功后用个人回执查询状态。])
#shot("02-review.png", [图 2　教师登录后筛选 A 班，只选中 002 和 001 两条待审记录。实测批准这两人、拒绝 A2 班的 003；刷新页面、重启服务并重新登录，三人的审批结果、申请时间和审批时间均保留。])
#text(size: 8.5pt, fill: muted)[图 1–6 均为本项目 macOS Chrome 实际页面的局部截图。课程「UI test」与学生「Test」均为测试数据；未截取回执、教师密钥或激活文件内容。]

#pagebreak()
#eyebrow[工作流　/　学生与教师]
#title[批准、求助与撤销是三件事]
#shot("03-join.png", [图 3　审批通过后下载个人激活文件，放到启动器旁。首次激活绑定设备并取得租约和凭证；仅有通过记录，不等于已经入网。])
#shot("04-hand.png", [图 4　学生举手后，教师看见签发节点核实的课程地址 `10.144.77.3`。点击按钮会再次核对身份。本轮验证到正确的 RustDesk 链接为止，没有打开远程桌面。])
#shot("05-revoke.png", [图 5　撤销后，名单与反馈条明确标为「签发端」。这是签发器的确认，不是学生屏幕已断开，也不是所有课程资源均已拒绝访问的证明。])
#note[*如何判断撤权有效？* 另用教师端 HTTP 资源检验：直连和中转两种情况下，原有 TCP 连接均失去访问能力，保存旧凭证再连也失败；未撤权学生仍能访问。本轮从签发确认到观察到阻断分别约 2.12 秒、1.57 秒，含探测耗时，不是保证上限。]

#pagebreak()
#eyebrow[验收边界　/　交付与反馈]
#title[还需哪些证据才能放行？]
#table(columns: (24%, 38%, 38%), align: left, inset: 6pt, stroke: 0.4pt + rgb("cbd9de"), fill: (x,y) => if y == 0 { rgb("edf5f2") },
  [*验收项*], [*已有证据*], [*待补证据*],
  [一键联网 · A1–A7], [Windows 包已实现 UAC 取消提示；隔离网实测入口恢复后无需重领。离线租约保留；仅在撤权并由管理员明确确认后可释放指定地址。], [两台干净 Windows 机：UAC、Wintun、双向 ping、错误路由、离线租约、故障恢复和退出清理。],
  [远程协助 · B1–B3], [教师端生成指向租约 IP 的协助链接；不能核实的设备不提供链接。], [Mac 教师到 Windows 学生：同意后看屏和输入、拒绝、断开与重连；再测 macOS 学生的屏幕录制和辅助功能权限。],
  [审批与举手 · C1–C3], [Mac Chrome 验证状态同步；Linux CLI 实测双人举手，撤销一人的凭证不关闭另一人的求助票。], [Mac、Windows 教师浏览器及两类学生端走完现场闭环；结束求助前须实际断开 RustDesk。],
  [部署与访问], [教师设备可凭独立配置加入、撤销和换发；Debian 冷启动保留租约，教师资源有白名单，学生端 21118 仅准持教师角色的 `.1` 发起连接。], [已在两台物理机用 SSH 回环复验在线撤权及离线撤权后重连；独立域名证书、外部入口和防火墙未验。需确认实际资源端口及学生互访规则。],
)

== 交付给测试人员
- 学生网页和 `course-cli` 均支持申请安全重试；同一标签页刷新后重填原信息可取回丢失的回执。CLI 的 12 项 JSON 操作见 `CLI.md`。
- `dist/`：Windows x64 学生 ZIP、Linux x64 后台包、Mac 学生 PKG（Apple Silicon／Intel）。Apple Silicon 已验证隔离 HTTPS 入网和撤权；Intel 仅交叉构建，均未实装或公证。
- 现场步骤：`ACCEPTANCE.md`、`scripts/WINDOWS-TEST.md`、`scripts/RUSTDESK-TEST.md`。技术边界：设备绑定为软件绑定，不抵御整套本地状态被复制；项目代码 3,742 物理行，高于约 2,000 行目标。

#shot("06-mac-guide.png", [图 6　学生在网页中查看拒绝、断开和 Mac 权限指引。网页不读取权限，也不判断远程会话是否已结束。])

== 请您反馈
#note[① 图 1–3 的申请、审批和激活文件交接，学生能否独立完成？\
② 图 4–5 能否区分「举手」「允许远程控制」和「撤权」？\
③ 可提供哪些隔离测试终端？是否要求禁止学生间互访？\
可直接回复「图号／验收编号 + 希望调整的内容」。]
