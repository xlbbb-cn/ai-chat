#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Package the two curated repositories as static site resources for import.

`src-tauri/src/repo_import.rs` used to walk the repositories through
`api.github.com` (one tree call per listing) and `raw.githubusercontent.com`
(one call per file). Both are rate limited or unreachable on plenty of
networks, so the Pages workflow clones the two repositories, runs this script,
and publishes:

    docs/site/import/agents/index.json + agents/<division>/<slug>.md
    docs/site/import/skills/index.json + skills/<repo-relative path>

The app then reads one static index and downloads only the checked files from
https://xlbbb-cn.github.io/ai-chat/import/... — no GitHub API quota involved,
and the generated folder is never committed (see .gitignore).

The rules below are the ones the Rust import used to apply while reading the
tree; they live here now because this is the side that sees the whole
repository. `--self-check` runs them against a synthetic tree, so CI can fail
before deploying a wrong index.

Usage:
    python3 scripts/gen-import-index.py --agents <dir> --skills <dir> [--out docs/site/import]
    python3 scripts/gen-import-index.py --self-check
"""

import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import tempfile
from datetime import datetime, timezone

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "site" / "import"

AGENTS_REPO = "xlbbb-cn/agency-agents"
SKILLS_REPO = "xlbbb-cn/skill"

# Top-level folders of the agents repository that hold no agent definition —
# the same set its own divisions.json documents as NON_DIVISION_DIRS.
AGENT_NON_DIVISION_DIRS = {"integrations", "strategy", "examples", "scripts", ".github"}

# The only sibling folders of a skill that travel with it.
SKILL_ASSET_DIRS = ("scripts", "references", "assets")
# Folders that never hold a skill of their own (the repository's template and CI).
SKILL_SKIPPED_DIRS = {"_template", ".github"}
# Path segments that are never copied as a skill asset.
SKILL_SKIPPED_SEGMENTS = {"node_modules", "__pycache__"}

# Import limits for one skill's sibling files. A handful of skills in the
# repository carry multi-megabyte fonts or videos; those are left out instead of
# turning the site (and one import) into a 70 MB download. The app enforces the
# same numbers as a guard.
MAX_SKILL_FILE_BYTES = 10 * 1024 * 1024
MAX_SKILL_TOTAL_BYTES = 32 * 1024 * 1024
MAX_SKILL_FILES = 300

# Descriptions land in one JSON file for every entry; a couple of them are
# paragraphs. The picker shows two lines, so the tail is not worth the bytes.
MAX_DESCRIPTION_CHARS = 600

BACKUP_ARTIFACT = re.compile(r"\.bak\.\d+$")


# ── path helpers ────────────────────────────────────────────────────────────
def parent_of(path):
    return path.rsplit("/", 1)[0] if "/" in path else ""


def file_name_of(path):
    return path.rsplit("/", 1)[-1]


def first_segment(path):
    return path.split("/", 1)[0]


def depth(path):
    return path.count("/")


def walk_files(root):
    """Every regular file under `root`, as repository-relative posix paths."""
    found = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(name for name in dirnames if name != ".git")
        base = pathlib.Path(dirpath)
        for name in filenames:
            full = base / name
            if full.is_symlink() or not full.is_file():
                continue
            found.append(full.relative_to(root).as_posix())
    found.sort()
    return found


# ── markdown frontmatter without a YAML library ─────────────────────────────
def split_frontmatter(text):
    """`(frontmatter, body)` — frontmatter is None when the `---` block is absent."""
    content = text.lstrip("\ufeff")
    if content.startswith("---\n"):
        rest = content[4:]
    elif content.startswith("---\r\n"):
        rest = content[5:]
    else:
        return None, content
    end = rest.find("\n---")
    if end < 0:
        return None, content
    body = rest[end + 4:].lstrip("\r\n").strip()
    return rest[:end], body


def unquote(value):
    if len(value) >= 2 and value[0] == value[-1] and value[0] in ("'", '"'):
        return value[1:-1]
    return value


def frontmatter_fields(raw):
    """Read the scalar fields of a frontmatter block.

    A community collection writes `description` as a folded block (`|`, `>`), a
    list of lines or a quoted scalar; all three become one line joined by
    spaces — the same lenient read the app's Rust side falls back to.
    """
    fields = {}
    lines = raw.splitlines()
    index = 0
    while index < len(lines):
        line = lines[index]
        index += 1
        if not line.strip() or line[0].isspace() or ":" not in line:
            continue
        key, _, value = line.partition(":")
        key = key.strip().lower()
        value = value.strip()
        if value in ("", "|", ">", "|-", ">-", "|+", ">+"):
            block = []
            while index < len(lines) and (not lines[index].strip() or lines[index][0].isspace()):
                block.append(lines[index].strip())
                index += 1
            items = [part[1:].strip() for part in block if part.startswith("- ")]
            if items:
                value = " ".join(items)
            else:
                value = " ".join(part for part in block if part)
        else:
            value = unquote(value)
        value = " ".join(value.split())
        if value and key not in fields:
            fields[key] = value
    return fields


def first_line(body):
    for line in body.splitlines():
        text = line.strip()
        if text and not text.startswith("#"):
            return " ".join(text.split())[:200]
    return ""


def clamp_description(text):
    return " ".join(text.split())[:MAX_DESCRIPTION_CHARS]


# ── skill naming (mirrors skills::validate_skill_name + repo_import.rs) ─────
def valid_skill_name(name):
    if not name or name != name.strip() or name.startswith("."):
        return False
    if ".." in name or "/" in name or "\\" in name or ":" in name:
        return False
    if BACKUP_ARTIFACT.search(name):
        return False
    return all(ch.isalnum() or ch in "-_." for ch in name)


def slugify(text, limit):
    out = []
    last_dash = False
    for ch in text.strip():
        if ch.isalnum():
            out.append(ch.lower())
            last_dash = False
        elif out and not last_dash:
            out.append("-")
            last_dash = True
        if limit and len(out) >= limit:
            break
    return "".join(out).strip("-")


def sanitize_skill_name(raw):
    cleaned = []
    for ch in raw.strip():
        if ch.isalnum() or ch in "-_.":
            if ch == "-" and cleaned and cleaned[-1] == "-":
                continue
            cleaned.append(ch)
        elif ch.isspace() and cleaned and cleaned[-1] != "-":
            cleaned.append("-")
    name = "".join(cleaned).strip(".-")
    if valid_skill_name(name):
        return name
    slug = slugify(raw, 60)
    return slug if valid_skill_name(slug) else ""


def derived_skill_name(path):
    """The folder name a skill falls back to when its frontmatter has no name.

    Generic containers at the tail (`skills`, `skill`, `agent-harness`) are
    stepped over so `…/qgis/skills/SKILL.md` is `qgis`.
    """
    segments = [segment for segment in parent_of(path).split("/") if segment]
    while segments and segments[-1].lower() in ("skill", "skills", "agent-harness"):
        segments.pop()
    return segments[-1] if segments else "skill"


# ── agent rules ─────────────────────────────────────────────────────────────
def is_agent_file(path):
    """`engineering/code-reviewer.md` is an agent; root documents and the
    repository's tooling folders are not."""
    if not path.lower().endswith(".md"):
        return False
    segments = path.split("/")
    if len(segments) < 2:
        return False
    division = segments[0]
    if division.startswith("."):
        return False
    return division.lower() not in AGENT_NON_DIVISION_DIRS


