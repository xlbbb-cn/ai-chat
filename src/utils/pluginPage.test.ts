/**
 * The plugin-page message contract, checked without a DOM.
 *
 * The frame is an opaque-origin sandbox, so this tagged channel is the only
 * thing that crosses the boundary — what it refuses matters as much as what it
 * accepts.
 */
import { describe, expect, it } from "vitest";
import {
  PLUGIN_PAGE_TAG,
  parsePluginPageRequest,
  pluginPageErrors,
  pluginPageMessage,
} from "./pluginPage";

describe("parsePluginPageRequest", () => {
  it("reads the four requests the page may send", () => {
    expect(parsePluginPageRequest({ tag: PLUGIN_PAGE_TAG, type: "ready" })).toEqual({
      type: "ready",
    });
    expect(parsePluginPageRequest({ tag: PLUGIN_PAGE_TAG, type: "close" })).toEqual({
      type: "close",
    });
    expect(
      parsePluginPageRequest({
        tag: PLUGIN_PAGE_TAG,
        type: "save",
        values: { timezone: "UTC" },
      }),
    ).toEqual({ type: "save", values: { timezone: "UTC" } });
    expect(
      parsePluginPageRequest({
        tag: PLUGIN_PAGE_TAG,
        type: "call",
        id: "7",
        tool: "status",
        args: { deep: true },
      }),
    ).toEqual({ type: "call", id: "7", tool: "status", args: { deep: true } });
  });

  it("reads a call, tolerating a missing id but never a missing tool", () => {
    expect(
      parsePluginPageRequest({ tag: PLUGIN_PAGE_TAG, type: "call", tool: "status" }),
    ).toEqual({ type: "call", id: "", tool: "status", args: undefined });
    expect(parsePluginPageRequest({ tag: PLUGIN_PAGE_TAG, type: "call", id: "1" })).toBeNull();
    expect(
      parsePluginPageRequest({ tag: PLUGIN_PAGE_TAG, type: "call", id: "1", tool: "x", args: [1] }),
    ).toBeNull();
  });

  it("ignores anything without our tag", () => {
    expect(parsePluginPageRequest({ tag: "other", type: "ready" })).toBeNull();
    expect(parsePluginPageRequest({ type: "ready" })).toBeNull();
    expect(parsePluginPageRequest(null)).toBeNull();
    expect(parsePluginPageRequest("ready")).toBeNull();
  });

  it("refuses a save whose payload is not an object", () => {
    expect(
      parsePluginPageRequest({ tag: PLUGIN_PAGE_TAG, type: "save", values: [1, 2] }),
    ).toBeNull();
    expect(
      parsePluginPageRequest({ tag: PLUGIN_PAGE_TAG, type: "save", values: null }),
    ).toBeNull();
    expect(parsePluginPageRequest({ tag: PLUGIN_PAGE_TAG, type: "save" })).toBeNull();
  });

  it("ignores an unknown request type", () => {
    expect(
      parsePluginPageRequest({ tag: PLUGIN_PAGE_TAG, type: "invoke", method: "x" }),
    ).toBeNull();
  });
});

describe("pluginPageErrors", () => {
  it("keeps the per-field list the command rejects with", () => {
    expect(pluginPageErrors([{ key: "token", message: "required" }])).toEqual([
      { key: "token", message: "required" },
    ]);
  });

  it("turns a plain string rejection into a whole-page error", () => {
    expect(pluginPageErrors("unknown plugin: clock")).toEqual([
      { key: "", message: "unknown plugin: clock" },
    ]);
  });

  it("falls back to a whole-page error for an empty list", () => {
    expect(pluginPageErrors([])).toEqual([{ key: "", message: "" }]);
  });
});

describe("pluginPageMessage", () => {
  it("tags every message it builds", () => {
    expect(pluginPageMessage({ type: "saved", ok: true })).toEqual({
      tag: PLUGIN_PAGE_TAG,
      type: "saved",
      ok: true,
    });
  });
});
