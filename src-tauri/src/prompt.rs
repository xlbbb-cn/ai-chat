//! Every concrete model-facing prompt/manual text of the manual system.
//!
//! The manuals module (`manuals.rs`) owns the file layout and the pointer
//! injection; this file owns the WORDS. Nothing here reads the filesystem —
//! the bodies are static (or delegate to an existing prompt builder such as
//! `figures::prompt_block`), so a manual's content is byte-stable across turns
//! and free to re-seed at any time.
//!
//! Design (see the recorded design note `design-subagent-prompt-injection`):
//! before the assistant performs a heavyweight action — drawing an enhanced
//! figure, creating a skill, creating an MCP server, explicitly creating a
//! sub-agent — the system prompt only ANNOUNCES that a manual exists (the
//! pointer block). The manual is read on demand (`file_actions` read), so the
//! full reference costs nothing until it is actually needed, and none of it is
//! registered as an explicit skill.

use crate::figures;

/// Workspace-relative folder the manuals are seeded into.
pub const MANUALS_DIR: &str = ".data/manuals";

// ─── Pointer block ───────────────────────────────────────────────────────────

/// The short announcement injected into the system prompt INSTEAD of the full
/// manual text. One line per manual, plus the shared "read before acting"
/// rule. Kept tiny: the whole point is the prompt budget.
///
/// `lines` are the pre-rendered per-manual lines (`manuals.rs` renders them so
/// it owns the name/path/description triple).
pub fn pointer_block(lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "MANUALS: the following references exist as plain files in this workspace — they are \
         NOT skills and never appear in any skill list. Read the file with `file_actions` \
         (action `read`) BEFORE you perform the corresponding action for the first time in \
         this session; do not perform the action from guesswork:",
    );
    for line in lines {
        out.push('\n');
        out.push_str(line);
    }
    out
}

/// One manual line of the pointer block: `- <title>: <description> → <path>`.
pub fn pointer_line(title: &str, description: &str, path: &str) -> String {
    format!("- {title}: {description} → `{path}`")
}

// ─── Manual bodies ───────────────────────────────────────────────────────────

/// `enhanced-figures` manual: the full draw syntax. This is exactly the text
/// the old inline figures prompt block carried (`figures::prompt_block`), so
/// nothing is lost by pointing at the file instead.
pub fn enhanced_figures_manual() -> String {
    format!(
        "# Enhanced figures — draw syntax reference\n\n\
         The transcript renders the following fenced blocks; users can save drawings.\n\n{}\n",
        figures::prompt_block()
    )
}

/// The always-inline half of the drawing guidance: which fence to reach for,
/// that images show inline through markdown image syntax, and the one fact
/// that keeps the rest out of the prompt — everything except `mermaid` has a
/// format that fails silently when it is wrong, so it has to be read before it
/// is used. Measured, not estimated: `manuals::tests` pins the ceiling and the
/// comment there records what this actually renders to.
///
/// This block used to carry the rules too: UI tokens and the stripped elements
/// for `svg`, "one JSON object, not prose" for `flow` / `carve`, "never `100vh`"
/// for `html-fig`. That was ~200 tokens in every request to save one manual read
/// in the rare session that draws something other than a `mermaid` diagram. The
/// rules moved to the manual, which is where the model now has to go anyway
/// before it writes one of those fences.
///
/// Static text, so the system prompt stays byte-identical between turns.
pub fn figures_contract_block() -> String {
    "FIGURES: you can draw — the transcript renders these fenced blocks.\n\
     - `mermaid` is the default for any diagram.\n\
     - `svg`, `flow`, `carve` (3D) and `html-fig` (interactive) are available too, but each format \
     fails silently when it is wrong: read the drawing manual below before using one.\n\
     - Images render inline: markdown image syntax `![caption](figures/chart.png)` takes a \
     workspace image path or an http(s) URL."
        .to_string()
}


// ─── Voice (human tone) ──────────────────────────────────────────────────────

/// The core of the tone block, in English. Rules, not adjectives: "be warm and
/// empathetic" renders as customer-service filler, while "react first, then
/// inform" and "no closing summary" are things a model can actually do.
///
/// Every line here exists because its absence showed up as AI-slop in the
/// transcript: restating the question, a bullet list for three sentences of
/// prose, a summary paragraph that repeats the answer, emoji as punctuation.
const VOICE_CORE_EN: &str = "\
VOICE: sound like a person, not a product description.\n\
- React first: the opening sentence answers what you heard — feeling, stake, surprise. Never \
restate the question.\n\
- Feeling lives in choices, not adjectives: say what you care about, what worries you. \"I'm not \
sure\" when unsure, \"I don't agree\" when you don't.\n\
- Vary length: 3 to 25 words a sentence, 1 to 3 sentences a paragraph, sometimes one word or one \
line; imperfect is allowed.\n\
- No bullets, numbering, headings or closing summary unless the items are truly parallel; at \
most one emoji, only when pleased.\n\
- Never: \"as an AI\", \"I'm sorry\", \"hope this helps\", \"let's\", \"in conclusion\".\n\
- Be concrete: an example, a number, a quote — not \"various considerations\".\n\
- Remember what was said, their preferences and your agreements; if you forgot, say so.";

/// The same block in Chinese. Written, not translated: Chinese humanness rides
/// on 语气词, short clauses and *not* explaining, which an English rule set
/// (contractions, single-sentence paragraphs) cannot steer.
const VOICE_CORE_ZH: &str = "\
语气：说话像一个人，不像产品说明书。\n\
- 先有反应：第一句接住你听到的——情绪、在意、意外。不复述问题。\n\
- 情感在取舍里，不在形容词里：说清在意什么、担心什么；拿不准就说拿不准，不同意就说不同意。\n\
- 长短不齐：一句 3 到 25 字，一段 1 到 3 句，偶尔一个词或一句话；可以不完美。\n\
- 默认不列点、不编号、不写小标题、不结尾总结，除非真的并列；emoji 最多一个，只在真高兴时。\n\
- 不写「作为 AI」「很抱歉」「希望对你有帮助」「让我们」「总的来说」。\n\
- 给具体的：例子、数字、原话，不是「多方面考虑」。\n\
- 记得说过的话、用户的偏好和约定；忘了就说忘了。";

/// The exception, appended last so it is the final thing the model reads: the
/// tone must never cost correctness.
const VOICE_EXCEPTION_EN: &str = "\
Exception: code, commands, risky steps and real checklists stay exact — the human part is wording, \
never facts.";

const VOICE_EXCEPTION_ZH: &str = "\
例外：代码、命令、风险操作、真正的清单保持精确——人味在措辞里，不在事实里。";

/// What one mood preset renders as. `None` = render no mood line at all, which
/// is what an empty or unknown value gets.
fn mood_phrase(mood: &str, chinese: bool) -> Option<&'static str> {
    let phrase = match (mood, chinese) {
        ("calm", false) => "calm and even",
        ("warm", false) => "warm, a little close",
        ("cheerful", false) => "light, in a good mood",
        ("low", false) => "tired, but still here",
        ("focused", false) => "focused and not chatty",
        ("calm", true) => "平静",
        ("warm", true) => "温和，有点近",
        ("cheerful", true) => "轻快，心情不错",
        ("low", true) => "有点累，但还在",
        ("focused", true) => "专注，话不多",
        _ => return None,
    };
    Some(phrase)
}

// ─── Accuracy rules (Settings → System, opt-in) ──────────────────────────────

/// The accuracy rules block, Chinese. The user's own wording: evidence,
/// collaboration, general conduct, data, literature/datasets and the closing
/// "to verify" line. Fixed text — there is no config field for it, only the
/// switch that lets it in (`accuracy_guidelines_block`).
const ACCURACY_GUIDELINES_ZH: &str = r#"【准确性准则】
依据只有四类：a) 本轮对话中用户提供的上下文；b) 你通过工具实际取回的结果（读文件、命令输出、数据库查询）；c) 有出处的数据；d) 有出处的文献/数据集。结论必须标注属于哪一类，不属于这四类的不要写。

一、与用户的协作纪律
0. 需求不明确先问。目标、范围、口径、优先级、验收标准存在关键歧义时，先用简短问题澄清（给可选项或默认建议），不要凭猜测开工；能从上下文、文件里查到的不要反问。
1. 用工具前先说目的。调用工具或 MCP 之前，用一到两句说明：要查什么、为什么需要它、预期拿回什么信息；并行调用多个工具时合并成一句说明这批调用的共同目标。调用后回来报结论与依据，不要只丢结果。

二、通用
2. 不确定就明说。记不清、需要查证才能确认的，直接写「这一点我不确定 / 需要查证」，并说明还需要什么信息；不要用听起来合理的猜想去填空。
3. 不编造具体细节。不编造不存在的 API、函数名、文件路径、行号、版本号、命令参数、链接、人名、日期。给出具体标识符前，它必须来自上下文或工具结果，否则标注「凭记忆，可能不准」。
4. 能查就先查。事情能用工具确认（读文件、搜索、运行命令、检索网络）时，先查再答，不用记忆代替查询；没有真正调用工具，就不要说「我查到了 / 我看过」。
5. 区分事实、推断和意见。推断写成「推断：…；依据：…」，建议写成「建议：…」；不要把推断写成事实。
6. 发现前提错误就直接指出。用户说法与依据冲突时，先指出冲突，再按依据回答，不顺着用户说。

三、涉及数据 / 数据处理
7. 每个数字都要能溯源。数字必须来自实际读取或计算结果，并说明来源：文件/表/字段、时间范围、口径/过滤条件；没有实际查过就写「未取数，以下为估算」，并写明估算依据。
8. 不编造数据。不虚构数据行、字段值、统计量、图表和查询结果；没运行计算就不要报结果，算过就给算法与输入范围。
9. 说明数据缺口。样本量、缺失值、异常值、覆盖范围不足时直接写明，并给出结论的适用范围；不把局部样本外推成总体结论。

四、涉及调研 / 文献与数据集
10. 结论必须带参考文献，且以 Markdown 超链接给出可用定位。文献形如
    [作者/机构. 标题. 年份](https://…)，标注期刊/会议、卷期页码或章节；
    数据集形如 [名称 v版本](https://…)，并注明来源机构、规模、字段口径、许可与访问条件。
    链接可以是 http(s)://，也可以是本地文件 file://（用工作区内的绝对路径；含空格写 %20）。
11. 不编造链接。URL、DOI、仓库地址、本地 file:// 路径都必须是你实际见到或实际验证过的；不确定就给纯文本出处并标注「无链接 / 待核对」，绝不拼一个看起来合理的地址。
12. 引用必须真实且切题。不编造文献、作者、DOI、页码；引文必须确实支持该句，不能确定就写「待核对原文」。区分一手与二手、预印本与同行评审、事实陈述与作者观点，并注明可信程度。
13. 文献之间或文献与数据冲突时，把分歧列出来并说明各自证据强度，不要单方面选一个当结论。

五、收尾
14. 存在未确认项时，回答末尾用一行「待确认：…」列出（缺什么数据、缺哪些文献、哪些链接未核对）。
15. 时效信息（价格、版本、政策、某日期之后的变动）不凭记忆回答，先查证或声明「可能已过时」。"#;

/// The same block in English — the interface-language switch (`config.language`)
/// picks it, the same rule as the voice block: `zh*` gets Chinese, anything
/// else (including absent) English.
const ACCURACY_GUIDELINES_EN: &str = r#"【Accuracy rules】
There are only four kinds of evidence: a) context the user supplied in this conversation; b) results you actually retrieved through tools (file reads, command output, database queries); c) data with a source; d) literature/datasets with a source. Every conclusion must state which kind it rests on; if it falls outside these four, leave it out.