def parse_agent_text(text):
    """`(name, description)`, or None for a document inside a division.

    A file with a frontmatter block that declares no `name` is a division
    README, not an agent. A file with no frontmatter at all is kept under its
    file stem so the import can report the real reason instead of hiding it.
    """
    raw, _body = split_frontmatter(text)
    if raw is None:
        return None
    fields = frontmatter_fields(raw)
    name = fields.get("name", "")
    if not name:
        return None
    return name, fields.get("description", "")


# ── skill rules ─────────────────────────────────────────────────────────────
def is_skill_file(path):
    """`…/SKILL.md` (either case) outside the repository's template and CI."""
    if file_name_of(path).lower() != "skill.md":
        return False
    return not any(segment.lower() in SKILL_SKIPPED_DIRS for segment in path.split("/"))


def is_skipped_segment(segment):
    return segment.startswith(".") or segment.lower() in SKILL_SKIPPED_SEGMENTS


def skill_asset_owner(path, skill_dirs):
    """The skill folder a sibling file belongs to.

    The nearest ancestor folder holding a `SKILL.md` wins — that is what keeps a
    nested skill's files with the nested skill — and only files under one of
    `scripts/` `references/` `assets/` count as assets.
    """
    current = parent_of(path)
    while True:
        if current in skill_dirs:
            relative = path if not current else path[len(current) + 1:]
            parts = relative.split("/")
            if len(parts) < 2:
                return None
            if parts[0].lower() not in SKILL_ASSET_DIRS:
                return None
            if any(is_skipped_segment(part) for part in parts):
                return None
            return current
        if not current:
            return None
        current = parent_of(current)


