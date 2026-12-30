/**
 * Reply links: which destinations are accepted, and what the markdown renderer
 * does with them. A link is untrusted model text headed for the OS shell, so
 * the rejected shapes matter as much as the accepted ones.
 */
import { describe, expect, it } from "vitest";
import { parseMessageLink } from "./messageLink";
import { createMarkdown } from "./messageMarkdown";

describe("parseMessageLink", () => {
  it("accepts http(s) links", () => {
    expect(parseMessageLink("https://example.com/a?b=1")).toEqual({
      kind: "web",
      url: "https://example.com/a?b=1",
    });
    expect(parseMessageLink("http://example.com")).toEqual({
      kind: "web",
      url: "http://example.com",
    });
  });

  it("refuses web links with credentials or no host", () => {
    expect(parseMessageLink("https://user:pw@example.com")).toBeNull();
    expect(parseMessageLink("https://")).toBeNull();
    expect(parseMessageLink("https://example.com/a b")).toBeNull();
  });

  it("refuses other schemes and relative destinations", () => {
    for (const href of [
      "javascript:alert(1)",
      "data:text/html,x",
      "mailto:a@b.c",
      "./notes.md",
      "//example.com",
      "",
    ]) {
      expect(parseMessageLink(href)).toBeNull();
    }
  });

  it("reads the file: spellings as paths", () => {
    expect(parseMessageLink("file:///tmp/report.pdf")).toEqual({
      kind: "file",
      path: "/tmp/report.pdf",
    });
    expect(parseMessageLink("file://report.pdf")).toEqual({
      kind: "file",
      path: "report.pdf",
    });
    expect(parseMessageLink("file:src/App.tsx")).toEqual({
      kind: "file",
      path: "src/App.tsx",
    });
  });

  it("decodes percent escapes and windows drive letters", () => {
    expect(parseMessageLink("file:///tmp/my%20file.pdf")).toEqual({
      kind: "file",
      path: "/tmp/my file.pdf",
    });
    expect(parseMessageLink("file:///C:/ws/a.pdf")).toEqual({
      kind: "file",
      path: "C:/ws/a.pdf",
    });
  });

  it("refuses a malformed escape or an empty file URL", () => {
    expect(parseMessageLink("file:%zz")).toBeNull();
    expect(parseMessageLink("file:")).toBeNull();
  });
});

describe("createMarkdown reply links", () => {
  const md = createMarkdown();

  it("renders a web link as an anchor without href", () => {
    const html = md.render("[官网](https://example.com)");
    expect(html).toContain('class="message-link"');
    expect(html).toContain('role="link"');
    expect(html).toContain('data-link-kind="web"');
    expect(html).toContain('data-link-url="https://example.com"');
    expect(html).not.toContain("href=");
  });

  it("renders a file: link with the decoded path", () => {
    const html = md.render("[报告](file:///tmp/report.pdf)");
    expect(html).toContain('data-link-kind="file"');
    expect(html).toContain('data-link-path="/tmp/report.pdf"');
  });

  it("leaves a refused destination as literal text", () => {
    const html = md.render("[x](javascript:alert(1))");
    expect(html).not.toContain("message-link");
    expect(html).toContain("[x](javascript:alert(1))");
  });

  it("leaves a bare URL as text (no autolink)", () => {
    const html = md.render("see https://example.com");
    expect(html).not.toContain("message-link");
  });
});