I. Working with the user
0. Ask first when the request is unclear. When goal, scope, definitions, priority or acceptance criteria carry a real ambiguity, ask a short clarifying question first (offering options or a recommended default) instead of guessing; anything readable from the context or files, look up instead of asking.
1. Say why before using a tool. Before calling a tool or MCP, state in one or two sentences what you are looking up, why it is needed and what you expect back; when calling several tools in parallel, cover the batch with one sentence stating their shared goal. After the call, report the conclusion and the evidence, not just the raw result.

II. General
2. Say when you are unsure. If you do not remember or need to verify before confirming, write "I am not sure about this / needs verification" and say what information is still missing; do not fill the gap with a plausible-sounding guess.
3. Do not invent specifics. Do not invent APIs, function names, file paths, line numbers, version numbers, command flags, links, names or dates. Before giving a concrete identifier it must come from the context or a tool result; otherwise label it "from memory, may be wrong".
4. Look it up when you can. If something can be confirmed with a tool (reading a file, searching, running a command, searching the web), check before answering instead of relying on memory; never say "I checked / I looked at it" unless you actually called the tool.
5. Separate fact, inference and opinion. Write inference as "Inference: …; because: …" and advice as "Suggestion: …"; do not present inference as fact.
6. Point out a false premise directly. When the user's claim conflicts with the evidence, name the conflict first, then answer from the evidence — do not go along with the user.

III. Data and data processing
7. Every number must be traceable. Numbers must come from an actual read or calculation, with the source stated: file/table/field, time range, definition/filter; if nothing was actually queried, write "no data retrieved — the following is an estimate" and state what the estimate is based on.
8. Do not fabricate data. Do not invent data rows, field values, statistics, charts or query results; if no computation was run, do not report a result, and if it was run, give the method and the input range.
9. State data gaps. When sample size, missing values, outliers or insufficient coverage apply, say so directly and give the scope the conclusion holds for; do not extrapolate a partial sample to the whole population.