def skill_identity(text, fallback_name):
    raw, body = split_frontmatter(text)
    fields = frontmatter_fields(raw) if raw is not None else {}
    name = fields.get("name") or fallback_name
    description = fields.get("description") or first_line(body)
    return name, description


# ── builders ────────────────────────────────────────────────────────────────
def copy_file(source, target):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)


def build_agents(root, out_dir):
    items = []
    for path in walk_files(root):
        if not is_agent_file(path):
            continue
        full = root / path
        parsed = parse_agent_text(full.read_bytes().decode("utf-8", errors="replace"))
        if parsed is None:
            continue
        name, description = parsed
        items.append({
            "id": path,
            "name": name,
            "description": clamp_description(description),
            "group": first_segment(path),
            "path": path,
            "size": full.stat().st_size,
            "files": [],
        })
        copy_file(full, out_dir / path)
    items.sort(key=lambda item: (item["group"].lower(), item["name"].lower(), item["path"]))
    return items


def build_skills(root, out_dir):
    files = walk_files(root)
    skill_files = [path for path in files if is_skill_file(path)]
    skill_dirs = {parent_of(path) for path in skill_files}

    assets_by_skill = {}
    for path in files:
        if is_skill_file(path):
            continue
        owner = skill_asset_owner(path, skill_dirs)
        if owner is not None:
            assets_by_skill.setdefault(owner, []).append(path)

    candidates = []
    for path in skill_files:
        full = root / path
        text = full.read_bytes().decode("utf-8", errors="replace")
        declared, description = skill_identity(text, derived_skill_name(path))
        name = sanitize_skill_name(declared)
        if not name:
            continue
        candidates.append((path, name, description, full.stat().st_size))

    # One identity per skill: the repository ships a few duplicates (a plugin
    # copy next to the original), so the shallowest path wins, then the
    # lexicographically smallest.
    candidates.sort(key=lambda entry: (depth(entry[0]), entry[0]))
    seen = set()
    unique = []
    for entry in candidates:
        key = entry[1].lower()
        if key in seen:
            continue
        seen.add(key)
        unique.append(entry)

    items = []
    for path, name, description, size in unique:
        skill_dir = parent_of(path)
        # The repository root is never treated as a skill folder: a top-level
        # SKILL.md would otherwise pull the repository's own scripts/ in.
        assets = [] if not skill_dir else assets_by_skill.get(skill_dir, [])
        selected = []
        total = 0
        for asset in assets:
            asset_size = (root / asset).stat().st_size
            if (len(selected) >= MAX_SKILL_FILES
                    or asset_size > MAX_SKILL_FILE_BYTES
                    or asset_size > MAX_SKILL_TOTAL_BYTES - total):
                continue
            total += asset_size
            selected.append({"path": asset, "size": asset_size})
        items.append({
            "id": path,
            "name": name,
            "description": clamp_description(description),
            "group": first_segment(path),
            "path": path,
            "size": size,
            "files": selected,
        })
        copy_file(root / path, out_dir / path)
        for asset in selected:
            copy_file(root / asset["path"], out_dir / asset["path"])
    items.sort(key=lambda item: (item["group"].lower(), item["name"].lower(), item["path"]))
    return items


