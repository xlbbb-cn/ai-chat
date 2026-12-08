#!/usr/bin/env python3
"""Keep the Rust module dependency graph from growing new edges.

`docs/agents/architecture.md` states a direction (`llm_complete -> agents ->
llm_client + tools`, never the reverse). Nothing enforced it, so the graph is
now one 25-module strongly connected component: any module may compile-depend on
any other, and a struct change recompiles the world.

A full cleanup is not a script's job. A ratchet is: the edges that exist today
are the baseline, and a *new* one fails until someone either removes it or
commits a baseline update — which is exactly the moment to ask whether the new
dependency is intended. Removing edges is always allowed and the baseline can be
tightened with `--update-baseline`.

  python3 scripts/module-graph.py                  summary + gate
  python3 scripts/module-graph.py --update-baseline
  python3 scripts/module-graph.py --edges          list every current edge

Top-level module only (the first path segment under `src-tauri/src`), which is
the granularity the architecture doc talks about. `crate::` paths count, so a
function-level call like `crate::tools::timer::cancel_for_session` is an edge
even without a `use`.
"""
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RS_ROOT = ROOT / "src-tauri" / "src"
BASELINE = ROOT / "scripts" / "baselines" / "module-edges.txt"

USE_RE = re.compile(r"\buse\s+crate::([A-Za-z_][A-Za-z0-9_]*)")
PATH_RE = re.compile(r"\bcrate::([A-Za-z_][A-Za-z0-9_]*)")
SKIP_DIRS = {"target", "node_modules", ".git", "dist"}


def rust_files() -> list[Path]:
    return [
        path
        for path in RS_ROOT.rglob("*.rs")
        if not SKIP_DIRS & set(path.relative_to(RS_ROOT).parts)
    ]


def module_of(path: Path) -> str:
    parts = list(path.relative_to(RS_ROOT).parts)
    parts[-1] = parts[-1][:-3]
    if parts[-1] in ("mod", "lib", "main"):
        parts = parts[:-1]
    return parts[0] if parts else "(root)"


def edges() -> tuple[dict[str, set[str]], Counter]:
    counts: Counter = Counter()
    graph: dict[str, set[str]] = defaultdict(set)
    for path in rust_files():
        me = module_of(path)
        text = path.read_text(encoding="utf-8", errors="replace")
        for match in list(USE_RE.finditer(text)) + list(PATH_RE.finditer(text)):
            target = match.group(1)
            if target != me:
                graph[me].add(target)
                counts[(me, target)] += 1
        graph.setdefault(me, set())
    known = set(graph)
    for source in list(graph):
        graph[source] = {t for t in graph[source] if t in known}
    return graph, counts


def strongly_connected(graph: dict[str, set[str]]) -> list[list[str]]:
    index: dict[str, int] = {}
    low: dict[str, int] = {}
    stack: list[str] = []
    on_stack: set[str] = set()
    counter = [0]
    out: list[list[str]] = []

    def visit(node: str) -> None:
        index[node] = low[node] = counter[0]
        counter[0] += 1
        stack.append(node)
        on_stack.add(node)
        for nxt in graph.get(node, ()):
            if nxt not in index:
                visit(nxt)
                low[node] = min(low[node], low[nxt])
            elif nxt in on_stack:
                low[node] = min(low[node], index[nxt])
        if low[node] == index[node]:
            comp = []
            while True:
                member = stack.pop()
                on_stack.discard(member)
                comp.append(member)
                if member == node:
                    break
            if len(comp) > 1:
                out.append(sorted(comp))

    for node in sorted(graph):
        if node not in index:
            visit(node)
    return out


def baseline_edges() -> set[tuple[str, str]]:
    if not BASELINE.exists():
        return set()
    out = set()
    for line in BASELINE.read_text(encoding="utf-8").splitlines():
        line = line.split("#", 1)[0].strip()
        if " -> " in line:
            source, target = line.split(" -> ", 1)
            out.add((source.strip(), target.strip()))
    return out


def write_baseline(pairs: set[tuple[str, str]]) -> None:
    BASELINE.parent.mkdir(parents=True, exist_ok=True)
    header = (
        "# Rust top-level module edges that exist today, as `source -> target`.\n"
        "# A line here is a known dependency, not an approved one: delete it when\n"
        "# the edge goes away. Regenerate with:\n"
        "#   python3 scripts/module-graph.py --update-baseline\n"
    )
    body = "".join(f"{source} -> {target}\n" for source, target in sorted(pairs))
    BASELINE.write_text(header + body, encoding="utf-8")


def main() -> int:
    args = sys.argv[1:]
    graph, counts = edges()
    current = {(source, target) for source, targets in graph.items() for target in targets}

    if "--update-baseline" in args:
        write_baseline(current)
        print(f"wrote {BASELINE.relative_to(ROOT)} with {len(current)} edge(s)")
        return 0

    if "--edges" in args:
        for source, target in sorted(current):
            print(f"{source:22} -> {target:22} {counts[(source, target)]:4} reference(s)")
        return 0

    cycles = strongly_connected(graph)
    fan_in: Counter = Counter()
    for _, target in current:
        fan_in[target] += 1

    print(f"modules:                {len(graph)}")
    print(f"edges:                  {len(current)}")
    print(f"strongly connected:     {sum(len(c) for c in cycles)} module(s) in {len(cycles)} cycle(s)")
    for comp in cycles:
        print(f"  cycle ({len(comp)}): {', '.join(comp)}")
    print("\nmost depended-on:")
    for module, count in fan_in.most_common(6):
        print(f"  {module:22} {count} incoming")

    known = baseline_edges()
    added = sorted(current - known)
    removed = sorted(known - current)

    if removed:
        print(f"\n{len(removed)} baseline edge(s) no longer exist — tighten with --update-baseline:")
        for source, target in removed[:10]:
            print(f"  - {source} -> {target}")

    if added:
        print("\nFAIL — new module edge(s) not in the baseline:", file=sys.stderr)
        for source, target in added:
            print(f"  {source} -> {target}  ({counts[(source, target)]} references)", file=sys.stderr)
        print(
            "\nEither remove the dependency, or — if it is intended — run\n"
            "  python3 scripts/module-graph.py --update-baseline\n"
            "and say why in the commit message.",
            file=sys.stderr,
        )
        return 1

    print("\nOK — no new module edges.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