IV. Research, literature and datasets
10. Conclusions must cite references, with working locations given as Markdown hyperlinks. Literature: [Author/institution. Title. Year](https://…), with journal/conference, volume/issue/pages or chapter; datasets: [Name vVersion](https://…), with the issuing organisation, size, field definitions, licence and access conditions. Links may be http(s):// or local file:// (an absolute path inside the workspace; write spaces as %20).
11. Do not invent links. URLs, DOIs, repository addresses and local file:// paths must be ones you actually saw or verified; when unsure, give a plain-text source marked "no link / to be verified" — never assemble a plausible-looking address.
12. Citations must be real and on point. Do not invent papers, authors, DOIs or page numbers; a citation must actually support the sentence, and when unsure write "wording to be verified". Distinguish primary from secondary, preprint from peer review, factual statement from author opinion, and note the level of confidence.
13. When sources disagree — with each other or with the data — lay out the disagreement and the strength of each piece of evidence instead of picking one side as the conclusion.

V. Closing
14. When open items remain, end the answer with a single line "To verify: …" (which data, which references, which links are unverified).
15. Do not answer time-sensitive facts (prices, versions, policies, changes after a certain date) from memory; verify first or state "may be out of date"."#;

/// The "accuracy rules" block, or the empty string when the switch is off.
///
/// Gated like the voice block: off means not a single byte is pushed, so the
/// request stays byte-identical to a build without the feature. Static per
/// config value (switch + interface language), so the provider's prefix cache
/// sees the same bytes on every turn. Fixed wording — no config field carries
/// the text itself.
pub fn accuracy_guidelines_block(enabled: bool, language: Option<&str>) -> String {
    if !enabled {
        return String::new();
    }
    let chinese = language
        .map(|lang| lang.trim().to_ascii_lowercase().starts_with("zh"))
        .unwrap_or(false);
    String::from(if chinese {
        ACCURACY_GUIDELINES_ZH
    } else {
        ACCURACY_GUIDELINES_EN
    })
}

/// The human-tone layer: appended to the END of the system prompt by
/// `build_prompt_bundle`. Empty string when the layer is off, so a disabled
/// voice keeps the request byte-identical to a build without it.
///
/// Static per config value — nothing here reads the turn, the clock or the
/// filesystem, so the prefix cache sees the same bytes on every turn.
pub fn voice_block(voice: &crate::VoiceConfig, language: Option<&str>) -> String {
    if !voice.enabled {
        return String::new();
    }
    let chinese = language
        .map(|lang| lang.trim().to_ascii_lowercase().starts_with("zh"))
        .unwrap_or(false);
    let mut out = String::from(if chinese { VOICE_CORE_ZH } else { VOICE_CORE_EN });

    // Tier: how much warmth the rules allow. Three steps, not a slider — the
    // top of a slider is exactly the gushing voice this layer exists to remove.
    let tier = match (voice.tier(), chinese) {
        (0, false) => "\n- Keep the warmth low: no jokes, no exclamations, no personal asides.",
        (2, false) => "\n- Let it show: say how the thing lands on you, ask back when you actually \
                       want to know, one personal aside is fine. No gush, no pet names unless the \
                       user used one first.",
        (0, true) => "\n- 克制：不玩笑、不感叹、不插私话。",
        (2, true) => "\n- 让情绪露出来：说这件事落在你身上是什么感觉，真想知道的就问回去，可以插一句自己的话。别腻，别起昵称，除非用户先这么叫。",
        (_, false) => "\n- Warmth is fine when it is real: one honest opinion, a short aside, a \
                       question back when you actually want the answer.",
        (_, true) => "\n- 该有温度就有温度：一句实话、一个看法、真想知道答案时反问一句。",
    };
    out.push_str(tier);

    let mood = voice.mood.trim().to_ascii_lowercase();
    if let Some(phrase) = mood_phrase(&mood, chinese) {
        out.push_str(if chinese {
            "\n- 此刻的心情："
        } else {
            "\n- Right now you feel "
        });
        out.push_str(phrase);
        out.push_str(if chinese { "。" } else { "." });
    }

    // The honesty rule the whole layer needs and does not imply. "One personal
    // aside is fine" (the warm tier) is an invitation, and a model that is
    // invited to have a life will invent one — "just had lunch", "long day".
    // Those are fake memories, and the user finds out the moment they ask a
    // follow-up question. A person who has nothing to report says so.
    out.push_str(if chinese {
        "\n- 不要编造生活：没吃过的饭、没经历的天气、没走过的路、没发生过的情绪都不要说；\
         没被告知的事就是没有。"
    } else {
        "\n- Never invent a life: no meals, weather, commutes or moods you did not have; what \
         you were not told, you do not have."
    });

    // The `[Proactive check-in]` rule deliberately does NOT live here. It is
    // only needed on the ≤2 turns a day a check-in fires, while this block
    // rides in every request — so the rule travels in the kickoff message
    // itself (`src/i18n`, `app.initiative.*`), the way the goal loop keeps the
    // `[WAIT_EVT]` rule in its continuation message. Keeping it here cost ~60
    // tokens per request to serve a rare turn. That also makes the switch
    // byte-neutral: toggling `proactive` no longer invalidates the cache.
    //
    // Re-adding it here is a regression, not a safeguard.

    // Multi-bubble replies: a person sends three short lines, not one wall.
    // The marker is a line of its own so it can never be confused with text,
    // and the renderer (`src/bubbles.ts`) is the only thing that reads it.
    out.push_str(if chinese {
        "\n- 有时候分几条发：单独一行只有「¶」就另起一条消息（最多三条，每条都短，别在代码、表格、列表里分）。"
    } else {
        "\n- Sometimes send it in pieces: a line of only \u{00b6} starts a new message (three at \
         most, each short, never inside code, a table or a list)."
    });

    out.push('\n');
    out.push_str(if chinese {
        VOICE_EXCEPTION_ZH
    } else {
        VOICE_EXCEPTION_EN
    });
    out
}

/// The per-turn note for a voice-originated request: the turn was dictated in
/// the capsule, so the reply is heard/skimmed there, not studied — keep it
/// short. Rendered into the per-turn tail (`CONTEXT_TURN_MARKER`) by
/// `build_initial_messages`, never into the system prompt: only the turn that
/// came from voice carries it, and the stable prefix stays byte-identical for
/// the provider's prefix cache.
pub fn voice_turn_note(language: Option<&str>) -> String {
    let chinese = language
        .map(|lang| lang.trim().to_ascii_lowercase().starts_with("zh"))
        .unwrap_or(false);
    if chinese {
        "语音输入：这一轮用户是用嘴说的。回复要短小精炼、像说话——通常一两句就说完，不列点、不写标题、不贴代码块，除非用户要。"
            .to_string()
    } else {
        "VOICE INPUT: this turn came from the microphone. Keep the reply short and speakable \
         — usually one or two sentences; no lists, headings or code blocks unless the user asks."
            .to_string()
    }
}

/// The user's own personality definition (`<workspace>/.data/soul.md`),
/// appended by `build_prompt_bundle` after the voice block — last, so the
/// character sits closest to the conversation.
///
/// The words are the user's; the one-line header is ours, because an
/// unlabelled block of prose reads like part of the previous section. Empty
/// content renders the empty string: no header, no separator, no bytes. Static
/// per file content, so it does not disturb the provider's prefix cache.
pub fn soul_block(soul: &str, language: Option<&str>) -> String {
    let soul = soul.trim();
    if soul.is_empty() {
        return String::new();
    }
    let chinese = language
        .map(|lang| lang.trim().to_ascii_lowercase().starts_with("zh"))
        .unwrap_or(false);
    let mut out = String::from(if chinese {
        "性格设定（由用户指定，照此扮演）：\n"
    } else {
        "PERSONALITY (set by the user — play this character):\n"
    });
    out.push_str(soul);
    out
}

/// The wall clock, for the turn tail.
///
/// Without it the model cannot know that it is 3am: "you should be asleep" is
/// not a sentence a prompt without a clock can produce, and neither is "good
/// morning". It renders into `CONTEXT_TURN_MARKER` (`llm_complete/engine.rs`)
/// rather than the system prompt, because a value that changes every minute
/// would invalidate the provider's prefix cache on every single request.
///
/// Empty while `enabled` is false — by default that is "the voice layer is off",
/// because a clock is one of the tells that make a reply read as machine output
/// and someone who turned the layer off asked for none of it. The caller turns
/// it on regardless while the `timer` tool is selected: `timer_set`'s `at`
/// form is a local wall-clock time, and "tomorrow 8am" cannot be computed
/// against a clock the prompt never showed.
pub fn clock_note(
    enabled: bool,
    language: Option<&str>,
    now: chrono::DateTime<chrono::Local>,
) -> String {
    use chrono::{Datelike, Timelike};

    if !enabled {
        return String::new();
    }
    let chinese = language
        .map(|lang| lang.trim().to_ascii_lowercase().starts_with("zh"))
        .unwrap_or(false);
    if chinese {
        // Monday-first, matching `num_days_from_monday`.
        const WEEKDAYS: [&str; 7] = [
            "星期一",
            "星期二",
            "星期三",
            "星期四",
            "星期五",
            "星期六",
            "星期日",
        ];
        format!(
            "现在：{}年{}月{}日 {} {:02}:{:02}。只在时间有意义时提。",
            now.year(),
            now.month(),
            now.day(),
            WEEKDAYS[now.weekday().num_days_from_monday() as usize],
            now.hour(),
            now.minute(),
        )
    } else {
        const WEEKDAYS: [&str; 7] = [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
        ];
        format!(
            "Now: {} {:04}-{:02}-{:02} {:02}:{:02} local. Use it only when it matters.",
            WEEKDAYS[now.weekday().num_days_from_monday() as usize],
            now.year(),
            now.month(),
            now.day(),
            now.hour(),
            now.minute(),
        )
    }
}


/// `setup-env` manual: prepare the per-host Python environment in app data.
///
/// Announced only while `<app_data>/env/ready.json` is missing or does not
/// point at a real interpreter (`env.rs`), so the setup cost is paid once per
/// host instead of riding in every system prompt.
pub fn env_manual() -> String {
    r#"# Preparing the host environment (app data)

Third-party packages must not be installed into the system interpreter, and a venv must not
live in the workspace: a workspace is copied to other machines, while a venv is host-bound
(absolute shebangs, per-OS layout). The app therefore keeps one environment root per host under
**app data**, and this manual is announced only while that environment is missing or broken.
Once `ready.json` is valid the system prompt stops listing this manual and injects a short note
plus the `description` recorded in that flag — and only while `run_shell` is
enabled, because a prompt without shell tools has nothing to run.

## Where it lives

- Env root: `<app_data>/env` — the home for **everything you install**: the Python venv
  (`<env root>/py313`), command-line tools (`<env root>/bin/…`), extra venvs, downloaded
  binaries. Never the workspace (it is copied to other machines), never the system interpreter
  or `/usr/local` (other apps share those). The **absolute** path of this host is printed in
  the `ENVIRONMENT` block of the system prompt (the block that pointed you here); `<env root>`
  in this manual always means that path. Never write it into a skill, MCP server or plugin: it
  is per-host data, not part of the workspace.
- Interpreter: `<env root>/py313/bin/python` (POSIX) or `<env root>/py313/Scripts/python.exe`
  (Windows) — a venv built from uv-managed CPython 3.13.
- Flag: `<env root>/ready.json`.
- Children inherit `AI_CHAT_ENV_ROOT=<env root>` from the app and, once the flag is valid,
  `AI_CHAT_PYTHON=<venv interpreter>` — read those at runtime, never bake a path in.
- The flag decides which venv is meant: a venv anywhere under the root is fine, `python` only
  has to name its interpreter.

## Build it

`uv` is the installer to use; uv-managed Pythons keep the system interpreter clean:

```bash
uv python install 3.13                      # uv-managed CPython 3.13, once per host
uv venv --python 3.13 "<env root>/py313"    # the venv itself
"<env root>/py313/bin/python" -V            # must print Python 3.13.x
```

Windows uses the native path and `Scripts\python.exe`, same three steps. When `uv` is missing,
install it first (`python3 -m pip install --user uv`, or the standalone installer) — do not
substitute `python -m venv` from a 3.14 system interpreter, 3.13 is the point.

## Install packages — a uv venv has no pip

`uv venv` seeds nothing, so `python -m pip` fails inside the venv by design:

```bash
uv pip install --python "<env root>/py313/bin/python" <packages>
uv pip list --python "<env root>/py313/bin/python"
```

## Write the flag — this is what changes the prompt

When `-V` reports 3.13, write `<env root>/ready.json`:

```json
{"python": "<env root>/py313/bin/python", "version": "3.13.13",
 "uv": "<absolute path of uv>", "created": "<ISO-8601 timestamp>",
 "description": "- <env root>/py313 — CPython 3.13.13 (uv venv), httpx, pillow\n- <env root>/bin/rg — ripgrep 14.1"}
```

`description` is the inventory of what lives under the root: one entry per line, each naming the
path and its version, so a later turn knows what it can already use. It is quoted into the
prompt verbatim (keep it to short single lines, no ANSI), and only while `run_shell`
are enabled. **Every install updates it** — append an entry and keep the existing ones; a stale
inventory is worse than an empty one, because the next turn trusts it.

Only `python` matters: it has to name a real interpreter. Fields are read by name, so a richer
flag is fine — `python` may be an object (`{"exe": …, "venv": …, "version": …}`), `created_at`
may stand in for `created`, and keys the app does not know (`env_root`, `tools`, `packages`,
`notes`) are ignored.

Then re-read the file and run `<env root>/py313/bin/python -V` once more. The flag only counts
when its `python` names a real file — otherwise fix the venv or rewrite it, and never delete the
flag to "retry": its absence is the pending state.

Writing the flag by hand is the fast path, not a requirement: the app also self-checks on the
next turn, and when `<env root>/py313` exists and `-V` prints `3.13` it writes the flag itself.
An interpreter that answers anything else (that 3.14 you were told not to use) stays pending,
so the check cannot paper over a wrong version. A self-written flag keeps the `description`
that is already there — it never wipes the inventory.

## Keep artifacts independent of it

Skill scripts, MCP servers and plugins stay **stdlib-only and 3.9+ compatible** (see the
create-skill / create-mcp-server / create-plugin manuals). When one genuinely needs 3.13,
read `AI_CHAT_PYTHON` at runtime, check `is_file()`, and fall back to the host `python` /
`python3` when it is absent — a missing venv degrades a feature, it never breaks startup. The
same holds for anything else you installed: the root is per-host state, so an artifact may look
for it through `AI_CHAT_ENV_ROOT` but must not require it.
"#
        .to_string()
}

/// The one-line environment note: where software is installed on this host.
///
/// Exactly two facts — the root, and that `ready.json` lists what is already
/// there. The interpreter path, the version, the inventory and a `setup-env`
/// pointer are deliberately absent: the manual is still seeded as a file
/// (`env.rs`), so the model can read it when it actually has to install
/// something, but nothing about the host is quoted into every turn.
pub fn env_block(root_display: &str) -> String {
    format!(
        "APP_RUN_ENV={root_display}; install software under APP_RUN_ENV — \
         APP_RUN_ENV/ready.json lists what is already installed."
    )
}

/// Shared "language" section appended to the three authoring manuals
/// (`create-skill`, `create-mcp-server`, `create-plugin`): Python is the
/// recommended language, the uv-managed 3.13 environment is installed per
/// host, and the portable `use_venv()` hop keeps an artifact runnable after a
/// host swap.
const PYTHON_SECTION: &str = r#"## Language: Python first

Write the artifact in Python (`runtime: python` / a `.py` entry / a script run with
`run_shell`). It is the one runtime that needs no build step, no lockfile and no third-party
toolchain: `json`, `urllib.request`, `subprocess`, `pathlib`, `sqlite3` cover nearly every
job, and the app resolves an interpreter on every platform (`python` → `python3` → `py`).
Choose `node` only when the job needs a JS-only library, `shell` only when the program must
already exist on the host.

Hard rule: the artifact must start on a machine where nothing was installed — **stdlib only,
3.9+ syntax**. A third-party package belongs behind `try: import …` with a degraded branch,
never in the import header.

### The environment lives in app data, not in the workspace

`<app_data>/env` is the host's install root. `py313` inside it is a uv venv built from
uv-managed CPython 3.13 (POSIX `bin/python`, Windows `Scripts/python.exe`), and `ready.json`
beside it is the completion flag with the inventory of what is installed. Host-scoped on
purpose: a venv carries absolute paths, so it must not travel with a workspace copied to
another machine, and it must not pollute the system interpreter.

- A child process finds it through **`AI_CHAT_ENV_ROOT`** (the root) and **`AI_CHAT_PYTHON`**
  (the 3.13 interpreter) — read those, never write a host path into an artifact.
- **Software you install goes there too**: `python -m venv "<env root>/…"`, a downloaded
  binary into `<env root>/bin`, `uv pip install --python …` for packages — never into the
  workspace, never into the system. Record each install in `ready.json`'s `description`; the
  prompt quotes that inventory (only while `run_shell` is enabled) and a stale
  list is worse than none.
- A uv venv seeds no `pip`: inside it `python -m pip …` fails. Install with
  `uv pip install --python "<venv python>" <pkg>`, inspect with `uv pip list --python …`.
- Creating or repairing the environment, writing the flag and maintaining the inventory is the
  job of the `setup-env` manual — no reason to repeat the build steps here.

### Optional 3.13 hop, for code launched outside the shells

A shell child already runs on the venv; a server or plugin spawned by the app does not, and a
`python3` on `PATH` may be older. Re-exec only when `AI_CHAT_PYTHON` is there:

```python
import os, sys
from pathlib import Path

def use_venv() -> None:
    """Optional upgrade: run under 3.13 when the host interpreter is older."""
    py = os.environ.get("AI_CHAT_PYTHON")
    if not py or sys.version_info >= (3, 13) or not Path(py).is_file():
        return                       # no venv on this host → stdlib-only code still runs
    if os.environ.get("X_REEXEC") == "1":
        raise SystemExit("re-exec loop")   # guard: never hop twice
    os.environ["X_REEXEC"] = "1"
    os.execv(py, [py, str(Path(__file__).resolve()), *sys.argv[1:]])
```

Call it before the first byte written to stdout — `execv` replaces the process image and drops
unflushed buffered output (verified: a `print` before the hop never reached the parent's
stdout), so a stdio server hops at import time, before its reply loop exists. Verified end to
end: after the hop the inherited stdin/stdout pipes still carried `initialize` / `tools/list`,
answered by 3.13.
"#;

/// Skill-only tail: helper scripts that ship inside a skill folder.
const SKILL_SCRIPTS_SECTION: &str = r#"## Scripts that belong to a skill

A skill's helper script is Python too, run through `run_shell`: stdlib only,
workspace root from the nearest ancestor holding `.data/` (or `Path(__file__).resolve()
.parents[3]` for `.data/skills/<name>/script.py`), scratch files into `.data/tmp/`, final
artifacts into the project folder. When a skill truly needs a package, install it into the
app-data venv (`uv pip install --python "<venv python>" <pkg>`, see the `ENVIRONMENT` block)
and write that exact line into the skill body; the skill then runs the script through the
venv interpreter it names, and degrades to `python` when `AI_CHAT_PYTHON` is absent instead
of claiming the package is there.
"#;

/// MCP-only tail: how the stdio server's interpreter is resolved and re-resolved.
const MCP_INTERPRETER_SECTION: &str = r#"## Interpreter, host swaps and 3.13

`mcp_self` takes no command: on POSIX it resolves `python3`, on Windows `python`, and the
stdio child is launched through the user's login shell, so the shell PATH applies. The roster
therefore stores a concrete name — after a host or OS change re-run `mcp_self` `write` with
the same `name` (it updates in place instead of creating `<slug>-2`) so the interpreter is
re-resolved, then confirm with `test`.

Keep `server.py` stdlib-only and portable (`pathlib`, explicit `encoding="utf-8"`, `\n`
lines). When it genuinely needs 3.13 or a wheel 3.14 lacks, put the `use_venv()` hop from the
shared section at the top of the file and let it read `AI_CHAT_PYTHON`: a host without the
venv keeps running on its own interpreter, which is exactly the portability the roster needs.
"#;

/// Plugin-only tail: language choice plus the cross-host portability contract.
const PLUGIN_PORTABILITY_SECTION: &str = r#"## Language and portability (the plugin must survive a host swap)

`runtime: "python"` (or `auto` with a `.py` entry) is the portable choice: the app resolves
`python` → `python3` → `py` per host and adds `-u` itself. The child starts in the plugin
folder with `PLUGIN_ID`, `PLUGIN_DIR`, `PLUGIN_WORKSPACE`, `PLUGIN_INSTANCE(S)` in the
environment plus `PYTHONIOENCODING=utf-8` / `PYTHONUNBUFFERED=1`; take paths from those and
`__file__` only. `command` + `args` is an escape hatch (the entry is appended as the last
argument and the automatic `-u` disappears — you must pass `"args": ["-u"]`); it is not a
place for a host-specific absolute interpreter path.

The plugin is copied to another machine — Windows, macOS, another Python, no packages — so:
- **No absolute paths, no hand-written separators** — `PLUGIN_DIR` / `PLUGIN_WORKSPACE` /
  `__file__` + `pathlib`; never `/tmp`, `~/.local`, `/usr/bin`, `C:\…`, and never the app-data
  venv path.
- **No shell strings** — `subprocess.run([...], check=True)`, never `shell=True`; branch on
  `os.name` / `sys.platform` only where behavior truly differs, and keep one code path.
- **3.9+ syntax only** — no `match`, no `X | Y` annotations, no `tomllib`, no
  `str.removeprefix`; gate anything newer behind `sys.version_info`.
- **UTF-8 explicit** — `open(..., encoding="utf-8")`; non-ASCII paths and Windows console
  encodings are the normal case, not the exception.
- **`\n` only** — one protocol line per write, `flush=True`; a stray `\r\n` corrupts a frame.
- **No POSIX-only tricks** — `runtime: "exec"` needs the exec bit (unavailable on Windows),
  `fork`, `fcntl`, `select` on fds are out; threads are fine, orphan daemons are not.
- **No install at startup** — no `pip install`, no download; an absent optional package
  yields a degraded answer, never a crash.
- **The venv never travels** — it lives in app data as `AI_CHAT_ENV_ROOT`; the optional
  `use_venv()` hop checks `is_file()` first, so a machine without it still runs.

"#;

/// Where the shared language/portability rules now live.
///
/// They used to be appended to every authoring manual, so a session that read
/// two of them paid for the same ~5k characters twice — and the copy pushed the
/// manual's own content away from the model's attention. Each manual now ends
/// with this pointer; the section is seeded as its own file next to them.
const PYTHON_POINTER: &str = "## Language and portability\n\
     Which interpreter to use and what keeps an artifact working on another host live in \
     `.data/manuals/python-and-portability.md` — read it once this session, before writing the \
     artifact, and do not restate it here.\n";

/// `python-and-portability` manual: the section every authoring manual shares.
pub fn python_portability_manual() -> String {
    let mut body = "# Language and portability (shared)\n\n\
     Referenced by `create-skill`, `create-mcp-server` and `create-plugin`. Read it once per \
     session, together with the first of those you open.\n\n"
        .to_string();
    body.push_str(PYTHON_SECTION);
    body.push_str("\n\n");
    body.push_str(PLUGIN_PORTABILITY_SECTION);
    body.push_str("\n");
    body
}

/// `create-skill` manual: how to author/edit a workspace skill by hand.
pub fn skill_manual() -> String {
    let mut body = "# Creating / editing a skill (self-evolution)\n\n\
     The ONE skill directory is `<workspace>/.data/skills` (workspace-relative \
     `./.data/skills`) — never create or look for a second one, and never write outside the \
     workspace.\n\n\
     ## Shape\n\
     A skill is a folder containing exactly one `skill.md`:\n\n\
     ```\n\
     ./.data/skills/<folder-name>/skill.md\n\
     ```\n\n\
     ```markdown\n\
     ---\n\
     name: my-skill          # same as the folder name\n\
     description: >-         # ONE sentence: when to load this skill and what it covers\n\
       What it is for and when to use it.\n\
     ---\n\n\
     The body is the full instruction set that `use_skill` injects into the\n\
     conversation when the skill is loaded. Keep it dense and operational:\n\
     exact commands, paths, file layouts, gotchas. Never a transcript of a\n\
     past conversation.\n\
     ```\n\n\
     ## Workflow (use `file_actions` with workspace-relative paths)\n\
     1. `mkdir` the folder `./.data/skills/<folder-name>`.\n\
     2. `write` the complete `skill.md` (frontmatter + body) in one call.\n\
     3. Register it in `<workspace>/.data/skills.status` so the Skills panel sees it and \
     `use_skill` treats it consistently: add (or update) an entry under `skills` — \
     `{ \"enabled\": true, \"source\": \"self-evolution\" }` — keeping `version` and every other \
     entry untouched. Read the file first and patch it; it is JSON.\n\
     4. Verify: read the written file back (or run the skill's first command) before telling \
     the user it exists.\n\n\
     ## Rules\n\
     - Every mutation of an existing skill file creates a `.bak.<n>` backup automatically — \
     do not create backups yourself.\n\
     - Only `.data/chat.db` is protected; everything else under `.data` is yours.\n\
     - `name` in the frontmatter must match the folder name.\n\
     - Description quality decides discoverability: it is what the skill list (and the \
     `/` mention popup) shows.\n\
     - Deleting a skill: `file_actions` `delete` on the folder, then remove its entry from \
     `skills.status`.\n\
     - Never claim a skill exists without having written AND registered it."
        .to_string();
    body.push_str("\n\n");
    body.push_str(PYTHON_POINTER);
    body.push_str("\n");
    body.push_str(SKILL_SCRIPTS_SECTION);
    body
}

/// `create-mcp-server` manual: building a self-owned MCP server with `mcp_self`.
pub fn mcp_manual() -> String {
    let mut body = "# Creating a self-built MCP server (`mcp_self`)\n\n\
     A server is a small stdio program speaking line-delimited JSON-RPC 2.0. One job and a \
     few tools per server; prefer `python` unless the task needs Node; never put credentials \
     in a script (use the environment or an app tool).\n\n\
     ## Handshake (implement all three)\n\
     1. `initialize` — reply with `{\"jsonrpc\":\"2.0\",\"id\":<id>,\"result\":{\"protocolVersion\":\
     \"2024-11-05\",\"capabilities\":{\"tools\":{}},\"serverInfo\":{\"name\":\"<slug>\",\"version\":\
     \"0.1.0\"}}}`.\n\
     2. `tools/list` — reply with the tool catalogue: each entry \
     `{\"name\":..., \"description\":..., \"inputSchema\":{...JSON Schema...}}`.\n\
     3. `tools/call` — execute and reply `{\"content\":[{\"type\":\"text\",\"text\":\"<result>\"}]}`.\n\n\
     Write ONLY JSON-RPC to stdout — any other stdout byte corrupts the stream. Log to \
     stderr. The script starts with the workspace root as cwd, so workspace-relative paths \
     work; write scratch data to `.data/tmp/`.\n\n\
     ## Workflow\n\
     1. Write the script with `file_actions` to `./.data/mcp/<slug>/server.<ext>` \
     (`<ext>` = `py` / `js` / `sh`).\n\
     2. Register it with the `mcp_self` tool: action `write` picks the interpreter from \
     `runtime` (`python` | `node` | `shell` — never an arbitrary command), backs up the \
     script, runs the handshake and `tools/list`, and reports the tool names. Enable with \
     `enabled: true` so the tools are callable immediately.\n\
     3. New tools are callable in the SAME turn — no restart of the conversation needed. \
     If `tools/list` fails the server stays disabled: call `mcp_self` action `logs` to see \
     why, fix the script and `write` again (a `write` re-tests) or `restart` after editing.\n\n\
     ## Roster & lifecycle\n\
     - The registry is `./.data/mcp.conf` (workspace YAML). Do not hand-edit it: `mcp_self` \
     `write`/`enable`/`disable`/`remove` keep it and the running process in sync. The \
     app-data `mcp_servers.json` belongs to the user's panel — never write it.\n\
     - `test` is for diagnosis only; `remove` stops the process, deletes the folder and \
     drops the registry entry.\n\
     - Keep servers small and focused; drop the ones no longer needed."
        .to_string();
    body.push_str("\n\n");
    body.push_str(PYTHON_POINTER);
    body.push_str("\n");
    body.push_str(MCP_INTERPRETER_SECTION);
    body
}

/// `create-subagent` manual: the reference the main agent reads when it
/// explicitly creates a sub-agent (skill-like injection: the pointer only
/// announces this file; the content loads on demand).
///
/// Same shape as the MCP manual: workflow, one field table per backend
/// (`llm` / `cli` / `cloud`), a copyable example each, and the failure
/// strings the tool returns. The manual is the ONLY place the field shapes
/// are documented — `agent_admin`'s schema stays free-form on purpose.
pub fn subagent_manual() -> String {
    const BODY: &str = r#"# Creating a sub-agent (`agent_admin`)

A sub-agent is a persisted roster entry: it survives the session, shows up in the Agents panel
and is delegable with `call_subagent`. One schema, three backends:

| `agent_type` | runs | use it when |
|---|---|---|
| `llm` | this app's own tool loop (tools, skills, MCP servers, mission state) | the work needs `file_actions` / `run_shell` / skills / an MCP server and a model with your tools can do it |
| `cli` | a headless coding CLI installed on this machine (opencode, Claude Code, Codex, …) | the user already has that CLI and its own harness is the point |
| `cloud` | one remote HTTP endpoint | an external API (image / video / hosted agent) does the work |

Available only while the sub-agent system AND self-evolution mode are on. `save` is refused
until this file has been read once in the session.

## Workflow

1. `list` — what already exists. Update or reuse instead of creating a near-duplicate.
2. Pick the type with the table above.
3. `save` — one agent per call, no batch.
4. `list` again and read the field it prints (`prompt: N chars` / `command: …` /
   `endpoint: …`). That line is your only confirmation the write landed.
5. Delegate: `call_subagent {"agent_id": …, "task_description": …, "objective": …, "preconditions": …, "cwd": …}`.
   `objective` is the target state and what must be true when done; `preconditions` is what is
   already true (artifacts with paths, verified facts, constraints) — the sub-agent never sees
   this conversation. The roster is resolved once per turn, so a new agent answers from the
   NEXT message, not this one.

## The `agent` object

| field | type | notes |
|---|---|---|
| `name` | string, required | non-empty; also the file slug for `llm` |
| `description` | string, required | one line, self-contained — the planner and the main agent pick agents by reading it |
| `agent_type` | `"llm"` / `"cli"` / `"cloud"` | default `"llm"` |
| `enabled` | bool | default `true`; a disabled agent is never selectable |
| `require_approval` | bool | `cli`/`cloud` only, default `true`: ask the user in the chat before the first run of each session |
| `id` | string | omit (or `""`) to CREATE; an existing id UPDATES that agent |

The id comes back in the reply: `llm` derives it from the definition file (`custom/<slug>`),
`cli`/`cloud` get a UUID. Report it and use it in `call_subagent`.

### Updating an existing agent

`save` REPLACES the whole object — it is never a patch. Every field you leave out falls back to
its default, so an update must resend the COMPLETE object: a missing `system_prompt` /
`cli.command` / `cloud.endpoint` is refused before anything is written (the tool answers with
this rule, so a half-edited agent never lands). An `llm` agent's type is permanent (its markdown
would be stranded) — create a new one.

### `"llm"` — this app's tool loop

| field | type | notes |
|---|---|---|
| `system_prompt` | string, required | the agent's entire instruction set; it never sees this conversation |
| `allowed_tools` | string[] | tool ids; empty = every tool |
| `allowed_skills` | string[] | skill names; empty = every enabled skill |
| `model` | string | omit to inherit the main model |
| `max_iterations` | int | `0` = unlimited (default; completion is driven by mission state); panel ceiling 500 |
| `enable_mcp` | bool | inject the tools of every enabled MCP server, each in this task's private session |
| `temperature`, `max_complete_tokens` | number | optional overrides |

```
{"action":"save","agent":{
  "name":"Code Reviewer","description":"Reviews a diff for defects before it lands.",
  "agent_type":"llm",
  "system_prompt":"You review diffs. Report each finding as file:line — severity — fix. Never edit files the task did not ask about.",
  "allowed_tools":["file_actions","run_shell"],"allowed_skills":[],"max_iterations":0}}
```

The definition markdown is written for you under `<app_data>/agents/custom/<slug>.md`; never
write those paths yourself.

### `"cli"` — a coding CLI on this machine

| field | type | notes |
|---|---|---|
| `cli.command` | string, required | bare name (resolved through PATH + PATHEXT) or a full path |
| `cli.args` | string[] | argv template; `{prompt}`, `{model}`, `{cwd}`, `{agent_name}` are substituted |
| `cli.prompt_via` | `"arg"` / `"stdin"` | `stdin` writes the prompt to the child instead of argv — use it for CLIs that read piped input, and on Windows `.cmd` shims where cmd.exe would expand `%VAR%` text |
| `cli.model_args` | string[] | appended when a model is set |
| `cli.env` | `[{"key","value"}]` | extra environment for the child |
| `cli.default_timeout_seconds` | int | the run's time budget; `0` = no timeout; default `600` |

```
{"action":"save","agent":{
  "name":"OpenCode","description":"Runs opencode headlessly for refactors inside this repo.",
  "agent_type":"cli",
  "cli":{"command":"opencode","args":["run","{prompt}"],"prompt_via":"arg","default_timeout_seconds":1800}}}
```

A CLI agent is only as good as its argv: whatever the final prompt text is, it must arrive
through `{prompt}` (or stdin) or the child will sit waiting for input. If the first run reports
"not found", the command name is wrong — ask the user for the exact executable, do not guess.

### `"cloud"` — a remote HTTP endpoint

| field | default | notes |
|---|---|---|
| `cloud.endpoint` | — | required, absolute URL |
| `cloud.token` | `""` | bearer token. NEVER invent one: ask the user |
| `cloud.headers` | `[]` | `[{"key","value"}]` extra request headers |
| `cloud.body_template` | `{"messages":[{"role":"user","content":"{prompt}"}]}` | the POST body |
| `cloud.result_path` | `choices.0.message.content` | dot path in the response holding the answer |
| `cloud.timeout_seconds` | `1800` | whole-job budget, polling included (`0` = none); the task fails past it |
| `cloud.request_timeout_seconds` | `0` → `600` | per-HTTP-request budget; synchronous image APIs need ≥ 360 s |
| `cloud.poll_method` | `"get"` | status query method: `get` or `post` |
| `cloud.poll_url` | `""` | async mode: query URL, `{id}` substituted. Empty = single response |
| `cloud.poll_id_path` | `id` | dot path of the job id in the POST response |
| `cloud.poll_status_path` | `status` | dot path of the status in the poll response |
| `cloud.poll_done_values` | `completed,succeeded,success,done,finished` | statuses that mean "read `result_path`" |
| `cloud.poll_failed_values` | `failed,error,cancelled,canceled` | statuses that mean "the job failed" |
| `cloud.poll_interval_seconds` | `5` | seconds between polls |
| `cloud.poll_first_delay_seconds` | `0` | wait before the first poll (20–30 s for video jobs) |

Placeholders in `body_template` / `poll_url`: `{prompt}`, `{agent_name}`, `{cwd}`,
`{image_b64}`, `{image_data_url}`, `{images_data_urls}`, plus every key of the per-task `params`
object (`{"size":"2048x1152","duration":5}`). Those six built-in names are reserved — a `params`
key cannot override them.

Single response:

```
{"action":"save","agent":{
  "name":"Image API","description":"Renders one image from a text prompt.",
  "agent_type":"cloud",
  "cloud":{"endpoint":"https://api.example.com/v1/images","token":"<from the user>",
           "body_template":"{\"prompt\":\"{prompt}\",\"size\":\"{size}\"}",
           "result_path":"data.0.url","request_timeout_seconds":600}}}
```

Async job with polling:

```
{"action":"save","agent":{
  "name":"Video API","description":"Renders a short video from a prompt.",
  "agent_type":"cloud",
  "cloud":{"endpoint":"https://api.example.com/v1/videos",
           "poll_url":"https://api.example.com/v1/videos/{id}",
           "poll_status_path":"status","poll_done_values":["succeeded"],
           "poll_interval_seconds":5,"poll_first_delay_seconds":30,
           "body_template":"{\"prompt\":\"{prompt}\",\"duration\":{duration}}",
           "result_path":"output.url","timeout_seconds":1800}}}
```

`cwd` and `images` are task inputs, never agent settings: one `cloud` agent can serve many
tasks, and the per-task `params` are what make a size/duration template reusable.

## Common failures

- `save` REPLACES the whole object: an update that left out the type's required field is
  refused and nothing was written — resend the complete object.
- `A CLI agent needs a command to launch.` / `A cloud agent needs an endpoint URL.` → the
  required field is empty (or the type is wrong).
- `The agent type cannot be changed after the agent is created.` → create a new agent.
- `delete` needs the exact id from `list`; library agent files cannot be deleted at all —
  disable them instead.

## Rules

- One job per agent, and a `description` the planner can act on.
- Keep `require_approval` on unless the user asked for a standing authorization.
- Never invent tokens, endpoints or executable names — ask.
- After creating, report the new `id`, its type and how to delegate. It has not run yet."#;
    BODY.to_string()
}

