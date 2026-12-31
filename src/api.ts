/**
 * IPC wrappers, split by backend domain (`src-tauri/src/ipc/`). This file
 * is a barrel: every wrapper keeps its `./api` import path.
 */
export * from "./api/config";
export * from "./api/workspace";
export * from "./api/chat";
export * from "./api/history";
export * from "./api/skills";
export * from "./api/evolution";
export * from "./api/app";
export * from "./api/tools";
export * from "./api/mcp";
export * from "./api/plugins";
export * from "./api/agents";
export * from "./api/import";
export * from "./api/voiceInput";
export * from "./api/plan";
export * from "./api/research";
