#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Generate docs/site/architecture.html — a self-contained architecture map for
Rabbit Chat Studio.

Static inline SVG, computed coordinates, no external assets. Colours come from
the design tokens in src/App.css so the document matches the product.

Usage:  python3 scripts/gen-architecture.py     (writes docs/site/architecture.html, no dependencies)
"""

import html
import pathlib

# Resolve from the repository root, not from this file's directory: the script
# lives in scripts/ while its output belongs to docs/site/, which is the folder
# the Pages workflow uploads. Writing relative to __file__ put the page in
# scripts/site/ and left the deployed copy stale (a 404 on the live site).
ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "site" / "architecture.html"
W = 1480
PAD = 48


# ── facts derived from the tree, never typed by hand ────────────────────────
def repo_facts():
    """Version and the counts the footer claims, read from the repository.

    The footer used to hardcode "90 命令 · 45 事件 · 8 表 · 78 个 Rust 文件"
    and a v3.3.2 stamp, so the page kept claiming November's shape long after
    the code moved. Deriving them means the page cannot go stale on its own.
    """
    import json
    import re

    version = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["version"]
    src = ROOT / "src-tauri" / "src"
    rs_files = list(src.rglob("*.rs"))

    # registered commands: the generate_handler! list in lib.rs, not raw
    # #[tauri::command] attributes (tests and helpers carry those too)
    lib = (src / "lib.rs").read_text(encoding="utf-8")
    handler = lib.split("generate_handler![", 1)[1].split("])", 1)[0]
    commands = len(re.findall(r"^\s*[\w:]+::[\w:]+,\s*$", handler, re.M))

    events_file = src / "events.rs"
    events = len(re.findall(r"^pub const \w+: &str", events_file.read_text(encoding="utf-8"), re.M)) \
        if events_file.exists() else 0

    tables = set()
    for f in (src / "db").rglob("*.rs"):
        tables.update(re.findall(r"CREATE TABLE IF NOT EXISTS (\w+)", f.read_text(encoding="utf-8")))

    return dict(version=version, commands=commands, events=events,
                tables=len(tables), files=len(rs_files))


FACTS = repo_facts()
# Expose the counts as plain names: inside the page's f-string a bare
# `{F_VER}` looks up a *variable* named version, not the dict key.
F_VER = FACTS["version"]
F_CMD = FACTS["commands"]
F_EVT = FACTS["events"]
F_TBL = FACTS["tables"]
F_FILES = FACTS["files"]


def fill_facts(s):
    """Substitute `{F_…}` placeholders in a chip label.

    The band tables below are plain literals (not f-strings), so a count has to
    be substituted where the label is drawn rather than where it is written.
    """
    return (s.replace("{F_CMD}", str(F_CMD)).replace("{F_EVT}", str(F_EVT))
             .replace("{F_TBL}", str(F_TBL)).replace("{F_FILES}", str(F_FILES))
             .replace("{F_VER}", F_VER))


# ── text metrics ────────────────────────────────────────────────────────────
def esc(s):
    return html.escape(str(s), quote=True)


NARROW = set("iljtfr.,'!:;|()[]·")


def tw(s, size):
    w = 0.0
    for c in s:
        o = ord(c)
        if o >= 0x2E80:
            w += size
        elif c in NARROW:
            w += size * 0.34
        elif c in "mwMW@":
            w += size * 0.88
        elif c.isupper():
            w += size * 0.67
        elif c == " ":
            w += size * 0.30
        else:
            w += size * 0.56
    return w


# ── svg builder ─────────────────────────────────────────────────────────────
class Svg:
    def __init__(self, w, uid):
        self.w, self.uid = w, uid
        self.body, self.defs = [], []
        self.h = 0

    def add(self, s):
        self.body.append("  " + s)

    def marker(self, name, color):
        self.defs.append(
            f'<marker id="{name}" viewBox="0 0 8 8" refX="6.6" refY="4" '
            f'markerWidth="7.5" markerHeight="7.5" orient="auto-start-reverse">'
            f'<path d="M0.6 0.8 L6.4 4 L0.6 7.2" fill="none" stroke="{color}" '
            f'stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>'
            f"</marker>"
        )

    def rect(self, x, y, w, h, fill="var(--c-surface)",
             stroke="var(--c-border-i)", rx=4, sw=1, dash=None):
        d = f' stroke-dasharray="{dash}"' if dash else ""
        self.add(f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" '
                 f'rx="{rx}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}"{d}/>')

    def text(self, x, y, s, size=12.5, fill="var(--c-text)", weight=400,
             anchor="start", mono=False):
        fam = "var(--mono)" if mono else "inherit"
        w = f' font-weight="{weight}"' if weight != 400 else ""
        a = f' text-anchor="{anchor}"' if anchor != "start" else ""
        self.add(f'<text x="{x:.1f}" y="{y:.1f}" font-size="{size}" fill="{fill}"'
                 f'{w}{a} style="font-family:{fam}">{esc(s)}</text>')

    def line(self, x1, y1, x2, y2, stroke="var(--c-border)", sw=1, dash=None):
        d = f' stroke-dasharray="{dash}"' if dash else ""
        self.add(f'<line x1="{x1:.1f}" y1="{y1:.1f}" x2="{x2:.1f}" y2="{y2:.1f}" '
                 f'stroke="{stroke}" stroke-width="{sw}"{d}/>')

    def path(self, d, stroke="var(--c-accent)", sw=1.2, marker=None, dash=None):
        m = f' marker-end="url(#{marker})"' if marker else ""
        ds = f' stroke-dasharray="{dash}"' if dash else ""
        self.add(f'<path d="{d}" fill="none" stroke="{stroke}" stroke-width="{sw}" '
                 f'stroke-linejoin="round"{m}{ds}/>')

    def dot(self, x, y, color="var(--c-border-i)", r=2.6):
        self.add(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{r}" fill="var(--c-bg)" '
                 f'stroke="{color}" stroke-width="1.3"/>')

    def render(self):
        self.h = round(self.h)
        defs = f"<defs>{''.join(self.defs)}</defs>" if self.defs else ""
        return (f'<svg viewBox="0 0 {self.w} {self.h}" role="img" '
                f'style="font-family:var(--font)">\n{defs}\n'
                + "\n".join(self.body) + "\n</svg>")


# ── diagram 1: layer map ────────────────────────────────────────────────────
CHIP_H = 46
CHIP_GAP = 10

BANDS = [
    dict(num="01", name="交互层", path="用户可见",
         groups=[
             ("窗口与输入", [
                 ("TitleBar", "窗口控制 · 应用菜单 · 运行状态", "n"),
                 ("Composer", "文本 · @文件 · /技能 · 模型选择", "n"),
                 ("空状态", "自进化「小憩」入口", "n"),
             ]),
             ("对话呈现", [
                 ("ChatMessage", "Markdown · KaTeX · 代码高亮 · 流式", "n"),
                 ("ToolCallGroup", "工具卡片 · 折叠 · 结果预览", "n"),
                 ("TodoList", "任务清单", "n"),
                 ("BackgroundTaskGroup", "轮内后台任务", "n"),
             ]),
         ]),
    dict(num="02", name="前端外壳", path="src/",
         groups=[
             ("外壳与桥接", [
                 ("App.tsx", "状态与事件中枢 · 7.7k 行", "core"),
                 ("api.ts", "invoke 包装 + listen 订阅", "core"),
                 ("types.ts", "前后端共享类型", "n"),
                 ("i18n", "en · zh-CN", "n"),
             ]),
             ("渲染", [
                 ("MarkdownPreview", "markdown-it · KaTeX · highlight.js", "n"),
                 ("ChatMessage 组件", "流式打字机 · 代码块复制", "n"),
                 ("Portal", "覆盖层挂载", "n"),
             ]),
             ("输入解析", [
                 ("fileMention", "@文件 / @目录 展开", "n"),
                 ("slashMention", "/技能 提及", "n"),
                 ("attachments", "图片与二进制转 base64", "n"),
             ]),
             ("侧边栏面板（10）", [
                 ("SettingsPanel", "设置 · 模型 · 主题", "n"),
                 ("SkillsPanel", "技能", "n"),
                 ("ToolsPanel", "工具", "n"),
                 ("McpPanel", "MCP", "n"),
                 ("AgentsPanel", "子智能体", "n"),
                 ("AgentMissionPanel", "任务监视", "n"),
                 ("HistoryPanel", "历史", "n"),
                 ("MemoryPanel", "记忆", "n"),
                 ("MonitorPanel", "请求审计", "n"),
                 ("UpdatePanel", "更新", "n"),
             ]),
         ]),
    dict(num="03", name="IPC 桥", path="Tauri 2",
         groups=[
             ("前后端契约", [
                 ("invoke", "{F_CMD} 个命令 · ipc/ 按域拆分", "n"),
                 ("emit / listen", "{F_EVT} 个事件通道 · events.rs 契约", "n"),
                 ("capabilities", "default.json 运行时权限白名单", "n"),
                 ("plugins", "opener · dialog · clipboard-manager", "n"),
             ]),
         ]),
    dict(num="04", name="后端核心", path="src-tauri/src/",
         groups=[
             ("", [
                 ("main.rs", "Tauri 启动入口", "n"),
                 ("lib.rs", "AppState · 菜单 · setup · 单一 generate_handler 列表", "core"),
                 ("ipc/", "{F_CMD} 个命令 · 19 个域文件", "core"),
                 ("events.rs", "事件名常量 + payload 结构体（推送契约）", "core"),
                 ("llm_client.rs", "SSE 传输 / 重试 / 头 / ChatMessage（chat 与子智能体共用）", "core"),
                 ("http.rs", "共享 reqwest 客户端（目录 + 流式）", "n"),
                 ("llm_complete.rs", "chat_completion 入口（引擎与上下文在子模块）", "core"),
                 ("turn/", "回合生命周期 · 守卫 · 进度 · 注册表", "n"),
                 ("instance.rs", "单实例锁 · shadow 窗口", "n"),
                 ("process_guard.rs", "子进程登记 · 进程树终止", "n"),
                 ("logger.rs", "app-<日期>.log · 保留天数", "n"),
                 ("utils/", "knowledge_graph · pdf2md-rs 两个独立 crate", "n"),
             ]),
         ]),
    dict(num="05", name="工具系统", path="src-tauri/src/tools/",
         groups=[
             ("分发与边界", [
                 ("mod.rs", "16 个核心工具 + 按开关注入", "core"),
                 ("security.rs", "L0–L6 · 语法闸门 · 加权评分", "core"),
                 ("paths.rs", "工作区沙箱 · 拒绝 `..` 与符号链接逃逸", "n"),
             ]),
             ("能力", [
                 ("run_cmd", "PATH 单程序 · serve 常驻", "n"),
                 ("run_shell", "任意脚本 · 语法闸门", "n"),
                 ("file_actions", "读写 · patch · diff · .bak 备份", "n"),
                 ("search.rs", "ignore · globset · 结果截断", "n"),
                 ("scripts.rs", "脚本库 · 审批 + 预览", "n"),
                 ("memory", "session · user · repo · evolution", "n"),
                 ("todos", "任务清单与归档", "n"),
                 ("timer_*", "delay timer · 到点入队", "n"),
                 ("background_task", "轮内后台任务 · 结果作 user 消息", "n"),
                 ("skill_read / use_skill", "按需加载指令", "n"),
                 ("mcp_self", "自建 stdio MCP 服务器", "n"),
                 ("skill_merge", "维护轮专用（仅自进化）", "n"),
             ]),
         ]),
    dict(num="06", name="子智能体", path="src-tauri/src/agents.rs",
         groups=[
             ("编排", [
                 ("agents/", "SubAgent · Task · Mission · 规划 / 监督 / 总线", "core"),
                 ("选择器", "按工作区与对话挑出可用 agent", "n"),
                 ("plan_tasks", "拆任务 · 依赖 · 每任务 cwd", "n"),
                 ("ask_main_agent", "子智能体回调主模型", "n"),
             ]),
             ("三类后端", [
                 ("llm", "内部工具循环 · 分节记忆摘要", "n"),
                 ("cli", "无头编码 CLI 子进程 · 流式", "n"),
                 ("cloud", "远程 HTTP Agent 端点", "n"),
             ]),
             ("运行时", [
                 ("files.rs", "llm 型 agent 的 markdown 定义 + index.yaml", "n"),
                 ("mbus.rs", "进程内 pub/sub 任务总线", "n"),
                 ("supervisor.rs", "事件驱动监督者 · 最多 10 次激活", "n"),
                 ("exchange.rs", "子代理交换区 .data/tmp/agents", "n"),
             ]),
         ]),
    dict(num="07", name="能力层", path="独立模块",
         groups=[
             ("", [
                 ("skills.rs", "SKILL.md · skills.status 唯一真源", "n"),
                 ("mcp/", "stdio 进程池 · SSE / HTTP · 工具桥接", "core"),
                 ("db/", "SQLite：历史 · 回合归档 · 审计", "core"),
                 ("evolution_maintenance.rs", "静默维护轮 · 20 轮 / 60 调用 / 15 分钟", "n"),
                 ("model_metadata.rs", "内嵌模型目录 · 上下文 · 思考档位", "n"),
                 ("pdf_mentions.rs", "@paper.pdf#2 → Markdown（pdf2md-rs）", "n"),
                 ("workspace_files.rs", "文件浏览 · 分片读取 · 二进制", "n"),
                 ("backup.rs", "应用状态 zip 导出 / 导入", "n"),
                 ("update.rs", "GitHub Releases 检查与下载", "n"),
             ]),
         ]),
    dict(num="08", name="持久化", path="随工作区 / 随应用",
         groups=[
             ("工作区 · 会话状态（切工作区即切换）", [
                 ("chat.db", "{F_TBL} 张表：历史 / 会话 / 摘要 / 审计 / 回合归档", "n"),
                 ("memory/", "user · repo · evolution（session 在内存）", "n"),
                 ("todos/", "任务清单", "n"),
                 ("timers.json", "未到点的 delay timer", "n"),
             ]),
             ("工作区 · 技能与交换区", [
                 ("skills/ + skills.status", "技能唯一根 + 启用状态", "n"),
                 ("scripts/", "run_cmd 脚本库", "n"),
                 ("mcp/ + mcp.conf", "自建 MCP 服务器", "n"),
                 ("tmp/agents/", "子代理交换区 · 中转，随会话删除", "n"),
             ]),
             ("应用数据", [
                 ("config.json", "30 个配置字段", "n"),
                 ("mcp_servers.json", "用户面板维护的 MCP 花名册", "n"),
                 ("sub_agents.json", "子智能体清单", "n"),
                 ("agents/", "定义 + index.yaml 发现清单", "n"),
                 ("shadow/", "每窗口一份配置 fork", "n"),
                 ("app-<日期>.log", "日志 · 按保留天数清理", "n"),
             ]),
         ]),
    dict(num="09", name="外部依赖", path="进程之外",
         groups=[
             ("", [
                 ("OpenAI 兼容 API", "SSE 流式 chat / models", "ext"),
                 ("MCP 服务器", "stdio 子进程 · SSE · HTTP", "ext"),
                 ("远程 Agent 端点", "cloud 子智能体", "ext"),
                 ("本机 CLI", "opencode · Claude Code · Codex", "ext"),
                 ("Neo4j", "knowledge-graph crate", "ext"),
                 ("GitHub Releases", "更新检查与下载", "ext"),
                 ("模型能力目录", "模型能力元数据", "ext"),
             ]),
         ]),
]


def chip_w(title, note):
    title, note = fill_facts(title), fill_facts(note)
    return min(max(max(tw(title, 12.5), tw(note, 11.0)) + 26, 150), 430)


def diagram_layers():
    s = Svg(W, 1)
    rail_w = 176
    cx0 = PAD + rail_w
    avail = W - PAD - cx0
    label_h, rgap, ggap, vpad = 20, 10, 18, 22

    y = 0.0
    warn = []
    for i, band in enumerate(BANDS):
        if i:
            s.line(PAD, y + 0.5, W - PAD, y + 0.5)
        plan = []
        for gname, chips in band["groups"]:
            widths = [chip_w(t, n) for t, n, _ in chips]
            rows, cur, curw = [], [], 0.0
            for chip, w in zip(chips, widths):
                need = w if not cur else CHIP_GAP + w
                if cur and curw + need > avail:
                    rows.append(cur)
                    cur, curw = [(chip, w)], w
                else:
                    cur.append((chip, w))
                    curw += need
            if cur:
                rows.append(cur)
            plan.append((gname, rows))

        content_h = 0.0
        for gi, (gname, rows) in enumerate(plan):
            if gi:
                content_h += ggap
            if gname:
                content_h += label_h
            content_h += len(rows) * CHIP_H + (len(rows) - 1) * rgap
        band_h = max(content_h, 56) + 2 * vpad

        # rail
        tx = PAD
        s.text(tx, y + vpad + 8, band["num"], 11, "var(--c-placeholder)", mono=True)
        s.text(tx, y + vpad + 32, band["name"], 15, "var(--c-text)", 500)
        s.text(tx, y + vpad + 51, band["path"], 10.5, "var(--c-muted)", mono=True)

        cy = y + vpad
        for gi, (gname, rows) in enumerate(plan):
            if gi:
                cy += ggap
            if gname:
                s.text(cx0, cy + 12, gname, 11, "var(--c-muted)")
                cy += label_h
            for ri, row in enumerate(rows):
                x = cx0
                for (title, note, kind), w in row:
                    if tw(fill_facts(note), 11.0) + 26 > w + 0.5:
                        warn.append(f"{band['num']}/{title}: note overflows")
                    if tw(fill_facts(title), 12.5) + 26 > w + 0.5:
                        warn.append(f"{band['num']}/{title}: title overflows")
                    if kind == "ext":
                        s.rect(x, cy, w, CHIP_H, fill="none", dash="4 3")
                    else:
                        s.rect(x, cy, w, CHIP_H)
                    if kind == "core":
                        s.add(f'<rect x="{x + 0.5:.1f}" y="{cy + 8:.1f}" width="2.5" '
                              f'height="{CHIP_H - 16}" fill="var(--c-accent)"/>')
                    s.text(x + 12, cy + 20, title, 12.5, "var(--c-text)", 500)
                    s.text(x + 12, cy + 35, fill_facts(note), 11, "var(--c-muted)")
                    x += w + CHIP_GAP
                cy += CHIP_H + (rgap if ri < len(rows) - 1 else 0)
        y += band_h

    s.h = y + 4
    for w in warn:
        print("WARN", w)
    return s.render()


# ── diagram 2: one chat turn ────────────────────────────────────────────────
TURN_STEPS = [
    ("提交", "Composer 提交", "回车 → sendMessage()：乐观渲染 user 气泡，分配本轮 turn id", "n"),
    ("装配请求", "invoke(\u201cchat_completion\u201d)", "session_id · 完整历史 · selected_tools · 模型与推理设置", "n"),
    ("装配请求", "lib.rs 组装请求", "AppState 配置 + 工具 schema + 技能目录 + @提及已展开", "n"),
    ("工具轮次循环", "stream_llm_request", "reqwest SSE → 上游 OpenAI 兼容 API（带取消 flag 与超时）", "loop"),
    ("工具轮次循环", "流式回传", "chat-token / chat-reasoning-token / chat-usage → 逐字渲染", "loop"),
    ("工具轮次循环", "判定 tool_calls", "空 id 补 call_xxx，保证 assistant(tool_calls) 与 tool 结果配对", "loop"),
    ("工具轮次循环", "风险闸门 risk::assess", "L0/L1 人工复核 · L2/L3 确认 · L4 审计 · L5/L6 放行", "loop"),
    ("工具轮次循环", "执行工具", "沙箱路径校验 → 子进程 / 文件 / 网络 / MCP / 子智能体", "loop"),
    ("工具轮次循环", "回填结果", "tool-call 事件 + tool 消息；失败计入 tool_failure_limit", "loop"),
    ("工具轮次循环", "边界注入与压缩", "turn_inbox 插话 · 后台任务 · mbus；超阈值先压缩再发下一轮", "loop"),
    ("收束", "chat-done", "无 tool_calls：写 history / session_summaries / memory，关注入窗口", "n"),
    ("收束", "end_turn_cleanup", "回收后台任务与进程登记，本轮注入窗口关闭", "n"),
]


def diagram_turn():
    W2 = 1440
    s = Svg(W2, 2)
    s.marker("ar2", "var(--c-accent)")
    s.marker("ar2m", "var(--c-border-i)")
    X, CW, CHH, GAP = 330, 720, 58, 26
    TL = X - 40          # timeline x
    y = 24.0
    centers = []
    first_of_phase = []
    seen = set()

    for i, (phase, title, note, kind) in enumerate(TURN_STEPS):
        if phase not in seen:
            seen.add(phase)
            first_of_phase.append((phase, y + CHH / 2))
        if kind == "loop" and TURN_STEPS[i - 1][3] != "loop":
            y += 34                      # room for the loop-box label
        if kind != "loop" and TURN_STEPS[i - 1][3] == "loop":
            y += 26                      # breathing room after the loop box
        centers.append(y + CHH / 2)
        y += CHH + GAP

    # loop box geometry
    loop_idx = [i for i, st in enumerate(TURN_STEPS) if st[3] == "loop"]
    box_top = centers[loop_idx[0]] - CHH / 2 - 15
    box_bot = centers[loop_idx[-1]] + CHH / 2 + 15
    box_left, box_right = X - 16, X + CW + 16
    box_mid = (box_top + box_bot) / 2
    ret_x = 1180
    target = centers[3]                  # stream_llm_request

    # return path first (sits behind the cards)
    s.path(f"M{box_right} {box_mid} H{ret_x} V{target} H{X + CW + 2}",
           "var(--c-accent)", 1.2, marker="ar2")
    s.text(ret_x + 16, (box_mid + target) / 2, "下一轮请求（tool 结果已配对）",
           11, "var(--c-accent-text)", anchor="start")

    # loop box
    s.rect(box_left, box_top, box_right - box_left, box_bot - box_top,
           fill="none", stroke="var(--c-border-i)", dash="5 4")
    s.text(box_left + 4, box_top - 9, "工具轮次循环 · 每轮一次上游请求，直到没有 tool_calls",
           11, "var(--c-accent-text)")

    # timeline + cards
    prev = None
    for i, (phase, title, note, kind) in enumerate(TURN_STEPS):
        cy = centers[i]
        if prev is not None:
            col = "var(--c-accent)" if kind == "loop" else "var(--c-border-i)"
            s.path(f"M{TL} {prev + 7} V{cy - 11}", col, 1.1,
                   marker="ar2" if kind == "loop" else "ar2m")
        s.dot(TL, cy, "var(--c-accent)" if kind == "loop" else "var(--c-border-i)")
        prev = cy

        s.rect(X, cy - CHH / 2, CW, CHH)
        s.text(X + 14, cy + 4, f"{i + 1:02d}", 11, "var(--c-placeholder)", mono=True)
        s.text(X + 44, cy - 2, title, 12.5, "var(--c-text)", 500,
               mono=not any(ord(c) >= 0x2E80 for c in title))
        s.text(X + 44, cy + 17, note, 11, "var(--c-muted)")
        if tw(note, 11) + 44 + 14 > CW:
            print("WARN turn note overflow:", title, int(tw(note, 11)))

    for phase, py in first_of_phase:
        s.text(TL - 18, py + 4, phase, 11, "var(--c-muted)", anchor="end")

    s.h = y + 18
    return s.render()


# ── diagram 3: sub-agent orchestration ──────────────────────────────────────
def diagram_agents():
    s = Svg(W, 3)
    s.marker("ar3", "var(--c-accent)")
    s.marker("ar3m", "var(--c-border-i)")
    CX, CHH = 620, 58
    ACC, MUT = "var(--c-accent)", "var(--c-border-i)"

    def card(x, w, cy, title, note, core=False):
        s.rect(x, cy - CHH / 2, w, CHH)
        if core:
            s.add(f'<rect x="{x + 0.5:.1f}" y="{cy - CHH / 2 + 8:.1f}" width="2.5" '
                  f'height="{CHH - 16}" fill="var(--c-accent)"/>')
        s.text(x + 14, cy - 2, title, 12.5, "var(--c-text)", 500,
               mono=not any(ord(c) >= 0x2E80 for c in title))
        s.text(x + 14, cy + 17, note, 11, "var(--c-muted)")
        if tw(note, 11) + 28 > w:
            print("WARN agent note overflow:", title, int(tw(note, 11)))

    def fan(xt, yt, xbs, yb, color=ACC, mk="ar3"):
        ym = (yt + yb) / 2
        if len(xbs) == 1:
            s.path(f"M{xt} {yt} V{yb - 2}", color, 1.2, marker=mk)
            return
        s.path(f"M{xt} {yt} V{ym}", color, 1.2)
        s.path(f"M{min(xbs)} {ym} H{max(xbs)}", color, 1.2)
        for xb in xbs:
            s.path(f"M{xb} {ym} V{yb - 2}", color, 1.2, marker=mk)

    def merge(xs, yt, xb, yb, color=ACC, mk="ar3"):
        ym = (yt + yb) / 2
        if len(xs) == 1:
            s.path(f"M{xs[0]} {yt} V{yb - 2}", color, 1.2, marker=mk)
            return
        for x in xs:
            s.path(f"M{x} {yt} V{ym}", color, 1.2)
        s.path(f"M{min(xs)} {ym} H{max(xs)}", color, 1.2)
        s.path(f"M{xb} {ym} V{yb - 2}", color, 1.2, marker=mk)

    yA = 44
    yC = yA + CHH + 48
    yD = yC + CHH + 48
    yE = yD + CHH + 52
    yF = yE + CHH + 48
    yG = yF + CHH + 44

    # A — main agent
    card(CX - 260, 520, yA, "主智能体", "call_subagent 工具 / 显式编排入口 · 只有主模型能派活", core=True)

    # C — selector + planner
    sel_x, sel_w = 190, 400
    pl_x, pl_w = 650, 400
    card(sel_x, sel_w, yC, "选择器", "按工作区与对话挑出可用 agent")
    card(pl_x, pl_w, yC, "规划器 plan_tasks", "拆任务 · 依赖 · 每任务 cwd 与后端")
    fan(CX, yA + CHH / 2, [sel_x + sel_w / 2, pl_x + pl_w / 2], yC - CHH / 2)
    # selector → planner
    s.path(f"M{sel_x + sel_w + 2} {yC} H{pl_x - 6}", ACC, 1.2, marker="ar3")

    # D — mission + tasks
    mw = 700
    card(CX - mw / 2, mw, yD, "Mission · Task 列表", "任务落 agent_tasks · 状态变化经 mbus 广播")
    merge([sel_x + sel_w / 2, pl_x + pl_w / 2], yC + CHH / 2, CX, yD - CHH / 2)

    # annotations on the right
    nx, nw = 1090, 330
    s.rect(nx, yD - CHH / 2, nw, CHH, fill="none", dash="4 3")
    s.text(nx + 14, yD - 2, "mbus", 12.5, "var(--c-text)", 500)
    s.text(nx + 14, yD + 17, "进程内 pub/sub 任务总线", 11, "var(--c-muted)")
    s.path(f"M{CX + mw / 2 + 2} {yD} H{nx - 2}", MUT, 1.1, marker="ar3m", dash="4 3")

    s.rect(nx, yD + CHH / 2 + 14, nw, CHH, fill="none", dash="4 3")
    s.text(nx + 14, yD + CHH / 2 + 30, "supervisor", 12.5, "var(--c-text)", 500)
    s.text(nx + 14, yD + CHH / 2 + 49, "只持 mbus 工具 · 最多 10 次激活", 11, "var(--c-muted)")

    # E — three backends
    bw, bgap = 260, 24
    bx0 = CX - (3 * bw + 2 * bgap) / 2
    bxs = [bx0 + i * (bw + bgap) for i in range(3)]
    card(bxs[0], bw, yE, "llm 后端", "内部工具循环 + 记忆摘要")
    card(bxs[1], bw, yE, "cli 后端", "无头编码 CLI 子进程")
    card(bxs[2], bw, yE, "cloud 后端", "远程 HTTP Agent 端点")
    fan(CX, yD + CHH / 2, [x + bw / 2 for x in bxs], yE - CHH / 2)

    # ask_main_agent — dashed callback from the llm backend up the left side
    lx = 150
    cy_llm = yE
    s.path(f"M{bxs[0] - 2} {cy_llm} H{lx} V{yA} H{CX - 260 - 2}",
           ACC, 1.1, marker="ar3", dash="4 3")
    s.add(f'<text font-size="10.5" fill="var(--c-accent-text)" text-anchor="middle" '
          f'transform="translate({lx - 16} {(cy_llm + yA) / 2}) rotate(-90)" '
          f'style="font-family:inherit">ask_main_agent · 子智能体回问主模型</text>')

    # F — exchange area
    card(CX - mw / 2, mw, yF, ".data/tmp/agents/<session-id>/<batch-id>/", "子代理交换区 · 中转，不是交付副本")
    merge([x + bw / 2 for x in bxs], yE + CHH / 2, CX, yF - CHH / 2)

    # G — report
    card(CX - mw / 2, mw, yG, "MissionReport", "文件清单 + 摘要 → 主智能体用 file_actions 读取")
    fan(CX, yF + CHH / 2, [CX], yG - CHH / 2)

    s.text(nx, yF + 4, "交换区不进 profile 备份", 11, "var(--c-muted)")
    s.text(nx, yF + 22, "⋯ 应用菜单可打开 .data/tmp", 11, "var(--c-muted)")

    s.h = yG + CHH / 2 + 26
    return s.render()


# ── html ────────────────────────────────────────────────────────────────────
CSS = """*,*::before,*::after{box-sizing:border-box;margin:0;padding:0}
:root,html[data-theme="light"]{
  color-scheme:light;
  --body-bg:
    radial-gradient(ellipse at 91% 4%, rgba(66,168,255,.28), transparent 31rem),
    radial-gradient(ellipse at 5% 34%, rgba(129,198,255,.22), transparent 36rem),
    linear-gradient(150deg,#f5faff 0%,#eaf4ff 48%,#f7fbff 100%);
  --ink:#10254d;--ink-2:#294d7c;--muted:#536b91;--body:#60799d;
  --blue:#1769ec;--blue-text:#1c70e9;
  --line:rgba(104,155,224,.24);--line-2:rgba(114,164,222,.20);
  --glass:rgba(255,255,255,.62);--glass-2:rgba(255,255,255,.80);
  --border-white:rgba(255,255,255,.95);
  --card:linear-gradient(145deg,rgba(255,255,255,.90),rgba(241,248,255,.66));
  --hero-bg:linear-gradient(135deg,rgba(255,255,255,.92),rgba(223,241,255,.70));
  --fig-bg:#fbfdff;--code-bg:rgba(226,241,255,.52);
  --shadow:0 24px 70px rgba(49,105,184,.14);
  --shadow-sm:0 15px 42px rgba(58,112,180,.08);
  --grid-line:rgba(104,155,224,.16);

  --c-bg:#fbfdff;--c-surface:#ffffff;--c-surface-2:#f2f8ff;--c-hover:rgba(23,105,236,.05);
  --c-text:#10254d;--c-body:#3f5e86;--c-muted:#5c7699;--c-placeholder:#7e96b8;
  --c-border:rgba(104,155,224,.22);--c-border-s:rgba(104,155,224,.14);
  --c-border-i:rgba(84,145,211,.34);
  --c-accent:#1769ec;--c-accent-soft:rgba(23,105,236,.10);--c-accent-text:#1c70e9;
  --c-danger:#c0392b;--c-success:#1f8a3b;--c-warning:#b07500;

  --r-sm:6px;--t-dur:.2s;--t-ease:cubic-bezier(.22,.8,.3,1);
  --font:Inter,"Segoe UI",system-ui,-apple-system,BlinkMacSystemFont,"Microsoft YaHei",
    "PingFang SC","Noto Sans CJK SC",sans-serif;
  --mono:ui-monospace,"SFMono-Regular","SF Mono",Menlo,Consolas,"Liberation Mono",monospace;
}
@media (prefers-color-scheme:dark){
  :root:not([data-theme="light"]){
    color-scheme:dark;
    --body-bg:
      radial-gradient(ellipse at 91% 4%, rgba(30,110,220,.30), transparent 31rem),
      radial-gradient(ellipse at 5% 34%, rgba(20,80,160,.22), transparent 36rem),
      linear-gradient(150deg,#081426 0%,#0b1a30 48%,#071120 100%);
    --ink:#ecf5ff;--ink-2:#c9ddff;--muted:#9db3d4;--body:#a9bfdc;
    --blue:#4d9bff;--blue-text:#6cb2ff;
    --line:rgba(120,170,255,.18);--line-2:rgba(120,170,255,.14);
    --glass:rgba(18,34,61,.62);--glass-2:rgba(22,42,74,.82);
    --border-white:rgba(140,185,255,.16);
    --card:linear-gradient(145deg,rgba(26,47,82,.88),rgba(15,32,58,.68));
    --hero-bg:linear-gradient(135deg,rgba(24,47,83,.92),rgba(12,29,55,.74));
    --fig-bg:#0b1a30;--code-bg:rgba(18,36,66,.66);
    --shadow:0 24px 70px rgba(0,0,0,.35);
    --shadow-sm:0 15px 42px rgba(0,0,0,.22);
    --grid-line:rgba(120,170,255,.10);

    --c-bg:#0b1a30;--c-surface:#12233f;--c-surface-2:#162a46;--c-hover:rgba(120,170,255,.07);
    --c-text:#ecf5ff;--c-body:#c3d6f0;--c-muted:#9db3d4;--c-placeholder:#7f97ba;
    --c-border:rgba(120,170,255,.16);--c-border-s:rgba(120,170,255,.10);
    --c-border-i:rgba(120,170,255,.30);
    --c-accent:#4d9bff;--c-accent-soft:rgba(77,155,255,.14);--c-accent-text:#6cb2ff;
    --c-danger:#e5655c;--c-success:#3bb55c;--c-warning:#e0a33c;
  }
}
html[data-theme="dark"]{
  color-scheme:dark;
  --body-bg:
    radial-gradient(ellipse at 91% 4%, rgba(30,110,220,.30), transparent 31rem),
    radial-gradient(ellipse at 5% 34%, rgba(20,80,160,.22), transparent 36rem),
    linear-gradient(150deg,#081426 0%,#0b1a30 48%,#071120 100%);
  --ink:#ecf5ff;--ink-2:#c9ddff;--muted:#9db3d4;--body:#a9bfdc;
  --blue:#4d9bff;--blue-text:#6cb2ff;
  --line:rgba(120,170,255,.18);--line-2:rgba(120,170,255,.14);
  --glass:rgba(18,34,61,.62);--glass-2:rgba(22,42,74,.82);
  --border-white:rgba(140,185,255,.16);
  --card:linear-gradient(145deg,rgba(26,47,82,.88),rgba(15,32,58,.68));
  --hero-bg:linear-gradient(135deg,rgba(24,47,83,.92),rgba(12,29,55,.74));
  --fig-bg:#0b1a30;--code-bg:rgba(18,36,66,.66);
  --shadow:0 24px 70px rgba(0,0,0,.35);
  --shadow-sm:0 15px 42px rgba(0,0,0,.22);
  --grid-line:rgba(120,170,255,.10);

  --c-bg:#0b1a30;--c-surface:#12233f;--c-surface-2:#162a46;--c-hover:rgba(120,170,255,.07);
  --c-text:#ecf5ff;--c-body:#c3d6f0;--c-muted:#9db3d4;--c-placeholder:#7f97ba;
  --c-border:rgba(120,170,255,.16);--c-border-s:rgba(120,170,255,.10);
  --c-border-i:rgba(120,170,255,.30);
  --c-accent:#4d9bff;--c-accent-soft:rgba(77,155,255,.14);--c-accent-text:#6cb2ff;
  --c-danger:#e5655c;--c-success:#3bb55c;--c-warning:#e0a33c;
}
html{background:var(--c-bg);scroll-behavior:smooth}
body{background:var(--body-bg);background-attachment:fixed;color:var(--body);
  font-family:var(--font);font-size:14px;line-height:1.65;-webkit-font-smoothing:antialiased}
.page{position:relative;z-index:1;max-width:1560px;margin:0 auto;padding:16px 40px 84px}

button{font:inherit;color:inherit;cursor:pointer;background:none;border:0}
button:focus-visible,a:focus-visible{outline:2px solid var(--c-accent);outline-offset:3px}

/* top bar */
.topbar{position:sticky;top:12px;z-index:50;display:flex;align-items:center;gap:18px;
  padding:9px 12px 9px 14px;border:1px solid var(--border-white);border-radius:16px;
  background:var(--glass-2);box-shadow:var(--shadow-sm);
  -webkit-backdrop-filter:blur(18px) saturate(150%);backdrop-filter:blur(18px) saturate(150%)}
.topbar.is-stuck{top:0;border-radius:0 0 16px 16px;border-top-color:transparent}
.brand{display:inline-flex;align-items:center;gap:10px;color:var(--ink);font-size:13.5px;
  font-weight:700;letter-spacing:-.01em;text-decoration:none;white-space:nowrap}
.brand-mark{display:grid;place-items:center;width:30px;height:30px;border-radius:9px;
  color:#fff;font-size:14px;font-weight:800;
  background:linear-gradient(145deg,#268bff,#1260dd);
  box-shadow:0 6px 14px rgba(24,111,235,.24)}
.toc{display:flex;gap:2px;margin-left:4px;overflow-x:auto;scrollbar-width:none;min-width:0}
.toc::-webkit-scrollbar{display:none}
.toc a{color:var(--muted);font-size:12px;font-weight:600;text-decoration:none;
  padding:7px 9px;border-radius:8px;white-space:nowrap;
  transition:color var(--t-dur) var(--t-ease),background var(--t-dur) var(--t-ease)}
.toc a:hover{color:var(--ink);background:var(--c-hover)}
.toc a.is-active{color:var(--blue-text);background:var(--c-accent-soft)}
.top-actions{margin-left:auto;display:flex;align-items:center;gap:8px}
.top-link{font-size:12px;font-weight:600;color:var(--muted);text-decoration:none;
  padding:7px 8px;border-radius:8px;white-space:nowrap;
  transition:color var(--t-dur) var(--t-ease),background var(--t-dur) var(--t-ease)}
.top-link:hover{color:var(--blue-text);background:var(--c-hover)}
.theme-toggle{display:inline-flex;align-items:center;gap:7px;padding:7px 11px;
  border:1px solid var(--line-2);border-radius:9px;color:var(--ink-2);
  background:var(--glass);font-size:12px;font-weight:600;
  transition:color var(--t-dur) var(--t-ease),border-color var(--t-dur) var(--t-ease),
    background var(--t-dur) var(--t-ease)}
.theme-toggle:hover{color:var(--blue-text);border-color:var(--c-border-i)}
.theme-toggle svg{width:15px;height:15px;flex:none}
.theme-toggle .i-sun{display:none}
.theme-toggle .i-moon{display:block}
html[data-theme="dark"] .theme-toggle .i-sun{display:block}
html[data-theme="dark"] .theme-toggle .i-moon{display:none}
@media (prefers-color-scheme:dark){
  html:not([data-theme="light"]) .theme-toggle .i-sun{display:block}
  html:not([data-theme="light"]) .theme-toggle .i-moon{display:none}
}

/* hero */
.hero{position:relative;overflow:hidden;margin-top:30px;padding:46px 48px 34px;
  border:1px solid var(--border-white);border-radius:28px;
  background:var(--hero-bg);box-shadow:var(--shadow)}
.hero::before{content:"";position:absolute;inset:0;pointer-events:none;
  background-image:linear-gradient(var(--grid-line) 1px,transparent 1px),
    linear-gradient(90deg,var(--grid-line) 1px,transparent 1px);
  background-size:44px 44px;
  -webkit-mask-image:radial-gradient(ellipse at 78% 18%,#000,transparent 70%);
  mask-image:radial-gradient(ellipse at 78% 18%,#000,transparent 70%)}
.hero::after{content:"";position:absolute;right:-110px;top:-170px;width:460px;height:460px;
  border-radius:50%;pointer-events:none;
  background:radial-gradient(circle,rgba(44,157,255,.20),transparent 65%)}
.hero>*{position:relative;z-index:1}
.eyebrow{display:inline-flex;align-items:center;gap:9px;font-family:var(--mono);
  font-size:10.5px;font-weight:600;letter-spacing:.07em;text-transform:uppercase;
  color:var(--blue-text)}
.eyebrow::before{content:"";width:6px;height:6px;border-radius:50%;background:var(--blue);
  box-shadow:0 0 0 4px var(--c-accent-soft)}
h1{font-size:clamp(36px,4.4vw,56px);font-weight:760;color:var(--ink);
  line-height:1.06;letter-spacing:-.045em;margin-top:13px}
.lede{font-size:15.5px;line-height:1.8;color:var(--body);max-width:860px;margin-top:16px;text-wrap:pretty}
.meta{display:flex;flex-wrap:wrap;gap:8px;margin-top:22px}
.meta span{font-family:var(--mono);font-size:10.5px;color:var(--ink-2);
  border:1px solid var(--line);border-radius:999px;padding:5px 11px;background:var(--glass)}

.stats{display:grid;grid-template-columns:repeat(4,1fr);gap:12px;margin-top:30px;
  padding-top:24px;border-top:1px solid var(--line)}
.stat{padding:16px 18px;border:1px solid var(--line-2);border-radius:14px;
  background:var(--glass)}
.stat b{display:block;font-size:28px;font-weight:760;color:var(--ink);
  line-height:1.1;letter-spacing:-.03em}
.stat span{display:block;margin-top:6px;font-size:11.5px;line-height:1.5;color:var(--muted)}

/* sections */
section{margin-top:56px;scroll-margin-top:96px}
.sec-head{display:flex;align-items:center;gap:12px}
.sec-num{display:grid;place-items:center;min-width:34px;height:26px;padding:0 8px;
  border-radius:8px;background:var(--c-accent-soft);color:var(--blue-text);
  font-family:var(--mono);font-size:11px;font-weight:700}
h2{font-size:25px;font-weight:720;color:var(--ink);letter-spacing:-.025em;line-height:1.2}
.sec-note{font-size:13.5px;line-height:1.8;color:var(--muted);max-width:920px;margin-top:10px;text-wrap:pretty}
.sec-note code{font-family:var(--mono);font-size:12px;color:var(--blue-text);
  background:var(--c-accent-soft);border-radius:4px;padding:1px 5px}

.figure{margin-top:20px;padding:18px;border:1px solid var(--line);border-radius:20px;
  background:var(--fig-bg);box-shadow:var(--shadow-sm);
  overflow-x:auto;overflow-y:hidden}
.figure svg{display:block;width:100%;height:auto;min-width:1080px}
.figure-hint{display:none;margin-top:14px;font-size:11px;color:var(--c-placeholder)}

.legend{display:flex;flex-wrap:wrap;gap:8px;margin-top:14px;padding:0;
  font-size:11px;color:var(--muted)}
.legend li{display:inline-flex;align-items:center;gap:7px;list-style:none;
  border:1px solid var(--line-2);border-radius:999px;padding:4px 10px;background:var(--glass)}
.sw{width:16px;height:12px;border:1px solid var(--c-border-i);border-radius:3px;
  background:var(--c-surface)}
.sw--core{border-left:2.5px solid var(--c-accent)}
.sw--ext{border-style:dashed}
.sw--accent{border:0;height:1.5px;background:var(--c-accent)}

.disk{display:grid;grid-template-columns:1fr 1fr;gap:16px;margin-top:20px;align-items:start}
.disk>div{padding:20px 22px;border:1px solid var(--line);border-radius:18px;
  background:var(--card);box-shadow:var(--shadow-sm);min-width:0}
.disk h3{font-size:14px;font-weight:700;color:var(--ink)}
.disk p{font-size:11.5px;color:var(--muted);margin:3px 0 14px}
pre.tree{font-family:var(--mono);font-size:11px;line-height:1.8;color:var(--c-body);
  border:1px solid var(--line-2);border-radius:12px;padding:14px 16px;
  background:var(--code-bg);overflow-x:auto;white-space:pre;tab-size:2}
pre.tree b{font-weight:600;color:var(--c-text)}
pre.tree .cm{color:var(--c-placeholder)}
pre.tree .ac{color:var(--c-accent-text)}

.rules{display:grid;grid-template-columns:1fr 1fr;gap:14px;margin-top:20px}
.rule{padding:18px 20px;border:1px solid var(--line-2);border-radius:16px;
  background:var(--glass);
  transition:border-color var(--t-dur) var(--t-ease),background var(--t-dur) var(--t-ease)}
.rule:hover{border-color:var(--c-border-i);background:var(--card)}
.rule h3{display:flex;align-items:center;gap:8px;font-size:13.5px;font-weight:700;
  color:var(--ink)}
.rule h3::before{content:"";width:6px;height:6px;border-radius:50%;background:var(--blue);
  flex:none}
.rule p{font-size:12.5px;line-height:1.75;color:var(--muted);margin-top:6px;text-wrap:pretty}
.rule code{font-family:var(--mono);font-size:11.5px;color:var(--blue-text);
  background:var(--c-accent-soft);border-radius:4px;padding:1px 5px}

footer{margin-top:64px;padding:22px 0 0;border-top:1px solid var(--line);
  display:flex;flex-wrap:wrap;justify-content:space-between;gap:10px;
  font-family:var(--mono);font-size:10.5px;color:var(--muted)}
footer a{color:var(--muted);text-decoration:none;border-bottom:1px solid transparent;
  transition:color var(--t-dur) var(--t-ease),border-color var(--t-dur) var(--t-ease)}
footer a:hover{color:var(--blue-text);border-color:var(--line-2)}

@media (max-width:1080px){
  .page{padding:12px 20px 64px}
  .topbar{position:static;flex-wrap:wrap;gap:6px 12px}
  .topbar.is-stuck{border-radius:16px}
  .toc{order:3;width:100%;margin-left:0;padding-top:2px}
  section{scroll-margin-top:24px}
  .figure-hint{display:block}
  .hero{padding:36px 28px 26px}
  .stats{grid-template-columns:1fr 1fr}
  .disk,.rules{grid-template-columns:1fr}
}
@media (max-width:640px){
  .page{padding:10px 14px 52px}
  .top-link{display:none}
  .toc{flex-wrap:wrap;overflow:visible}
  .hero{margin-top:20px;padding:28px 20px 20px;border-radius:22px}
  h1{font-size:34px;margin-top:11px}
  .lede{font-size:14px;line-height:1.75}
  .meta span{font-size:9.5px;padding:4px 9px}
  .stats{grid-template-columns:1fr 1fr;gap:8px;margin-top:24px;padding-top:18px}
  .stat{padding:13px 14px}
  .stat b{font-size:23px}
  .stat span{font-size:10.5px}
  section{margin-top:42px}
  h2{font-size:21px}
  .sec-note{font-size:12.5px}
  .figure{margin-top:16px;padding:10px;border-radius:16px}
  .figure svg{min-width:980px}
  .disk>div{padding:16px}
  pre.tree{font-size:10px;padding:12px}
  .rule{padding:16px}
  footer{font-size:9.5px}
}
@media print{
  .topbar{display:none}
  body{background:#fff;color:#171A20}
  .page{padding:0;max-width:none}
  .hero{box-shadow:none;border:1px solid #ddd}
  .figure{overflow:visible;box-shadow:none}
  .figure svg{min-width:0}
  section{break-inside:avoid}
}
@media (prefers-reduced-motion:reduce){
  html{scroll-behavior:auto}
  *,*::before,*::after{transition-duration:.01ms!important;animation-duration:.01ms!important}
}
"""

EARLY = """
try {
  var saved = localStorage.getItem('rabbit-site-theme');
  if (saved === 'light' || saved === 'dark') {
    document.documentElement.setAttribute('data-theme', saved);
  }
} catch (e) {}
"""

JS = """
(function(){
  var root = document.documentElement;
  var btn = document.getElementById('themeToggle');
  var label = document.getElementById('themeLabel');
  var media = window.matchMedia('(prefers-color-scheme: dark)');

  function resolvedTheme(){
    var t = root.getAttribute('data-theme');
    if (t === 'light' || t === 'dark') return t;
    return media.matches ? 'dark' : 'light';
  }

  function paintTheme(){
    var dark = resolvedTheme() === 'dark';
    var target = dark ? '浅色' : '深色';
    if (label) label.textContent = target;
    if (btn) btn.setAttribute('aria-label', '切换主题（切换到' + target + '）');
  }

  if (btn) {
    btn.addEventListener('click', function(){
      var next = resolvedTheme() === 'dark' ? 'light' : 'dark';
      root.setAttribute('data-theme', next);
      try { localStorage.setItem('rabbit-site-theme', next); } catch (e) {}
      paintTheme();
    });
  }
  if (media.addEventListener) media.addEventListener('change', paintTheme);
  paintTheme();

  var links = Array.prototype.slice.call(document.querySelectorAll('.toc a[href^="#"]'));
  var sections = links.map(function(a){
    return document.querySelector(a.getAttribute('href'));
  }).filter(Boolean);
  var topbar = document.querySelector('.topbar');
  var tick = false;

  function updateActive(){
    var y = window.scrollY + 140;
    if (topbar) topbar.classList.toggle('is-stuck', window.scrollY > 8);
    var current = null;
    sections.forEach(function(section){
      if (section.offsetTop <= y) current = section.id;
    });
    links.forEach(function(a){
      var active = a.getAttribute('href') === '#' + current;
      a.classList.toggle('is-active', active);
      if (active) a.setAttribute('aria-current', 'location');
      else a.removeAttribute('aria-current');
    });
    tick = false;
  }

  function requestActive(){
    if (tick) return;
    tick = true;
    window.requestAnimationFrame(updateActive);
  }

  window.addEventListener('scroll', requestActive, { passive: true });
  window.addEventListener('resize', requestActive);
  updateActive();
})();
"""


def build_html(d1, d2, d3):
    return f"""<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1"/>
<title>Rabbit Chat Studio · 架构图</title>
<style>{CSS}</style>
<script>{EARLY}</script>
</head>
<body>
<div class="page">

  <header class="topbar">
    <a class="brand" href="./index.html" aria-label="Rabbit Chat Studio 首页">
      <span class="brand-mark" aria-hidden="true">R</span><span>Rabbit Chat Studio</span>
    </a>
    <nav class="toc" aria-label="页内导航">
      <a href="#map">01 分层架构</a>
      <a href="#turn">02 一次对话轮</a>
      <a href="#agents">03 子智能体编排</a>
      <a href="#disk">04 磁盘与数据库</a>
      <a href="#rules">05 关键约束</a>
    </nav>
    <div class="top-actions">
      <a class="top-link" href="./index.html">← 返回首页</a>
      <button id="themeToggle" class="theme-toggle" type="button" aria-label="切换主题">
        <svg class="i-sun" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M19.1 4.9l-1.4 1.4M6.3 17.7l-1.4 1.4" stroke-linecap="round"/></svg>
        <svg class="i-moon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path d="M21 14.5A8.5 8.5 0 0 1 9.5 3 8.5 8.5 0 1 0 21 14.5Z" stroke-linejoin="round"/></svg>
        <span id="themeLabel">浅色</span>
      </button>
    </div>
  </header>

  <section class="hero" aria-labelledby="archTitle">
    <p class="eyebrow">architecture map · v{F_VER}</p>
    <h1 id="archTitle">Rabbit Chat Studio</h1>
    <p class="lede">Tauri 2 桌面客户端：React 19 前端 + Rust 后端，把任意 OpenAI 兼容 API 变成带技能、
      工具与子智能体的工作台。下图自上而下是一条调用链——界面只通过 invoke 与事件和 Rust 通信，
      所有「能做事」的能力都在后端，虚线框是项目之外的依赖。</p>
    <div class="meta">
      <span>Tauri 2 · React 19 · Rust</span>
      <span>Rust 78 文件 / 6.22 万行</span>
      <span>前端 54 文件 / 1.44 万行（.ts/.tsx）</span>
      <span>SQLite · 单文件</span>
      <span>MIT</span>
    </div>

    <div class="stats">
      <div class="stat"><b>90</b><span>Tauri 命令（invoke 入口）</span></div>
      <div class="stat"><b>45</b><span>事件通道（emit → listen）</span></div>
      <div class="stat"><b>8</b><span>SQLite 表</span></div>
      <div class="stat"><b>3</b><span>子智能体后端：llm / cli / cloud</span></div>
    </div>
  </section>

  <section id="map">
    <div class="sec-head"><span class="sec-num">01</span><h2>分层架构</h2></div>
    <p class="sec-note">九个层次，每一层只依赖它下面的那一层。想读懂这个项目，先看四个文件：
      <code style="font-family:var(--mono);font-size:12px">lib.rs</code>（状态与装配）、
      <code style="font-family:var(--mono);font-size:12px">ipc/</code>（命令层）、
      <code style="font-family:var(--mono);font-size:12px">events.rs</code>（事件契约）、
      <code style="font-family:var(--mono);font-size:12px">llm_complete/</code>（对话主循环）。</p>
    <p class="figure-hint">左右滑动查看完整架构图</p>
    <div class="figure" role="region" aria-label="分层架构图，可横向滚动" tabindex="0">
{d1}
    </div>
    <ul class="legend">
      <li><span class="sw sw--core"></span>核心入口（先读这几个）</li>
      <li><span class="sw"></span>项目内模块</li>
      <li><span class="sw sw--ext"></span>外部依赖</li>
      <li><span class="sw sw--accent"></span>主链路 / 循环</li>
    </ul>
  </section>

  <section id="turn">
    <div class="sec-head"><span class="sec-num">02</span><h2>一次对话轮</h2></div>
    <p class="sec-note">一轮 = 多次上游请求。工具结果必须紧邻它的
      <code style="font-family:var(--mono);font-size:12px">assistant(tool_calls)</code>，
      所以 mid-turn 插话只在「轮首」这个唯一安全边界注入，上下文压缩也只在这里做。</p>
    <p class="figure-hint">左右滑动查看完整架构图</p>
    <div class="figure" role="region" aria-label="一次对话轮的请求流水线，可横向滚动" tabindex="0">
{d2}
    </div>
  </section>

  <section id="agents">
    <div class="sec-head"><span class="sec-num">03</span><h2>子智能体编排</h2></div>
    <p class="sec-note">规划器把一条请求拆成若干 Task，交给三类后端并行执行；交换文件走
      <code style="font-family:var(--mono);font-size:12px">.data/tmp/agents</code>
      这个中转区，而不是塞进答案，监督者只在旁边观察、不碰文件。</p>
    <p class="figure-hint">左右滑动查看完整架构图</p>
    <div class="figure" role="region" aria-label="子智能体编排图，可横向滚动" tabindex="0">
{d3}
    </div>
  </section>

  <section id="disk">
    <div class="sec-head"><span class="sec-num">04</span><h2>磁盘与数据库</h2></div>
    <p class="sec-note">应用数据与工作区状态分开存放：工作区可以切换，
      <code style="font-family:var(--mono);font-size:12px">.data</code>
      跟着工作区走，于是同一份配置能开多个互不干扰的项目。</p>
    <div class="disk">
      <div>
        <h3>&lt;app data&gt;/</h3>
        <p>应用自己的文件，与工作区无关</p>
        <pre class="tree"><b>config.json</b>          <span class="cm"># 30 个配置字段：模型 / 主题 / 工作区 / 守卫阈值</span>
<b>mcp_servers.json</b>    <span class="cm"># 用户面板维护的 MCP 花名册</span>
<b>sub_agents.json</b>     <span class="cm"># 子智能体清单</span>
<b>agents/</b>             <span class="cm"># llm 型 agent 的 markdown 定义 + index.yaml</span>
<b>shadow/</b>             <span class="cm"># 每个窗口一份 config fork</span>
<b>workspace/</b>          <span class="cm"># 默认工作区</span>
<b>app-日期.log</b>     <span class="cm"># 日志，按 log_retention_days 清理</span></pre>
      </div>
      <div>
        <h3>&lt;workspace&gt;/.data/</h3>
        <p>随工作区走的隐藏状态，不自动创建的一律按需生成</p>
        <pre class="tree"><b>chat.db</b>              <span class="cm"># history · session_meta · session_summaries</span>
                       <span class="cm"># api_requests · interaction_log · agent_missions</span>
                       <span class="cm"># agent_tasks · agent_bus_messages</span>
<b>memory/</b>             <span class="cm"># user/ · repo/ · evolution/（session 在内存）</span>
<b>todos/</b>              <span class="cm"># 任务清单</span>
<b>skills/</b>             <span class="cm"># 技能唯一根，每个技能一个 skill.md</span>
<b>skills.status</b>       <span class="cm"># 启用状态的唯一真源</span>
<b>scripts/</b>            <span class="cm"># run_cmd 脚本库（审批 + 预览）</span>
<b>mcp/ + mcp.conf</b>     <span class="cm"># 自建 MCP 服务器</span>
<b>tmp/agents/&lt;sid&gt;/&lt;batch&gt;/</b>  <span class="cm"># 子智能体交换区，随会话删除</span>
<b>timers.json</b>         <span class="cm"># 未到点的 delay timer</span></pre>
      </div>
    </div>
  </section>

  <section id="rules">
    <div class="sec-head"><span class="sec-num">05</span><h2>关键约束</h2></div>
    <p class="sec-note">这些是读代码时最容易踩空的地方，也是这个架构真正的形状。</p>
    <div class="rules">
      <div class="rule">
        <h3>三个执行工具，三种边界</h3>
        <p><code>file_actions</code> 只能在工区内（<code>chat.db</code> 例外）；
           <code>run_cmd</code> 只能跑一个 PATH 里的程序；<code>run_shell</code> 能到任意位置，
           但先过语法闸门。</p>
      </div>
      <div class="rule">
        <h3>风险七级，处置不同</h3>
        <p>L0/L1 人工复核（≥90 强制拒绝）· L2/L3 警告 + 确认 · L4 放行 + 审计 ·
           L5/L6 直接放行。确认可被 <code>auto_accept_confirm_kinds</code> 按类别放开。</p>
      </div>
      <div class="rule">
        <h3>一轮 = 多次请求</h3>
        <p>带 <code>tool_calls</code> 的 assistant 消息必须紧邻它的 tool 结果，所以注入只发生在
           轮首；窗口已关的插话由前端丢掉并作为下一轮重发。</p>
      </div>
      <div class="rule">
        <h3>上下文四层压缩</h3>
        <p>结构化摘要（用量 0.8）· 工具台账（每轮 name(args)→结果）· 摘要接管
           <code>session_summaries</code> · 预判 90% + 反应式重试；压缩失败自动退回机械摘要，
           永远不会因此中断一次对话。</p>
      </div>
      <div class="rule">
        <h3>技能只有一个根</h3>
        <p><code>skill.md</code> 所在目录即根，<code>..</code> 一律拒绝。技能文件夹消失后
           记录仍留在 <code>skills.status</code>，只是不再进模型。</p>
      </div>
      <div class="rule">
        <h3>交换区不清理</h3>
        <p><code>.data/tmp</code> 刻意不进应用状态备份——它是暂存区，不是状态；直接放在
           <code>tmp/</code> 的粘贴文件 24 小时后被扫掉，<code>agents/</code> 下的批次在子目录里，
           扫不到，随会话删除。</p>
      </div>
      <div class="rule">
        <h3>单实例 + shadow 窗口</h3>
        <p>一个进程一个实例（<code>instance.rs</code>），每个窗口在
           <code>shadow/</code> 下拿一份配置 fork，互不覆盖。</p>
      </div>
      <div class="rule">
        <h3>自进化的护栏</h3>
        <p>维护轮可改 skills 与 memory，但 <code>chat.db</code> 与 <code>skill.md</code>
           受保护：<code>file_actions</code> 只能读、只能写辅助文件，
           <code>delete/rename/move</code> 被拒绝。</p>
      </div>
    </div>
  </section>

  <footer>
    <span>依据 v{F_VER} 源码实测：{F_CMD} 命令 · {F_EVT} 事件 · {F_TBL} 表 · {F_FILES} 个 Rust 文件</span>
    <span>配色与版式取自 <a href="./index.html">Rabbit Chat Studio</a> · <a href="https://github.com/xlbbb-cn/ai-chat" target="_blank" rel="noopener noreferrer">GitHub</a> · MIT</span>
  </footer>

</div>
<script>{JS}</script>
</body>
</html>
"""


def main():
    d1 = diagram_layers()
    d2 = diagram_turn()
    d3 = diagram_agents()
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(build_html(d1, d2, d3), encoding="utf-8")
    print("wrote", OUT, OUT.stat().st_size, "bytes")


if __name__ == "__main__":
    main()