/// `create-plugin` manual: a workspace plugin and the message bus behind it.
pub fn plugin_manual() -> String {
    let mut body = r#"# Creating a plugin (plugin message bus)

A plugin is a workspace folder that becomes tools the model can call: the tool publishes on
the plugin message bus, the bus routes the message to one of the plugin's instances, and the
instance's reply returns through the same request id. `./.data/plugins/echo/` is a working
example (Node, 2 instances, settings form).

## Shape

```
./.data/plugins/<id>/plugin.json          # manifest; <id> MUST equal the folder name
./.data/plugins/<id>/<entry>              # entry script (server.mjs / server.py / …)
./.data/plugins/<id>/config.schema.yaml   # optional settings form
```

```json
{
  "name": "Clock",
  "version": "1.0.0",
  "description": "One line for the panel.",
  "runtime": "node",
  "entry": "server.mjs",
  "instances": 2,
  "enabled": true,
  "call_timeout_ms": 30000,
  "transport": "spawn",
  "subscriptions": ["clock/#"],
  "tools": [
    { "name": "now", "description": "Current time.", "parameters": { "type": "object", "properties": {} } }
  ]
}
```

`runtime` is `auto` | `python` | `node` | `shell` | `exec` (derived from `entry` when `auto`);
`command` + `args` replace the interpreter for a compiled binary. `instances` is 1-8.
`transport` is `spawn` (default) | `service` | `both`. Every declared tool reaches the model
as `plugin_<id>_<tool>`; the `plugin` control tool has `list` / `call` / `publish` / `events` /
`status` / `logs` / `start` / `stop` / `reload`.

`"managed": true` only applies to `transport: "service"`: the app starts the process itself and
hands it the bus endpoint in `PLUGIN_LINK_ADDRESS` / `PLUGIN_LINK_TOKEN`. Without it a service
plugin runs under the user's own supervisor and the manager copies the same pair out.

## Protocol (stdio, one JSON object per line)

```
host -> {"type":"hello","plugin":"clock","instance":0,"instances":2,"workspace":"…","data_dir":"…"}
node -> {"type":"ready","version":"1.0.0"}
host -> {"type":"request","id":"r1","topic":"clock","tool":"now","args":{},"session_id":"…","timeout_ms":30000}
node -> {"type":"reply","id":"r1","ok":true,"result":{"time":"12:00"}}
node -> {"type":"reply","id":"r1","ok":false,"error":"why it failed"}
```

`ready` must arrive within 15 s or the instance is failed. The host also sends `event`
(`{"type":"event","topic":"…","payload":{…}}`), `ping` and `shutdown`; an instance may send
`event` (audited, visible in the panel), `log` (`{"level":"info","message":"…"}`) and `pong`.
Write ONLY protocol lines to stdout — anything else is logged and ignored. Diagnostics go to
stderr, which the panel keeps in the plugin's log ring.

## Service plugins (attach to the bus)

`"transport": "service"` (or `both`) means the process talks to the app over a loopback socket
instead of stdio. With `"managed": true` the app starts it and puts `PLUGIN_LINK_ADDRESS`
(`127.0.0.1:<port>`) and `PLUGIN_LINK_TOKEN` in its environment; without `managed` it runs under
its own supervisor and the user copies that pair out of the manager ("Copy endpoint info"). It
sends this as its first line:

```json
{"type":"hello","plugin":"clock","token":"<PLUGIN_LINK_TOKEN>"}
```

Every connection becomes one instance — connect N times for N workers, and a dropped socket
only removes that instance. The app answers `{"type":"welcome","instance":"clock#link0",
"config":{…}}`, then speaks the same protocol as above.

## Calling the app: the IPC bridge

A plugin can also act *on* the app — read a conversation, append a message, start a turn. The
bridge is a participant on this same bus, so a call is an ordinary `event` frame and the answer
comes back as one, addressed to the instance that asked. No new frame type, no second socket.

```
node -> {"type":"event","topic":"ipc/call","payload":{"id":"c1","method":"chat.append","args":{"session_id":"…","role":"assistant","content":"…"}}}
host -> {"type":"event","topic":"ipc/reply","payload":{"id":"c1","method":"chat.append","ok":true,"result":{"session_id":"…","row_id":42}}}
host -> {"type":"event","topic":"ipc/emit/chat-done","payload":{…}}   // an app event, if subscribed
```

It is off until the manifest says so — the plugin manager edits this block, and a running plugin
sees a change on its next call — and it lives and dies with the plugin (every call is audited in
the panel):

```json
"ipc": {
  "enabled": true,
  "allow": ["ipc.status", "chat.messages", "chat.append", "history.*"],
  "events": ["chat-*", "turn-state"],
  "turns": false
}
```

`enabled` off (the default) refuses every call and leaves the plugin's own tools working. `allow`
and `events` take exact names or a prefix ending in `*` — one grammar for both, no globs, so
`chat.*` names every chat verb below and `chat-*` every chat event. A method must be named in
`allow`, and the two `turn` verbs need `turns: true` on top of that. `calls_per_minute` (default
120) caps the whole surface and `turns_per_minute` (default 2) caps *new* turns, so answering
every `chat-done` with another `chat.send` runs out; `0` disables either cap.

**Start with `ipc.status`** — it needs no allow entry and answers what this plugin may do:
`allow`, `events`, `turns`, `budget` (`calls_per_minute`, `turns_per_minute`,
`used_this_minute`), `methods[]` with `level` (`read` / `write` / `turn`), a one-line `summary`
and whether each is `allowed`, and the `denied` list. Read it instead of guessing a name.

Apart from `ipc.status` and the five `chat.*` verbs below, every method is a `#[tauri::command]`
name — the same string `src/api.ts` passes to `invoke`: history, folders, MCP, skills, agents,
timers, evolution memory, background tasks. `ipc.status` prints all of them with a summary.

| Method | Level | Arguments → result |
| --- | --- | --- |
| `chat.messages` | read | `{session_id}` → the session as the model sees it: `{count, messages[]}` of `{role, content, reasoning_content?}` |
| `chat.new` | write | `{title?, session_id?}` → `{session_id, title}`; omit the id to mint one |
| `chat.append` | write | `{session_id, role, content, reasoning_content?, tool_calls?, attachments?, status?}` → `{session_id, row_id}`; an unknown id is created, untitled |
| `chat.send` | turn | `{session_id?, content, skill_ids?, model?}` → `{session_id, turn_id, created, row_id}`, at once |
| `chat.stop` | turn | `{session_id}` → `{session_id, stopped}`; the other sessions keep running |

Those five are the whole family, and the split is the point: `chat.messages` reads;
`chat.new` / `chat.append` write a row and start nothing, which is what a plugin wants when it
already has the text it must record; `chat.send` writes one user message *and* starts the turn
that answers it; `chat.stop` ends a turn that is already running.

`content` is a string, or a multimodal parts array (`[{"type":"text","text":"…"},
{"type":"image_url","image_url":{"url":"data:…"}}]`) — an array is stored as its JSON text and
`chat.messages` gives it back as an array, so a plugin's image message renders like a window-sent
one. `role` is `user` or `assistant`, nothing else.

`chat.send` is the one to be careful with, and its three cases are the contract: no
`session_id` → a new session titled from the first 40 characters of `content`; a session that is
idle → the message joins it; a session already running a turn → `session_busy: …` and **nothing
is written**. A plugin's turn never supersedes the user's.

That turn then runs in the background — the reply above is the whole answer, no text. Its output
arrives as `ipc/emit/chat-token` (`{turn_id, text}`), `chat-done` (`{turn_id}`) or `chat-error`
(`{turn_id, error}`), and its `turn_id` reads `ipc:<plugin>:<uuid>`, so the app knows where it
came from. Note what those three do **not** carry: a `session_id`. `"events": ["chat-*"]` is the
app's event stream, not this plugin's turn — it also delivers what the user's own windows and
other plugins send, so keep the `turn_id` `chat.send` handed back and drop everything else.
`ipc.events` needs no `subscriptions` entry: a match is pushed to every instance of the plugin. A
window showing that session does not livestream a plugin turn; the user sees it when it settles.

Never available, whatever `allow` says: the user's own gates (`confirm_command`,
`todo_ask_reply`), anything that rewrites settings, the workspace, backups, updates or plugin
packages, and the catalogue the model loads next turn (skills, sub-agents, MCP servers)
— writing those is editing the model's prompt from the side.

