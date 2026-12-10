// Memory tool: session (in-memory), user/repo/evolution (file-backed) and the
// read-only `all` fan-out across every scope.
//
// The `evolution` scope is special: it is the self-evolution memory area, and
// it is the only scope with a structured on-disk format (YAML front matter),
// a ranked read path the model queries on demand, and a "consolidate into a
// skill" archive path.
//
// Split by concern; the crate sees one flat `tools::memory::` namespace:
// `entry` (paths, entry model, parse / serialize), `load` (ranking, parse
// cache, prompt rendering), `hint` (request hint), `write` (upsert / merge /
// archive), `consolidate` (clusters, apply guard, auto conclusion), `sweep`
// (noise / duplicates), `handler` (the tool call), `panel` (read-only commands).

#[cfg(test)]
use crate::util::truncate_with_ellipsis;
#[cfg(test)]
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::fs;
#[cfg(test)]
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Arc;

mod consolidate;
mod entry;
mod handler;
mod hint;
mod load;
mod panel;
mod sweep;
mod write;

// The crate keeps one namespace: `tools::memory::X` resolves as before the split.
// A glob re-export carries the item's own visibility (`pub` stays `pub`).
pub use consolidate::*;
#[allow(unused_imports)]
pub use entry::*;
pub(super) use handler::handle_memory_tool;
pub(in crate::tools::memory) use handler::*;
pub use hint::*;
pub use load::*;
pub use panel::*;
pub use sweep::*;
pub use write::*;

// Items private to the memory module, re-exported at that same visibility so
// the sibling files reach them through `use super::*`.
#[allow(unused_imports)]
pub(in crate::tools::memory) use entry::*;

/// The self-evolution memory area.
///
/// A dedicated scope for verified facts that must survive across sessions:
/// the default interpreter / runtime environment, the correct way to operate a
/// tool, the file locations that are used often. It only exists while
/// self-evolution mode is on.
pub const EVOLUTION_SCOPE: &str = "evolution";

/// Stable key of the evolution-maintenance resume note.
///
/// The silent maintenance turn writes this entry before it stops (user
/// double-click, budget exhaustion, upstream error). The next pass reads it
/// from its inventory, verifies what is already saved and continues from
/// there. It is deliberately excluded from consolidation clusters and cannot
/// be archived or deleted by the `memory` tool; only the maintenance turn
/// clears it after a completed pass.
pub const MAINTENANCE_PROGRESS_KEY: &str = "evolution-maintenance-progress";

/// Budget (in characters) of one rendered block of the self-evolution memory
/// area — what the panel shows as the top tier and what a `plan` consolidation
/// measures its clusters against. A UI/analysis budget: the request only carries
/// the much smaller `MEMORY_HINT_BUDGET_CHARS` prefix built from keyword hits.
pub const EVOLUTION_CONTEXT_BUDGET_CHARS: usize = 4_000;

/// On-disk format version of an evolution memory entry.
pub const EVOLUTION_FORMAT_VERSION: u32 = 2;

/// Character caps that keep one entry from crowding out the rest.
const EVOLUTION_TITLE_MAX: usize = 100;
const EVOLUTION_SUMMARY_MAX: usize = 300;
/// Cap of the one-line conflict reason echoed back when a refuted record is
/// deleted (and of the legacy `last_conflict` field an old file still carries).
const EVOLUTION_CONFLICT_NOTE_MAX: usize = 200;
/// Maximum number of automatic (`source: auto`) entries kept on disk.
const EVOLUTION_AUTO_LIMIT: usize = 40;
/// A memory cluster is only a consolidation candidate above these thresholds —
/// "a block that occupies a large share of memory", not every pair of facts.
const CONSOLIDATE_MIN_ENTRIES: usize = 4;
const CONSOLIDATE_MIN_SHARE_PCT: usize = 20;
/// Space held back for the "+ N lower-ranked facts" tail line. The renderer
/// measures the final pointer line as well: when a very small budget cannot
/// spare this reserve, the lowest-ranked placed lines are popped until the
/// render fits.
const EVOLUTION_TAIL_RESERVE: usize = 140;

#[cfg(test)]
mod tests {
    use super::*;

    struct TempWorkspace {
        dir: PathBuf,
    }

    impl TempWorkspace {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "rabbit-chat-studio-memory-test-{tag}-{}-{}",
                std::process::id(),
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self { dir }
        }

        fn evolution(&self) -> PathBuf {
            let dir = evolution_dir(&self.dir);
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        fn write(&self, key: &str, content: &str) {
            fs::write(self.evolution().join(format!("{key}.md")), content).unwrap();
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    /// The parse cache is keyed by `(mtime, len)`: a rewrite that keeps the
    /// length the same is still re-read, so only the mtime can save it.
    #[test]
    fn a_rewritten_entry_is_not_served_from_the_cache() {
        let workspace = TempWorkspace::new("cache-rewrite");
        let first = "---\nformat_version: 2\nkey: python\ntitle: Python\nkind: fact\ntags: []\n---\n\nAlfa1 is the interpreter.\n";
        let second = "---\nformat_version: 2\nkey: python\ntitle: Python\nkind: fact\ntags: []\n---\n\nBeta2 is the interpreter.\n";
        assert_eq!(first.len(), second.len(), "the test needs equal lengths");

        workspace.write("python", first);
        let loaded = load_evolution_entries(&workspace.dir);
        assert_eq!(loaded.len(), 1);
        assert!(loaded[0].body.contains("Alfa1"), "{}", loaded[0].body);

        workspace.write("python", second);
        let reloaded = load_evolution_entries(&workspace.dir);
        assert_eq!(reloaded.len(), 1);
        assert!(reloaded[0].body.contains("Beta2"), "{}", reloaded[0].body);
        assert!(!reloaded[0].body.contains("Alfa1"));
    }

    /// A deleted file disappears on the next read instead of being resurrected
    /// from the cache.
    #[test]
    fn a_deleted_entry_leaves_the_cache() {
        let workspace = TempWorkspace::new("cache-delete");
        workspace.write("alpha", "# alpha\n\nAlpha fact.\n");
        workspace.write("beta", "# beta\n\nBeta fact.\n");
        assert_eq!(load_evolution_entries(&workspace.dir).len(), 2);

        fs::remove_file(workspace.evolution().join("alpha.md")).unwrap();
        let remaining = load_evolution_entries(&workspace.dir);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].meta.key, "beta");
    }

    /// The evolution scope only exists while self-evolution mode is on.
    #[test]
    fn the_evolution_scope_follows_the_self_evolution_switch() {
        assert!(!concrete_scopes(false).contains(&EVOLUTION_SCOPE));
        assert!(concrete_scopes(true).contains(&EVOLUTION_SCOPE));
    }

    #[test]
    fn the_fan_out_includes_the_evolution_scope() {
        let scopes = concrete_scopes(true);
        assert_eq!(scopes, vec!["session", "user", "repo", "evolution"]);
        assert_eq!(concrete_scopes(false), vec!["session", "user", "repo"]);
    }

    /// Legacy files (no front matter) keep working and are upgraded once.
    #[test]
    fn legacy_entries_are_parsed_and_migrated() {
        let workspace = TempWorkspace::new("migrate");
        workspace.write(
            "python",
            "# python\n\nUse `python`, not `python3`.\n\ntags: runtime, python\n",
        );

        let entry = parse_evolution_entry(&workspace.evolution().join("python.md")).unwrap();
        assert_eq!(entry.meta.key, "python");
        assert_eq!(entry.meta.tags, vec!["runtime", "python"]);
        assert_eq!(entry.body, "Use `python`, not `python3`.");
        assert_eq!(entry.meta.format_version, 0);

        assert_eq!(persist_evolution_migration(&workspace.dir), 1);
        let migrated = parse_evolution_entry(&workspace.evolution().join("python.md")).unwrap();
        assert_eq!(migrated.meta.format_version, EVOLUTION_FORMAT_VERSION);
        assert_eq!(migrated.body, "Use `python`, not `python3`.");
        // Migration is idempotent.
        assert_eq!(persist_evolution_migration(&workspace.dir), 0);
    }

    /// `conclusion-*` dumps are demoted to cheap automatic notes.
    #[test]
    fn conclusion_dumps_are_demoted_to_auto_notes() {
        let workspace = TempWorkspace::new("conclusion");
        workspace.write(
            "conclusion-session-20260101-000000",
            "# conclusion-session-20260101-000000\n\nA very long final answer that was stored verbatim.\n",
        );
        let entry = parse_evolution_entry(
            &workspace
                .evolution()
                .join("conclusion-session-20260101-000000.md"),
        )
        .unwrap();
        assert_eq!(entry.meta.source, "auto");
        assert_eq!(entry.meta.importance, 1);
    }

    /// Re-adding a key updates the same file and increments its evidence.
    #[test]
    fn re_adding_a_key_bumps_evidence_without_creating_a_file() {
        let workspace = TempWorkspace::new("upsert");
        let first = upsert_evolution_entry(
            &workspace.dir,
            "python",
            "Use `python`.",
            "Default interpreter",
            "fact",
            Some(3),
            false,
            &["runtime".to_string()],
            true,
        )
        .unwrap();
        assert!(first.created);

        let second = upsert_evolution_entry(
            &workspace.dir,
            "python",
            "Use `python`, not `python3`.",
            "Default interpreter",
            "fact",
            Some(4),
            false,
            &["python".to_string()],
            true,
        )
        .unwrap();
        assert!(!second.created);
        assert_eq!(second.entry.meta.evidence, 2);
        assert_eq!(second.entry.meta.importance, 4);
        assert!(second.entry.meta.tags.contains(&"runtime".to_string()));
        assert!(second.entry.meta.tags.contains(&"python".to_string()));

        let files: Vec<_> = fs::read_dir(workspace.evolution())
            .unwrap()
            .flatten()
            .filter(|entry| entry.path().extension().and_then(|e| e.to_str()) == Some("md"))
            .collect();
        assert_eq!(files.len(), 1);
    }