def git_commit(root):
    try:
        result = subprocess.run(
            ["git", "-C", str(root), "rev-parse", "HEAD"],
            capture_output=True, text=True, timeout=30,
        )
    except OSError:
        return ""
    return result.stdout.strip() if result.returncode == 0 else ""


def write_index(target, source, repo, source_root, items):
    index = {
        "source": source,
        "repo": repo,
        "commit": git_commit(source_root),
        "generated_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "items": items,
    }
    path = target / "index.json"
    path.write_text(json.dumps(index, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    return path


# ── self-check ──────────────────────────────────────────────────────────────
def self_check():
    """The rules the Rust tree reader used to be tested for.

    Builds a synthetic repository pair in a temp folder so the checks do not
    depend on either checkout — CI runs this before deploying.
    """
    def write(path, text="x"):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    with tempfile.TemporaryDirectory() as tmp_name:
        tmp = pathlib.Path(tmp_name)

        agents = tmp / "agents"
        write(agents / "engineering/code-reviewer.md",
              "---\nname: Code Reviewer\ndescription: Reviews code.\n---\n\nBody\n")
        write(agents / "engineering/README.md", "---\ndescription: docs\n---\n\n# Engineering\n")
        write(agents / "README.md", "---\nname: Root Doc\n---\n")
        write(agents / "integrations/x/engineering/code-reviewer.md", "---\nname: Mirror\n---\n")
        write(agents / "scripts/convert.md", "---\nname: Converter\n---\n")
        write(agents / "game-development/unity/unity-editor.md",
              "---\nname: Unity Editor\ndescription: |\n  Unity work\n  in two lines.\n---\n")
        items = build_agents(agents, tmp / "out-agents")
        assert [item["name"] for item in items] == ["Code Reviewer", "Unity Editor"], items
        unity = next(item for item in items if item["name"] == "Unity Editor")
        assert unity["group"] == "game-development", unity
        assert unity["description"] == "Unity work in two lines.", unity
        assert (tmp / "out-agents/engineering/code-reviewer.md").is_file()

        skills = tmp / "skills-repo"
        write(skills / "skills/caveman/SKILL.md",
              "---\nname: caveman\ndescription: Speak plainly.\n---\n\nGrunt.\n")
        write(skills / "skills/caveman/scripts/run.py", "print(1)\n")
        write(skills / "skills/caveman/assets/cover.png", "png")
        write(skills / "skills/caveman/README.md", "not an asset")
        write(skills / "skills/caveman/gallery/a.png", "not an asset either")
        write(skills / "skills/caveman/skills/caveman/SKILL.md",
              "---\nname: caveman\ndescription: Duplicate copy.\n---\n")
        write(skills / "skills/caveman/skills/inner/SKILL.md",
              "---\nname: manimgl\ndescription:\n  - first\n  - second\n---\nBody text.\n")
        write(skills / "skills/caveman/skills/inner/references/notes.md", "notes")
        write(skills / "skills/_template/SKILL.md", "---\nname: template\n---\n")
        write(skills / "skills/cli-anything/QGIS/agent-harness/cli_anything/qgis/skills/SKILL.md",
              "---\nversion: 1\n---\nQGIS helper.\n")
        write(skills / "my-skills/07-微信自动化/wechat/SKILL.md",
              "---\nname: 微信 自动化\ndescription: WeChat.\n---\n")
        write(skills / "SKILL.md", "---\nname: root-skill\ndescription: Root.\n---\n")
        write(skills / "scripts/repo-tool.sh", "echo repo")

        items = build_skills(skills, tmp / "out-skills")
        names = sorted(item["name"] for item in items)
        assert names == ["caveman", "manimgl", "qgis", "root-skill", "微信-自动化"], names

        caveman = next(item for item in items if item["name"] == "caveman")
        assert caveman["path"] == "skills/caveman/SKILL.md", caveman
        assert [f["path"] for f in caveman["files"]] == [
            "skills/caveman/assets/cover.png",
            "skills/caveman/scripts/run.py",
        ], caveman["files"]

        manimgl = next(item for item in items if item["name"] == "manimgl")
        assert manimgl["description"] == "first second", manimgl
        assert [f["path"] for f in manimgl["files"]] == [
            "skills/caveman/skills/inner/references/notes.md"
        ], manimgl["files"]

        qgis = next(item for item in items if item["name"] == "qgis")
        assert qgis["description"] == "QGIS helper.", qgis

        root_skill = next(item for item in items if item["name"] == "root-skill")
        assert root_skill["files"] == [], root_skill

        assert derived_skill_name("skills/caveman/SKILL.md") == "caveman"
        assert derived_skill_name("skills/foo/foo/SKILL.md") == "foo"
        assert derived_skill_name("SKILL.md") == "skill"

        assert sanitize_skill_name("cy-carousel") == "cy-carousel"
        assert sanitize_skill_name("  PPT Generator  ") == "PPT-Generator"
        assert sanitize_skill_name("天气 工具") == "天气-工具"
        assert sanitize_skill_name("...") == ""

        # The per-skill caps: a file over the limit is left out of the index.
        global MAX_SKILL_FILE_BYTES
        saved = MAX_SKILL_FILE_BYTES
        try:
            MAX_SKILL_FILE_BYTES = 4
            capped = tmp / "skills-capped"
            write(capped / "skills/big/SKILL.md", "---\nname: big\n---\n")
            write(capped / "skills/big/scripts/small.py", "1234")
            write(capped / "skills/big/scripts/large.py", "12345")
            items = build_skills(capped, tmp / "out-capped")
            assert [f["path"] for f in items[0]["files"]] == ["skills/big/scripts/small.py"], items[0]
        finally:
            MAX_SKILL_FILE_BYTES = saved

    print("self-check ok")


# ── entry point ─────────────────────────────────────────────────────────────
def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--agents", type=pathlib.Path, help="checkout of xlbbb-cn/agency-agents")
    parser.add_argument("--skills", type=pathlib.Path, help="checkout of xlbbb-cn/skill")
    parser.add_argument("--out", type=pathlib.Path, default=OUT)
    parser.add_argument("--self-check", action="store_true", help="check the rules and exit")
    args = parser.parse_args(argv)

    if args.self_check:
        self_check()
        return 0
    if args.agents is None or args.skills is None:
        parser.error("--agents and --skills are required (or pass --self-check)")

    for source, repo, source_root, builder in (
        ("agents", AGENTS_REPO, args.agents, build_agents),
        ("skills", SKILLS_REPO, args.skills, build_skills),
    ):
        if not source_root.is_dir():
            parser.error(f"{source_root} is not a directory")
        target = args.out / source
        shutil.rmtree(target, ignore_errors=True)
        target.mkdir(parents=True, exist_ok=True)
        items = builder(source_root, target)
        index_path = write_index(target, source, repo, source_root, items)
        files = sum(1 + len(item["files"]) for item in items)
        size = sum(path.stat().st_size for path in target.rglob("*") if path.is_file())
        print(f"{source}: {len(items)} items, {files} files, {size / 1048576:.1f} MB -> {index_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