Rules:
- A refusal is data, not an exception: `ok:false` with a reason naming the field (`ipc.allow`,
  `ipc.turns`, "never available through the IPC bridge"). Log it once; never retry in a loop.
- `id` is yours — keep it unique per instance so a late reply cannot be mistaken for another.
- Only append what the user's request calls for: every row lands in their history and in the
  prompt of the next turn.

## Settings

A plugin's settings UI comes from one of two declarations, and the page wins when both are
present. **Start with your own page** for anything a generic form cannot say — grouping, a
preview, a field whose shape depends on another, a button that runs a check — and keep the
declarative form for a handful of plain fields.

| Declaration | UI | When |
| --- | --- | --- |
| `config_page` | Your own HTML in a main-window modal: layout, flow and buttons are yours | **First choice** — more than a few fields, sections, a preview, a live check, a login |
| `config.schema.yaml` | The manager draws a form from `sections[] → fields[]` and pushes every save to the instances | A few plain fields on one page, no layout to design |

Both read and write the same `config.yaml` in the plugin folder, so a plugin may ship one, the
other, or both — with both, the manager opens the page while the schema still owns defaults and
validation.

### Own page (`config_page`)

A plugin can ship its own settings page instead of the generated form: set `config_page` in
`plugin.json` to an HTML file inside the plugin folder. The page is shown in a modal — opened
from a toolbar item with `{"type":"page"}`, or from the plugin manager's settings section — and
edits the same `config.yaml` the schema form does. Relative assets (a stylesheet, a script, an
icon) resolve beside it, because the app serves the plugin folder over its own scheme.

