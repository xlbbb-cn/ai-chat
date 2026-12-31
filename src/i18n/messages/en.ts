/**
 * English strings — the source of truth for the whole i18n catalogue.
 *
 * Conventions
 * - Nested groups keep related strings together; components read them with a
 *   dot path, e.g. `t("settings.appearance.title")`.
 * - `{name}` placeholders are replaced by the values passed as the second
 *   argument of `t()`.
 * - A `{ one, other }` value selects the branch matching `t(key, { count })`
 *   (see `src/i18n/index.tsx`). Locales that do not inflect for plurals use a
 *   plain string instead.
 */
const en = {
  common: {
    save: "Save",
    saving: "Saving...",
    saveChanges: "Save Changes",
    saved: "Saved",
    cancel: "Cancel",
    close: "Close",
    collapse: "Collapse panel",
    delete: "Delete",
    edit: "Edit",
    add: "Add",
    all: "All",
    none: "None",
    reset: "Reset",
    refresh: "Refresh",
    retry: "Retry",
    done: "Done",
    loading: "Loading...",
    copy: "Copy",
    copied: "Copied!",
    enable: "Enable",
    disable: "Disable",
    unnamed: "(unnamed)",
    empty: "(empty)",
  },

  // Start screen — the boot veil shown before the app itself, until the shell
  // has its config AND the launch-time database pass has settled. Two lines
  // only: what the launch is doing. The titlebar above already says the name.
  start: {
    booting: "Starting…",
    maintenance: "Tidying the database…",
  },
  voiceInput: {
    entry: "Voice input",
  entryTitle: "Voice input (in current chat; new chat from home)",
    placeholder: "Listening…",
    listening: "Listening · sends after a pause",
    startingDictation: "Starting dictation…",
    thinking: "Thinking…",
    thinkingLabel: "Thinking",
    toolRunning: "Running actions…",
    actionsLabel: "Actions",
    answering: "Answering…",
    done: "Done",
    waitingOutput: "Waiting for model output…",
    stopGenerating: "Stop generating",
    sendNow: "Finish dictation and send",
    listenAgain: "Dictate again",
    restoreWindow: "Back to full window (Esc)",
    hintEsc: "Esc or click the rabbit to restore",
    paused: "Paused",
    pausedPlaceholder: "Paused — click the wave to listen again",
    pauseListening: "Pause listening",
    resumeListening: "Resume listening",
    bargeInPlaceholder: "Speak to add input…",
    speakToAdd: "Speak to add",
    micOff: "Microphone off",
    micOffPlaceholder: "Microphone off — press {shortcut} or click the wave to listen again",
    micOffBargeInPlaceholder: "Microphone off — press {shortcut} to listen again",
    hintMic: "{shortcut} toggles the mic",
    continuousOn: "Continuous on",
    continuousOff: "Continuous off",
    stageConnect: "Connecting to the model…",
    stagePlan: "Working out what to do…",
    stageDeep: "Reasoning through the answer…",
    initializing: "Initializing…",
  },

  app: {
    newChat: "New Chat",
    newChatTitle: "New chat",
    toolbarAgents: "Agents",
    toolbarAgentsTitle: "Sub Agents",
    toolbarAgentsTitleEnabled: "Sub Agents (Enabled)",
    toolbarSkills: "Skills",
    toolbarMcp: "MCP",
    toolbarMcpTitle: "MCP Servers",
    toolbarTools: "Tools",
    toolbarHistory: "History",
    toolbarSettings: "Settings",
    toolbarMore: "More tools",
    toolbarMoreBuiltin: "Built-in tools",
    toolbarMoreDynamic: "Dynamic tools",
    pluginMenuFailed: "Plugin menu failed: {error}",

    windowMinimize: "Minimize",
    windowMaximize: "Maximize",
    windowRestore: "Restore",
    windowClose: "Close",
    appMenu: "App menu",
    appMenuOpenDataDir: "Open app data directory",
    appMenuOpenWorkspaceDir: "Open workspace directory",
    appMenuOpenWorkspaceData: "Open workspace data folder",
    appMenuSaveBackup: "Back up…",
    appMenuRestoreBackup: "Restore backup…",
    appMenuMarkdownEdit: "Markdown edit…",
    appMenuReportIssue: "Report an issue…",
    devNotify: "Test notification",
    devNotifyTitle:
      "Dev build only — click for a plain card, Shift+click for one with a button",

    workspaceSwitch: "Switch workspace",
    workspaceSwitchAria: "Workspace {workspace} — switch workspace",
    workspaceCurrent: "Current",
    workspaceMissing: "Not found",
    workspaceRemove: "Remove from list (the folder is not deleted)",
    workspacePickOther: "Choose another folder…",
    workspacePickTitle: "Choose a workspace folder",
    workspaceBusy: "A reply is still streaming — switch when the turn ends.",
    workspaceShadowNote:
      "This window keeps its own settings and shares the history — both are lost when it closes.",
    workspacePrimaryNote:
      "Main window — the settings every window starts from, and the shared history, are saved here.",

    workspaceCreate: "New workspace…",
    workspaceCreateTitle: "New workspace",
    workspaceCreateDefaultName: "New workspace",
    workspaceBranchSwitch: "Switch branch",
    workspaceBranchAria: "Branch {branch} — switch branch",
    workspaceBranchTitle: "Git branch: {branch}",
    workspaceBranchDetached: "Git detached HEAD: {branch}",
    workspaceBranchCurrent: "Current",
    workspaceBranchLoading: "Reading branches…",
    workspaceBranchEmpty: "No local branches",

    dream: {
      hint: "Click to let me take a short nap",
      statusTitle: "Tidying skills and memory…",
      statusDetail: "Dreaming Scene {round}/{tools}",
      phase: {
        inventory: "Taking stock of skills and memory",
        files: "Checking skill files",
        skills: "Merging overlapping skills",
        memory: "Consolidating memory entries",
        wrap_up: "Wrapping up the report",
      },
      resultTitle: "Maintenance finished",
      resultDismiss: "Click to dismiss",
      ariaStart: "Click to let me take a short nap and tidy skills and memory",
      ariaRunning:
        "Napping while tidying skills and memory; double-click to stop, not recommended",
      failed: "Memory maintenance failed: {error}",
      reviewPending:
        "{count} turn(s) waiting for a retrospective — click the face to tidy",
    },

    tip: {
      organizeMemory:
        "Save facts with the memory tool; review them in Settings → Debug.",
      skills:
        "Enable a skill in the Skills panel, then type /skill to load it.",
      subAgents: "Type +agent in a new chat to embed a sub-agent's role.",
      fileMentions:
        "Type @ in the composer to attach a file; PDFs become Markdown.",
      figures:
        "Ask for a diagram to get a figure card; drag 3D scenes to orbit.",
      maintenance:
        "Turn on self-evolution mode, then click the face to tidy skills and memory.",
      backup:
        "Titlebar ⋯ menu exports config, skills, memory and history as one zip.",
      createSkill: "Skills panel → + New Skill, then load it with /skill.",
      mcpSetup:
        "MCP panel → + Add Server: command for stdio, URL and token for SSE.",
      subAgentCreate:
        "Agents panel → + New Agent, enable it, then embed it with +agent.",
      scriptLibrary:
        "Ask the assistant to save a command as a script; run_shell runs it by name.",
      modelDepth:
        "Switch models from the toolbar; reasoning models add a depth control.",
      workspaceSwitch:
        "Click the workspace name in the titlebar to switch workspace.",
      timerBackground:
        "Let the assistant wait on a timer; enable background execution too.",
    },

    backupExportLabel: "Exporting and compressing the backup...",
    backupExportPreparing: "Preparing the backup export...",
    backupExportHint: "Chat is locked during export and sending is disabled.",
    backupExportFailed: "Backup export failed: {error}",

    updateAvailable:
      "New version {version} is available — you are on {current}.",
    viewUpdate: "View update",
    dismiss: "Dismiss",
    noticeDismiss: "Dismiss notice",
    toolDisabledNotice:
      "`{tool}` failed {limit} times in a row — disabled for this session.",
    budgetExhaustedNotice:
      "Tool budget spent ({rounds} rounds, {toolCalls} calls) — wrapping up with what it has.",

    timers: {
      title: "Timers",
      untitled: "timer",
      firesIn: "in {time}",
      firesAt: "Fires at {time}",
      cancel: "Cancel timer",
      otherSession:
        "Timer “{label}” fired in another chat session. Insert it here to continue that task.",
      insert: "Insert into input",
      dismiss: "Dismiss",
      sleepLock: "Sleep blocked",
      sleepLockRunning: "Sleep blocked · turn {time}",
      sleepLockHint:
        "Keeps the machine awake while a timer or a turn is pending.",
    },

    resume: {
      planStale: "Left off at {time} · {count} unfinished",
      plan: "{count} unfinished",
      interrupted: "The last turn stopped halfway",
      resume: "Continue",
      dismiss: "Leave it",
      prompt:
        "[Resume] Pick the unfinished list back up: {titles}. Continue from where it stopped, one step at a time, and do not re-explain the plan from the start.",
      interruptedPrompt:
        "[Resume] The last turn stopped halfway. Continue from where it broke off — do not start over.",
    },

    initiative: {
      gapMinute: "{count} minutes",
      gapHour: "{count} hours",
      gapDay: "{count} days",
      plan: "[Proactive check-in] Nobody has spoken for {gap}. Still open on the list: {titles}.\nThis is your own silence, not a request: one short line, no summary, no remark about the pause, no question mark unless you need an answer.",
      silence:
        "[Proactive check-in] Nobody has spoken for {gap}, and the last line was yours.\nThis is your own silence, not a request: one short line, no summary, no remark about the pause, no question mark unless you need an answer.",
    },

    background: {
      cancel: "Cancel task",
      toolName: "Background",
    },

    fileMention: {
      title: "Insert file reference",
      converts: "text",
      convertsHint:
        "Sent as Markdown — #2 quotes one page, paragraph, slide or sheet",
      pathOnly: "path",
      pathOnlyHint:
        "Content is not sent — the assistant gets the path and can read the file with a tool",
      handoffHint: "check the reference file: {path}",
      rangeIgnored:
        "{name} cannot be sliced here — the range was ignored and only the path is sent",
      hint: "↑↓ choose · #12-24 picks lines · #2 picks a page or paragraph · Esc closes",
      loading: "Loading workspace files…",
      noMatches: "No file matches “{query}” for this model.",
      listFailed: "Could not list workspace files: {error}",
      readFailed: "Could not read {name}: {error}",
      rangeNotSupported:
        "{name} cannot be sliced by lines — attached the whole file.",
      binaryRefused:
        "{name} looks like binary, so it was not attached — read or convert it with a tool instead.",
      pdfFailed: "Could not convert the PDF {name}: {error}",
      docFailed: "Could not convert {name}: {error}",
      converting: "Converting {name} to Markdown…",
      unitPage: "page {page} / {total}",
      unitParagraph: "paragraph {page} / {total}",
      unitSlide: "slide {page} / {total}",
      unitSheet: "sheet {page} / {total}",
      unitPart: "{page} / {total} ({unit})",
    },
    slashMention: {
      title: "Slash commands & capability references",
      hint: "↑↓ choose · Enter/Tab insert or run · Esc close",
      loading: "Loading workspace skills and sub-agents…",
      noMatches: "No capability matches “{query}”.",
      listFailed: "Could not list workspace skills: {error}",
      modeOn: "{mode} mode on — applies to the next turn",
      modeOff: "{mode} mode off",
    },
    agentMention: {
      listFailed: "Could not list sub-agents: {error}",
    },
    subWorkspace: {
      title: "Choose a sub-workspace",
      hint: "↑↓ choose · Enter/Tab insert · Esc close · new sessions only",
      loading: "Loading workspace folders…",
      noMatches: "No folder matches “{query}”.",
      noFolders: "No folder to offer; type a name to create one.",
      create: "New folder",
      createTitle: "Create {path} and use it for this conversation",
      createFailed: "Could not create the folder {path}: {error}",
      listFailed: "Could not list workspace folders: {error}",
    },
    attachmentUnsupported:
      "{names}: {model} cannot read this format; only the path is handed over.",
    composer: {
      dropHint:
        "Drop to attach — copied to .data/tmp (or referenced in place) and inserted as @",
      busy: "The assistant is replying: add files once this turn ends.",
      tooLarge: "{name} is too large to attach (24 MB limit).",
      empty: "{name} has no content (the clipboard provided no file data).",
      unreadable: "Could not read {name}: {error}",
      saveFailed: "Could not save {name}: {error}",
      dropFailed: "Could not attach the dropped file: {error}",
      toolFile: "File",
      toolCapability: "Capability",
      toolWorkspace: "Folder",
    },
    messageRenderFailed: "This message could not be rendered: {error}",
    interfaceCrashed: "The interface stopped drawing",
    interfaceCrashedHint:
      "Something outside a message threw while the window was rendering, so the whole interface was taken down to keep the session intact. Nothing is lost — the conversation is stored; reload to draw it again.",
    reloadWindow: "Reload window",
    // `#` (and the `/` picker's agent rows) exist in a new conversation only
    // (frozen by its first send); `inputPlaceholderNew` is the fresh-composer
    // variant.
    inputPlaceholder:
      "Type a message… (@ file, / capability, Enter to send)",
    inputPlaceholderNew:
      "Type a message… (@ file, / capability, # sub-workspace, Enter to send)",
    injections: {
      title: "Added mid-turn",
      queued: "Waiting to be delivered",
      placeholder:
        "The assistant is working — type an update to add it mid-turn (Enter to add)",
    },
    selectModel: "Select model",
    modelFilterPlaceholder: "Filter models…",
    modelFilterEmpty: "No matching models",
    reasoningDepth: "Thinking depth",
    reasoningDepthTitle:
      "How much the model should think before answering. Only the levels this model supports are listed.",
    reasoningDefault: "Default",
    reasoningOff: "Off",
    reasoningLow: "Low",
    reasoningMedium: "Medium",
    reasoningHigh: "High",
    reasoningMax: "Max",
    modelSettingsLocked:
      "This conversation's turn is still running — its model and thinking depth stay as they are until it ends.",
    modelPinned:
      "Model pinned for this conversation (Settings → Advanced): it keeps the model of its first reply, because the provider caches prompts per model and a switch would re-read the whole transcript. Start a new conversation, or turn the pin off.",
    send: "Send",
    stop: "Stop",
    append: "Add",
    appendTitle:
      "Add this to the turn that is running (Enter does the same). Clear the box to stop it instead.",
    stoppingSummary: "Summarizing",
    stopConfirm: {
      title: "Stop this turn?",
      body:
        "It is still working. Summarizing writes down where things stand before the turn ends; stopping now throws that part away.",
      instant: "Stop now",
      instantHint: "Break it off at once — nothing is summarized.",
      graceful: "Stop and summarize",
      gracefulHint:
        "Finish the current step, recap plan / done / not done, then end.",
      gracefulPending: "Summarizing — waiting for the recap.",
    },
    stopSummaryNotice:
      "Stopping after a progress summary: the turn ends as soon as it is written.",
    contextUsage: "Context usage: {percent}%",
    contextUsageWithCache:
      "Context usage: {percent}% · cache hit {cachePercent}%",

    generationStopped: "[Generation stopped]",
    turnWriteFailed:
      "This message could not be stored in the conversation, so the turn was not sent (the model's history is read from the stored transcript — without this row it would answer the previous question): {error}",
    turnLostEvent:
      "This turn ended in the backend without a terminal event, so it was closed here. What had already been generated is kept.",

    notify: {
      doneTitle: "Task completed",
      errorTitle: "Task failed",
      askTitle: "Assistant is asking",
      confirmTitle: "Approval required",
      timerTitle: "Timer fired",
      snooze: "Remind me in 10 minutes",
    },
    sessionSwitchBlocked:
      "A reply is currently being generated. Please stop it before switching history sessions.",
    deleteFailed: "Failed to delete message: {error}",
    forkFailed: "Failed to fork session: {error}",
    markdownPathEmpty: "Markdown file path is empty.",
    markdownSaveFailed: "Failed to save markdown file: {error}",
    continueUnfinished:
      "Continue the unfinished reply above without repeating what you already generated.",

    markdownEditorAria: "Markdown editor",
    markdownEditorTitle: "Markdown Edit",
    markdownPdf: "Export PDF",
    markdownPdfTip: "Write the preview to a PDF file (A4, light theme).",
    pdfFailed: "PDF export failed: {error}",
    pdfFallback:
      'No Edge or Chrome found — opened the print dialog instead. Choose "Save as PDF" there.',

    planMode: {
      toggle: "Plan",
      commandDescription: "Toggle plan mode (read-only: plan first, implement after you confirm)",
      strip: "Plan · v{revision} · {lines} lines",
      open: "Open plan",
      modalAria: "Plan review",
      modalTitle: "Plan · v{revision}",
      lines: "{lines} lines",
      editorAria: "Plan (rich text)",
      rt: {
        toolbar: "Formatting",
        paragraph: "Body text",
        heading1: "Heading 1",
        heading2: "Heading 2",
        heading3: "Heading 3",
        bold: "Bold",
        italic: "Italic",
        strike: "Strikethrough",
        inlineCode: "Inline code",
        bulletList: "Bulleted list",
        numberedList: "Numbered list",
        quote: "Quote",
        codeBlock: "Code block",
        hr: "Divider",
        undo: "Undo",
        redo: "Redo",
        mermaidSource: "Source",
        mermaidPreview: "Preview",
        mermaidDiagram: "Mermaid diagram",
        mermaidFailed: "Could not draw this diagram",
      },
      close: "Close",
      submit: "Submit edit & feedback",
      submitTitle:
        "Save the edited plan file and send the change (a unified diff) to the assistant as your next message.",
      implement: "Start implementation",
      implementTitle:
        "Save any pending edit, leave plan mode and send the go-ahead: the assistant gets all tools back and implements the plan.",
      unchanged: "No changes — nothing was sent.",
      discardHint: "Unsaved edits — press Esc / Close again to discard them.",
      saving: "Saving…",
      modalHint: "Edit the plan, then submit it as feedback — or start implementation.",
      diffLegend:
        "Green = added · Red = removed, against the previous revision — the marks clear once you edit.",
      streamingLock: "This conversation is still answering — wait until the turn ends.",
      implementPrompt:
        "[Start implementation] The plan is confirmed: {path} (v{revision}). Plan mode is off and the write tools are back — read the plan file as it stands and implement it step by step.",
    },

    researchMode: {
      toggle: "Research",
      commandDescription: "Toggle research mode (writes a research report)",
      strip: "Research report · v{revision} · {lines} lines",
      open: "Open research report",
      modalTitle: "Research report · v{revision}",
    },

    research: {
      modalAria: "Research report",
      close: "Close",
      contents: "Contents",
      sources: "Sources",
      sourcesCount: { one: "{count} source", other: "{count} sources" },
      minutes: { one: "{count} min read", other: "{count} min read" },
      copyMarkdown: "Copy Markdown",
      copyTitle: "Copy the report's Markdown source to the clipboard.",
      copied: "Markdown copied",
      copyFailed: "Copy failed",
      print: "Print / PDF",
      printTitle: "Export the report as a PDF (A4, light theme).",
      pdfSaved: "PDF saved",
      jumpToSource: "Jump to source",
      openLink: "Open link",
      citeAria: "Source {n}",
    },

    confirm: {
      titleSudo: "Privileged operation (sudo)",
      titleElevation: "Privileged operation (administrator)",
      titleExternalAgent: "External agent request",
      titleRisk: "Risk Level {level} — confirm execution",
      titleDangerous: "Dangerous command detected",
      badgeSudo: "SUDO",
      badgeAdmin: "ADMIN",
      badgeExternalAgent: "AGENT",
      badgeRisk: "RISK",
      badgeDangerous: "DANGEROUS",
      reason: "Reason:",
      type: "Type:",
      score: "Score: {score}/100",
      blacklistHits: "Blacklist hits",
      penaltyItems: "Penalty items",
      username: "Username (optional)",
      usernamePlaceholder: "leave blank for current user",
      password: "Password",
      passwordPlaceholder: "required",
      sudoHint: "Runs with elevated privileges and may change your system.",
      elevationHint:
        "Asks for admin elevation (UAC); may change system settings.",
      externalAgentHint:
        "This agent runs outside the app, with your permissions in the workspace.",
      deny: "Deny",
      allow: "Allow",
    },

    gate: {
      expand: "Expand",
      collapse: "Collapse",
    },

    ask: {
      title: "The assistant is asking you",
      progress: "{answered}/{total} answered",
      contextBody: "Message",
      tabN: "Q{n}",
      customPlaceholder: "Type your own answer…",
      incomplete: "Answer every question, then submit.",
      ready: "All questions answered — ready to submit.",
      dismiss: "Dismiss",
      submit: "Submit answers",
    },

    agents: {
      planner: "Planner",
      selector: "Selector",
      aggregator: "Aggregator",
      tool: "Tool",
      planDone: "Plan completed — {count} tasks total",
      plannerMonitoring: "Planner monitoring — {count} tasks",
      plannerActionSchedule: "Planner scheduled tasks",
      plannerActionSend: "Planner request → {target}",
      plannerActionStatus: "Planner checked agent status",
      plannerActionHistory: "Planner read bus history",
      plannerActionSubscribe: "Planner subscribed to {target}",
      plannerActionUnsubscribe: "Planner unsubscribed from {target}",
      plannerActionDirect: "Planner directive → {target}",
      plannerActionEndTask: "Planner ended {target}",
      plannerActionFinish: "Planner finished supervision",
      plannerActionUnknown: "Planner action: {action}",
      selectionDone: {
        one: "Selected {count} agent — {names}",
        other: "Selected {count} agents — {names}",
      },
      aggregated: {
        one: "Aggregated {count} subtask result",
        other: "Aggregated {count} subtask results",
      },
      loadingSkill: "Loading skill: {name}",
    },
  },

  chat: {
    thoughtProcess: "Thought Process",
    reasoningShowFull: "Show full reasoning ({size} KB total)",
    turnSubWorkspace: "Sub-workspace",
    turnRoles: "Roles",
    turnSkills: "Skills",
    turnMode: "Mode",
    // The activity panel head (ActivityHead, PATCH v2.18): the two states of
    // the turn plus its summary.
    activityRegion: "Assistant activity",
    activityWorking: "Thinking",
    activityDone: "Thought for {seconds}s",
    activityDoneNoTime: "Done",
    activitySummaryCalls: "{count} tool calls",
    activitySummaryTodos: "{done}/{total} todos",
    activitySummaryBackground: "{count} running in background",
    // Title row of the plan step (the demo's "任务计划 · <title>").
    todoPlanTitle: "Plan · {title}",
    tokenUsage: "Token usage",
    retryTitle: "Retry this unfinished user message",
    exportTitle: "Export this reply to PDF",
    copyTitle: "Copy this reply",
    deleteTitle: "Delete this message",
    forkTitle: "Fork conversation from this message",
    injected: "Added mid-turn",
    systemNotes: "System notes",
    stoppedNote: "Generation stopped",
    interruptedNote: "Generation interrupted (cut off before it finished)",
    foldMore: "Show more",
    // A file path inside a reply: accent like a mention, click reveals.
    filePathRevealTitle: "Click to reveal this file in the file manager",
    filePathRevealFailed: "Could not reveal this file: {error}",
    // A markdown link inside a reply: http(s) opens the browser, file: the file.
    linkOpenFailed: "Could not open this link: {error}",
    fileLinkOpenFailed: "Could not open this file: {error}",
    // The full-window view of one picture from a reply (ImageLightbox).
    imagePreview: {
      title: "Image",
      close: "Close this picture",
      reveal: "Show in folder",
    },
    foldLess: "Show less",
    continue: "Continue",
    // One turn's cost, shown next to a finished reply's action buttons.
    turnMeta: "{duration} · {tokens}",
    turnMetaWithCache: "{duration} · {tokens} · cache hit {percent}%",
    turnDurationSeconds: "{seconds}s",
    turnDurationMinutes: "{minutes}m {seconds}s",
    turnTokens: "{count} tokens",
    // Accessible name of the plan card's progress track.
    todoProgress: {
      one: "{done} of {count} task complete",
      other: "{done} of {count} tasks complete",
    },
  },

  figure: {
    title: "Figure {index}",
    diagramTitle: "Diagram {index}",
    drawing: "Drawing…",
    rendering: "Rendering…",
    save: "Save PNG",
    saving: "Saving…",
    saved: "Saved · {path}",
    saveFailed: "Save failed",
    resetView: "Reset view",
    zoomIn: "Zoom in",
    zoomOut: "Zoom out",
    zoomLevel: "Zoom: {percent}%",
    actualSize: "Actual size",
    saveAll: "Save all figures",
    openFolder: "Open figures folder",
    webglUnavailable:
      "3D needs WebGL, which is unavailable in this environment.",
    open: "Open",
    reveal: "Show in folder",
    opening: "Opening…",
    opened: "Opened",
    openFailed: "Could not open",
    linkInvalid: "This is not an http(s) link, so no card was made.",
    pathInvalid: "This is not a file in the workspace, so no card was made.",
    saveHtml: "Save HTML",
    htmlTooLarge: "Dynamic figure is too large to run",
    playsWhenDone: "Plays when the reply finishes",
    playDynamic: "Play dynamic figure",
    sandboxHint: "Contains script · runs sandboxed · no network",
    rememberSession: "Play automatically this session",
    navigatedAway:
      "This figure tried to load an outside page, so it was stopped",
    unrenderable: "This figure could not be drawn: the source did not parse.",
    copySource: "Copy source",
    showSource: "Show source",
  },

  toolGroup: {
    completed: {
      one: "{count} tool call completed",
      other: "{count} tool calls completed",
    },
    completedWithErrors: {
      one: "{count} step: {done} completed, {errors} failed",
      other: "{count} steps: {done} completed, {errors} failed",
    },
    completedWithSkipped: {
      one: "{count} step: {done} completed, {skipped} skipped",
      other: "{count} steps: {done} completed, {skipped} skipped",
    },
    completedWithBlocked: {
      one: "{count} step: {done} completed, {blocked} not executed",
      other: "{count} steps: {done} completed, {blocked} not executed",
    },
    completedWithCancelled: {
      one: "{count} step: {done} completed, {cancelled} cancelled",
      other: "{count} steps: {done} completed, {cancelled} cancelled",
    },
    steps: { one: "{count} step", other: "{count} steps" },
    running: "{active} in progress · {done} completed",
    waitingApproval: "{count} waiting for approval",
    thinkingLive: "Thinking · {count} chars · {seconds}s",
    waitingOutput: "Waiting for output · {seconds}s",
    confirmTitle: "Allow this shell command?",
    rejected: "Rejected by user",
    mbusCounts: "mbus · {sent} sent · {received} received",
    /* Sub-agent call card (PATCH v2.21): actions, the thinking count beside the
       live line, the mbus voice line's counts and its quotation marks. */
    agent: {
      openChat: "Chat",
      room: "Room",
      thinkingChars: "thinking {count} chars",
      sent: "{count} sent",
      received: "{count} received",
      voiceBody: "“{body}”",
    },
    metrics: {
      lines: { one: "{count} line", other: "{count} lines" },
      linesRange: "lines {from}–{to}",
      matches: {
        one: "{count} match · {files} file",
        other: "{count} matches · {files} files",
      },
      truncated: "truncated",
    },
    output: {
      show: "Show output",
      showError: "Show error",
    },
    /* What a row's leading glyph means: the kind of work, never its state. */
    kind: {
      read: "File read",
      write: "File write",
      search: "Search",
      exec: "Shell",
      knowledge: "Knowledge",
      plan: "Plan",
      agent: "Sub-agent",
      external: "External",
      other: "Tool",
    },
    /* The trailing mark: how far the call got, or why it stopped. */
    state: {
      queued: "Queued",
      waiting: "Waiting for approval",
      blocked: "Not executed",
      cancelled: "Cancelled",
    },
    /* Why a blocked call never ran; a backend code picks the line. */
    blocked: {
      disabled: "not executed — the tool is disabled for this session",
      budget: "not executed — this turn's tool budget is spent",
    },
  },

  /* The right-hand inspector dock: what one tool call was asked to do and what
     came back. */
  inspector: {
    title: "Call inspector",
    close: "Close the inspector",
    resize: "Drag to resize the inspector",
    input: "Input",
    output: "Output",
    noInput: "No arguments recorded.",
    noOutput: "No output recorded.",
    contentRead: "Content read",
    contentWrite: "Content written",
    contentPatch: "Patch",
    contentDiff: "Diff",
    truncated: "Clipped — the rest is not stored.",
  },

  backgroundGroup: {
    title: "Background",
    running: "{count} running",
    waiting: "{count} waiting",
    serves: "Serve processes",
    tasks: "Background tasks",
    hint: "Waiting for a background result…",
    cancelTask: "Cancel task",
    stopServe: "Stop",
    serveMeta: "pid {pid} · {uptime}",
  },

  settings: {
    aria: "Settings",
    title: "Settings",
    subtitle: "Manage appearance, API and runtime options.",
    shadowNote: "Shadow window — settings saved here are lost on the next launch.",
    navAria: "Settings sections",

    sections: {
      appearance: "Appearance",
      api: "API & Model",
      system: "System Message",
      voice: "Humanization & Voice",
      advanced: "Advanced settings",
      about: "About & Updates",
    },

    backup: {
      title: "Backup",
      subtitle:
        "Export config, skills, memory and chat history as one zip, to a local folder or WebDAV.",
      target: "Backup target",
      targetLocal: "Local folder",
      targetWebDav: "WebDAV",
      localDir: "Local folder",
      localDirHint: "Blank = the backups folder under the app data directory.",
      webdavUrl: "WebDAV URL",
      webdavUrlHint: "e.g. https://dav.example.com/remote.php/dav/files/your-name",
      webdavUser: "Username",
      webdavPassword: "Password",
      webdavDir: "Remote folder",
      webdavInsecure: "Allow plain HTTP",
      webdavInsecureHint:
        "Only https is allowed by default: Basic auth over plain http leaks the password.",
      keep: "Keep",
      keepHint: "Keep only the newest N backups; blank keeps all of them.",
      autoHours: "Automatic backup interval (hours)",
      autoHoursHint:
        "Blank = off. While the app runs, a backup is taken at this interval (applies after saving).",
      autoLast: "Last automatic backup: {time}",
      autoLastFailed: "Last automatic backup failed ({time}): {error}",
      autoNever: "No automatic backup has run yet.",
      test: "Test connection",
      testOk: "Connection works.",
      runNow: "Back up now",
      runStarted: "Backup started — refresh the list in a moment.",
      refresh: "Refresh list",
      files: "Backup files",
      noFiles: "No backups on the target yet.",
      restore: "Restore",
      restoreConfirm:
        "Overwrite the current config, workspace and chat history with {key}? This cannot be undone.",
      restoreTitle: "Restore backup",
      restoreDone: "Restore finished.",
      savedHint: "“Back up now”, the file list and Restore use the saved settings.",
      busy: "Working…",
    },

    security: {
      title: "Security",
      subtitle:
        "Check what the endpoint adds to a request before the model sees it.",
      probeTitle: "Endpoint injection check",
      probeHint:
        "Sends one “hello” with no system prompt and no tools, max_tokens 1, then reads the reported prompt tokens. About {expected} tokens is normal for one message — more means something was prepended.",
      probeRun: "Run check",
      probeRunning: "Checking…",
      probeShowDump: "Ask the model what it received",
      probeClean: "No injected system prompt or tool list detected.",
      probeSuspicious:
        "The count deviates by about {tokens} tokens. Some gateways add a preamble; ask the model what it received.",
      probeRisk:
        "High risk: about {tokens} prompt tokens for a one-word message.",
      probeUnknown: "Cannot judge: {error}",
      probeNoUsage:
        "The endpoint returned no usage figures, so the count cannot be judged.",
      probeBaseline: "Baseline prompt tokens",
      probeExpected: "Expected",
      probeInjected: "Excess",
      probeStatus: "HTTP {status} · {ms} ms",
      probeDumpTitle: "What the model says it received",
      probeDumpHint:
        "Both probe requests declared zero tools, so any tool name below was injected server-side.",
      probeDumpEmpty: "The model returned no text.",
      probeDumpFailed: "The second request failed: {error}",
      probeRetryNote:
        "The endpoint rejected max_tokens, so the check retried with max_completion_tokens — that cost one extra request.",
      probeNote:
        "These checks report a deviation, not proof: a provider may legitimately prepend a tool-usage preamble.",
      probeStale: "Result from {endpoint} · {model}. Run again to test the current settings.",
      accountTitle: "User content accounting",
      accountHint:
        "Each request records the characters of its user messages and a local prompt estimate. Growth the endpoint reports beyond that estimate is content this app did not send. Needs two rounds with usage figures.",
      accountEnable: "Record per-request accounting",
      accountEnableHint:
        "Adds three numbers to each API log row; it sends no extra request.",
      accountThreshold: "Alert threshold (tokens)",
      accountThresholdHint:
        "How far a round may exceed the estimate before it is reported.",
      accountRefresh: "Refresh",
      accountEmpty:
        "No accounted requests yet. Send a message, then refresh.",
      accountNoSession: "Open a conversation to see its accounting.",
      accountDisabled:
        "Accounting is off, so no new request is recorded.",
      accountVerdictClean:
        "No extra content detected in the last {count} comparable requests.",
      accountVerdictRisk:
        "{count} request(s) carried content this app did not send.",
      accountVerdictUnknown: "Not enough comparable requests yet.",
      accountColTime: "Time",
      accountColUserChars: "User chars",
      accountColTokens: "Prompt tokens",
      accountColEstimate: "Estimate",
      accountColResidual: "Residual",
      accountColVerdict: "Verdict",
      accountRowRisk: "Injected",
      accountRowSkipped: "Skipped",
      accountRowEmpty: "—",
    },

    appearance: {
      title: "Appearance",
      subtitle: "Pick how the interface follows your system theme.",
      colorMode: "Color mode",
      themeAuto: "Auto",
      themeLight: "Light",
      themeDark: "Dark",
      palette: "Color scheme",
      paletteDefault: "Default",
      paletteCream: "Cream",
      paletteMacaron: "Muji Bone",
      paletteHint: "Applies immediately and is stored in your configuration.",
      glass: "Frosted glass",
      glassOff: "Off",
      glassSubtle: "Subtle",
      glassStandard: "Standard",
      glassStrong: "Strong",
      glassHint:
        "Off by default: opaque faux glass, no blur. Subtle / Standard / Strong restore translucency and blur.",
      language: "Language",
      languageHint: "Applies immediately and is stored in your configuration.",
      chatBackground: "Chat background",
      chatBackgroundHint:
        "Photo behind the messages; copied into app data when chosen.",
      chatBackgroundChoose: "Choose photo…",
      chatBackgroundReplace: "Replace photo…",
      chatBackgroundDefault: "Use default wallpaper",
      chatBackgroundRemove: "Remove",
      chatBackgroundPickTitle: "Choose a chat background",
      chatBackgroundFilter: "Images",
      chatBackgroundMissing:
        "The saved photo could not be found. Choose another one.",
    },

    api: {
      title: "API & Model",
      subtitle: "Connect any OpenAI-compatible endpoint and pick a model.",
      baseUrl: "Base URL",
      apiKey: "API Key",
      model: "Model",
      modelCatalog: "Model catalog",
      fetchModels: "Fetch Models From API",
      loadingModels: "Loading models…",
      addModelManually: "Add model manually",
      addModelPlaceholder: "gpt-4.1-mini",
      addModelTitle: "Add this model to the catalog",
      providers: "Providers (auto-switch by model name)",
      providersHint:
        "Pick a provider by model name: the first profile whose pattern matches supplies its Base URL and API key; a model that matches nothing uses the default settings above. `*` wildcards are supported (kimi-*, deepseek-*). With patterns filled in, Fetch models keeps only the matching models.",
      providerName: "Name",
      providerBaseUrl: "Base URL",
      providerApiKey: "API key",
      providerModels: "Model patterns (comma separated, e.g. kimi-*, deepseek-*)",
      providerAdd: "Add provider",
      providerRemove: "Remove provider",
      providerFetchModels: "Fetch models",
      providerNoMatch: "None of the fetched models match {patterns}",
      adapterOverride: "Adapter override (current model)",
      adapterAuto: "Auto (infer from model name / host)",
      adapterOverrideHint:
        "Force a provider compatibility adapter for the current model instead of inferring it from the model name and host.",
      contextWindow: "Context window for “{model}” (tokens)",
      contextPlaceholder: "auto (provider-reported or default)",
      contextHint:
        "Auto-filled from the API or model catalogue; used for context budgeting.",
      capabilities: "Model capabilities",
      capabilitiesEmpty:
        "No capability data for {model} yet — use Fetch Models From API.",
      capabilitiesMatched: "matched “{name}” · {percent}% similar",
      capabilitiesSummary:
        "Capability metadata matched for {matched}/{total} models.",
      capabilitiesError: "Capability metadata unavailable: {error}",
      capabilityTools: "Tools",
      capabilityReasoning: "Thinking",
      capabilityVision: "Vision",
      capabilityFiles: "Files",
      capabilityAudio: "Audio",
      capabilityOpenWeights: "Open weights",
      capabilityDeprecated: "Deprecated",
      capabilityContext: "{tokens} context",
      capabilityMaxOutput: "{tokens} max output",
      conversationHeader: "Conversation ID header",
      conversationHeaderHint:
        "Header carrying the session id. Empty = x-conversation-id.",
      customHeaders: "Custom request headers",
      customHeadersHint:
        "Extra headers on every request; an Authorization row replaces the API key.",
      customHeaderName: "Header name",
      customHeaderValue: "Value",
      addHeader: "Add header",
      removeHeader: "Remove header",
    },

    system: {
      title: "System Message",
      subtitle: "Instructions sent at the start of every conversation.",
      content: "Content",
      placeholder: "You are a helpful assistant…",
      accuracyGuidelines: "Accuracy rules",
      accuracyGuidelinesHint:
        "Inject the fixed accuracy-rules prompt right after the system message (follows the interface language). Every request then carries it and spends that context.",
    },

    voice: {
      title: "Humanization & Voice",
      subtitle:
        "How the assistant sounds — the human tone, personality and proactive check-ins — and the microphone dictation of the voice capsule.",
      humanize: "Humanization",
      humanizeHint:
        "Adds style rules and a human typing pace; code stays exact. Off adds nothing to typed turns — a voice-initiated turn applies it anyway.",
      intensity: "Warmth",
      restrained: "Restrained",
      natural: "Natural",
      warm: "Warm",
      mood: "Mood",
      moodNone: "None",
      moodCalm: "Calm",
      moodWarm: "Close",
      moodCheerful: "Cheerful",
      moodLow: "Tired",
      moodFocused: "Focused",
      proactive: "Speaks first",
      proactiveHint:
        "Speaks first after a long quiet or with work left: silent 23–08, twice a day.",
      soul: "Personality",
      soulPlaceholder:
        "Who this is: name, age, what it does, how it talks… Markdown is fine.",
      soulHint:
        "Follows Humanization: appended after the system prompt while it is on. One per workspace, kept in .data/soul.md; blank sends nothing.",
      enabled: "Voice input",
      enabledHint:
        "The master switch: off hides the microphone entry in the titlebar and the capsule will not open.",
      continuous: "Continuous conversation",
      continuousHint:
        "Listen again automatically after each reply; off pauses the capsule after every round — click the wave or the capsule's Continuous button to go on.",
      micShortcut: "Microphone shortcut",
      micShortcutHint:
        "Press it inside the voice capsule to turn microphone input on or off — off stops dictation at once; the ASR stays idle with no input. Click the button and press the combo to record; it must include Ctrl or Alt; Esc cancels, Backspace clears (disabled).",
      micShortcutIdle: "Not set (disabled)",
      micShortcutRecording: "Press a shortcut…",
      micShortcutInvalid: "Needs Ctrl or Alt",
      micShortcutReset: "Reset to default",
      engine: "Engine",
      engineLocal: "Local · SenseVoice (offline)",
      engineSystem: "System dictation (Win+H / macOS)",
      language: "Language",
      languageAuto: "Auto-detect",
      languageZh: "Chinese",
      languageEn: "English",
      languageJa: "Japanese",
      languageKo: "Korean",
      languageYue: "Cantonese",
      itn: "Punctuation and numbers",
      itnHint: "Let SenseVoice normalise punctuation and digits (ITN).",
      model: "SenseVoice model",
      modelInstalled: "Installed · {size}",
      modelMissing: "Not downloaded · {size}",
      download: "Download model",
      downloading: "Downloading… {percent}%",
      downloadError: "Download failed: {error}",
    },

    advanced: {
      // The merged group (advanced & run + backup + debug): one heading and
      // the three sub-blocks under it.
      groupTitle: "Advanced settings",
      groupSubtitle: "Run settings, backup and debug.",
      title: "Advanced & Run",
      subtitle:
        "Model sampling and limits, plus how turns run: background tools, notifications, window behavior.",
      temperature: "Temperature",
      topP: "Top P",
      maxCompletionTokens: "Max Completion Tokens",
      placeholderDefault: "default",
      placeholderDefaultLimit: "default limit",
      maxRounds: "Max rounds per turn",
      maxRoundsHint: "Model requests per turn. 0 = unlimited (max 1000).",
      maxToolCalls: "Max tool calls per turn",
      maxToolCallsHint: "Tool calls per turn. 0 = unlimited (max 5000).",
      toolFailureLimit: "Disable an MCP tool after N failures",
      toolFailureLimitHint:
        "Disable an MCP tool after N failures in a row; built-ins exempt. 0 = off (max 50).",
      maxConcurrentTurns: "Max concurrent sessions",
      maxConcurrentTurnsHint:
        "Turns that may run at once in one window. 0 = unlimited (max 16).",
      reasoningReplay: "Keep reasoning for the last N rounds",
      reasoningReplayHint:
        "In a long turn, blank reasoning_content older than the newest N assistant rounds (the field stays, empty). Empty = keep every round (default). Cuts the replayed context at the cost of one prompt-cache break.",
      reasoningReplayPlaceholder: "off",
      mcpRequestTimeout: "MCP request timeout (seconds)",
      mcpRequestTimeoutHint:
        "Wall-clock budget for one foreground MCP request (tools/call, tools/list), the same on stdio and HTTP/SSE. 0 = the default 120; max 3600. A timeout does not count against the tool-failure guard; a background MCP task has its own 600 s budget.",
      mcpDescriptionMaxChars: "Cap MCP tool descriptions at N characters",
      mcpDescriptionMaxCharsHint:
        "Cut every description in an MCP tool's schema to N characters (whitespace folded, cut at a word boundary). Empty = verbatim (default); 400 is a good start. Changing it breaks the prompt cache once.",
      planDiffContextLines: "Plan feedback diff context (lines)",
      planDiffContextLinesHint:
        "Context lines around each change in the diff sent back to the model after you edit a plan (1–12). Empty = 3 (default).",
      planFeedbackMaxChars: "Cap the plan feedback diff at N characters",
      planFeedbackMaxCharsHint:
        "Cut the edit diff sent back to the model at N characters; the tail tells it to read the plan file. Empty = 12000 (default); 0 = uncapped.",
      enhancedFigures: "Enhanced drawing",
      enhancedFiguresHint:
        "Let the assistant draw Mermaid, SVG and HTML figures, saved to figures/.",
      imageCompression: "Compress images before sending",
      imageCompressionHint:
        "Downscale and re-encode every image on its way to the model; the saved message keeps the original.",
      imageQuality: "Image quality",
      imageQualityHint:
        "JPEG quality of the re-encode (40–95). 88 is visually lossless; below 75 smears screenshot text.",
      imageMaxDimension: "Longest edge (px)",
      imageMaxDimensionHint:
        "Images larger than this are downscaled (320–4096). 1600 is what a vision model still uses.",
      pinModel: "Pin model per conversation",
      pinModelHint:
        "Lock to the first model, greying the picker; unpinned switching summarizes first.",
      memoryHint: "Memory hint on user input",
      memoryHintHint:
        "Add keyword-matched memory titles (under 200 chars) to the newest message.",
    },

    run: {
      title: "Run",
      subtitle:
        "How turns run: background tools, notifications, window behavior.",
      backgroundTools: "Background execution",
      backgroundToolsHint:
        "Run slow tools in the background; the result arrives before the next request.",
      allowNotifications: "Allow notifications",
      allowNotificationsHint:
        "Sound and desktop notifications when a turn ends; stopped turns stay quiet.",
      singleInstance: "Run a single instance",
      singleInstanceHint:
        "A second launch focuses the running window instead of opening a copy.",
      selfEvolution: "Enable Self-Evolution Mode",
      selfEvolutionHint:
        "Let the assistant write its own skills, memory and MCP servers here.",
      pluginsMoved:
        "The plugin system moved to the Tools panel, with the tools it enables.",
    },

    debug: {
      title: "Debug",
      subtitle: "Where logs go, how long they are kept, and the monitors.",
      loggerOutput: "Logger output",
      loggerFile: "Write to app-<date>.log",
      loggerPrintln: "Print to terminal (println)",
      loggerOutputHint: "Only a debug build writes log lines.",
      retention: "Log retention (days)",
      retentionHint:
        "Delete logs older than this at startup and on Compact DB. 0 = keep forever.",
      payloadRetention: "Payload text kept (days)",
      payloadRetentionHint:
        "Past this a row keeps metrics, losing prompt and output text; must be shorter.",
      monitors: "Monitors",
      monitorsHint:
        "Each row opens a read-only dialog; a running turn shows after it ends.",
      interactionMonitor: "Interaction monitor",
      interactionMonitorOff:
        "The interaction monitor appears once recording is on.",
      logInteractions: "Record interactions",
      logInteractionsHint:
        "Write rounds, tool output and MCP traffic for the monitors; off skips them.",
      maintenanceHint:
        "Clean deletes every request and interaction row; Compact applies the retention window and rewrites the file to hand the space back to the disk. Neither touches chat history.",
      compactTurnActive:
        "A turn is running — compacting waits until it finishes.",
      clearTurnActive:
        "A turn is running — clearing waits until it finishes.",
      evolutionMemory: "Evolution memory",
      launchMonitor: "Launch Monitor",
      monitorsEmpty:
        "No monitor here: open a session, or turn on self-evolution mode.",
    },

    about: {
      title: "About & Updates",
      subtitle: "Version, plus update checks against GitHub releases.",
      currentVersion: "Current version",
      checkOnStartup: "Check for updates on startup",
      checkOnStartupHint:
        "Check GitHub releases at launch and show a banner for new versions.",
      prerelease: "Include pre-releases",
      prereleaseHint:
        "Also offer pre-releases; drafts stay invisible to the API.",
      updates: "Updates",
      checkNow: "Check for updates…",
      links: "Links",
      website: "Website",
      github: "GitHub",
      fonts: "Fonts",
      fontsDetail: "Inter for Latin, MiSans for Chinese.",
    },

    messageEditor: {
      aria: "Edit system message",
      title: "System Message Editor",
      placeholder: "Write your system message in Markdown...",
    },

    soulEditor: {
      aria: "Edit personality",
      title: "Personality Editor",
      placeholder:
        "Write the person in Markdown: who they are, what they do, how they talk, what they care about...",
    },

    evolutionMemoryMonitorAria: "Evolution memory monitor",
  },

  memoryPanel: {
    title: "Evolution memory",
    summary: "{count} entries · {injected} in the top tier",
    budget: "{chars} / {budget} chars in top-tier facts",
    loading: "Loading…",
    empty:
      "No evolution memories yet; recorded while self-evolution mode is on.",
    pinned: "pinned",
    auto: "auto",
    confidence: "trust {value}/5",
    conflicts: "{count}× contradicted",
    evidence: "{count}× confirmed",
    uses: "{count}× used",
    traceUsage: "in {hits} turns · {failed} failed",
    archivedTitle: "Archived into skills ({count} entries)",
    archivedMeta: "{entries} entries · {chars} chars",
    archivedMissing: " · skill file missing",
    detailFailed: "Could not load the entry.",
  },

  skills: {
    title: "Skills",
    empty: "No skills yet. Click the button below to create one.",
    newSkill: "+ New Skill",
    name: "Name",
    namePlaceholder: "e.g. code-reviewer",
    description: "Description",
    descriptionPlaceholder: "Short description and trigger condition",
    systemPrompt: "System Prompt",
    systemPromptPlaceholder: "You are a helpful assistant that…",
    version: "Version",
    versionPlaceholder: "e.g. 1.0.0 (optional)",
    allowedCommands: "Allowed Commands",
    allowedCommandsPlaceholder: "e.g. curl, wget, git  (empty = unrestricted)",
    allowedCommandsHint:
      "Comma-separated executable names. Leave empty to allow all.",
    usage: "loaded in {count} turn(s)",
    usageNever: "never loaded",
    promptEditor: {
      aria: "Edit system prompt",
      title: "System Prompt Editor",
      placeholder: "Write your system prompt in Markdown...",
    },
  },

  // The second-level import page shared by the Skills and Sub Agents panels
  // (`ImportPage.tsx`); the two curated repositories live in `repo_import.rs`.
  repoImport: {
    open: "Import",
    titleSkills: "Import skills",
    titleAgents: "Import agents",
    back: "Back to the list",
    refresh: "Reload the repository list",
    loading: "Reading the site index…",
    loadingHint:
      "The Pages workflow packages the index from both repositories; a failed read falls back to this machine's cache.",
    retry: "Retry",
    empty: "Nothing matches this search.",
    searchPlaceholder: "Search name, description or folder",
    count: "{count} of {total}",
    selectAll: "Select all shown",
    clearSelection: "Clear selection",
    groupRoot: "Repository root",
    installed: "installed",
    stale: "Offline cache ({time})",
    packaged: "Packaged {time} · {commit}",
    importSelected: "Import selected ({count})",
    importing: "Importing…",
    resultImported: "Imported {count}",
    resultSkipped: "Skipped {count}",
    resultSkippedFiles: "Left out {count} files over the size limit",
    resultFailed: "Failed {count}",
  },

  tools: {
    title: "Tools",
    builtIn: "Built-In Tool Set",
    autoAccept: "AutoAccept Mode",
    parallelTools: "Parallel tool calls",
    parallelToolsHint:
      "Independent calls run together; writes, memory and timers stay in order. Off also tells the model to send one tool call per round.",
    parallelCount: "Calls at once",
    parallelCountHint:
      "How many independent calls may run at once (1–8). 1 is strictly sequential.",
    lockedBadge: "Required",
    lockedBySelfEvolution:
      "Required by self-evolution mode — it cannot be switched off.",
    plugins: {
      enable: "Plugin system",
    },
    items: {
      fileActions: {
        name: "File Actions",
        description: "Read and edit workspace files",
      },
      sessionActivity: {
        name: "Session Activity",
        description: "See what other conversations of this workspace are doing, and message them",
      },
      runShell: {
        name: "Run Shell",
        description: "Run scripts and long-lived child processes",
      },
      calculator: {
        name: "Calculator",
        description: "Exact calculations",
      },
      memory: {
        name: "Memory",
        description: "Remember facts across chats",
      },
      todoList: {
        name: "Todo List",
        description:
          "Track multi-step work with a session to-do list",
      },
      timer: {
        name: "Timer",
        description: "Resume a task later",
      },
    },
    autoAcceptItems: {
      all: {
        label: "Auto-approve everything",
        description:
          "One click: skip every approval dialog, including confirmation kinds added in future versions.",
      },
      dangerous: {
        label: "Dangerous commands (L0)",
        description:
          "Skip the approval prompt for L0 system-risk run_shell requests (risk score ≥ 85).",
      },
      systemConfig: {
        label: "System configuration changes (L1)",
        description:
          "Skip the approval prompt for L1 requests that modify system configuration or system software (score 70–84).",
      },
      userSoftware: {
        label: "User software changes (L2)",
        description:
          "Skip the approval prompt for L2 requests that install, uninstall, or modify user applications (score 55–69).",
      },
      userData: {
        label: "User data changes (L3)",
        description:
          "Skip the approval prompt for L3 requests that modify or delete user data files (score 40–54).",
      },
    },
  },

  mcp: {
    title: "MCP Servers",
    addTitle: "Add MCP Server",
    editTitle: "Edit MCP Server",
    description:
      "Model Context Protocol (MCP) servers extend the AI with external tools and data sources.",
    empty: "No servers configured yet.",
    schemaCost: "{tools} tools · ≈ {tokens} tokens per request",
    selfBuilt: "self-built",
    selfBuiltHint:
      "Built by the assistant; stored in .data/mcp.conf. Script: {path}",
    addServer: "+ Add Server",
    name: "Name",
    namePlaceholder: "My MCP Server",
    transport: "Transport",
    transportStdio: "stdio (subprocess)",
    transportSse: "SSE (HTTP + Server-Sent Events)",
    transportHttp: "HTTP (plain JSON-RPC)",
    transportStreamHttp: "Streamable HTTP (recommended)",
    command: "Command",
    commandPlaceholder: "npx / python / ./server",
    arguments: "Arguments",
    argumentsHint: "(space-separated)",
    argumentsPlaceholder: "-m my_mcp_server --port 8080",
    envVars: "Environment Variables",
    envVarsHint: "(KEY=value, one per line)",
    url: "URL",
    authToken: "Auth Token",
    authTokenHint: "(optional, Bearer)",
    testConnection: "Test connection",
    validityOk: "Test connection — configuration is valid (checked automatically)",
    validityFail: "Test connection — check failed (click for the reason)",
    viewLogs: "View diagnostic logs",
    testing: "testing…",
    testingTitle: "Testing connection…",
    toggleTitle: "Click to {action} {name}",
    logsTitle: "Logs: {name}",
    cancelTest: "Cancel Test",
    testInProgress: "Test in progress — logs auto-refresh every 1.5s",
    noLogs: "No log entries yet. Run a test to populate.",
    logCount: {
      one: "{count} entry (auto-refresh every 1.5s)",
      other: "{count} entries (auto-refresh every 1.5s)",
    },
    logPlaceholder: "Diagnostic info will appear here once you run a test.",
  },

  agents: {
    title: "Sub Agents",
    orchestration: "Orchestration settings",
    enableMode: "Sub-agent system",
    moreSettings: "More settings",
    autoPlan: "Automatic planning",
    autoPlanHint: "Plan every message before answering; off answers directly.",
    autoConfigure: "Smart agent selection",
    autoConfigureHint:
      "Name each turn's agents inside the planning call; off uses all enabled.",
    plannerModel: "Planner model",
    plannerModelInherit: "Follow the main model ({model})",
    plannerModelHint:
      "Model for agent selection and planning; empty = main chat model.",
    mbus: "Mission bus (mbus)",
    mbusHint:
      "Let the planner supervise sub-agents, and agents message each other.",
    mbusPairLimit: "Messages per agent pair",
    mbusPairLimitHint:
      "Messages between two agents, both directions. 0 = no limit.",
    executionMode: "Execution mode",
    modeParallel: "Parallel",
    modeSequential: "Sequential",
    maxConcurrency: "Max concurrency",
    maxPerAgent: "Per-agent concurrency",
    maxPerAgentHint:
      "How many instances of one agent may run at once — mission tasks and parallel call_subagent calls share the limit. 0 = no cap: the same agent can run several instances.",
    empty: "No agents yet. Click the button below to create one.",
    newAgent: "+ New Agent",
    missions: "Missions",
    missionsAria: "Agent missions monitor",
    missionsHint:
      "Every sub-agent mission of this chat: plan, bus messages, summary. Each row opens a read-only dialog.",
    typeLabel: "Agent type",
    typeLlm: "LLM",
    typeCli: "CLI",
    typeCloud: "Cloud",
    typeHint:
      "LLM runs in-app, CLI runs a local CLI, Cloud calls a remote endpoint.",
    searchPlaceholder: "Search agents by name, role or category",
    filterByStatus: "Filter agents by enablement",
    filterAll: "All",
    filterEnabled: "Enabled",
    filterDisabled: "Disabled",
    enabledCount: "{enabled} of {total} enabled",
    groupCustom: "Custom",
    groupUncategorized: "Uncategorized",
    rescan: "Refresh agent index",
    openFolder: "Open agents folder",
    noResults: "No agents match these filters.",
    sourceFile: "Definition file: agents/{file}",
    definitionStorageHint:
      "Prompts live in app_data/agents/*.md; runtime settings in sub_agents.json.",
    emoji: "Emoji",
    emojiHint: "Stored in the frontmatter and shown next to the name.",
    color: "Color",
    colorHint: "Stored in the frontmatter; not painted as a UI accent.",
    enableMcp: "MCP tools",
    enableMcpHint:
      "Inject the tools of every enabled MCP server; processes belong to the task.",
    typeLockedHint:
      "The type is fixed after creation; create a new agent to change it.",
    deleteCustomConfirm:
      'Delete agent "{name}"? Its markdown file is removed from agents/custom (a .bak copy is kept).',
    parseError: "Definition error: {error}",
    name: "Name",
    namePlaceholder: "e.g. code-analyzer",
    description: "Description",
    descriptionPlaceholder: "Briefly describe this agent's role",
    systemPrompt: "System prompt",
    systemPromptPlaceholder: "You are an expert in... focused on...",
    modelLimits: "Model & limits",
    model: "Model (optional, overrides main config)",
    modelPlaceholder: "Leave empty to inherit the main model",
    modelHint: "Overrides the main model for this agent's LLM requests.",
    contextWindow: "Context window (tokens)",
    contextWindowPlaceholder: "Default 131072",
    contextWindowHint:
      "Context window per model id; empty = 131072. Compresses at 80% of it.",
    maxTokens: "Max completion tokens",
    maxTokensPlaceholder: "Default completion limit 8192",
    temperature: "Temperature",
    temperaturePlaceholder: "Inherit default",
    maxIterations: "Max iter",
    maxIterationsHint:
      "0 = no iteration limit; external task state decides completion.",
    capabilities: "Capabilities",
    allowedTools: "Allowed tools",
    statusRunning: "Running",
    statusDone: "Done",
    statusError: "Error",
    conversation: "Conversation",
    conversationBrief: "Brief",
    conversationThinking: "Thinking",
    conversationTool: "Tool call",
    conversationEmpty: "Waiting for output…",
    conversationSettled: "No output recorded",
    thread: "Thread",
    threadSummary: "Context summary",
    threadLoading: "Loading…",
    threadEmpty: "No messages in this thread yet",
    threadCompressed: "Context compressed · covers up to #{id}",
    threadTask: "Task",
    threadChat: "Chat",
    threadBus: "mbus message",
    threadUser: "Message",
    threadAssistant: "Reply",
    threadFinal: "Final answer",
    threadToolResult: "Tool result",
    chat: "New chat",
    chatHint: "Start a new conversation with this agent",
    promptEditor: {
      aria: "Edit system prompt",
      title: "System Prompt Editor",
      placeholder: "Write your system prompt in Markdown...",
    },
    toolHints: {
      fileActions: "Read, write, patch and search files inside the workspace",
      runShell:
        "Run a script or manage a long-lived child process (direct or serve)",
      todos: "Session todo list: add, update, clear and archive items.",
      memory:
        "Shared session / user / repo memory store (every sub-agent reads and writes the same one)",
    },

    // ── cli backend ──
    cliSection: "CLI settings",
    cliCommand: "Command",
    cliCommandPlaceholder: "opencode",
    cliCommandHint:
      "Executable name or full path; Windows .cmd launchers are handled.",
    cliArgs: "Arguments — one per line",
    cliArgsHint:
      "One argument per line. Placeholders: {prompt}, {cwd}, {agent_name}. Empty = default.",
    cliPromptVia: "Prompt delivery",
    cliPromptViaArg: "As an argument ({prompt})",
    cliPromptViaStdin: "Through stdin",
    cliPromptViaHint:
      "Use stdin for CLIs that read piped input or prompts with %VAR%.",
    cliModelArgs: "Model arguments — one per line",
    cliModelArgsHint:
      "Extra arguments for every run, one per line, e.g. -m then the model id.",
    cliEnv: "Environment — KEY=VALUE per line",
    cliEnvHint:
      "Environment for the run; colour output is stripped automatically.",
    timeout: "Timeout (seconds)",
    timeoutHint: "0 = no timeout; runs are capped at 7200 s. Empty keeps 600.",
    noCommand: "No command configured",
    inheritModel: "Inherits the main model",

    // ── cloud backend ──
    cloudSection: "Cloud settings",
    cloudEndpoint: "Endpoint URL",
    cloudEndpointPlaceholder: "https://api.example.com/agent",
    cloudToken: "Token",
    cloudTokenPlaceholder: "optional",
    cloudTokenHint: "Sent as `Authorization: Bearer <token>`.",
    cloudHeaders: "Extra headers — KEY=VALUE per line",
    cloudBodyTemplate: "Request body template (JSON)",
    cloudBodyTemplateHint:
      "JSON POST body; {prompt}, {agent_name}, {cwd} and image keys are filled in.",
    cloudResultPath: "Result path",
    cloudResultPathHint: "Dot path into the response that holds the text.",
    cloudPollUrl: "Poll URL (optional)",
    cloudPollUrlHint:
      "Poll this URL for async jobs; {id} is the job id. Empty = one response.",
    cloudPollIdPath: "Job id path",
    cloudPollStatusPath: "Status path",
    cloudPollInterval: "Poll interval (s)",
    cloudPollFirstDelay: "First poll delay (s)",
    cloudPollMethod: "Query method",
    cloudPollDoneValues: "Done status values — one per line",
    cloudPollFailedValues: "Failed status values — one per line",
    cloudUnreachable: "unreachable",
    cloudTimeoutHint: "Timeout for the whole job; empty = 1800 s.",
    cloudRequestTimeout: "Request timeout (s)",
    cloudRequestTimeoutHint:
      "Timeout per HTTP request. 0 = 600 s; image APIs need 360 or more.",

    // ── shared ──
    requireApproval: "Ask before running",
    requireApprovalHint:
      "Ask for approval on this agent's first run in each app session.",
    probe: "Test",
    probing: "Running…",
    probeCliHint: "Runs <command> --version to check the executable.",
    probeCloudHint: "Sends a GET request to check the endpoint is reachable.",
    noEndpoint: "No endpoint configured",
  },

  history: {
    title: "History",
    searchPlaceholder: "Search sessions by keyword",
    searchAria: "Search history sessions",
    clearSearch: "Clear search",
    runningTitle:
      "A turn is still running in this conversation — it keeps working in the background",
    runningTitleWithModel: "Running in the background — {model} · {depth}",
    waitingConfirm: "Approval",
    waitingAsk: "Answer",
    waitingTitleConfirm:
      "This conversation is blocked until you approve or deny a command",
    waitingTitleAsk: "This conversation is waiting for your answer",
    tabAll: "All",
    tabFavorites: "Favorites",
    tabArchived: "Archived",
    empty: "No history yet.",
    noMatch: 'No sessions matched "{keyword}".',
    noFavorites: "No favorite sessions yet.",
    noArchived: "No archived sessions.",
    renameAria: "Rename session",
    messageCount: { one: "{count} message", other: "{count} messages" },
    archived: " · archived",
    loading: "Loading…",
    agentRoles: "Sub-agents: {names}",

    addFavorite: "Add to favorites",
    removeFavorite: "Remove from favorites",
    rename: "Rename session",
    archive: "Archive session",
    unarchive: "Unarchive session",
    delete: "Delete session",
    titleEmpty: "(empty)",
    titleAttachment: "(attachment)",
  },

  update: {
    aria: "Software update",
    title: "Software Update",
    subtitleInstalled: "Installed v{version} · {platform}",
    subtitleUnknown:
      "Checks the newest published GitHub release for this repository.",
    checkAgain: "Check again",
    checking: "Checking…",
    statusChecking: "Checking for updates…",
    latest: "You are on the latest published version (v{version})",
    latestWithDate:
      "You are on the latest published version (v{version}), released {date}.",
    available: "Version {version} is available",
    prerelease: "pre-release",
    recommended: "recommended",
    noPlatformAsset:
      "This release has no bundle for {platform}. Choose a file below or open the release page.",
    download: "Download",
    downloading: "Downloading…",
    noAssets: "No downloadable files attached to this release.",
    runInstaller: "Run installer",
    showInFolder: "Show in folder",
    releaseNotes: "Release notes",
    noNotes: "This release has no notes.",
    openReleasePage: "Open release page",
    draftsSkipped: "Draft releases are not published and are skipped.",
    mirrorNote:
      "The Simplified-Chinese UI downloads through the gh-proxy mirror and falls back to GitHub when it is unreachable.",
  },

  monitor: {
    aria: "Interaction Monitor",
    title: "Interaction Monitor",
    refresh: "Refresh",
    waitForTurn:
      "A turn is running — the interaction log is readable once it finishes.",
    loadFailed: "Failed to load the interaction log",
    clearLogs: "Clear logs",
    clearTitle:
      "Delete all request and interaction logs (chat history is kept)",
    clearConfirm:
      "Delete all request and interaction logs? Chat history is not affected.",
    compact: "Compact DB",
    compactTitle: "Delete logs older than 90 days and reclaim disk space",
    compactConfirm:
      "Delete logs older than the retention window? Chat history is kept.",
    compacting2: "Compacting… this can take a few seconds",
    vacuumAfterDelete: "Compact after deleting a chat",
    vacuumAfterDeleteHint:
      "Deleting a chat frees rows, not disk; past 32 MB it rewrites in the background.",
    interactions: "Interactions ({count})",
    cacheChip: "Cache {percent}%",
    thinkingChip: "thought {duration}",
    cacheAvg: "avg cache {percent}%",
    noInteractions: "No interactions recorded",
    selectPrompt: "Select an interaction to view details",
    details: "Details",
    type: "Type",
    actor: "Actor",
    action: "Action",
    timestamp: "Timestamp",
    duration: "Duration",
    error: "Error",
    input: "Input",
    output: "Output",
    metadata: "Metadata",
    capped:
      "Stored capped at {kb} KB — {chars} char(s) were logged in full, the middle is replaced here. Full-payload fingerprint {hash}.",
    removed: {
      one: "Removed {count} log row — compact to free the space",
      other: "Removed {count} log rows — compact to free the space",
    },
    clearFailed: "Clear failed: {error}",
    compactFailed: "Compact failed: {error}",
    compacted: "Compacted: {before} → {after}",
    freed: " (freed {bytes})",
    pruned: " · pruned {count} expired rows",
    shrunk: " · rewrote {count} oversized row(s)",
    window: " · window {days}d",
    retentionDisabled: " · retention disabled",
    report: {
      aria: "Session report",
      title: "Session report",
      hint: "Aggregated from this session's logs.",
      empty: "No requests recorded for this session yet",
      totalTokens: "Total tokens",
      tokenSplit: "{prompt} prompt · {completion} completion",
      cacheHit: "Cache hit",
      cacheMiss: "Cache miss",
      cacheReported: "{hits} of {reported} requests reported a cache",
      noCacheData: "Provider reports no cache metrics",
      context: "Context used",
      contextDetail: "{used} / {window}",
      contextUnknown: "Context window unknown — set it in Settings → Model",
      requests: "Requests",
      requestDetail: "{failed} failed · avg {avg}",
      reasoning: "Thinking per round",
      reasoningDetail: "{count} rounds · {total} in total · first token {ttft}",
      reasoningNone: "Model answers without reasoning",
      toolCalls: "Tool calls",
      toolDetail: "{failed} failed · avg {avg}",
      toolRanking: "Busiest tools",
      noTools: "No tool calls in this session",
      toolRow: "{count} calls",
      toolFailures: "{count} failed",
    },
  },

  plugins: {
    windowTitle: "Plugins",
    subtitle: "Plugins add tools that the model calls over a message bus.",
    refresh: "Refresh",
    reload: "Reload manifests",
    openManager: "Open plugin manager",
    copyEndpoint: "Copy endpoint info",
    copyEndpointHint:
      "Copies the address and token a service plugin dials ({address}).",
    copied: "Copied",
    issues: "Manifests that could not be loaded",
    empty: "No plugins installed",
    emptyHint:
      "Add a folder with a plugin.json under .data/plugins, then reload.",
    search: "Filter plugins",
    searchEmpty: "No plugin matches “{query}”.",
    count: "{shown} of {total}",
    package: {
      import: "Import package",
      importPreparing: "Importing and installing dependencies…",
      importHint: "Unpacking, validating and installing dependencies — this can take a minute or two.",
      exportHint: "Packing files, please wait.",
      busyAria: "Operation in progress",
      busyImporting: "Importing plugin package…",
      busyExporting: "Exporting plugin package…",
      importTitle: "Import a plugin package",
      export: "Export",
      exporting: "Exporting…",
      exportTitle: "Export {name}",
      filter: "Plugin package",
      importFailed: "Import failed: {message}",
      exportFailed: "Export failed: {message}",
      imported: "Imported {name} — {files} files",
      importReplace: "the previous copy moved to {dir}",
      runtimeReady: "runtime ready",
      runtimeNotReady: "installed, but the runtime is not ready:",
      exported: "Exported {files} files to {path}",
      exportedSecrets: "{count} secret value(s) removed",
      exportedNoSettings: "settings stayed in this workspace",
      exportedSettingsSkipped: "settings stayed here: {reason}",
      exportedSkipped: "not included: {names}",
      exportedSkippedEnv: "a .env file stayed here — whoever imports the package must supply those values",
      exportDoneTitle: "Export complete",
      exportedCount: "Exported {count} files to",
      exportedSkippedCount: "Not included ({count}):",
      revealExport: "Show in folder",
      hint: "A package is one plugin folder as a .zip with plugin.json at its root.",
    },
    transportSpawn: "Spawned",
    transportService: "Service",
    transportBoth: "Spawned or service",
    transportManaged: "Started by the app",
    running: "Running",
    stopped: "Stopped",
    start: "Start",
    restart: "Restart",
    stop: "Stop",
    instances: "Instances",
    state: "State",
    inflight: "In flight",
    noInstances:
      "No instance is running. Start the plugin, or start its service so it attaches.",
    ipcTitle: "IPC bridge",
    ipcEnable: "Let this plugin call the app",
    ipcEnableHint: "Off refuses every ipc/call; the plugin's own tools keep working.",
    ipcAllow: "Methods",
    ipcAllowHint:
        "One per line: name or * prefix (chat.* = every chat verb). ipc.status always works.",
    ipcEvents: "Events",
    ipcEventsHint:
        "Pushed as ipc/emit/<name>, no subscription entry: chat-* (all chats), turn-state.",
    ipcTurns: "Allow turns (spends tokens)",
    ipcTurnsHint: "chat.send starts a turn and chat.stop ends one: both also need the verb allowed.",
    ipcCallsPerMinute: "Calls per minute",
    ipcTurnsPerMinute: "Turns per minute",
    capCatBridge: "Bridge",
    capCatChat: "Chat history",
    capCatTurn: "Turns",
    capCatWorkspace: "Workspace",
    capCatUi: "Interface",
    capCatConfig: "Config & memory",
    capCatOther: "Other",
    capLevelRead: "read",
    capLevelWrite: "write",
    capLevelTurn: "turn",
    capLevelDenied: "denied",
    capNeedsTurns: "needs turns",
    capImported: "It can reach:",
    capTurnsOn: "it can start turns",
    ipcBudgetHint:
        "0 means no limit. Changes apply on the plugin's next call — no restart needed.",
    stateStarting: "Starting",
    stateReady: "Ready",
    stateFailed: "Failed",
    stateStopped: "Stopped",
    instanceInflight: "{count} in flight",
    instanceRestarts: "{count} restarts",
    settings: "Settings",
    save: "Save",
    saving: "Saving…",
    saved: "Saved",
    reset: "Reset to defaults",
    advanced: "Advanced",
    // The generated settings form: what each control offers, and how a field
    // says it cannot be saved. Issue text is chosen from the code the shared
    // validator returns (`src/pluginForm.ts`), never from the backend.
    field: {
      reset: "Reset to its default",
      addItem: "Add a value and press Enter",
      removeItem: "Remove {item}",
      addRow: "Add row",
      removeRow: "Remove this row",
      rowKey: "Name",
      rowValue: "Value",
      formatJson: "Format",
      pickFile: "Choose a file",
      pickDirectory: "Choose a folder",
      reveal: "Show in the file manager",
      openUrl: "Open in the browser",
      revealSecret: "Show what I typed",
      hideSecret: "Hide what I typed",
      clearSecret: "Remove the stored value",
      keepSecret: "Keep it",
      secretClearing: "The stored value will be removed when you save.",
    },
    issue: {
      required: "A value is required",
      number: "Enter a number",
      integer: "Enter a whole number",
      min: "At least {min}",
      max: "At most {max}",
      maxLength: "At most {limit} characters",
      maxItems: "At most {limit} entries",
      option: "Not one of the allowed values",
      json: "This is not valid JSON",
      url: "Enter an http:// or https:// link",
      color: "Enter a colour like #1f6feb",
      duplicateKey: "That name is used twice",
    },
    changes: { one: "{count} unsaved change", other: "{count} unsaved changes" },
    discard: "Discard changes",
    saveHint: "Saving pushes the values to the plugin right away.",
    hiddenIssues: "Fields this page cannot show need attention",
    schemaMissing: "This plugin declares no settings.",
    pageHint: "This plugin ships its own settings page ({page}).",
    pageOpen: "Open settings page",
    pageLoading: "Loading the plugin's page…",
    pageFailed: "The plugin's page could not be opened: {error}",
    pageAria: "{name} settings",
    configModeSchema: "Form",
    configModePage: "Custom page",
    secretStored: "Stored — type a new value to replace it",
    secretEmpty: "Not set",
    logs: "Logs",
    noLogs: "Nothing logged yet.",
    bus: "Bus traffic",
    noBus: "No messages yet.",
    help: {
      open: "How to create a plugin",
      title: "Creating a plugin",
      close: "Close",
      intro:
        "A plugin is a folder whose tools the model calls over the message bus.",
      folder: "1 · Folder shape",
      folderBody:
        "The folder name is the plugin id; everything lives inside it.",
      manifest: "2 · Manifest",
      manifestBody:
        "plugin.json declares runtime, entry, tools (plugin_<id>_<tool>) and toolbar menus (menus).",
      protocol: "3 · Protocol",
      protocolBody:
        "Line-delimited JSON on stdin and stdout; reply with the same id.",
      service: "4 · Or attach as a service",
      serviceBody:
        "`service` with `managed: true` is started by the app, which hands it PLUGIN_LINK_ADDRESS and PLUGIN_LINK_TOKEN to dial; without it, start the process yourself and copy the endpoint info.",
      settings: "5 · Settings page",
      settingsBody:
        "Start with your own page (config_page: HTML plus the postMessage bridge, layout and buttons of your own); only for a few plain fields does config.schema.yaml become this form, with saves pushed live.",
      agent:
        "In self-evolution mode the agent builds the whole folder for you.",
    },
  },

  mission: {
    aria: "Mission monitor",
    title: "Mission Monitor",
    subtitle: "Mission state, active tasks and summaries for this session.",
    autoRefresh: "Auto refresh",
    refresh: "Refresh",
    missions: "Missions ({count})",
    empty: "No mission state recorded for this session yet.",
    activeTasks: { one: "{count} active task", other: "{count} active tasks" },
    mission: "Mission",
    agent: "Agent",
    status: "Status",
    created: "Created",
    updated: "Updated",
    context: "Context",
    activeTasksLabel: "Active Tasks",
    messageBus: "Message bus (mbus)",
    noBusMessages: "No bus messages recorded for this mission batch.",
    episodicSummary: "Episodic Summary",
    finalReport: "Final Report",
    noActiveTasks: "No active tasks.",
    selectPrompt: "Select a mission to inspect its external state.",
    statusCompleted: "completed",
    statusRunning: "running",
    statusFailed: "failed",
    statusStopped: "stopped",
  },

  // Meeting room (PATCH v2.24): seats, the group channel (mbus topic), a
  // private thread and the composer.
  room: {
    title: "Meeting room",
    close: "Close the meeting room",
    seats: { one: "{count} seated", other: "{count} seated" },
    seatsAria: "Seated agents",
    seatsTitle: "Seated",
    subtitle: "Group channel and private threads",
    group: "Room",
    private: "Private",
    groupState: {
      one: "Group · {count} message",
      other: "Group · {count} messages",
    },
    hintGroup: "mbus topic · broadcast",
    hintPrivate: "This agent's own thread",
    emptyGroup: "No messages in the room yet",
    targetRoom: "To: room #{topic}",
    targetAgent: "To: {name} · private",
    placeholderGroup: "Say something to the room…",
    placeholderPrivate: "Just to this agent…",
    send: "Send",
    you: "You",
    planner: "Planner",
    streaming: "Generating…",
    thinking: "thinking · {count} chars",
    turnFailed: "The turn failed: {error}",
  },
} as const;

/** A pluralised message: `one` is used when `t()` receives `count: 1`. */
export interface PluralValue {
  one: string;
  other: string;
}

/**
 * Recursively widens a message tree so a locale only has to satisfy the
 * *shape* of the English catalogue, not its literal string values.
 *
 * Pluralised entries accept either form: a locale without plural inflection
 * can supply a single plain string.
 */
export type LocaleMessages<T> = {
  [K in keyof T]: T[K] extends string
    ? string
    : T[K] extends PluralValue
      ? string | PluralValue
      : LocaleMessages<T[K]>;
};

export type Messages = LocaleMessages<typeof en>;

/** Every dot path of the catalogue, e.g. `"settings.appearance.title"`. */
export type Leaves<T> = {
  [K in keyof T & string]: T[K] extends string | PluralValue
    ? K
    : `${K}.${Leaves<T[K]>}`;
}[keyof T & string];

export type MessageKey = Leaves<Messages>;

export default en;