    /// A near-duplicate title merges into the existing entry instead of
    /// creating a second file (the anti-pile-up rule).
    #[test]
    fn similar_titles_merge_into_the_existing_entry() {
        let workspace = TempWorkspace::new("merge");
        upsert_evolution_entry(
            &workspace.dir,
            "idc-shanghai",
            "跳板机 10.0.0.1",
            "上海机房跳板机",
            "location",
            Some(3),
            false,
            &["idc".to_string()],
            true,
        )
        .unwrap();

        let outcome = upsert_evolution_entry(
            &workspace.dir,
            "idc-shanghai-bastion",
            "跳板机 10.0.0.1，端口 22",
            "上海机房跳板机",
            "location",
            Some(3),
            false,
            &["idc".to_string()],
            true,
        )
        .unwrap();
        assert_eq!(outcome.merged_into.as_deref(), Some("idc-shanghai"));
        assert_eq!(load_evolution_entries(&workspace.dir).len(), 1);
        // The incoming key stays addressable as an alias of the survivor.
        assert!(resolve_entry_index(
            &load_evolution_entries(&workspace.dir),
            "idc-shanghai-bastion"
        )
        .is_some());
    }

    /// Pinned entries outrank high-evidence ones, and evidence raises a score.
    #[test]
    fn ranking_prefers_pinned_importance_and_evidence() {
        let workspace = TempWorkspace::new("rank");
        upsert_evolution_entry(
            &workspace.dir,
            "a-plain",
            "plain fact",
            "plain",
            "fact",
            Some(2),
            false,
            &[],
            true,
        )
        .unwrap();
        upsert_evolution_entry(
            &workspace.dir,
            "b-evidence",
            "confirmed fact",
            "confirmed",
            "fact",
            Some(2),
            false,
            &[],
            true,
        )
        .unwrap();
        // Second confirmation raises evidence.
        upsert_evolution_entry(
            &workspace.dir,
            "b-evidence",
            "confirmed fact",
            "confirmed",
            "fact",
            None,
            false,
            &[],
            true,
        )
        .unwrap();
        upsert_evolution_entry(
            &workspace.dir,
            "c-pinned",
            "critical fact",
            "critical",
            "fact",
            Some(1),
            true,
            &[],
            true,
        )
        .unwrap();

        let ranked = ranked_evolution_entries(&workspace.dir);
        assert_eq!(ranked.first().unwrap().entry.meta.key, "c-pinned");
        let evidence_score = ranked
            .iter()
            .find(|scored| scored.entry.meta.key == "b-evidence")
            .unwrap()
            .score;
        let plain_score = ranked
            .iter()
            .find(|scored| scored.entry.meta.key == "a-plain")
            .unwrap()
            .score;
        assert!(evidence_score > plain_score);
    }

    /// Build an in-memory entry whose `updated_at` sits exactly `days_ago`
    /// behind the wall clock (no file involved).
    fn entry_with_age(days_ago: f64) -> EvolutionEntry {
        let stamp = (chrono::Utc::now()
            - chrono::Duration::nanoseconds((days_ago * 86_400.0 * 1e9) as i64))
        .to_rfc3339();
        EvolutionEntry {
            meta: EvolutionMeta {
                key: "age-test".to_string(),
                title: "age test".to_string(),
                kind: "fact".to_string(),
                importance: 2,
                confidence: 3,
                evidence: 2,
                uses: 4,
                pinned: false,
                source: "verified".to_string(),
                created_at: stamp.clone(),
                updated_at: stamp,
                ..Default::default()
            },
            summary: "age test summary".to_string(),
            body: "age test body".to_string(),
            path: None,
        }
    }

    /// The recency term is bucketed to whole days: two entries whose exact
    /// ages fall into the same day bucket score identically, so the injected
    /// system-prompt render cannot drift within a day (prompt-cache
    /// stability). Crossing a bucket boundary still drops the term.
    #[test]
    fn recency_score_is_bucketed_to_whole_days() {
        // A quarter of a day apart, both floor into "day 0" — identical score.
        let early_today = entry_with_age(0.05);
        let late_today = entry_with_age(0.90);
        assert_eq!(
            score_evolution_entry(&early_today),
            score_evolution_entry(&late_today)
        );
        // One bucket older: the exp term falls, the score drops.
        let yesterday = entry_with_age(1.10);
        assert!(
            score_evolution_entry(&yesterday) < score_evolution_entry(&early_today),
            "an older day bucket must score lower"
        );
    }

    /// The budget is a hard cap, the tail line accounts for what was dropped,
    /// and two renders are byte-identical (prompt-cache stability).
    #[test]
    fn rendering_respects_the_budget_and_is_deterministic() {
        let workspace = TempWorkspace::new("render");
        for index in 0..12 {
            upsert_evolution_entry(
                &workspace.dir,
                &format!("fact-{index:02}"),
                &format!("This is a sufficiently long fact number {index} with details that fill the line."),
                &format!("Fact {index}"),
                "fact",
                Some(3),
                false,
                &[],
                true,
            )
            .unwrap();
        }

        let first = render_evolution_context(&workspace.dir, 600);
        let second = render_evolution_context(&workspace.dir, 600);
        assert_eq!(first, second);
        assert!(first.chars().count() <= 600);
        assert!(first.contains("lower-ranked facts"));
    }

    /// The budget is counted in characters, not bytes: a CJK workspace fills
    /// the injection instead of silently getting a third of it.
    #[test]
    fn budget_is_counted_in_characters_not_bytes() {
        let workspace = TempWorkspace::new("cjk-budget");
        let fact =
            "这是一条足够长的中文事实，用来证明预算必须按字符而不是按字节统计才能够把整个注入区域用满。";
        for index in 0..12 {
            upsert_evolution_entry(
                &workspace.dir,
                &format!("fact-{index:02}"),
                &format!("{fact}编号 {index}。"),
                &format!("中文事实 {index}"),
                "fact",
                Some(3),
                false,
                &[],
                true,
            )
            .unwrap();
        }

        let budget = 600;
        let first = render_evolution_context(&workspace.dir, budget);
        let second = render_evolution_context(&workspace.dir, budget);
        assert_eq!(first, second);
        assert!(first.chars().count() <= budget);
        // Each CJK summary line is ~60 characters (~180 bytes). Byte
        // accounting renders the same lines as roughly a third of the budget,
        // leaving most of it unused.
        assert!(
            first.chars().count() > budget * 2 / 5,
            "the CJK render must fill the character budget: {} of {budget} chars",
            first.chars().count()
        );
    }

    /// Even a very small budget keeps the final render within the cap: the
    /// tail line is measured, and placed lines are popped when the reserve
    /// cannot cover the pointer.
    #[test]
    fn a_tiny_budget_still_respects_the_hard_cap() {
        let workspace = TempWorkspace::new("tiny-cap");
        for index in 0..12 {
            upsert_evolution_entry(
                &workspace.dir,
                &format!("fact-{index:02}"),
                &format!("This is a sufficiently long fact number {index} with details that fill the line."),
                &format!("Fact {index}"),
                "fact",
                Some(3),
                false,
                &[],
                true,
            )
            .unwrap();
        }

        let budget = 300;
        let rendered = render_evolution_context(&workspace.dir, budget);
        assert!(
            rendered.chars().count() <= budget,
            "the render must respect the budget: {} chars for budget {budget}",
            rendered.chars().count()
        );
        assert!(rendered.contains("lower-ranked facts"));
    }

    /// Pinned entries are protected: a flood of pins ranked first still
    /// contributes every one of its lines, while the lower-ranked plain
    /// entries give way under the same cap.
    #[test]
    fn pinned_entries_survive_the_budget_cut() {
        let workspace = TempWorkspace::new("pinned-flood");
        for index in 0..8 {
            upsert_evolution_entry(
                &workspace.dir,
                &format!("critical-{index:02}"),
                &format!(
                    "Critical fact {index}: a body long enough to overflow the tier one budget."
                ),
                &format!("Critical {index}"),
                "fact",
                Some(1),
                true,
                &[],
                true,
            )
            .unwrap();
            upsert_evolution_entry(
                &workspace.dir,
                &format!("plain-{index:02}"),
                &format!(
                    "Plain fact {index}: fillers that will be cut when the pins flood the budget."
                ),
                &format!("Plain {index}"),
                "fact",
                Some(3),
                false,
                &[],
                true,
            )
            .unwrap();
        }

        let rendered = render_evolution_context(&workspace.dir, 600);
        assert!(rendered.chars().count() <= 600);
        // Every pinned entry lands, whichever tier fits it.
        for index in 0..8 {
            assert!(
                rendered.contains(&format!("critical-{index:02}")),
                "pinned entry {index} was dropped from the render"
            );
        }
        // At most two of the lower-ranked plain entries fit behind the pins.
        assert!(
            rendered.matches("plain-0").count() <= 2,
            "plain entries must give way to pinned entries"
        );
        assert!(rendered.contains("plain-00"));
    }

    /// CJK truncation is by characters, never by bytes.
    #[test]
    fn truncation_is_character_safe() {
        let text = "上海机房跳板机";
        assert_eq!(truncate_with_ellipsis(text, 3), "上海…");
        assert_eq!(truncate_with_ellipsis(text, 100), text);
    }