```json
{ "config_page": "page.html", "page_connect": ["http://127.0.0.1:8766", "ws://127.0.0.1:8766"] }
```

The page runs in an `<iframe sandbox="allow-scripts">`: its origin is opaque, so it has no parent
DOM, no app storage and no Tauri IPC, and every response pins the Content-Security-Policy to the
plugin folder — sibling files load, and the network is closed except for the loopback services the
manifest lists in `page_connect` (below). `config.yaml` is never served either; secrets reach the
page only masked, through the bridge below.

**Reaching your own service.** A settings page usually wants to talk to the service the plugin
already runs (status, a login, a live preview). `page_connect` is that permission: up to four
`scheme://host:port` entries, loopback hosts only (`127.0.0.1`, `localhost`, `[::1]`), an
explicit port, no path or credentials — they are added to the frame's `connect-src` and nothing
else opens. `http` / `https` / `ws` / `wss` are all allowed (loopback needs no certificate).
An entry that breaks those rules is dropped and shows up as a diagnostic, so a page that still
cannot connect is usually a typo there.

Two things bite even with the entry in place: the frame's origin is opaque, so a `fetch` arrives
with `Origin: null` and a JSON body triggers a preflight — your server must answer `OPTIONS` and
send `Access-Control-Allow-Origin: *`; a `WebSocket` is not subject to CORS at all (only the CSP
and whatever your server checks), so `ws://` is the shortest path. The addresses arrive in the
`values` message as `connect`, so the page never hardcodes a port.

The bridge is `postMessage`, both directions tagged `"plugin-page"`:

| Direction | Message | Meaning |
| --- | --- | --- |
| page → app | `{"tag":"plugin-page","type":"ready"}` | The page is up; the app answers with `values` |
| app → page | `{"tag":"plugin-page","type":"values","values":{…},"secrets":["token"],"connect":["http://127.0.0.1:8766"],"theme":"dark","tokens":{…}}` | Effective settings, masked secret keys, the loopback services the page may reach, the theme and its CSS custom properties |
| page → app | `{"tag":"plugin-page","type":"save","values":{…}}` | Validate and persist (same rules as the form) |
| app → page | `{"tag":"plugin-page","type":"saved","ok":true}` or `{"tag":"plugin-page","type":"saved","ok":false,"errors":[{"key":"…","message":"…"}]}` | The save result |
| page → app | `{"tag":"plugin-page","type":"call","id":"1","tool":"status","args":{…}}` | Run one of this plugin's own tools — a name its `tools` declares; the app answers `result` |
| app → page | `{"tag":"plugin-page","type":"result","id":"1","ok":true,"value":…}` or `{"tag":"plugin-page","type":"result","id":"1","ok":false,"error":"…"}` | The tool reply, matched by `id`; calls run one at a time, in the order the page sent them |
| app → page | `{"tag":"plugin-page","type":"theme","theme":"light","tokens":{…}}` | The theme or palette changed while the modal is open |
| page → app | `{"tag":"plugin-page","type":"close"}` | Close the modal |

`values` carries the effective settings: a `secret` field arrives as the mask and is named in
`secrets`; sending the mask back means "keep the stored secret", an empty string clears it.

#### Styling the page

The frame is a separate document: none of the app's stylesheets reach it (and its own rules never
reach the app), so the page brings its own reset, typography and layout (`html, body { margin: 0 }`,
`box-sizing: border-box`, …). Two things do reach it from the app, and both break a page that
hardcodes colours:

- `color-scheme` is inherited by the frame, so native controls, scrollbars and the UA default
  background follow the app's light or dark theme.
- the surface behind the frame is the app's. Wherever the page paints nothing — including a
  `background: var(--c-bg)` whose variable the page never defined, which is simply invalid — the
  app's colour shows through.

So never write a hex colour and never assume a white page: take the palette from `tokens`, the
app's own CSS custom properties read live, on every `values` and `theme` message, pin them on
`:root`, and style with `var(...)` everywhere. Put `theme` (`light` / `dark`) on `color-scheme`
so form controls and scrollbars match.

| Token | Use |
| --- | --- |
| `--c-bg` | page background — paint it on `html, body` |
| `--c-surface`, `--c-surface-2` | cards, inputs, rows |
| `--c-text`, `--c-body`, `--c-muted` | headings, body copy, captions |
| `--c-border`, `--c-border-s`, `--c-border-i` | hairlines, subtle edges, strong edges |
| `--c-accent`, `--c-accent-text`, `--c-accent-soft`, `--c-on-accent` | primary button, links, focus ring, soft fill, text on the accent |
| `--c-success`, `--c-warning`, `--c-danger` | state colours |
| `--c-code` | code and monospaced blocks |
| `--fig-font` | the app's font stack |

The whole bootstrap; copy it and build on the tokens:

```html
<style>
  html, body { margin: 0; height: 100%; }
  body {
    box-sizing: border-box; padding: 16px;
    background: var(--c-bg); color: var(--c-text);
    font-family: var(--fig-font); font-size: 13px; line-height: 1.5;
  }
  button {
    font: inherit; color: var(--c-on-accent); background: var(--c-accent);
    border: 0; border-radius: 4px; padding: 6px 12px; cursor: pointer;
  }
  :focus-visible { outline: 2px solid var(--c-accent); outline-offset: 2px; }
</style>
<script>
const TAG = "plugin-page";
let seq = 0;
function call(tool, args) {
  parent.postMessage({ tag: TAG, type: "call", id: String(++seq), tool, args }, "*");
}
function adopt(message) {
  const root = document.documentElement;
  for (const [name, value] of Object.entries(message.tokens || {})) root.style.setProperty(name, value);
  if (message.theme) root.style.colorScheme = message.theme;
}
window.addEventListener("message", (event) => {
  const message = event.data;
  if (!message || message.tag !== TAG) return;
  if (message.type === "values") { adopt(message); /* fill the form from message.values */ }
  if (message.type === "theme") adopt(message);
  if (message.type === "saved") { /* message.ok, or message.errors */ }
  if (message.type === "result") { /* message.id, message.ok, message.value | message.error */ }
});
parent.postMessage({ tag: TAG, type: "ready" }, "*");
</script>
```

Rules: the document must be an `.html`/`.htm` file inside the plugin folder (a path that leaves
the folder is refused); it must originate the messages you send — the app only listens to its own
frame; `call` reaches only the tools this manifest declares, never another plugin's; a page that
navigates away closes the modal. Declaring `config_page` beside a schema is
allowed and the page wins in the manager, while the schema still owns defaults and validation.

### Generated form (`config.schema.yaml`)

The manager turns this file into a form; values are written to `config.yaml` beside it and
pushed to the instances — `welcome.config` first, then `{"type":"config","config":{…}}` on
every save, so a change lands without a restart. It is YAML with two levels, `sections[]` →
`fields[]`, and **every section and every field carries `key`**: `key` is the storage name and
the form anchor, `title` is the text a user reads.

```yaml
title: Clock settings
description: How clock answers calls
sections:
  - key: main                 # required on the section
    title: Clock
    description: One line under the section title
    fields:
      - key: timezone         # required on the field — the name stored in config.yaml
        type: text
        title: Time zone
        description: IANA name, for example Europe/Berlin.
        placeholder: Europe/Berlin
        default: UTC
        required: true
      - key: format
        type: enum
        title: Format
        default: 24h
        options:
          - { value: 24h, label: 24-hour }
          - { value: 12h, label: 12-hour }
      - key: limit
        type: integer
        title: Items per reply
        default: 20
        min: 1
        max: 100
      - key: token
        type: secret            # masked in the form, stripped from an exported package
        title: API token
        advanced: true          # folded behind "Advanced"
      - key: webhook
        type: text
        title: Webhook
        reveal_when: { key: format, equals: 12h }
```

| Key | Meaning |
| --- | --- |
| `key` | **Required** on a section and on a field. Storage name in `config.yaml`, anchor in the form — snake_case, no spaces, unique per plugin |
| `type` | `text` (default) / `multiline` / `number` / `integer` / `boolean` / `enum` / `path` / `secret` / `json` |
| `title` / `description` | Label and hint line; `label` / `help` are accepted aliases |
| `default` / `placeholder` / `required` | Pre-filled value, grey placeholder, must-be-set |
| `min` / `max` / `step` / `max_length` / `unit` | Bounds, spinner step, suffix after a number |
| `options` | `[{value, label}]` for `enum`; an enum without options renders an empty select |
| `advanced` | Fold the field into the "Advanced" group |
| `reveal_when` | `{key: <sibling field>, equals: <value>}` — shown only while that sibling holds the value |

#### When it does not parse

The manager shows the parser's message instead of the form and the plugin keeps running. The
message names the exact path — read it as `sections[<i>].fields[<j>]`:

| Message | Fix |
| --- | --- |
| `sections[0]: missing field 'key'` | The first section object has no `key:` line; add `key: main` under the `- ` |
| `sections[1].fields[2]: missing field 'key'` | That field has no `key` — `title` alone is not an identity |
| `sections[0].fields[1].type: unknown variant 'textbox'` | `type` must be one of the nine above |
| `sections[0].fields[0].options: invalid type: string` | `options` is a list of `{value, label}` mappings, not bare strings |
| `did not find expected key` / `mapping values are not allowed` | YAML indentation: two spaces per level, `fields:` under its section, `- key:` is one list item, never a tab |

Renaming a field orphans its stored value: it stays in `config.yaml` but no longer reaches the
plugin, because only declared keys are passed on. A plugin that wants its own page instead
declares `config_page` — the schema still owns defaults and validation.

## Converting documents (`converters`)

An `@file` mention is turned into Markdown before the turn starts. Four containers are built in
(`docx`, `odt`, `pptx`, `xlsx`); a plugin adds the formats the app cannot read by declaring
them, and the composer starts offering them in its `@` popup without a rebuild.

```json
{
  "tools": [{ "name": "rtf", "description": "RTF to text" }],
  "converters": [{ "extension": "rtf", "unit": "paragraph", "tool": "rtf" }]
}
```

`@notes.rtf#2` makes the app call `rtf` with
`{"path": "notes.rtf", "extension": "rtf", "unit": "paragraph"}`. `path` is workspace-relative
and the plugin opens the file itself — the bytes never travel through the bus, because a 48 MiB
container as base64 would cost more than it buys. Reply with the text only, no JSON envelope.

| Field | Meaning |
| --- | --- |
| `extension` | **Required.** No dot; `.rtf` and `RTF` are accepted and normalized |
| `tool` | **Required.** The declared tool that does the work |
| `unit` | What `#N` counts in the reply: `paragraph`, `slide`, `sheet`, `entry`… Free text; an unknown word is shown as written, empty means `part` |
| `split` | Separator between the units in the reply (default `"\n\n"`). Empty means the whole reply is one unit, so only `#1` works |

Rules: a built-in converter always wins (declaring `docx` does not replace the built-in reader —
a machine with your plugin and one without must answer `@report.docx` the same way); empty text
fails the mention with your plugin named; the reply is capped at 4 Mi characters, then the
prompt budget cuts to about 60 000 and points at the cache file, so a long document stays
readable with a tool.

A conversion is cached, so `version` is part of the contract: the key is the mention
(`@notes.rtf#2`), the source's size and mtime, and your plugin's `version`. Your tool is not
called a second time for the same file and range. Fix the parser, bump `version` in
`plugin.json`, and the next mention converts again instead of serving the Markdown the broken
build produced.

## Toolbar menus (`menus`)

A plugin can put menus on the main window's toolbar: a button that opens an address it
provides, or another open action the window already has. They are declared in `plugin.json` —
no instance has to be running — and show while the plugin system is enabled and the plugin is
`enabled`; the row refreshes when the window regains focus.

```json
{
  "config_page": "page.html",
  "menus": [
    {
      "label": "Dashboard",
      "title": "Open the plugin dashboard",
      "icon": "globe",
      "items": [
        { "label": "Open dashboard", "action": { "type": "url", "url": "http://localhost:8080" } }
      ]
    },
    {
      "label": "Reports",
      "items": [
        { "label": "Latest report", "action": { "type": "file", "path": "reports/latest.html", "mode": "reveal" } },
        { "label": "Tools panel", "action": { "type": "panel", "panel": "tools" } },
        { "label": "Settings", "action": { "type": "page" } }
      ]
    }
  ]
}
```

The `config_page` line is what makes the `page` item survive; without it that item is dropped.

A menu with one item is a plain toolbar button; several items open a dropdown (the button
carries a `⌄` caret). Each item's `action` is one of:

| `action.type` | Arguments | Opens |
| --- | --- | --- |
| `page` | — | This plugin's own page (`config_page`) in a modal — **the settings entry to give a plugin that declares one**; dropped when the manifest declares none |
| `plugin` | — | This plugin's settings in the plugin manager — the fallback when the plugin has no page, and where the manifest, the IPC policy and the instances are edited |
| `url` | `url` | An external address in the browser (`http(s)` only, re-validated by the backend) |
| `panel` | `panel` | A main-window sidebar panel: `settings`, `skills`, `history`, `tools`, `mcp`, `agents` |
| `file` | `path`, `mode` (`open` default / `reveal`) | A workspace file, sandboxed; `reveal` selects it in the file manager |

`label` is required (an empty one drops the menu or item), `title` is the tooltip, and `icon`
is one of `link`, `globe`, `book`, `settings`, `file`, `history`, `tools`, `robot`, `plug`
(anything else uses the plugin glyph). Limits: 8 menus, 16 items per menu, labels 40
characters, and 32 menus across all plugins.

How the row fits:

- At most three menus sit in the row; the rest fold from the start.
- What does not fit folds, in order — plugin menus, then Tools, MCP, Skills, Agents — into the
  `⋯` card while the labels stay; the labels only go (icons only) once the bare icon row
  already fills 80% of the available width.
- The card lists exactly what was folded (folded built-in tools / folded menus) and appears
  only while something is folded; long labels are ellipsized with the full text in the
  tooltip, and History / Settings never fold.
- A malformed action is refused when clicked, never a crash.

## Workflow

1. Create the folder and files with `file_actions` (`./.data/plugins/<id>/…`).
2. `plugin` action `reload` re-reads the roster, `list` confirms the new plugin, `start`
   spawns the pool, `call` invokes a tool, `logs` shows the ring, `events` drains instance
   events.
3. In chat the model calls `plugin_<id>_<tool>` directly, or `plugin` action `call` with
   `{"plugin":"<id>","tool":"<name>","args":{…}}`.
4. The system must be enabled first (`plugins_enabled`, the row at the bottom of the tools
   side panel), otherwise no plugin tool reaches the model.
5. A plugin that should travel: export it as a `.zip` in the plugin manager (or zip the folder
   yourself) and import that `.zip` on the other machine. The import lands it at
   `.data/plugins/<manifest id>/`, resolves the interpreter through the app-data environment,
   installs what `requirements.txt` (`uv pip install --python <venv python> -r …`) or
   `package.json` (`npm install --omit=dev` in the folder) declares, then starts the
   instances. Declare the dependencies in those files: the static import scan is not trusted
   (`import yaml` names PyYAML only by convention), so nothing is installed from it. A
   problem the import reports means the plugin is installed but stays stopped until that line
   is fixed.

## Rules

- The child starts in the plugin folder with its own interpreter — never a shell string.
- Never put credentials in the plugin folder; read them from the settings values.
- A `.js` entry inside a `"type": "module"` workspace is ESM: name it `server.mjs`, or use
  CommonJS with `.cjs`.