    /// Identical bodies collapse into one ranked row with summed evidence.
    #[test]
    fn duplicate_bodies_collapse_in_the_ranked_view() {
        let workspace = TempWorkspace::new("dedupe");
        workspace.write(
            "a",
            "---\nformat_version: 2\nkey: a\ntitle: same\nimportance: 3\nconfidence: 3\nevidence: 1\n---\n\n同一件事\n",
        );
        workspace.write(
            "b",
            "---\nformat_version: 2\nkey: b\ntitle: same\nimportance: 3\nconfidence: 3\nevidence: 4\n---\n\n同一件事\n",
        );

        let ranked = ranked_evolution_entries(&workspace.dir);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].entry.meta.evidence, 5);
    }

    /// Clustering only groups related entries and ignores blocks below the
    /// size threshold.
    #[test]
    fn clustering_isolates_a_large_related_block() {
        let workspace = TempWorkspace::new("cluster");
        for index in 0..5 {
            upsert_evolution_entry(
                &workspace.dir,
                &format!("idc-{index}"),
                &format!("上海机房条目 {index}: 10.0.0.{index}"),
                &format!("上海机房 {index}"),
                "location",
                Some(3),
                false,
                &["idc".to_string(), "shanghai".to_string()],
                false,
            )
            .unwrap();
        }
        upsert_evolution_entry(
            &workspace.dir,
            "python",
            "Use python",
            "默认 python",
            "fact",
            Some(3),
            false,
            &["runtime".to_string()],
            true,
        )
        .unwrap();

        let ranked = ranked_evolution_entries(&workspace.dir);
        let clusters = plan_clusters(&ranked, 200);
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].keys.len(), 5);
        assert!(clusters[0].keys.iter().all(|key| key.starts_with("idc-")));
    }

    fn archive_skill_md(name: &str, keys: &[&str]) -> String {
        let keys = keys
            .iter()
            .map(|key| format!("\"{key}\""))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "---\nname: {name}\ndescription: 上海机房运维归档\nsource-memory: [{keys}]\n---\n\n# 上海机房\n\n## 环境\n10.0.0.1\n"
        )
    }

    /// The skill must cover every key before memory is touched.
    #[test]
    fn apply_refuses_when_the_skill_does_not_cover_all_keys() {
        let workspace = TempWorkspace::new("apply-refuse");
        for index in 0..2 {
            upsert_evolution_entry(
                &workspace.dir,
                &format!("idc-{index}"),
                &format!("10.0.0.{index}"),
                "上海机房",
                "location",
                Some(3),
                false,
                &["idc".to_string()],
                false,
            )
            .unwrap();
        }
        let keys = vec!["idc-0".to_string(), "idc-1".to_string()];
        let error = apply_consolidation(
            &workspace.dir,
            &archive_skill_md("idc-archive", &["idc-0"]),
            &keys,
        )
        .unwrap_err();
        assert!(error.contains("idc-1"));
        assert_eq!(load_evolution_entries(&workspace.dir).len(), 2);
        assert!(!crate::workspace::skills_root(&workspace.dir)
            .join("idc-archive")
            .exists());
    }

    /// A panel-authored skill is never overwritten by a memory archive.
    #[test]
    fn apply_refuses_to_overwrite_a_panel_authored_skill() {
        let workspace = TempWorkspace::new("apply-user-skill");
        upsert_evolution_entry(
            &workspace.dir,
            "idc-0",
            "10.0.0.1",
            "上海机房",
            "location",
            Some(3),
            false,
            &["idc".to_string()],
            false,
        )
        .unwrap();

        // A skill created in the Skills panel, recorded in `skills.status`.
        let mut status = crate::skills::SkillsStatus::default();
        status.skills.insert(
            "idc-archive".to_string(),
            crate::skills::SkillStatusEntry {
                enabled: true,
                source: crate::skills::SKILL_SOURCE_USER.to_string(),
                ..Default::default()
            },
        );
        let status_path = crate::workspace::skills_status_path(&workspace.dir);
        fs::create_dir_all(status_path.parent().unwrap()).unwrap();
        fs::write(&status_path, serde_json::to_string(&status).unwrap()).unwrap();

        let skill_dir = crate::workspace::skills_root(&workspace.dir).join("idc-archive");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("skill.md"),
            "---\nname: idc-archive\ndescription: user skill\n---\n\nbody\n",
        )
        .unwrap();

        let keys = vec!["idc-0".to_string()];
        let error = apply_consolidation(
            &workspace.dir,
            &archive_skill_md("idc-archive", &["idc-0"]),
            &keys,
        )
        .unwrap_err();
        assert!(error.contains("Skills panel"));
        assert_eq!(load_evolution_entries(&workspace.dir).len(), 1);
    }

    /// A successful apply writes + enables the skill, then archives the entries.
    #[test]
    fn apply_archives_entries_into_the_skill_and_restore_round_trips() {
        let workspace = TempWorkspace::new("apply-ok");
        for index in 0..2 {
            upsert_evolution_entry(
                &workspace.dir,
                &format!("idc-{index}"),
                &format!("10.0.0.{index}"),
                "上海机房",
                "location",
                Some(3),
                false,
                &["idc".to_string()],
                false,
            )
            .unwrap();
        }
        let keys = vec!["idc-0".to_string(), "idc-1".to_string()];
        let report = apply_consolidation(
            &workspace.dir,
            &archive_skill_md("idc-archive", &["idc-0", "idc-1"]),
            &keys,
        )
        .unwrap();
        assert!(report.contains("Archived 2 entries"));

        // Hot memory is empty, the archive and the skill exist.
        assert!(load_evolution_entries(&workspace.dir).is_empty());
        assert!(crate::workspace::skills_root(&workspace.dir)
            .join("idc-archive")
            .join("skill.md")
            .is_file());
        assert_eq!(collect_archived_skills(&workspace.dir).len(), 1);
        assert!(find_archived_entry(&workspace.dir, "idc-0").is_some());

        // The skill was enabled automatically, otherwise its description would
        // never reach the prompt.
        let status: crate::skills::SkillsStatus = serde_json::from_str(
            &fs::read_to_string(crate::workspace::skills_status_path(&workspace.dir)).unwrap(),
        )
        .unwrap();
        assert!(status
            .skills
            .get("idc-archive")
            .map(|e| e.enabled)
            .unwrap_or(false));

        // Restore moves the entries back and clears `source-memory`.
        let restored = restore_consolidation(&workspace.dir, "idc-archive").unwrap();
        assert!(restored.contains("Restored 2 entries"));
        assert_eq!(load_evolution_entries(&workspace.dir).len(), 2);
        assert!(collect_archived_skills(&workspace.dir).is_empty());
        let skill = crate::skills::resolve_skill_by_name(
            &crate::workspace::skills_root(&workspace.dir),
            "idc-archive",
        )
        .unwrap();
        assert!(skill.skill.source_memory.is_empty());
    }

    /// End-to-end smoke test for the whole lifecycle: legacy migration →
    /// ranked injection → consolidation plan → skill archive → restore.
    #[test]
    fn end_to_end_memory_lifecycle_smoke() {
        let workspace = TempWorkspace::new("e2e");

        // 1. A legacy fact and a structured one must coexist and be ranked.
        workspace.write(
            "legacy-python",
            "# legacy-python\n\nUse `python`, not `python3`.\n",
        );
        for index in 0..4 {
            upsert_evolution_entry(
                &workspace.dir,
                &format!("idc-{index}"),
                &format!("上海机房节点 {index}: 10.0.0.{index}"),
                &format!("上海机房节点 {index}"),
                "location",
                Some(3),
                false,
                &["idc".to_string()],
                false,
            )
            .unwrap();
        }

        let rendered = render_evolution_context(&workspace.dir, 4_000);
        assert!(rendered.contains("legacy-python"));
        assert!(rendered.contains("idc-0"));

        // 2. The plan finds the idc block and nothing else. A 200-char budget
        //    keeps the 20%-of-budget threshold reachable for the tiny fixtures.
        let ranked = ranked_evolution_entries(&workspace.dir);
        let clusters = plan_clusters(&ranked, 200);
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].keys.len(), 4);

        // 3. Apply writes + enables the skill and empties the hot area.
        let keys: Vec<String> = clusters[0].keys.clone();
        let skill_md = archive_skill_md(
            "idc-archive",
            &keys.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        apply_consolidation(&workspace.dir, &skill_md, &keys).unwrap();

        let remaining: Vec<String> = ranked_evolution_entries(&workspace.dir)
            .into_iter()
            .map(|scored| scored.entry.meta.key)
            .collect();
        assert_eq!(remaining, vec!["legacy-python"]);
        assert_eq!(collect_archived_skills(&workspace.dir)[0].entries, 4);

        // 4. The panel view only shows the hot entry.
        let view = evolution_memory_view(&workspace.dir);
        assert_eq!(view.len(), 1);
        assert_eq!(view[0].key, "legacy-python");

        // 5. The archive is still reachable, then restorable.
        assert!(find_archived_entry(&workspace.dir, "idc-2").is_some());
        restore_consolidation(&workspace.dir, "idc-archive").unwrap();
        assert_eq!(load_evolution_entries(&workspace.dir).len(), 5);
        assert!(collect_archived_skills(&workspace.dir).is_empty());
    }

    /// Auto-recorded conclusions are distilled, not dumped.
    #[test]
    fn conclusions_are_distilled_into_a_dense_fact() {
        let answer = "结论：默认解释器是 python。\n\n- 不要用 python3\n- 用 python -m pip\n- 虚拟环境在 .venv\n\n\
                      这是一段很长的补充说明，不应该整段进入记忆，因为它只是解释。";
        let (title, body) = distill_conclusion(answer);
        assert!(body.chars().count() <= 320);
        assert!(body.contains("python"));
        assert!(body.contains(".venv"));
        assert!(!title.is_empty());

        let workspace = TempWorkspace::new("distill");
        let key = record_auto_conclusion(&workspace.dir, "s1", answer).unwrap();
        let entry =
            parse_evolution_entry(&workspace.evolution().join(format!("{key}.md"))).unwrap();
        assert_eq!(entry.meta.source, "auto");
        assert!(entry.body.chars().count() <= 320);

        // The same conclusion twice only raises evidence.
        record_auto_conclusion(&workspace.dir, "s2", answer).unwrap();
        assert_eq!(load_evolution_entries(&workspace.dir).len(), 1);
        let files = fs::read_dir(workspace.evolution())
            .unwrap()
            .flatten()
            .filter(|entry| entry.path().extension().and_then(|ext| ext.to_str()) == Some("md"))
            .count();
        assert_eq!(
            files, 1,
            "a repeated conclusion must not create a second file"
        );
    }

    /// `apply` is refused unless this session was shown a plan and every key
    /// belongs to it (B1).
    #[test]
    fn apply_is_refused_without_a_matching_plan() {
        let workspace = TempWorkspace::new("consolidate-guard");
        let session = Some("consolidate-guard-session");
        let cluster = EvolutionCluster {
            id: "c1".to_string(),
            suggested_skill: "demo".to_string(),
            keys: vec!["a".to_string(), "b".to_string()],
            chars: 10,
            titles: vec![("a".to_string(), "A".to_string())],
        };

        // No plan on record → refused, and the message asks for `plan`.
        let err = check_apply_keys(session, &workspace.dir, &["a".to_string()]).unwrap_err();
        assert!(err.contains("No consolidation plan"), "{err}");

        // A recorded plan accepts its own keys.
        record_consolidation_plan(session, &[cluster]);
        assert!(check_apply_keys(session, &workspace.dir, &["a".to_string()]).is_ok());

        // A key outside the plan is refused and named.
        let err = check_apply_keys(
            session,
            &workspace.dir,
            &["a".to_string(), "zzz".to_string()],
        )
        .unwrap_err();
        assert!(err.contains("zzz"), "{err}");

        if let Ok(mut slots) = consolidation_slots().lock() {
            slots.remove(&consolidation_slot_key(session));
        }
    }

    /// The newest user message is recorded per session and drives the
    /// "only tidy when the user asked" guard on `apply`.
    #[test]
    fn last_user_message_is_tracked_per_session() {
        note_last_user_message("last-user-guard-a", "帮我整理记忆");
        assert_eq!(
            last_user_message_for(Some("last-user-guard-a")).as_deref(),
            Some("帮我整理记忆")
        );
        assert!(last_user_message_for(Some("last-user-guard-unknown")).is_none());
        assert!(last_user_message_for(None).is_none());

        note_last_user_message("last-user-guard-b", "what does this function do?");
        assert!(!last_user_message_for(Some("last-user-guard-b"))
            .map(|text| wants_memory_consolidation(&text))
            .unwrap_or(false));
    }

    /// The explicit "tidy my memory" trigger is recognised in EN and ZH.
    #[test]
    fn consolidation_trigger_is_multilingual() {
        assert!(wants_memory_consolidation("帮我整理记忆"));
        assert!(wants_memory_consolidation("Please consolidate memory now"));
        assert!(!wants_memory_consolidation("explain how memory works"));
    }

    /// The sweep judge names the event, a reusable fact names its subject.
    #[test]
    fn noise_patterns_flag_progress_reports_only() {
        assert_eq!(
            noise_reason("报告已生成", "report-generated"),
            Some("已生成")
        );
        assert_eq!(noise_reason("完成task1", "task1"), Some("完成task"));
        assert_eq!(noise_reason("Current progress", "wip"), Some("wip"));
        // A fact names a subject, so it is never offered to the sweep.
        assert_eq!(noise_reason("python-default", "python-default"), None);
        assert_eq!(noise_reason("cargo-test-exe-locked", "cargo-test"), None);
        // Latin words match whole, so a longer word cannot trip them.
        assert_eq!(noise_reason("autocomplete", "autocomplete"), None);
        assert_eq!(noise_reason("todos-tool", "todos-tool"), None);
    }

    fn write_sweep_entry(workspace: &TempWorkspace, key: &str, title: &str, body: &str) {
        workspace.write(
            key,
            &format!(
                "---\nformat_version: 2\nkey: {key}\ntitle: {title}\nkind: fact\ntags: []\n---\n\n{body}\n"
            ),
        );
    }

    #[test]
    fn the_noise_sweep_skips_trusted_and_reusable_entries() {
        let workspace = TempWorkspace::new("noise-guards");
        // Importance 5: a fact worth keeping, even though its title reports
        // progress — the guard is evidence, never wording.
        workspace.write(
            "kept-high",
            "---\nformat_version: 2\nkey: kept-high\ntitle: 报告已生成\nkind: fact\ntags: []\nimportance: 5\n---\n\nkeep me\n",
        );
        // A recipe is reusable by definition.
        workspace.write(
            "kept-recipe",
            "---\nformat_version: 2\nkey: kept-recipe\ntitle: 已完成\nkind: recipe\ntags: []\n---\n\nrun it\n",
        );
        write_sweep_entry(
            &workspace,
            "noise",
            "报告已生成",
            "报告已生成，放在临时目录。",
        );
        // The resume note is never a candidate.
        write_sweep_entry(
            &workspace,
            MAINTENANCE_PROGRESS_KEY,
            "已完成",
            "Reason: stopped by user",
        );

        let keys: Vec<String> = noise_candidates(&workspace.dir)
            .into_iter()
            .map(|candidate| candidate.key)
            .collect();
        assert_eq!(keys, vec!["noise".to_string()]);
    }

    #[test]
    fn duplicate_groups_pair_two_notes_about_the_same_subject() {
        let workspace = TempWorkspace::new("duplicates");
        write_sweep_entry(
            &workspace,
            "python-default",
            "python 默认解释器",
            "默认解释器是 python，python3 是 Store 桩，store 里没有可执行文件。",
        );
        write_sweep_entry(
            &workspace,
            "python3-stub",
            "python3 不可用",
            "python3 是 Store 桩，store 里没有可执行文件，改用 node。",
        );
        write_sweep_entry(
            &workspace,
            "mermaid-api",
            "mermaid 渲染接口",
            "mermaid.render 返回 promise，必须等它 resolve 再插入 SVG。",
        );

        let groups = duplicate_groups(&workspace.dir);
        assert_eq!(groups.len(), 1, "{groups:?}");
        let keys: Vec<String> = groups[0]
            .entries
            .iter()
            .map(|(_, key, _)| key.clone())
            .collect();
        assert!(keys.contains(&"python-default".to_string()), "{keys:?}");
        assert!(keys.contains(&"python3-stub".to_string()), "{keys:?}");
    }

    #[test]
    fn a_progress_note_is_never_a_merge_target() {
        let workspace = TempWorkspace::new("duplicates-noise");
        write_sweep_entry(
            &workspace,
            "python-default",
            "python 默认解释器",
            "默认解释器是 python，store 里没有可执行文件。",
        );
        write_sweep_entry(
            &workspace,
            "python-report",
            "报告已生成",
            "报告已生成：默认解释器是 python，store 里没有可执行文件。",
        );

        assert!(duplicate_groups(&workspace.dir).iter().all(|group| group
            .entries
            .iter()
            .all(|(_, key, _)| key != "python-report")));
    }

    #[test]
    fn an_auto_note_at_low_importance_is_a_weak_candidate() {
        let workspace = TempWorkspace::new("noise-auto");
        workspace.write(
            "looked-at-it",
            "---\nformat_version: 2\nkey: looked-at-it\ntitle: I read the whole path\nkind: fact\ntags: []\nimportance: 2\nsource: auto\n---\n\nI read the whole path and split it into three parts.\n",
        );
        write_sweep_entry(
            &workspace,
            "noise",
            "报告已生成",
            "报告已生成，放在临时目录。",
        );

        let candidates = noise_candidates(&workspace.dir);
        // The phrase match is strong, so it is listed before the auto note.
        assert_eq!(candidates[0].key, "noise", "{candidates:?}");
        assert_eq!(candidates.len(), 2, "{candidates:?}");
        assert!(candidates[1].reason.contains("auto note"), "{candidates:?}");
    }

    /// Trust calibration: an explicit `confidence` overwrites (so trust can
    /// fall) while `importance` keeps its `max` semantics.
    #[test]
    fn explicit_confidence_can_lower_trust_while_importance_only_grows() {
        let workspace = TempWorkspace::new("trust-explicit");
        upsert_evolution_entry(
            &workspace.dir,
            "python-default",
            "Use `python`.",
            "默认解释器",
            "fact",
            Some(3),
            false,
            &[],
            false,
        )
        .unwrap();

        let lowered = upsert_evolution_entry_trusted(
            &workspace.dir,
            "python-default",
            "",
            "",
            "",
            None,
            false,
            &[],
            false,
            TrustUpdate {
                confidence: Some(2),
                ..TrustUpdate::confirming()
            },
        )
        .unwrap();
        assert_eq!(lowered.confidence_before, 3);
        assert_eq!(lowered.entry.meta.confidence, 2);
        assert_eq!(
            lowered.entry.body, "Use `python`.",
            "an empty content keeps the stored body"
        );

        let raised = upsert_evolution_entry_trusted(
            &workspace.dir,
            "python-default",
            "",
            "",
            "",
            Some(1),
            false,
            &[],
            false,
            TrustUpdate {
                confidence: Some(5),
                ..TrustUpdate::confirming()
            },
        )
        .unwrap();
        assert_eq!(raised.entry.meta.confidence, 5);
        assert_eq!(raised.entry.meta.importance, 3, "importance never drops");
    }

    /// A plain re-add is one confirmation: +1 confidence, capped at 5.
    #[test]
    fn a_plain_re_add_raises_confidence_by_one_capped_at_five() {
        let workspace = TempWorkspace::new("trust-confirm");
        let mut confidences: Vec<u32> = Vec::new();
        for _ in 0..5 {
            let outcome = upsert_evolution_entry(
                &workspace.dir,
                "build-tag-first",
                "Run the tagged build before the tests.",
                "build tag first",
                "recipe",
                None,
                false,
                &[],
                false,
            )
            .unwrap();
            confidences.push(outcome.entry.meta.confidence);
        }
        assert_eq!(confidences, vec![3, 4, 5, 5, 5]);
    }

    /// A refuted fact leaves memory: the record is deleted and the corrected
    /// fact is stored as a fresh entry in the same call.
    #[test]
    fn a_conflict_deletes_the_record_and_stores_the_correction() {
        let workspace = TempWorkspace::new("trust-conflict");
        upsert_evolution_entry(
            &workspace.dir,
            "python-default",
            "Use `python3` for everything.",
            "默认解释器",
            "fact",
            Some(4),
            false,
            &[],
            false,
        )
        .unwrap();

        let outcome = upsert_evolution_entry_trusted(
            &workspace.dir,
            "python-default",
            "Use `python`, not `python3` — python3 is a Store stub here.",
            "默认解释器",
            "fact",
            None,
            false,
            &[],
            false,
            TrustUpdate {
                conflict: true,
                note: "python3 打开应用商店，实测失败".to_string(),
                ..TrustUpdate::default()
            },
        )
        .unwrap();

        assert!(outcome.deleted, "a refutation deletes the record");
        assert_eq!(outcome.confidence_before, 3);
        assert_eq!(outcome.removed_keys, vec!["python-default".to_string()]);
        assert_eq!(
            outcome.conflict_note.as_deref(),
            Some("python3 打开应用商店，实测失败")
        );
        // `entry` is the removed record, so the caller can report what was wrong.
        assert!(outcome.entry.body.contains("for everything"));

        let replacement = outcome.replacement.expect("the corrected fact is stored");
        assert_eq!(replacement.meta.confidence, 2);
        assert_eq!(replacement.meta.evidence, 1);
        assert!(replacement.body.contains("Store stub"));

        // Exactly one record survives, and it is the corrected one.
        let stored = load_evolution_entries(&workspace.dir);
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].meta.key, "python-default");
        assert_eq!(stored[0].meta.confidence, 2);
        assert!(stored[0].body.contains("Store stub"));
        assert!(!stored[0].body.contains("for everything"));
        assert_eq!(
            stored[0].meta.contradictions, 0,
            "no legacy demotion counter is written any more"
        );
    }

    /// Without a corrected fact the record still goes: a fact the real result
    /// contradicted must not be left behind at low trust.
    #[test]
    fn a_conflict_without_content_still_deletes_the_record() {
        let workspace = TempWorkspace::new("trust-no-content");
        upsert_evolution_entry(
            &workspace.dir,
            "idc-sh",
            "跳板机 10.0.0.1",
            "上海机房跳板机",
            "location",
            Some(3),
            false,
            &[],
            false,
        )
        .unwrap();

        let outcome = upsert_evolution_entry_trusted(
            &workspace.dir,
            "idc-sh",
            "",
            "",
            "",
            None,
            false,
            &[],
            false,
            TrustUpdate {
                conflict: true,
                note: "该跳板机已下线".to_string(),
                ..TrustUpdate::default()
            },
        )
        .unwrap();
        assert!(outcome.deleted);
        assert!(outcome.replacement.is_none());
        assert_eq!(outcome.conflict_note.as_deref(), Some("该跳板机已下线"));
        assert_eq!(outcome.entry.body, "跳板机 10.0.0.1");
        assert!(load_evolution_entries(&workspace.dir).is_empty());
        assert!(!workspace.evolution().join("idc-sh.md").exists());
    }

    /// A conflict must target an entry that exists, and the maintenance resume
    /// note has no trust to calibrate.
    #[test]
    fn a_conflict_never_invents_an_entry_or_touches_the_resume_note() {
        let workspace = TempWorkspace::new("trust-guards");
        let unknown = upsert_evolution_entry_trusted(
            &workspace.dir,
            "never-stored",
            "",
            "",
            "",
            None,
            false,
            &[],
            true,
            TrustUpdate {
                conflict: true,
                ..TrustUpdate::default()
            },
        )
        .unwrap_err();
        assert!(unknown.contains("must target"), "{unknown}");
        assert!(load_evolution_entries(&workspace.dir).is_empty());

        let note = upsert_evolution_entry_trusted(
            &workspace.dir,
            MAINTENANCE_PROGRESS_KEY,
            "progress",
            "resume note",
            "fact",
            Some(5),
            false,
            &[],
            true,
            TrustUpdate {
                conflict: true,
                ..TrustUpdate::default()
            },
        )
        .unwrap_err();
        assert!(note.contains(MAINTENANCE_PROGRESS_KEY), "{note}");
    }

    /// Every copy of the refuted fact goes: the read path only folds identical
    /// bodies together, so a leftover file would resurrect it with fresh evidence.
    #[test]
    fn a_conflict_removes_every_copy_of_the_wrong_fact() {
        let workspace = TempWorkspace::new("trust-conflict-copies");
        for key in ["python-default", "python-copy"] {
            workspace.write(
                key,
                &format!(
                    "---\nformat_version: 2\nkey: {key}\ntitle: 默认解释器\nkind: fact\ntags: []\n\
                     confidence: 3\nevidence: 1\n---\n\nUse `python3` for everything.\n"
                ),
            );
        }
        assert_eq!(
            load_evolution_entries(&workspace.dir).len(),
            1,
            "identical bodies collapse when read"
        );

        let outcome = upsert_evolution_entry_trusted(
            &workspace.dir,
            "python-default",
            "",
            "",
            "",
            None,
            false,
            &[],
            false,
            TrustUpdate {
                conflict: true,
                ..TrustUpdate::default()
            },
        )
        .unwrap();
        assert!(outcome.deleted);
        assert_eq!(outcome.removed_keys.len(), 2, "{:?}", outcome.removed_keys);
        assert!(load_evolution_entries(&workspace.dir).is_empty());
        assert!(!workspace.evolution().join("python-copy.md").exists());
    }

    /// A refutation targets the key it names: the similarity merge must never
    /// turn it into the deletion of a *different* fact.
    #[test]
    fn a_conflict_never_deletes_a_merely_similar_entry() {
        let workspace = TempWorkspace::new("trust-conflict-merge");
        upsert_evolution_entry(
            &workspace.dir,
            "idc-shanghai",
            "跳板机 10.0.0.1",
            "上海机房跳板机",
            "location",
            Some(3),
            false,
            &["idc".to_string()],
            true,
        )
        .unwrap();

        let error = upsert_evolution_entry_trusted(
            &workspace.dir,
            "idc-shanghai-bastion",
            "",
            "上海机房跳板机",
            "location",
            None,
            false,
            &["idc".to_string()],
            true,
            TrustUpdate {
                conflict: true,
                ..TrustUpdate::default()
            },
        )
        .unwrap_err();
        assert!(error.contains("must target"), "{error}");
        assert_eq!(load_evolution_entries(&workspace.dir).len(), 1);
    }

    /// `delete` finds a key that was folded into another entry as an alias.
    #[test]
    fn delete_resolves_a_key_folded_into_another_entry() {
        let workspace = TempWorkspace::new("delete-alias");
        upsert_evolution_entry(
            &workspace.dir,
            "idc-shanghai",
            "跳板机 10.0.0.1",
            "上海机房跳板机",
            "location",
            Some(3),
            false,
            &["idc".to_string()],
            true,
        )
        .unwrap();
        upsert_evolution_entry(
            &workspace.dir,
            "idc-shanghai-bastion",
            "跳板机 10.0.0.1，端口 22",
            "上海机房跳板机",
            "location",
            Some(3),
            false,
            &["idc".to_string()],
            true,
        )
        .unwrap();
        assert_eq!(load_evolution_entries(&workspace.dir).len(), 1);

        let report = remove_evolution_records(&workspace.dir, "idc-shanghai-bastion").unwrap();
        assert_eq!(report.files, 1);
        assert!(load_evolution_entries(&workspace.dir).is_empty());

        let error = remove_evolution_records(&workspace.dir, "never-stored").unwrap_err();
        assert!(error.contains("No evolution memory found"), "{error}");
    }

    /// An entry recorded at explicit low confidence is still flagged, so a claim
    /// the model must re-verify cannot pass for a trusted fact.
    #[test]
    fn the_panel_and_the_hints_flag_an_explicitly_low_confidence_entry() {
        let workspace = TempWorkspace::new("trust-panel");
        let created = upsert_evolution_entry_trusted(
            &workspace.dir,
            "python-default",
            "Use python3",
            "默认解释器",
            "fact",
            Some(4),
            false,
            &[],
            false,
            TrustUpdate {
                confidence: Some(1),
                ..TrustUpdate::default()
            },
        )
        .unwrap();
        assert_eq!(created.entry.meta.confidence, 1);

        let entries = load_evolution_entries(&workspace.dir);
        let hint = low_trust_hint(&entries[0]).expect("a confidence-1 entry is flagged");
        assert!(hint.contains("confidence 1/5"), "{hint}");
        assert!(hint.contains("conflict: true"), "{hint}");

        let view = evolution_memory_view(&workspace.dir);
        assert_eq!(view[0].confidence, 1);
    }

    /// The panel view uses the same ranking and marks injected rows.
    #[test]
    fn panel_view_reports_rank_and_injection() {
        let workspace = TempWorkspace::new("view");
        for index in 0..4 {
            upsert_evolution_entry(
                &workspace.dir,
                &format!("fact-{index}"),
                &format!("fact {index}"),
                &format!("Fact {index}"),
                "fact",
                Some(3),
                false,
                &[],
                true,
            )
            .unwrap();
        }
        let view = evolution_memory_view(&workspace.dir);
        assert_eq!(view.len(), 4);
        assert_eq!(view[0].rank, 1);
        assert!(view.iter().any(|row| row.injected));
    }

    /// A legacy workspace without an evolution area renders nothing.
    #[test]
    fn a_missing_evolution_area_renders_nothing() {
        let workspace = TempWorkspace::new("missing");
        assert!(render_evolution_context(&workspace.dir, 4_000).is_empty());
    }

    /// Write one structured entry with an explicit confidence / importance.
    fn write_entry(
        workspace: &TempWorkspace,
        key: &str,
        title: &str,
        confidence: u32,
        importance: u32,
        body: &str,
    ) {
        workspace.write(
            key,
            &format!(
                "---\nformat_version: 2\nkey: {key}\ntitle: {title}\nimportance: {importance}\n\
                 confidence: {confidence}\nevidence: 1\n---\n\n{body}\n"
            ),
        );
    }

    /// Write one structured entry whose write time is fixed, so a test can pin
    /// the recency order instead of racing the filesystem clock.
    fn write_entry_at(
        workspace: &TempWorkspace,
        key: &str,
        title: &str,
        confidence: u32,
        updated_at: &str,
        body: &str,
    ) {
        workspace.write(
            key,
            &format!(
                "---\nformat_version: 2\nkey: {key}\ntitle: {title}\nimportance: 3\n\
                 confidence: {confidence}\nevidence: 1\ncreated_at: {updated_at}\n\
                 updated_at: {updated_at}\n---\n\n{body}\n"
            ),
        );
    }

    /// A keyword hit is injected, unrelated entries are not, the stronger
    /// evidence comes first, and only the title is rendered.
    #[test]
    fn a_keyword_hit_is_injected_and_ranked_by_evidence() {
        let workspace = TempWorkspace::new("hint-rank");
        write_entry(
            &workspace,
            "build-tag",
            "Tauri build needs a tag",
            5,
            3,
            "`tauri build` needs a git tag first.",
        );
        write_entry(
            &workspace,
            "python-default",
            "Default interpreter",
            4,
            3,
            "Use `python`, not `python3`.",
        );
        write_entry(
            &workspace,
            "menu-colours",
            "Menu colours",
            5,
            3,
            "The menu uses the accent token.",
        );

        let hint = build_memory_hint(
            &workspace.dir,
            "tauri build 需要先打 tag 吗？python 解释器用哪个",
            true,
        )
        .unwrap();
        assert!(hint.text.starts_with(MEMORY_HINT_HEADER), "{}", hint.text);
        let tag = hint.text.find("Tauri build needs a tag").expect(&hint.text);
        let python = hint.text.find("Default interpreter").expect(&hint.text);
        assert!(tag < python, "{}", hint.text);
        assert!(!hint.text.contains("Menu colours"), "{}", hint.text);
        // Titles only: the bodies are matched against, never printed.
        assert!(!hint.text.contains("git tag first"), "{}", hint.text);
        assert!(!hint.text.contains("build-tag"), "{}", hint.text);
        assert_eq!(hint.keys, vec!["build-tag", "python-default"]);
    }

    /// Evidence beats trust: an entry whose *name* answers the question is a
    /// better pointer than a higher-confidence entry that merely shares a word
    /// with its prose. Ranking confidence first used to hand the budget to the
    /// latter and hide the entry the message was about.
    #[test]
    fn a_title_hit_outranks_a_higher_confidence_body_hit() {
        let workspace = TempWorkspace::new("hint-evidence");
        write_entry(
            &workspace,
            "trusted-prose",
            "Misc notes",
            5,
            3,
            "The interpreter note mentions python in passing.",
        );
        write_entry(
            &workspace,
            "interpreter-note",
            "Interpreter note",
            3,
            3,
            "Unrelated prose.",
        );

        let hint = build_memory_hint(&workspace.dir, "interpreter note", true).unwrap();
        assert_eq!(
            hint.keys,
            vec!["interpreter-note", "trusted-prose"],
            "{}",
            hint.text
        );
    }

    /// Nothing matches → nothing is injected (an unrelated message pays zero).
    #[test]
    fn an_unrelated_or_empty_message_gets_no_hint() {
        let workspace = TempWorkspace::new("hint-none");
        write_entry(
            &workspace,
            "runtime",
            "Interpreter",
            4,
            3,
            "Use `python`, not `python3`.",
        );

        assert!(build_memory_hint(&workspace.dir, "", true).is_none());
        assert!(build_memory_hint(&workspace.dir, "   \n  ", true).is_none());
        assert!(build_memory_hint(&workspace.dir, "颜色面板的间距", true).is_none());
    }

    /// The block never exceeds the budget, and dropped entries leave a counter.
    #[test]
    fn the_hint_stays_within_the_budget() {
        let workspace = TempWorkspace::new("hint-budget");
        for index in 0..6 {
            write_entry(
                &workspace,
                &format!("note-{index}"),
                // Long titles: one of them already fills the block on its own.
                &format!(
                    "Runtime interpreter note {index} that keeps going on and on about the \
                     environment it runs in"
                ),
                4,
                3,
                &format!(
                    "Very long interpreter note number {index} that keeps talking about the \
                     runtime environment and everything around it for far longer than one line."
                ),
            );
        }

        let hint = build_memory_hint(&workspace.dir, "the interpreter note", true).unwrap();
        let chars = hint.text.chars().count();
        assert!(chars <= MEMORY_HINT_BUDGET_CHARS, "{chars}: {}", hint.text);
        assert!(!hint.text.contains('\n'), "{}", hint.text);
        assert!(hint.text.contains(" more)"), "{}", hint.text);
        // Shorter titles mean more than one entry now fits — the cap still holds
        // and the omitted ones are counted in the header.
        assert!(
            (2..=4).contains(&hint.keys.len()),
            "{}: {}",
            hint.keys.len(),
            hint.text
        );
    }

    /// A fact the model has to re-verify anyway never takes budget.
    #[test]
    fn low_trust_entries_are_never_injected() {
        let workspace = TempWorkspace::new("hint-low-trust");
        write_entry(
            &workspace,
            "weak",
            "Interpreter",
            LOW_TRUST_CONFIDENCE,
            3,
            "Interpreter note that was contradicted.",
        );
        assert!(build_memory_hint(&workspace.dir, "interpreter note", true).is_none());
    }

    /// The maintenance resume note is an internal bookmark, not a fact.
    #[test]
    fn the_maintenance_note_is_never_injected() {
        let workspace = TempWorkspace::new("hint-maintenance");
        write_entry(
            &workspace,
            MAINTENANCE_PROGRESS_KEY,
            "Maintenance",
            5,
            5,
            "Interpreter maintenance pass in progress.",
        );
        assert!(build_memory_hint(&workspace.dir, "interpreter maintenance", true).is_none());
    }

    /// `user` / `repo` notes are eligible; they rank below a confirmed fact.
    #[test]
    fn user_and_repo_notes_are_eligible_with_a_neutral_confidence() {
        let workspace = TempWorkspace::new("hint-notes");
        write_entry(
            &workspace,
            "runtime",
            "Default interpreter",
            4,
            3,
            "Use `python`, not `python3`.",
        );
        let repo = crate::workspace::memory_root(&workspace.dir).join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(
            repo.join("interpreter.md"),
            "# repo interpreter note\n\nPrefer the workspace python.\n\ntags: runtime\n",
        )
        .unwrap();

        let hint = build_memory_hint(&workspace.dir, "which python interpreter", true).unwrap();
        let runtime = hint.text.find("Default interpreter").expect(&hint.text);
        let note = hint.text.find("repo interpreter note").expect(&hint.text);
        assert!(runtime < note, "{}", hint.text);
        assert_eq!(hint.keys, vec!["runtime", "repo interpreter note"]);
    }

    /// Write one `user` / `repo` note and return its path.
    fn write_note(workspace: &TempWorkspace, scope: &str, key: &str, body: &str) -> PathBuf {
        let dir = crate::workspace::memory_root(&workspace.dir).join(scope);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{key}.md"));
        fs::write(&path, format!("# {key}\n\n{body}\n")).unwrap();
        path
    }

    /// Backdate a note so the ordering test does not race the file clock.
    fn set_mtime(path: &Path, seconds_ago: u64) {
        let stamp = std::time::SystemTime::now() - std::time::Duration::from_secs(seconds_ago);
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
    }

    /// A `user` / `repo` search lists the newest note first and shows its time,
    /// the hit tier and the body summary.
    #[test]
    fn note_search_lists_the_newest_note_first() {
        let workspace = TempWorkspace::new("note-search-order");
        let old = write_note(
            &workspace,
            "repo",
            "python-old",
            "Prefer the workspace python for scripts.",
        );
        let new = write_note(
            &workspace,
            "repo",
            "python-new",
            "The python interpreter is pinned to 3.13.",
        );
        // The file clock is the only ordering signal a free-text note has.
        set_mtime(&old, 7_200);
        set_mtime(&new, 60);

        let listing = render_note_matches(&workspace.dir, "repo", "python interpreter").unwrap();
        assert!(
            listing.starts_with("2 repo matches for 'python interpreter', newest first:"),
            "{listing}"
        );
        let newest = listing.find("python-new").expect(&listing);
        let oldest = listing.find("python-old").expect(&listing);
        assert!(newest < oldest, "{listing}");
        assert!(listing.contains(", repo note, "), "{listing}");
        assert!(listing.contains("pinned to 3.13"), "{listing}");

        // One hit still renders; a query with no usable keyword, or one that
        // matches nothing, defers to the literal sweep instead of inventing a
        // match.
        let single = render_note_matches(&workspace.dir, "repo", "pinned").unwrap();
        assert!(single.starts_with("1 repo match"), "{single}");
        assert!(render_note_matches(&workspace.dir, "repo", "??").is_none());
        assert!(render_note_matches(&workspace.dir, "repo", "mermaid rendering").is_none());
    }

    /// Without the self-evolution mode only file notes are considered.
    #[test]
    fn without_the_evolution_mode_only_file_notes_are_used() {
        let workspace = TempWorkspace::new("hint-mode-off");
        write_entry(
            &workspace,
            "runtime",
            "Interpreter",
            5,
            5,
            "Use `python`, not `python3`.",
        );
        assert!(build_memory_hint(&workspace.dir, "which python interpreter", false).is_none());

        let repo = crate::workspace::memory_root(&workspace.dir).join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(
            repo.join("interpreter.md"),
            "# interpreter\n\nPrefer python3.\n",
        )
        .unwrap();
        let hint = build_memory_hint(&workspace.dir, "which python interpreter", false).unwrap();
        assert_eq!(hint.keys, vec!["interpreter"]);
    }

    /// Two builds of the same memory set render byte-identical text.
    #[test]
    fn the_render_is_deterministic() {
        let workspace = TempWorkspace::new("hint-determinism");
        for (key, confidence) in [("alpha", 3), ("beta", 4), ("gamma", 5)] {
            write_entry(
                &workspace,
                key,
                key,
                confidence,
                3,
                // Distinct bodies: `load_evolution_entries` folds identical
                // facts together, which would leave a single candidate.
                &format!("The {key} interpreter note for this workspace."),
            );
        }
        let first = build_memory_hint(&workspace.dir, "interpreter note", true).unwrap();
        let second = build_memory_hint(&workspace.dir, "interpreter note", true).unwrap();
        assert_eq!(first.text, second.text);
        assert_eq!(first.keys, second.keys);
    }

    /// One body keyword is not evidence; two are. (English words are used here
    /// because jieba's CJK segmentation is dictionary-driven, not a fixed
    /// bigram — the assertion is about the strength rule, not the cutter.)
    #[test]
    fn a_body_only_match_needs_two_keywords() {
        let workspace = TempWorkspace::new("hint-body");
        write_entry(
            &workspace,
            "noise",
            "Noise",
            3,
            3,
            "A remark about the interpreter only.",
        );
        assert!(build_memory_hint(&workspace.dir, "python interpreter", true).is_none());

        write_entry(
            &workspace,
            "signal",
            "Signal",
            3,
            3,
            "The python interpreter is explained.",
        );
        let hint = build_memory_hint(&workspace.dir, "python interpreter", true).unwrap();
        assert_eq!(hint.keys, vec!["signal"]);
    }

    /// Two entries sharing a name render one line — the block shows titles, so a
    /// repeat would be a wasted line.
    #[test]
    fn a_repeated_title_is_rendered_once() {
        let workspace = TempWorkspace::new("hint-same-title");
        write_entry(
            &workspace,
            "interpreter",
            "Interpreter",
            4,
            3,
            "Use `python`, not `python3`.",
        );
        let repo = crate::workspace::memory_root(&workspace.dir).join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(
            repo.join("interpreter.md"),
            "# Interpreter\n\nPrefer python3.\n",
        )
        .unwrap();

        let hint = build_memory_hint(&workspace.dir, "which python interpreter", true).unwrap();
        assert_eq!(hint.text.matches("Interpreter").count(), 1, "{}", hint.text);
        // The better-evidenced (`c4`) entry is the one that survives.
        assert_eq!(hint.keys, vec!["interpreter"]);
    }

    /// `search` matches tokens, not the whole query as one substring.
    #[test]
    fn search_matches_tokens_not_the_whole_query() {
        let workspace = TempWorkspace::new("search-tokens");
        write_entry(
            &workspace,
            "python-default",
            "Default interpreter",
            4,
            3,
            "Use `python`, not `python3`.",
        );

        // The old matcher needed "python解释器" verbatim and found nothing.
        let matches =
            rank_keyword_matches(ranked_evolution_entries(&workspace.dir), "python 解释器");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].1.entry.meta.key, "python-default");
        assert_eq!(matches[0].0.tier, HINT_TITLE_WEIGHT);
        assert_eq!(matches[0].0.hits, 1);
    }

    /// CJK tokens are dictionary words (`用户输入` → `用户` + `输入`), not the
    /// old overlapping bigrams (`户输`).
    #[test]
    fn cjk_segmentation_yields_words_not_bigrams() {
        let keywords = hint_keywords("用户输入的时候");
        assert!(keywords.contains("用户"), "{keywords:?}");
        assert!(keywords.contains("输入"), "{keywords:?}");
        assert!(!keywords.contains("户输"), "{keywords:?}");
    }

    /// English inflections fold onto one stem, so `building` finds `build`.
    #[test]
    fn search_stems_english_inflections() {
        let workspace = TempWorkspace::new("search-stem");
        write_entry(
            &workspace,
            "tauri-build",
            "Tauri build",
            4,
            3,
            "A git tag is required before the tauri build.",
        );

        let matches = rank_keyword_matches(
            ranked_evolution_entries(&workspace.dir),
            "building the tauri app",
        );
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].1.entry.meta.key, "tauri-build");
        // `building` stemmed to `build`, so the title token matched.
        assert_eq!(matches[0].0.tier, HINT_TITLE_WEIGHT);
    }

    /// Recency first: the newest entry leads even when its match is weaker, and
    /// entries written within the same second fall back to relevance (a name hit
    /// carrying both query words in order, then coverage, then tier).
    #[test]
    fn search_orders_by_recency_then_relevance() {
        let workspace = TempWorkspace::new("search-order");
        // One instant for the whole block: the clock alone must not decide.
        let same = "2026-06-01T09:00:00+00:00";
        write_entry_at(
            &workspace,
            "name-hit",
            "Python interpreter",
            3,
            same,
            "No prose match here.",
        );
        workspace.write(
            "tag-hit",
            "---\nformat_version: 2\nkey: tag-hit\ntitle: Shell notes\nimportance: 3\nconfidence: 3\ntags: [python]\ncreated_at: 2026-06-01T09:00:00+00:00\nupdated_at: 2026-06-01T09:00:00+00:00\n---\n\nUnrelated prose.\n",
        );
        write_entry_at(
            &workspace,
            "body-two",
            "Misc one",
            3,
            same,
            "The python interpreter lives in the toolchain.",
        );
        write_entry_at(
            &workspace,
            "body-one",
            "Misc two",
            3,
            same,
            "Only python appears.",
        );

        let matches = rank_keyword_matches(
            ranked_evolution_entries(&workspace.dir),
            "python interpreter",
        );
        let order: Vec<&str> = matches
            .iter()
            .map(|(_, scored)| scored.entry.meta.key.as_str())
            .collect();
        // The same instant → relevance decides: phrase, coverage, tier.
        assert_eq!(order, vec!["name-hit", "body-two", "tag-hit", "body-one"]);
        // Both words, in order, in the title → the phrase flag is on.
        assert!(matches[0].0.phrase);

        let text = render_search_matches(&matches);
        assert_eq!(text.lines().count(), 4, "{text}");
        assert!(text.starts_with("- name-hit (2026-06-01 09:00,"), "{text}");
        assert!(text.contains(", title, phrase, 2 hits):"), "{text}");
        assert!(text.contains(", tags, 1 hit):"), "{text}");
        assert!(text.contains(", body, 2 hits):"), "{text}");
        // A single body word is a pointer to verify, not one of the results.
        assert!(text.contains("- weak (body word only"), "{text}");
        assert!(text.contains("body-one"), "{text}");

        // A newer entry with a single body keyword jumps ahead of all of them.
        write_entry_at(
            &workspace,
            "fresh",
            "Fresh note",
            3,
            "2026-06-02T09:00:00+00:00",
            "A fresh note about python only.",
        );
        let matches = rank_keyword_matches(
            ranked_evolution_entries(&workspace.dir),
            "python interpreter",
        );
        let order: Vec<&str> = matches
            .iter()
            .map(|(_, scored)| scored.entry.meta.key.as_str())
            .collect();
        assert_eq!(
            order,
            vec!["fresh", "name-hit", "body-two", "tag-hit", "body-one"]
        );
        let text = render_search_matches(&matches);
        // `fresh` leads the *match* order (it is the newest), but one body word
        // is still weak evidence, so it lands in the folded line.
        assert!(text.starts_with("- name-hit "), "{text}");
        assert!(text.contains("fresh"), "{text}");
    }

    /// A body-only single-keyword hit is still found, but it is not evidence
    /// enough to count as usage (`uses` feeds the ranking).
    #[test]
    fn a_weak_hit_is_returned_but_does_not_count_as_usage() {
        let workspace = TempWorkspace::new("search-weak");
        write_entry(
            &workspace,
            "prose-only",
            "Misc",
            3,
            3,
            "Only python appears.",
        );

        let matches = rank_keyword_matches(
            ranked_evolution_entries(&workspace.dir),
            "python interpreter",
        );
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].0.tier, HINT_CONTENT_WEIGHT);
        assert!(!matches[0].0.is_credible());
    }

    // ─── Recall baseline and the tokenizer / scorer units it rests on ────────

    /// Recall baseline: a corpus shaped like the real store (English slug keys,
    /// mixed-language titles) with every fact asked twice — once in English and
    /// once in Chinese.
    ///
    /// It pins what the matcher can do today and prints both rates, so the next
    /// stage has a number to move instead of an opinion. The Chinese rate is the
    /// one to watch: keys and `repo` note headings are English, so a Chinese
    /// question reaches the body tier at best, and misses outright when the
    /// entry carries no Chinese at all (the last case).
    #[test]
    fn memory_recall_baseline_fixture() {
        let workspace = TempWorkspace::new("recall-baseline");
        write_entry(
            &workspace,
            "python-default",
            "Default interpreter",
            4,
            3,
            "Use `python`, not `python3`.",
        );
        write_entry(
            &workspace,
            "build-tag-first",
            "Tauri build needs a tag",
            5,
            3,
            "`tauri build` needs a git tag first.",
        );
        write_entry(
            &workspace,
            "memory-recall-matching",
            "记忆召回按关键词打分",
            4,
            3,
            "hint 用 tier 打分：key 与 title 3 分，tags 2 分，正文 1 分。",
        );
        write_entry(
            &workspace,
            "stop-clears-todo-plan",
            "Stopping a turn clears the todo plan",
            3,
            3,
            "The todo plan is archived when the user stops the turn.",
        );
        write_entry(
            &workspace,
            "db-lock-copy",
            "Copy the sqlite file while the app runs",
            3,
            3,
            "数据库被锁时先复制 .data/chat.db 再读。",
        );

        let groups = [
            [
                ("which python interpreter should I use", "python-default"),
                ("tauri build needs a tag", "build-tag-first"),
                (
                    "how does memory recall score a match",
                    "memory-recall-matching",
                ),
                (
                    "stopping a turn clears the todo plan",
                    "stop-clears-todo-plan",
                ),
            ],
            [
                ("python 解释器用哪个", "python-default"),
                ("记忆召回怎么打分", "memory-recall-matching"),
                ("数据库被锁时怎么复制", "db-lock-copy"),
                ("停止之后计划会不会清空", "stop-clears-todo-plan"),
            ],
        ];

        let mut report = String::new();
        let mut tally = [0usize; 2];
        for (index, cases) in groups.iter().enumerate() {
            for (query, expected) in cases {
                let hint = build_memory_hint(&workspace.dir, query, true);
                let keys = hint.map(|hint| hint.keys).unwrap_or_default();
                let hit = keys.iter().any(|key| key == expected);
                tally[index] += usize::from(hit);
                report.push_str(&format!(
                    "\n  [{}] {query} -> {expected}",
                    if hit { "hit" } else { "miss" }
                ));
            }
        }
        println!(
            "recall baseline — english {}/{} chinese {}/{}:{report}",
            tally[0],
            groups[0].len(),
            tally[1],
            groups[1].len()
        );
        assert_eq!(
            tally[0],
            groups[0].len(),
            "an English query must reach a slug key{report}"
        );
        // The bilingual bridge (`TERM_GROUPS`) closed the gap this fixture was
        // built around: the last Chinese case asks about an entry that carries
        // no Chinese at all, and it is reached through `停止`/`计划`/`清空`.
        assert_eq!(
            tally[1],
            groups[1].len(),
            "Chinese recall regressed{report}"
        );
    }

    /// Two-letter technical words survive the tokenizer, and an entry and a
    /// query cannot disagree about them because both come through here. They
    /// may bring their aliases along (`db` also yields `database`/`数据库`).
    #[test]
    fn two_letter_technical_tokens_are_indexed() {
        for word in ["db", "ui", "ci", "os", "ai"] {
            let tokens = tokenize(word);
            assert!(tokens.contains(&word.to_string()), "{word} in {tokens:?}");
        }
        let tokens = tokenize("chat.db 被锁了，ui 间距，ci 流程");
        for word in ["db", "ui", "ci"] {
            assert!(tokens.contains(&word.to_string()), "{word} in {tokens:?}");
        }
        // The three-character floor still keeps one-letter ASCII junk out.
        assert!(tokenize("x y").is_empty());
    }

    /// A term in two groups silently welds their vocabularies together, because
    /// the index merges the members. Catch it here rather than as a strange
    /// match later.
    #[test]
    fn every_term_belongs_to_one_group() {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for (index, group) in TERM_GROUPS.iter().enumerate() {
            for &term in *group {
                if let Some(first) = seen.insert(term, index) {
                    panic!("`{term}` is in group {first} and group {index}");
                }
            }
        }
    }

    /// The point of the bridge: a Chinese question reaches an entry that carries
    /// no Chinese at all, because the key is an English slug.
    #[test]
    fn a_chinese_question_reaches_an_english_keyed_entry() {
        let workspace = TempWorkspace::new("alias-zh-to-en");
        write_entry(
            &workspace,
            "memory-recall-matching",
            "How recall ranks a hit",
            4,
            3,
            "The hint scores by tier and coverage.",
        );

        let hint = build_memory_hint(&workspace.dir, "记忆召回怎么匹配", true).unwrap();
        assert_eq!(hint.keys, vec!["memory-recall-matching"], "{}", hint.text);
    }

    /// ...and the other way round: an English question reaches an entry whose
    /// title is Chinese.
    #[test]
    fn an_english_question_reaches_a_chinese_title() {
        let workspace = TempWorkspace::new("alias-en-to-zh");
        write_entry(
            &workspace,
            "alias-reverse",
            "记忆召回按关键词打分",
            4,
            3,
            "正文不涉及这些词。",
        );

        let hint = build_memory_hint(&workspace.dir, "memory recall scoring", true).unwrap();
        assert_eq!(hint.keys, vec!["alias-reverse"], "{}", hint.text);
    }

    /// A word every entry carries discriminates nothing, so it scores zero — it
    /// must not come back negative, which would punish exactly the entries that
    /// mention it in all four fields. `df` used to be counted per field, so it
    /// could exceed `n` and flip the idf's sign.
    #[test]
    fn a_word_every_entry_carries_is_neutral_not_a_penalty() {
        let workspace = TempWorkspace::new("idf-sign");
        for index in 0..3 {
            write_entry(
                &workspace,
                &format!("fact-{index}"),
                "runtime",
                3,
                3,
                &format!("runtime runtime runtime note {index}"),
            );
        }
        let ranked = ranked_evolution_entries(&workspace.dir);
        let corpus = corpus_stats(&ranked);
        // The tokenizer stems English, so the lookup key is the stemmed form —
        // read it from the tokenizer instead of guessing it.
        let word = tokenize("runtime").pop().expect("one token");
        assert_eq!(
            corpus.df.get(&word),
            Some(&3),
            "df counts documents, not field occurrences"
        );

        let keywords: HashSet<String> = [word.clone()].into_iter().collect();
        let query_ordered = [word];
        for scored in &ranked {
            let (score, _) = relevance(scored, &keywords, &query_ordered, &corpus);
            assert_eq!(score, 0.0, "a universal word is neutral, not a penalty");
        }
    }

    /// The cached token bags are exactly what the tokenizers produce, so reusing
    /// them in `relevance` cannot change what "the same word" means.
    #[test]
    fn entry_views_cache_agrees_with_the_tokenizers() {
        let workspace = TempWorkspace::new("views-cache");
        write_entry(
            &workspace,
            "crlf-rewrite",
            "源码改写要保留 CRLF",
            3,
            3,
            "用 node 脚本改写时文件是 CRLF，多行锚点会返回 0 次匹配。",
        );
        let entries = load_evolution_entries(&workspace.dir);
        let views = EntryViews::of(&entries[0]);
        let texts = entry_field_texts(&entries[0]);
        for index in 0..4 {
            assert_eq!(
                views.fields[index],
                tokenize(&texts[index]),
                "fields[{index}]"
            );
            assert_eq!(
                views.multi[index],
                tokenize_multi(&texts[index]),
                "multi[{index}]"
            );
        }
    }

    /// A note is parsed and tokenized once, then reused while `(mtime, len)`
    /// holds: the hint runs on every user message and used to re-read and
    /// re-tokenize every note each time.
    #[test]
    fn note_views_are_reused_until_the_file_changes() {
        let workspace = TempWorkspace::new("note-cache");
        let path = write_note(&workspace, "repo", "python-default", "python interpreter");
        let first = cached_scope_note(&path).expect("the note parses");
        let second = cached_scope_note(&path).expect("the note still parses");
        assert!(
            Arc::ptr_eq(&first.views, &second.views),
            "a warm read must reuse the parsed views"
        );

        // A rewrite changes the length, so stale text cannot be served.
        write_note(
            &workspace,
            "repo",
            "python-default",
            "python interpreter, now longer",
        );
        let third = cached_scope_note(&path).expect("the rewritten note parses");
        assert!(
            !Arc::ptr_eq(&first.views, &third.views),
            "a changed note must be parsed again"
        );
    }

    /// A follow-up has no keywords of its own, so the topic it is still about
    /// comes from the previous message — otherwise the hint vanishes on exactly
    /// the turn that continues the same work.
    #[test]
    fn a_follow_up_inherits_the_previous_question() {
        let workspace = TempWorkspace::new("hint-follow-up");
        write_entry(
            &workspace,
            "python-default",
            "Default interpreter",
            4,
            3,
            "Use `python`.",
        );
        assert!(
            build_memory_hint(&workspace.dir, "继续", true).is_none(),
            "a bare follow-up matches nothing on its own"
        );

        let query = hint_query("继续", Some("python 解释器用哪个"));
        assert_eq!(query, "python 解释器用哪个 继续");
        let hint =
            build_memory_hint(&workspace.dir, &query, true).expect("the inherited topic matches");
        assert_eq!(hint.keys, vec!["python-default"]);
    }

    /// A real question keeps its own topic instead of dragging the previous one
    /// in — only a message that cannot stand on its own inherits.
    #[test]
    fn a_substantive_question_does_not_inherit_the_previous_one() {
        assert_eq!(
            hint_query("tauri build 要 tag 吗", Some("python 解释器用哪个")),
            "tauri build 要 tag 吗"
        );
        assert_eq!(hint_query("继续", None), "继续");
    }

    /// Past the keyword cap the *rarest* words keep the slots, not the longest:
    /// a long identifier no memory contains is worth nothing, while a short word
    /// a single memory carries is the signal.
    #[test]
    fn a_long_message_keeps_the_discriminating_word() {
        let views = Arc::new(EntryViews::from_texts([
            "rare-topic".to_string(),
            "Rare".to_string(),
            String::new(),
            "signature".to_string(),
        ]));
        let candidate = HintCandidate {
            key: "rare-topic".to_string(),
            title: "Rare".to_string(),
            confidence: 3,
            importance: 3,
            score: 0,
            views,
        };
        let mut tokens: HashSet<String> = (0..40)
            .map(|index| format!("candidateidentifier{index}"))
            .collect();
        // The keyword set holds tokens, i.e. the stemmed form of the word.
        let word = tokenize("signature").pop().expect("one token");
        tokens.insert(word.clone());

        let picked = pick_hint_keywords(tokens, &[candidate]);
        assert_eq!(
            picked.len(),
            1,
            "only the word a memory carries survives: {picked:?}"
        );
        assert!(picked.contains(&word));
    }
}