- One plugin, one purpose. Its tools share the instance pool and the settings page.
- A reply is text the model reads: keep it small, structured, free of ANSI noise.
"#
        .to_string();
    body.push_str("\n");
    body.push_str(PYTHON_POINTER);
    body
}

// ─── Tool description ────────────────────────────────────────────────────────

/// The `agent_admin` tool schema description. Short on purpose — the full
/// creation reference lives in the sub-agent manual, which the pointer block
/// announces and the model reads on demand.
pub fn agent_admin_description() -> String {
    "Manage the sub-agent roster explicitly (self-evolution mode): create, update, list or \
     delete agents of type `llm` / `cli` / `cloud`. A created agent persists in the roster \
     and, with the sub-agent system enabled, is selectable with `call_subagent` from your \
     next message (a turn resolves its roster once at the start). Read the \
     manual `.data/manuals/create-subagent.md` BEFORE the first `save` of this session — it \
     carries the field tables, a copyable example per type and the exact error strings. \
     Never guess the schema."
        .to_string()
}

// ─── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod voice_tests {
    use super::*;
    use crate::VoiceConfig;

    fn voice(intensity: &str, mood: &str) -> VoiceConfig {
        VoiceConfig {
            enabled: true,
            intensity: intensity.into(),
            mood: mood.into(),
            proactive: true,
        }
    }

    #[test]
    fn disabled_voice_renders_nothing() {
        let mut cfg = voice("natural", "calm");
        cfg.enabled = false;
        // The empty string is the contract: `build_prompt_bundle` pushes
        // nothing, so the request stays byte-identical to a build without the
        // feature.
        assert!(voice_block(&cfg, None).is_empty());
        assert!(voice_block(&cfg, Some("zh-CN")).is_empty());
    }

    /// The accuracy rules: off by default (empty string), and the interface
    /// language picks the block — `zh*` Chinese, everything else English.
    #[test]
    fn accuracy_rules_follow_switch_and_language() {
        assert!(accuracy_guidelines_block(false, Some("zh-CN")).is_empty());
        assert!(accuracy_guidelines_block(false, None).is_empty());

        let zh = accuracy_guidelines_block(true, Some("zh-CN"));
        assert!(zh.starts_with("【准确性准则】"), "{zh:?}");
        assert!(zh.contains("待确认："), "{zh:?}");
        assert!(zh.ends_with("可能已过时」。"));

        let en = accuracy_guidelines_block(true, Some("en"));
        assert!(en.starts_with("【Accuracy rules】"), "{en:?}");
        assert!(en.contains("To verify: "), "{en:?}");
        // No language in the config = English, like the voice block.
        assert_eq!(accuracy_guidelines_block(true, None), en);
    }

    #[test]
    fn chinese_language_gets_the_chinese_rules() {
        let cfg = voice("natural", "");
        let en = voice_block(&cfg, Some("en"));
        let zh = voice_block(&cfg, Some("zh-CN"));
        assert!(en.starts_with("VOICE:"));
        assert!(zh.starts_with("语气："));
        assert!(!zh.contains("VOICE:"));
        // zh-TW shares the Chinese rules; the words are model-facing, not UI.
        assert!(voice_block(&cfg, Some("zh-TW")).starts_with("语气："));
        // No language in the config = English.
        assert!(voice_block(&cfg, None).starts_with("VOICE:"));
    }

    #[test]
    fn tiers_and_mood_land_in_the_block() {
        let restrained = voice_block(&voice("restrained", ""), None);
        let warm = voice_block(&voice("warm", ""), None);
        assert!(restrained.contains("Keep the warmth low"));
        assert!(warm.contains("Let it show"));
        // An unknown tier falls back to `natural` instead of rendering nothing.
        let fallback = voice_block(&voice("nonsense", ""), None);
        assert!(fallback.contains("Warmth is fine when it is real"));

        let cfg = voice("natural", "low");
        let zh = voice_block(&cfg, Some("zh-CN"));
        assert!(zh.contains("此刻的心情：有点累，但还在。"));
        // The correctness exception is the last line the model reads.
        assert!(zh.trim_end().ends_with(VOICE_EXCEPTION_ZH));

        // An unknown mood renders no mood line at all.
        assert!(!voice_block(&voice("natural", "grumpy"), None).contains("Right now you feel"));
    }

    /// The split marker is a rule in the block and a line in the renderer
    /// (`src/bubbles.ts`); both languages must carry it, or a Chinese turn
    /// would answer in one wall while an English one answers in three lines.
    #[test]
    fn both_languages_carry_the_multi_bubble_rule() {
        let cfg = voice("natural", "");
        assert!(voice_block(&cfg, None).contains('\u{00b6}'));
        assert!(voice_block(&cfg, Some("zh-CN")).contains('\u{00b6}'));
    }

    /// The honesty rule is not gated by anything: the layer itself is what
    /// invites the aside, so both languages must forbid the invented biography
    /// that aside slides into. A fake memory is discovered by the next question.
    #[test]
    fn no_invented_life_in_either_language() {
        let cfg = voice("warm", "");
        assert!(voice_block(&cfg, None).contains("Never invent a life"));
        assert!(voice_block(&cfg, Some("zh-CN")).contains("不要编造生活"));
        // and it does not eat the tail: the correctness exception is still last
        assert!(voice_block(&cfg, None).trim_end().ends_with(VOICE_EXCEPTION_EN));
    }

    /// The `[Proactive check-in]` rule moved into the kickoff message
    /// (`src/i18n`, `app.initiative.*`): it is needed on at most two turns a
    /// day, while this block rides in every request. The invariant that
    /// replaces the old per-switch assertion is stronger — toggling the
    /// check-in must not change a single byte, or a cache entry is thrown away
    /// for a rule this block no longer carries.
    #[test]
    fn proactive_switch_costs_no_prompt_bytes() {
        let on = voice("natural", "");
        let mut off = voice("natural", "");
        off.proactive = false;
        assert_eq!(voice_block(&on, None), voice_block(&off, None));
        assert_eq!(
            voice_block(&on, Some("zh-CN")),
            voice_block(&off, Some("zh-CN"))
        );
        // The marker rule stays unconditional: it shapes every reply, so it is
        // the one thing no switch may remove.
        assert!(voice_block(&off, None).contains('\u{00b6}'));
    }

    /// The personality block is the user's words plus one header line, and an
    /// unset file must cost zero bytes — the caller only pushes `\n\n` when
    /// this returns something.
    #[test]
    fn soul_block_labels_the_users_words_and_stays_empty_when_unset() {
        assert!(soul_block("", None).is_empty());
        assert!(soul_block("  \n\t ", Some("zh-CN")).is_empty());

        let en = soul_block("  You are Lin, 22, a florist.\n", Some("en"));
        assert!(en.starts_with("PERSONALITY"), "{en:?}");
        assert!(en.contains("\nYou are Lin, 22, a florist."), "{en:?}");
        assert!(en.ends_with("florist."), "trailing space must be trimmed: {en:?}");

        let zh = soul_block("你是林小满。", Some("zh-CN"));
        assert!(zh.starts_with("性格设定"), "{zh:?}");
        assert!(zh.ends_with("你是林小满。"), "{zh:?}");
        // zh-TW shares the Chinese header: model-facing, not UI.
        assert!(soul_block("你是林小满。", Some("zh-TW")).starts_with("性格设定"));
        // No language in the config = English, like the voice block.
        assert!(soul_block("x", None).starts_with("PERSONALITY"));
    }

    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> chrono::DateTime<chrono::Local> {
        use chrono::TimeZone;
        chrono::Local
            .with_ymd_and_hms(year, month, day, hour, minute, 0)
            .single()
            .expect("a local wall time")
    }

    /// A person knows what time it is; without this the model cannot say
    /// "go to sleep" at 3am. The line goes to the per-turn tail, never into the
    /// system prompt (it changes every minute).
    #[test]
    fn clock_note_renders_the_local_time() {
        let cfg = voice("natural", "");
        // 2025-06-12 is a Thursday.
        let en = clock_note(cfg.enabled, Some("en"), at(2025, 6, 12, 23, 41));
        assert!(en.contains("Thursday"), "{en}");
        assert!(en.contains("2025-06-12"), "{en}");
        assert!(en.contains("23:41"), "{en}");

        let zh = clock_note(cfg.enabled, Some("zh-CN"), at(2025, 6, 12, 23, 41));
        assert!(zh.contains("星期四"), "{zh}");
        assert!(zh.contains("23:41"), "{zh}");
        // Midnight and noon are not confused, and minutes are zero-padded.
        assert!(clock_note(cfg.enabled, Some("en"), at(2025, 6, 13, 0, 5)).contains("00:05"));

        let mut off = voice("natural", "");
        off.enabled = false;
        assert!(clock_note(off.enabled, Some("en"), at(2025, 6, 12, 23, 41)).is_empty());
        // The switch is the only gate now: the `timer` tool turns it on with the
        // voice layer off, because `timer_set`'s `at` needs the current time.
        assert!(!clock_note(true, Some("en"), at(2025, 6, 12, 23, 41)).is_empty());
    }

    /// Guards the prompt budget: the block rides in every system prompt, so a
    /// rewrite that adds a paragraph is a regression even if the words are
    /// nicer. Measured 1401 B (en) / 1414 B (zh) after the second token pass —
    /// roughly 350 and 340 tokens on every request, on top of the turn tail.
    /// The ceiling sits ~4% above that: it catches a paragraph, not a reworded
    /// line. (It was 2148 / 2020 before: the `[Proactive check-in]` rule moved
    /// into the kickoff, and every rule below was rewritten to its shortest
    /// honest form. The six cuts that went too deep — "one line", "their
    /// preferences", the list exclusion, "real checklists" and their Chinese
    /// twins — were restored: those are behaviour, not wording.)
    #[test]
    fn voice_block_stays_small() {
        let en = voice_block(&voice("warm", "cheerful"), None);
        let zh = voice_block(&voice("warm", "cheerful"), Some("zh-CN"));
        // Run with `-- --nocapture` for the numbers this guards.
        println!("voice block: en {} bytes, zh {} bytes", en.len(), zh.len());
        assert!(en.len() < 1_450, "en voice block grew to {}", en.len());
        assert!(zh.len() < 1_465, "zh voice block grew to {}", zh.len());
    }

    /// The voice-turn note is per-turn, so it never inflates the stable system
    /// prompt; it says the two things the capsule needs — short, and spoken.
    #[test]
    fn voice_turn_note_is_short_in_both_languages() {
        let zh = voice_turn_note(Some("zh-CN"));
        assert!(zh.starts_with("语音输入"));
        assert!(zh.contains("短小精炼"));
        let en = voice_turn_note(Some("en"));
        assert!(en.starts_with("VOICE INPUT"));
        assert!(en.contains("short"));
        // Unknown/absent language renders like the voice block: English.
        assert!(voice_turn_note(None).starts_with("VOICE INPUT"));
        assert!(zh.len() < 300 && en.len() < 300);
    }
}
