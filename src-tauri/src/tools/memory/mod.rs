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
// (noise / duplicates), `gate` (admission gate), `trace` (per-turn structured
// trace), `handler` (the tool call), `panel` (read-only commands).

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
mod gate;
mod handler;
mod hint;
mod load;
mod panel;
mod review;
mod session;
mod sweep;
mod trace;
mod write;

// The crate keeps one namespace: `tools::memory::X` resolves as before the split.
// A glob re-export carries the item's own visibility (`pub` stays `pub`).
pub use consolidate::*;
#[allow(unused_imports)]
pub use entry::*;
// gate.rs's only `pub` item is the test-only wrapper; production reaches
// `check_evolution_candidate_excluding` at module visibility.
#[cfg(test)]
pub use gate::*;
#[cfg(not(test))]
pub(in crate::tools::memory) use gate::*;
pub(super) use handler::handle_memory_tool;
pub(in crate::tools::memory) use handler::*;
pub use hint::*;
pub use load::*;
pub use panel::*;
pub use review::*;
pub use session::*;
pub use sweep::*;
pub use trace::*;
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

        // A recorded plan without explicit user consent is refused for a
        // normal session (no `.unwrap_or(true)` bypass).
        record_consolidation_plan(session, &[cluster.clone()]);
        let err = check_apply_keys(session, &workspace.dir, &["a".to_string()]).unwrap_err();
        assert!(err.contains("did not explicitly ask"), "{err}");

        // Explicit user intent unlocks `apply` for that plan's keys.
        note_last_user_message("consolidate-guard-session", "帮我整理记忆");
        record_consolidation_plan(session, &[cluster.clone()]);
        assert!(check_apply_keys(session, &workspace.dir, &["a".to_string()]).is_ok());

        // A key outside the plan is refused and named.
        let err = check_apply_keys(
            session,
            &workspace.dir,
            &["a".to_string(), "zzz".to_string()],
        )
        .unwrap_err();
        assert!(err.contains("zzz"), "{err}");

        // The silent maintenance pass is explicitly exempt from user intent.
        let maint = Some(crate::evolution_maintenance::MISSION_ID);
        record_consolidation_plan(maint, &[cluster]);
        assert!(check_apply_keys(maint, &workspace.dir, &["a".to_string()]).is_ok());

        if let Ok(mut slots) = consolidation_slots().lock() {
            slots.remove(&consolidation_slot_key(session));
            slots.remove(&consolidation_slot_key(maint));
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

    /// The session scope is persisted per workspace: an entry survives a
    /// reload, a corrupt file is skipped, and an empty map removes the file.
    #[test]
    fn session_memory_persists_and_reloads() {
        let workspace = TempWorkspace::new("session-persist");
        let mut entries: HashMap<String, serde_json::Value> = HashMap::new();
        entries.insert(
            "note-a".to_string(),
            serde_json::json!({
                "key": "note-a",
                "content": "hello",
                "tags": [],
                "scope": "session",
            }),
        );
        persist_session_memory(&workspace.dir, "sess-1", &entries);
        let loaded = load_session_memories(&workspace.dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded["sess-1"]["note-a"]["content"], "hello");

        // A file that does not parse is skipped, not fatal.
        fs::write(
            session_memory_dir(&workspace.dir).join("broken.json"),
            "{not json",
        )
        .unwrap();
        assert_eq!(load_session_memories(&workspace.dir).len(), 1);

        // An empty map deletes the file — "no notes" is a missing file.
        persist_session_memory(&workspace.dir, "sess-1", &HashMap::new());
        assert!(!session_memory_file(&workspace.dir, "sess-1").exists());
        assert!(load_session_memories(&workspace.dir).is_empty());
    }

    /// `memory list` for the session scope renders what each entry holds:
    /// archives first with their coverage, tags and a one-line preview — not
    /// the bare key list that told the model nothing about what
    /// `session-archive-57` contained.
    #[test]
    fn session_list_renders_archives_with_coverage_tags_and_preview() {
        let mut entries: HashMap<String, serde_json::Value> = HashMap::new();
        entries.insert(
            "note-b".to_string(),
            serde_json::json!({
                "key": "note-b",
                "content": "first note",
                "tags": ["todo"],
                "scope": "session",
            }),
        );
        entries.insert(
            "session-archive-120".to_string(),
            serde_json::json!({
                "key": "session-archive-120",
                "content": "1. Completed Work:\nshipped the per-round budget",
                "tags": ["compression", "session-archive"],
                "scope": "session",
            }),
        );
        entries.insert(
            "session-archive-57".to_string(),
            serde_json::json!({
                "key": "session-archive-57",
                "content": format!("1. Completed Work: {}", "x".repeat(300)),
                "tags": ["compression", "session-archive"],
                "scope": "session",
            }),
        );
        let out = handler::render_session_list(&entries);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 4, "{out}");
        assert!(lines[0].starts_with("scope: session — 3 entries"), "{out}");
        // Archives first, ordered by coverage (numeric, not lexical).
        assert!(
            lines[1].starts_with("- session-archive-57 — covers 57 message(s)"),
            "{out}"
        );
        assert!(lines[1].contains("[compression, session-archive]"), "{out}");
        assert!(lines[1].contains("1. Completed Work:"), "{out}");
        assert!(lines[1].ends_with('…'), "{out}");
        assert!(
            lines[1].chars().count() < 240,
            "the preview is one bounded line: {out}"
        );
        assert!(
            lines[2].starts_with("- session-archive-120 — covers 120 message(s)"),
            "{out}"
        );
        assert!(lines[2].contains("shipped the per-round budget"), "{out}");
        assert_eq!(lines[3], "- note-b [todo]: first note");
        assert_eq!(
            handler::render_session_list(&HashMap::new()),
            "(no session memories)"
        );
    }

    /// The review queue dedupes by turn, skips a corrupt line, caps the file
    /// and is removed by `clear_review_queue`.
    #[test]
    fn review_queue_enqueues_dedupes_caps_and_clears() {
        let workspace = TempWorkspace::new("review-queue");
        let item = |turn: &str, reason: &str| ReviewItem {
            session_id: "sess".to_string(),
            turn_id: turn.to_string(),
            queued_at: "2026-12-25T00:00:00Z".to_string(),
            reason: reason.to_string(),
            failed_steps: 1,
            injected: vec!["k".to_string()],
            user_text: "do it".to_string(),
        };
        enqueue_review(&workspace.dir, &item("t1", "failed"));
        enqueue_review(&workspace.dir, &item("t1", "failed"));
        enqueue_review(&workspace.dir, &item("t2", "goal_done"));
        let pending = pending_reviews(&workspace.dir);
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[1].reason, "goal_done");
        assert_eq!(pending_review_count(&workspace.dir), 2);

        // A corrupt line is skipped rather than poisoning the queue.
        let path = review_queue_path(&workspace.dir);
        let mut raw = fs::read_to_string(&path).unwrap();
        raw.push_str("{not json\n");
        fs::write(&path, raw).unwrap();
        assert_eq!(pending_review_count(&workspace.dir), 2);

        for index in 0..REVIEW_QUEUE_MAX_ITEMS + 5 {
            enqueue_review(&workspace.dir, &item(&format!("bulk-{index}"), "failed"));
        }
        assert_eq!(pending_review_count(&workspace.dir), REVIEW_QUEUE_MAX_ITEMS);

        clear_review_queue(&workspace.dir);
        assert_eq!(pending_review_count(&workspace.dir), 0);
        assert!(!path.exists());
    }

    /// `record_trace_usage` accumulates trace hits (and failed hits) into the
    /// entry front matter, so the signal outlives the trace window.
    #[test]
    fn trace_usage_is_written_back_to_the_entry() {
        let workspace = TempWorkspace::new("trace-usage");
        workspace.write(
            "used-key",
            "---\nformat_version: 2\nkey: used-key\ntitle: Used\ntags: []\n---\n\nbody\n",
        );
        assert_eq!(
            record_trace_usage(&workspace.dir, &["used-key".to_string()], true),
            1
        );
        let entry = load_evolution_entries(&workspace.dir)
            .into_iter()
            .find(|entry| entry.meta.key == "used-key")
            .unwrap();
        assert_eq!(entry.meta.trace_hits, 1);
        assert_eq!(entry.meta.trace_failed_hits, 1);

        record_trace_usage(&workspace.dir, &["used-key".to_string()], false);
        let entry = load_evolution_entries(&workspace.dir)
            .into_iter()
            .find(|entry| entry.meta.key == "used-key")
            .unwrap();
        assert_eq!(entry.meta.trace_hits, 2);
        assert_eq!(entry.meta.trace_failed_hits, 1);

        // An unknown key touches nothing.
        assert_eq!(
            record_trace_usage(&workspace.dir, &["missing".to_string()], true),
            0
        );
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

    /// A `user` / `repo` search lists the most relevant note first — evidence,
    /// then the file clock — and shows its time, the hit tier and the summary.
    #[test]
    fn note_search_orders_by_relevance_then_recency() {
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
        // Fresh, but only one body word of the query.
        let fresh_weak = write_note(
            &workspace,
            "repo",
            "scratch-thought",
            "A note written a minute ago that merely mentions python.",
        );
        // The file clock is the only ordering signal a free-text note has;
        // set it so recency alone would give the opposite order.
        set_mtime(&old, 7_200);
        set_mtime(&new, 60);
        set_mtime(&fresh_weak, 1);

        let listing = render_note_matches(&workspace.dir, "repo", "python interpreter").unwrap();
        assert!(
            listing.starts_with("3 repo matches for 'python interpreter', most relevant first:"),
            "{listing}"
        );
        // Two keywords beat one, and the fresh single word is weak evidence:
        // it goes to the folded pointer line instead of ahead of the older
        // notes.
        let newest = listing.find("python-new").expect(&listing);
        let oldest = listing.find("python-old").expect(&listing);
        assert!(newest < oldest, "{listing}");
        assert!(!listing.lines().any(|line| line.starts_with("- scratch-thought (")), "{listing}");
        assert!(listing.contains("scratch-thought"), "{listing}");
        assert!(listing.contains(", repo note, "), "{listing}");
        assert!(listing.contains("pinned to 3.13"), "{listing}");

        // With equal evidence the clock decides. A fresh workspace, so the
        // notes above do not count towards the listing, and both stamps are
        // set explicitly: the key is the same in both, the tier and the
        // coverage are the same, so only the file clock can order them.
        let tied = TempWorkspace::new("note-search-tie");
        let eq_old = write_note(&tied, "repo", "python-eq-a", "The python interpreter is 3.12.");
        let eq_new = write_note(&tied, "repo", "python-eq-b", "The python interpreter is 3.13.");
        set_mtime(&eq_old, 7_200);
        set_mtime(&eq_new, 60);
        let listing = render_note_matches(&tied.dir, "repo", "python interpreter").unwrap();
        let a = listing.find("python-eq-b").expect(&listing);
        let b = listing.find("python-eq-a").expect(&listing);
        assert!(a < b, "{listing}");

        // One hit still renders; a query with no usable keyword, or one that
        // matches nothing, defers to the literal sweep instead of inventing a
        // match.
        let single = render_note_matches(&workspace.dir, "repo", "pinned").unwrap();
        assert!(single.starts_with("1 repo match"), "{single}");
        assert!(single.contains("most relevant first"), "{single}");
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

    /// Relevance first: a name hit carrying both query words in order, then
    /// coverage, then tier. A newer entry with a single body keyword does not
    /// jump ahead of any of them — it is weak evidence however fresh.
    #[test]
    fn search_orders_by_relevance_then_recency() {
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

        // A newer entry with a single body keyword: weak evidence, so it goes
        // to the end of the match order, fresh as it is.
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
        // The credible order is unchanged. `body-one` and `fresh` each carry a
        // single body word, so both are weak and sit behind every credible
        // hit; how they order among themselves is experience-then-clock,
        // covered elsewhere.
        let credible: Vec<&str> = matches
            .iter()
            .filter(|(hit, _)| hit.is_credible())
            .map(|(_, scored)| scored.entry.meta.key.as_str())
            .collect();
        assert_eq!(credible, vec!["name-hit", "body-two", "tag-hit"]);
        let weak: Vec<&str> = matches
            .iter()
            .filter(|(hit, _)| !hit.is_credible())
            .map(|(_, scored)| scored.entry.meta.key.as_str())
            .collect();
        assert_eq!(weak.len(), 2);
        assert!(weak.contains(&"fresh") && weak.contains(&"body-one"));
        let text = render_search_matches(&matches);
        // One body word is still weak evidence, so both land in the folded line.
        assert!(text.starts_with("- name-hit "), "{text}");
        assert!(text.contains("fresh"), "{text}");
    }

    /// Two entries that match a query equally well are ordered by experience,
    /// not by the clock: the one confirmed and used more keeps its place
    /// against a note written a day later. Only equal experience falls back to
    /// recency.
    #[test]
    fn search_breaks_relevance_ties_by_experience_before_recency() {
        let workspace = TempWorkspace::new("search-experience");
        // Same tier, same coverage, same importance and confidence; the older
        // one has been confirmed and used.
        workspace.write(
            "seasoned",
            "---\nformat_version: 2\nkey: seasoned\ntitle: Python interpreter\nimportance: 3\n\
             confidence: 3\nevidence: 5\nuses: 7\ncreated_at: 2026-05-01T09:00:00+00:00\n\
             updated_at: 2026-05-01T09:00:00+00:00\n---\n\nSeasoned prose, no query word.\n",
        );
        workspace.write(
            "novice",
            "---\nformat_version: 2\nkey: novice\ntitle: Python interpreter\nimportance: 3\n\
             confidence: 3\nevidence: 1\nuses: 0\ncreated_at: 2026-06-01T09:00:00+00:00\n\
             updated_at: 2026-06-01T09:00:00+00:00\n---\n\nNovice prose, no query word.\n",
        );
        // A third with the same experience as `novice` but written later: with
        // experience equal, the clock decides — and it must be the only thing
        // that does, or the seasoned entry would not have led above.
        write_entry_at(
            &workspace,
            "newcomer",
            "Python interpreter",
            3,
            "2026-06-02T09:00:00+00:00",
            "Newcomer prose, no query word.",
        );

        let matches = rank_keyword_matches(
            ranked_evolution_entries(&workspace.dir),
            "python interpreter",
        );
        let order: Vec<&str> = matches
            .iter()
            .map(|(_, scored)| scored.entry.meta.key.as_str())
            .collect();
        assert_eq!(order, vec!["seasoned", "newcomer", "novice"], "experience, then recency");
        // The bodies differ, so nothing was folded by the body-signature dedupe.
        assert_eq!(order.len(), 3);
    }

    /// A weak hit never leads, however recent and however well used: a stray
    /// body word is a pointer to verify, not an answer.
    #[test]
    fn search_puts_every_credible_hit_before_every_weak_one() {
        let workspace = TempWorkspace::new("search-credible-first");
        // Old, unused, but a name hit.
        write_entry_at(
            &workspace,
            "name-hit",
            "Python interpreter",
            3,
            "2026-01-01T09:00:00+00:00",
            "No prose match.",
        );
        // Fresh and heavily used, but a single body word.
        workspace.write(
            "popular-prose",
            "---\nformat_version: 2\nkey: popular-prose\ntitle: Unrelated\nimportance: 5\n\
             confidence: 5\nevidence: 20\nuses: 50\npinned: true\n\
             created_at: 2026-12-01T09:00:00+00:00\n\
             updated_at: 2026-12-01T09:00:00+00:00\n---\n\nOnly python appears.\n",
        );

        // Only the split between credible and weak is asserted here: the two
        // weak hits are ordered by experience and clock among themselves,
        // which the other two tests cover.
        let matches = rank_keyword_matches(
            ranked_evolution_entries(&workspace.dir),
            "python interpreter",
        );
        let first_weak = matches
            .iter()
            .position(|(hit, _)| !hit.is_credible())
            .expect("a weak hit");
        assert!(matches[..first_weak].iter().all(|(hit, _)| hit.is_credible()));
        assert!(matches[first_weak..].iter().all(|(hit, _)| !hit.is_credible()));
        assert!(matches[..first_weak].iter().any(|(_, scored)| scored.entry.meta.key == "name-hit"));
        assert!(matches[0].0.is_credible());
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

        let query = hint_query("继续", &history(["python 解释器用哪个"]));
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
            hint_query("tauri build 要 tag 吗", &history(["python 解释器用哪个"])),
            "tauri build 要 tag 吗"
        );
        assert_eq!(hint_query("继续", &[]), "继续");
    }

    /// `history` in message order: the strings as the transcript holds them.
    fn history<const N: usize>(texts: [&str; N]) -> Vec<String> {
        texts.iter().map(|text| text.to_string()).collect()
    }

    /// A run of short follow-ups used to lose the topic on its second link:
    /// "继续" inherited "好", which has no keywords either. The hint now looks
    /// back up to three messages, so the last substantive one is still found.
    #[test]
    fn a_run_of_short_follow_ups_reaches_the_last_substantive_message() {
        let workspace = TempWorkspace::new("hint-follow-up-run");
        write_entry(
            &workspace,
            "python-default",
            "Default interpreter",
            4,
            3,
            "Use `python`.",
        );
        let transcript = history(["python 解释器用哪个", "好", "继续"]);

        // One message back is the topic-less "继续"; three reach the question.
        let query = hint_query("再改一下", &transcript);
        assert_eq!(query, "python 解释器用哪个 好 继续 再改一下");
        let hint = build_memory_hint(&workspace.dir, &query, true)
            .expect("the topic three messages back is still inherited");
        assert_eq!(hint.keys, vec!["python-default"]);

        // The window is bounded: a topic older than three messages is a
        // finished one, and must not be dragged in.
        let stale = history(["python 解释器用哪个", "一", "二", "三"]);
        let query = hint_query("继续", &stale);
        assert_eq!(query, "一 二 三 继续");
        assert!(
            build_memory_hint(&workspace.dir, &query, true).is_none(),
            "a topic past the window is not inherited"
        );
    }

    /// Equally evidenced, an entry a person confirmed outranks one the
    /// maintenance turn recorded on its own: `source: auto` is a tie-breaker
    /// behind `confidence`, so a c4 auto entry no longer beats a c4 verified
    /// one merely by having a shorter title.
    #[test]
    fn a_confirmed_entry_outranks_an_auto_one_on_equal_evidence() {
        let workspace = TempWorkspace::new("hint-auto-demoted");
        // Same tier (title hit), same confidence, same importance; the auto
        // entry has the *shorter* title, which is the later tie-breaker it
        // used to win on.
        workspace.write(
            "runtime",
            "---\nformat_version: 2\nkey: runtime\ntitle: interpreter\nimportance: 3\n\
             confidence: 4\nevidence: 1\nsource: auto\n---\n\nUse python.\n",
        );
        write_entry(
            &workspace,
            "interpreter-note",
            "The verified interpreter note",
            4,
            3,
            "Use python, not python3.",
        );
        let hint = build_memory_hint(&workspace.dir, "interpreter", true).unwrap();
        assert_eq!(hint.keys, ["interpreter-note", "runtime"], "{}", hint.text);

        // Evidence still decides first: a *tag* hit on the verified entry
        // loses to a *title* hit on the auto one. `verified` only settles ties.
        workspace.write(
            "runtime",
            "---\nformat_version: 2\nkey: runtime\ntitle: interpreter\nimportance: 3\n\
             confidence: 4\nevidence: 1\nsource: auto\n---\n\nUse python.\n",
        );
        let _ = fs::remove_file(workspace.evolution().join("interpreter-note.md"));
        workspace.write(
            "python-note",
            "---\nformat_version: 2\nkey: python-note\ntitle: Python note\nimportance: 3\n\
             confidence: 4\nevidence: 1\nsource: verified\ntags: [interpreter]\n---\n\nUse python, not python3.\n",
        );
        let hint = build_memory_hint(&workspace.dir, "interpreter", true).unwrap();
        assert_eq!(hint.keys[0], "runtime", "{}", hint.text);
    }

    /// A note's `aliases:` line is what lets a Chinese message find an
    /// English-named note: it ranks with `tags` (a weaker hit than the key),
    /// it is stripped from the body the reader sees, and the hint and the
    /// on-demand `search` agree on the match.
    #[test]
    fn a_note_alias_matches_like_a_tag() {
        let workspace = TempWorkspace::new("note-alias");
        let repo = crate::workspace::memory_root(&workspace.dir).join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(
            repo.join("acrylic-vibrancy.md"),
            "# acrylic-vibrancy\n\nThe window frame uses Acrylic.\ntags: window\naliases: 毛玻璃, 云母\n",
        )
        .unwrap();

        // The hint finds the note from the Chinese term alone…
        let hint = build_memory_hint(&workspace.dir, "毛玻璃", true).unwrap();
        assert_eq!(hint.keys, ["acrylic-vibrancy"], "{}", hint.text);
        // …and so does `search`, with the same tier.
        let listing = render_note_matches(&workspace.dir, "repo", "毛玻璃").unwrap();
        assert!(listing.contains("acrylic-vibrancy"), "{listing}");
        assert!(listing.contains("tag"), "an alias ranks as a tag: {listing}");
        // The alias line is metadata: the body the reader gets ends at the
        // sentence, and the tags are still read as tags.
        let note = read_scope_note(&repo.join("acrylic-vibrancy.md")).unwrap();
        assert_eq!(note.body, "The window frame uses Acrylic.");
        assert_eq!(note.tags, ["window"]);
        assert_eq!(note.aliases, ["毛玻璃", "云母"]);

        // An alias is not a title: with the key itself matching, the same
        // word as an alias elsewhere ranks below it.
        fs::write(
            repo.join("mica-frame.md"),
            "# mica-frame\n\nAnother frame.\naliases: acrylic\n",
        )
        .unwrap();
        let hint = build_memory_hint(&workspace.dir, "acrylic", true).unwrap();
        assert_eq!(hint.keys[0], "acrylic-vibrancy", "{}", hint.text);
    }

    /// An entry whose *name* carries a `TERM_GROUPS` topic gets that topic as
    /// a tag on write — so a Chinese message finds an English-titled entry
    /// through the tag tier. The body never earns a tag, and an explicit tag
    /// is never duplicated.
    #[test]
    fn an_entry_inherits_the_tags_its_name_states() {
        let workspace = TempWorkspace::new("inferred-tags");
        // A name with no `TERM_GROUPS` topic infers nothing, and the explicit
        // tag is kept once — the inference adds, it never rewrites.
        upsert_evolution_entry(
            &workspace.dir,
            "python-default",
            "Use `python`, never `python3`; the file lives beside the error log.",
            "Default python interpreter",
            "fact",
            None,
            false,
            &["interpreter".to_string()],
            true,
        )
        .unwrap();
        // `recall` is a topic (`记忆` ↔ `recall`), stated by the name alone.
        upsert_evolution_entry(
            &workspace.dir,
            "recall-baseline",
            "The recall baseline fixture pins the matcher.",
            "Recall baseline",
            "fact",
            None,
            false,
            &[],
            true,
        )
        .unwrap();
        let entries = load_evolution_entries(&workspace.dir);
        let python = entries
            .iter()
            .find(|entry| entry.meta.key == "python-default")
            .unwrap();
        assert_eq!(python.meta.tags, ["interpreter"], "kept once, nothing added");
        let baseline = entries
            .iter()
            .find(|entry| entry.meta.key == "recall-baseline")
            .unwrap();
        assert_eq!(baseline.meta.tags, ["recall"]);

        // Body-only words earn nothing: `file` and `error` are topics, but
        // they occur only in the prose of the first entry.
        assert!(!python.meta.tags.iter().any(|tag| tag == "error" || tag == "file"));

        // The inferred tag is what a Chinese message matches on. `召回` shares
        // `recall`'s group, so it meets the tag — while the name alone (an
        // English title, a key) offered a Chinese query nothing. `记忆` is a
        // *different* group (`memory`), and rightly does not reach it.
        let hint = build_memory_hint(&workspace.dir, "召回", true)
            .unwrap_or_else(|| panic!("no hint; keywords={:?}", hint_keywords("召回")));
        assert_eq!(hint.keys, ["recall-baseline"], "{}", hint.text);
    }

    /// `uses` counts the entries a search *showed*, not every credible match
    /// it found: a broad query with more matches than the list renders must
    /// not rank the unlisted ones up, since the model never reached them.
    #[test]
    fn search_counts_use_only_for_the_matches_it_shows() {
        let workspace = TempWorkspace::new("bump-shown-only");
        for index in 0..(EVOLUTION_SEARCH_MAX_MATCHES + 3) {
            write_entry(
                &workspace,
                &format!("python-{index:02}"),
                &format!("Python note {index}"),
                4,
                3,
                // Distinct bodies: `dedupe_cached` folds entries that state
                // the same fact, which is not what this test is about.
                &format!("Use python for script {index}."),
            );
        }
        let matches = rank_keyword_matches(ranked_evolution_entries(&workspace.dir), "python");
        let credible: Vec<String> = matches
            .iter()
            .filter(|(hit, _)| hit.is_credible())
            .map(|(_, scored)| scored.entry.meta.key.clone())
            .collect();
        assert_eq!(
            credible.len(),
            EVOLUTION_SEARCH_MAX_MATCHES + 3,
            "every entry is a credible title hit"
        );
        // The rule under test, exactly as the handler applies it.
        let shown = credible.len().min(EVOLUTION_SEARCH_MAX_MATCHES);
        bump_uses(&workspace.dir, &credible[..shown]);
        let entries = load_evolution_entries(&workspace.dir);
        let bumped = entries.iter().filter(|entry| entry.meta.uses > 0).count();
        assert_eq!(bumped, EVOLUTION_SEARCH_MAX_MATCHES);
        // Every bumped entry advances from 0 → 1 (no jump to 2).
        let uses: HashSet<u32> = entries
            .iter()
            .filter(|entry| entry.meta.uses > 0)
            .map(|entry| entry.meta.uses)
            .collect();
        assert_eq!(uses, HashSet::from([1]), "each entry bumped 0→1 once: {uses:?}");
        // The unlisted ones were never reached, so their count did not move.
        let untouched = entries.iter().filter(|entry| entry.meta.uses == 0).count();
        assert_eq!(untouched, 3);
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
            tier: 0,
            verified: true,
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

    // ─── Per-step recall (execution-event invocation) ────────────────────────

    /// The per-step note keeps name/tag hits only. A tool name or an error line
    /// is two or three words, so a shared word in a prose body — enough for the
    /// turn-start hint — is not evidence that the entry is about this step.
    #[test]
    fn a_step_note_ignores_a_body_only_match() {
        let workspace = TempWorkspace::new("round-note");
        write_entry(
            &workspace,
            "crash-dump-notes",
            "Crash dump notes",
            4,
            3,
            "A windbg symbols cache lives beside the dump.",
        );

        // Two keywords in the prose, none in the name: the turn-start hint
        // takes it (a credible body match), the step note must not.
        assert!(
            build_memory_hint(&workspace.dir, "windbg symbols", true).is_some(),
            "the turn-start hint still answers a credible body match"
        );
        assert!(
            build_round_memory_hint(&workspace.dir, "windbg symbols", &[], true).is_none(),
            "a prose word must not trigger a step note"
        );

        // The entry's own name is what a step note answers on.
        let note = build_round_memory_hint(&workspace.dir, "crash dump again", &[], true)
            .expect("the title matches the step");
        assert_eq!(note.keys, vec!["crash-dump-notes"]);
        assert!(note.text.starts_with(MEMORY_HINT_HEADER), "{}", note.text);
    }

    /// A key the turn already placed is not pointed at a second time: the note
    /// stays a pointer at something new instead of repeating the same line on
    /// every round of a long tool loop.
    #[test]
    fn a_step_note_skips_a_key_the_turn_already_placed() {
        let workspace = TempWorkspace::new("round-note-dedupe");
        write_entry(
            &workspace,
            "crash-dump-notes",
            "Crash dump notes",
            4,
            3,
            "A windbg symbols cache lives beside the dump.",
        );
        let already = vec!["crash-dump-notes".to_string()];
        assert!(
            build_round_memory_hint(&workspace.dir, "crash dump", &already, true).is_none(),
            "the same key must not be injected twice in one turn"
        );
        // Nothing matches a step nobody has a memory about.
        assert!(build_round_memory_hint(&workspace.dir, "queen bee", &[], true).is_none());
    }

    // ─── Admission gate ─────────────────────────────────────────────────────

    /// Three entries whose 48-character titles fill the hint budget, so only
    /// one more of them can ever be placed.
    fn gate_corpus(workspace: &TempWorkspace) {
        write_entry(
            workspace,
            "anchor-entry",
            "Zulu yoke alpha pipeline widget integration notes today",
            4,
            3,
            "anchor body",
        );
        write_entry(
            workspace,
            "filler-one",
            "Zulu yoke bravo pipeline widget integration notes today",
            5,
            3,
            "filler one body",
        );
        write_entry(
            workspace,
            "filler-two",
            "Zulu yoke charlie pipeline widget integration notes today",
            5,
            4,
            "filler two body",
        );
    }

    /// A candidate that would take the last slot from a trusted entry is
    /// refused, and the refusal names the anchor it would bury.
    #[test]
    fn the_gate_refuses_a_candidate_that_buries_an_anchor() {
        let workspace = TempWorkspace::new("gate-bury");
        gate_corpus(&workspace);

        // Baseline: the three entries fit the budget, so the anchor is placed.
        let candidate = EvolutionEntry {
            meta: EvolutionMeta {
                format_version: EVOLUTION_FORMAT_VERSION,
                key: "candidate-entry".to_string(),
                title: "Zulu yoke delta pipeline widget integration notes today".to_string(),
                kind: "fact".to_string(),
                importance: 5,
                confidence: 5,
                source: "verified".to_string(),
                ..EvolutionMeta::default()
            },
            summary: "candidate body".to_string(),
            body: "candidate body".to_string(),
            path: None,
        };
        let reason = check_evolution_candidate(&workspace.dir, &candidate)
            .expect("the fourth title pushes the weakest anchor out of the hint");
        assert!(reason.contains("anchor-entry"), "{reason}");
        assert!(reason.contains("memory gate"), "{reason}");
    }

    /// An unrelated entry is admitted, and so is a confirmation of an entry
    /// that is already stored (its slot is being kept, not taken).
    #[test]
    fn the_gate_admits_a_neutral_candidate_and_a_confirmation() {
        let workspace = TempWorkspace::new("gate-admit");
        gate_corpus(&workspace);

        let neutral = EvolutionEntry {
            meta: EvolutionMeta {
                format_version: EVOLUTION_FORMAT_VERSION,
                key: "neutral-entry".to_string(),
                title: "Quebec harbour pilot notes for the eastern channel".to_string(),
                kind: "fact".to_string(),
                importance: 4,
                confidence: 4,
                source: "verified".to_string(),
                ..EvolutionMeta::default()
            },
            summary: "harbour body".to_string(),
            body: "harbour body".to_string(),
            path: None,
        };
        assert!(
            check_evolution_candidate(&workspace.dir, &neutral).is_none(),
            "an entry no anchor query matches cannot bury one"
        );

        let entries = load_evolution_entries(&workspace.dir);
        let anchor = entries
            .iter()
            .find(|entry| entry.meta.key == "anchor-entry")
            .expect("the anchor was written")
            .clone();
        assert!(
            check_evolution_candidate(&workspace.dir, &anchor).is_none(),
            "re-confirming a stored entry keeps its own slot"
        );
        // A low-trust write is never injected at all, so the gate stays out of it.
        let mut low = neutral.clone();
        low.meta.key = "low-trust".to_string();
        low.meta.confidence = 2;
        assert!(check_evolution_candidate(&workspace.dir, &low).is_none());
    }

    // ─── Structured trace ───────────────────────────────────────────────────

    #[test]
    fn a_trace_records_injected_keys_and_tool_steps() {
        let workspace = TempWorkspace::new("trace");
        let mut trace = TurnTrace::new("sess-1", "turn-1", "fix the build\nplease");
        assert!(!trace.has_evidence());
        assert!(
            write_turn_trace(&workspace.dir, &trace).is_none(),
            "a turn that neither looked a memory up nor ran a tool leaves no file"
        );

        trace.note_keys(&["python-default".to_string(), "build-tag".to_string()]);
        trace.note_step("run_shell", false, Some("exit code 1: missing tag"));
        trace.note_step("file_actions", true, Some("patched"));
        trace.outcome = "completed".to_string();
        let path = write_turn_trace(&workspace.dir, &trace).expect("a trace with evidence lands");
        assert!(path.exists());

        let read = recent_traces(&workspace.dir, TRACE_KEEP_FILES);
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].injected, vec!["python-default", "build-tag"]);
        assert_eq!(read[0].steps.len(), 2);
        assert!(read[0].failed(), "a failed step marks the turn as failed");

        let (usage, total) = key_usage(&workspace.dir);
        assert_eq!(total, 1);
        assert_eq!(usage["build-tag"].hits, 1);
        assert_eq!(usage["build-tag"].failed_hits, 1);
        assert_eq!(usage["python-default"].hits, 1);
    }

    /// A compression pass is traced with the archive key it wrote, and its
    /// checkpoint's fate moves `pending` → `obeyed` / `lapsed` / `superseded`
    /// / `unresolved` — a compression alone is evidence, so a turn that
    /// compressed and ignored the note still lands in the ratio.
    #[test]
    fn a_trace_records_compression_passes_and_their_checkpoint_fate() {
        let workspace = TempWorkspace::new("trace-compression");
        let mut trace = TurnTrace::new("sess-1", "turn-1", "keep going");
        assert!(!trace.has_evidence());
        let first = trace.note_compression("predictive", 42, "session-archive-42");
        assert!(trace.has_evidence(), "a compression alone is evidence");
        trace.note_compression_shown(first);
        assert_eq!(trace.compressions[first].shown, 1);
        assert_eq!(trace.compressions[first].checkpoint, "pending");

        // A second pass supersedes the still-pending checkpoint of the first.
        let second = trace.note_compression("reactive", 60, "session-archive-60");
        assert_eq!(trace.compressions[first].checkpoint, "superseded");
        trace.note_compression_obeyed(second, "history_recall:recent");
        assert_eq!(trace.compressions[second].checkpoint, "obeyed");
        assert_eq!(
            trace.compressions[second].recalled_by.as_deref(),
            Some("history_recall:recent")
        );
        trace.outcome = "completed".to_string();
        let path = write_turn_trace(&workspace.dir, &trace).expect("lands");
        assert!(path.exists());
        let read = recent_traces(&workspace.dir, TRACE_KEEP_FILES);
        assert_eq!(read[0].compressions.len(), 2);
        assert_eq!(read[0].compressions[0].trigger, "predictive");
        assert_eq!(read[0].compressions[1].archive_key, "session-archive-60");
        assert_eq!(read[0].compressions[1].checkpoint, "obeyed");

        // Lapsed stays lapsed; a pending entry is sealed as unresolved.
        let mut third = TurnTrace::new("sess-1", "turn-2", "go on");
        let lapsed = third.note_compression("post-response", 12, "session-archive-12");
        third.note_compression_lapsed(lapsed);
        assert_eq!(third.compressions[lapsed].checkpoint, "lapsed");
        let pending = third.note_compression("model-switch", 90, "session-archive-90");
        third.seal_compression_checkpoints();
        assert_eq!(third.compressions[pending].checkpoint, "unresolved");
        assert_eq!(third.compressions[lapsed].checkpoint, "lapsed");
    }

    /// Traces written before compression was traced still deserialize: the
    /// new field carries `#[serde(default)]`.
    #[test]
    fn a_legacy_trace_without_compressions_still_parses() {
        let legacy = r#"{
            "session_id": "s", "turn_id": "t", "started_at": "2026-12-27T00:00:00+00:00",
            "user_text": "hi", "injected": ["k"], "steps": [], "outcome": "completed"
        }"#;
        let trace: TurnTrace = serde_json::from_str(legacy).expect("legacy trace parses");
        assert!(trace.compressions.is_empty());
    }

    #[test]
    fn the_trace_window_drops_the_oldest_files() {
        let workspace = TempWorkspace::new("trace-prune");
        for index in 0..(TRACE_KEEP_FILES + 3) {
            let mut trace = TurnTrace::new("s", &format!("turn-{index:03}"), "x");
            trace.note_keys(&[format!("k{index}")]);
            write_turn_trace(&workspace.dir, &trace).expect("written");
        }
        let files = fs::read_dir(trace_dir(&workspace.dir)).unwrap().count();
        assert_eq!(files, TRACE_KEEP_FILES);
    }

    // ─── Long-horizon recall fixture ────────────────────────────────────────

    /// One episode: the instruction a turn opened with, the tool step that then
    /// failed, the goal that was still open, and the entry the model should
    /// have been pointed at.
    struct Episode {
        instruction: &'static str,
        tool: &'static str,
        error: &'static str,
        goal: &'static str,
        expected: &'static str,
    }

    /// The episodes, in the order a long session would meet them. Every
    /// instruction is a vague follow-up — that is what the tenth round of a
    /// long turn inherits — and every failure line names what the step needed.
    const LONG_HORIZON_EPISODES: &[Episode] = &[
        Episode {
            instruction: "刚才那步又没过，你继续看看",
            tool: "run_shell",
            error: "git push to github failed: Permission denied (publickey); fatal: could not read from remote repository",
            goal: "把这个分支同步到远端",
            expected: "push-over-ssh",
        },
        Episode {
            instruction: "还是不行，再看下",
            tool: "run_shell",
            error: "LNK1104: cannot open file rustgui_lib-abc123.exe — 拒绝访问",
            goal: "把测试跑起来",
            expected: "cargo-test-exe-locked",
        },
        Episode {
            instruction: "再跑一次试试",
            tool: "run_shell",
            error: "python: 无法将“python”项识别为 cmdlet、函数、脚本文件或可运行程序的名称",
            goal: "查一下那个脚本的依赖",
            expected: "run-shell-python-is-venv",
        },
        Episode {
            instruction: "继续，别停",
            tool: "run_shell",
            error: "rg: command not found — ripgrep is not on PATH in run_shell",
            goal: "在仓库里找那个配置项",
            expected: "rg-not-on-path",
        },
    ];

    /// Write one structured entry that carries tags, the way the real store
    /// does: a step note can only match at the tag tier if the tags are there.
    fn write_entry_with_tags(
        workspace: &TempWorkspace,
        key: &str,
        title: &str,
        tags: &[&str],
        confidence: u32,
        importance: u32,
        body: &str,
    ) {
        let tags_yaml = if tags.is_empty() {
            "tags: []".to_string()
        } else {
            format!(
                "tags:\n{}",
                tags.iter()
                    .map(|tag| format!("- {tag}\n"))
                    .collect::<String>()
                    .trim_end()
            )
        };
        workspace.write(
            key,
            &format!(
                "---\nformat_version: 2\nkey: {key}\ntitle: {title}\nkind: fact\n{tags_yaml}\n\
                 importance: {importance}\nconfidence: {confidence}\nevidence: 1\n---\n\n{body}\n"
            ),
        );
    }

    /// The fixture's corpus: six entries copied from the live store (title,
    /// tags, confidence and importance are the real ones). Two of them are
    /// distractors a step query can also hit — the 200-character budget is the
    /// point of the exercise.
    fn long_horizon_corpus(workspace: &TempWorkspace) {
        write_entry_with_tags(
            workspace,
            "cargo-test-exe-locked",
            "cargo test LNK1104 / 拒绝访问 on rustgui_lib-*.exe = leftover test process; kill it and retry",
            &[],
            3,
            3,
            "If cargo test dies with LNK1104 / 拒绝访问 on target\\debug\\deps\\rustgui_lib-*.exe, a leftover test binary holds the file: kill that PID and re-run.",
        );
        write_entry_with_tags(
            workspace,
            "rg-not-on-path",
            "rg is not on PATH in run_shell; use file_actions search",
            &["ripgrep", "search", "run_shell", "rg"],
            3,
            4,
            "rg is not on PATH in run_shell children; use the file_actions search action instead.",
        );
        write_entry_with_tags(
            workspace,
            "run-shell-python-is-venv",
            "run_shell 子进程里的 python 就是 app-data 的 3.13 venv",
            &[],
            3,
            4,
            "In run_shell children python resolves to the app-data 3.13 venv with VIRTUAL_ENV set.",
        );
        write_entry_with_tags(
            workspace,
            "push-over-ssh",
            "git push 走 SSH remote `github` 可用，CI 状态用 release-status.ps1 查",
            &["git", "release", "ci"],
            4,
            5,
            "本工作区可以用 git push github 推送：remote 是 SSH git@github.com，push main 与 push tag 均成功。",
        );
        write_entry_with_tags(
            workspace,
            "cargo-test-known-failures",
            "Two pre-existing cargo test failures on this box (walk_files, security probe)",
            &["rust", "cargo", "test", "windows"],
            3,
            4,
            "cargo test --lib has two pre-existing failures unrelated to any new change; do not treat them as a regression.",
        );
        write_entry_with_tags(
            workspace,
            "memory-hint-evidence-ordering",
            "hint 排序改为证据优先，confidence 只作 tie-break",
            &[],
            3,
            3,
            "build_memory_hint 按 tier×12 + min(hits,4)×4 + phrase×8 + confidence 排序。",
        );
    }

    /// Long-horizon recall fixture.
    ///
    /// `memory_recall_baseline_fixture` asks what the *user* asked. A long tool
    /// loop asks a different question: by round twenty the user message is
    /// stale, and the only thing that knows what the agent is doing is the step
    /// it just ran. So each episode is a real incident — a vague follow-up that
    /// cannot name the topic, then a tool step whose failure line does — and
    /// the fixture runs the two arms the engine runs and prints both rates:
    ///
    ///   A  `build_memory_hint` on the instruction: what a turn started with
    ///      before the step note existed, and all a long turn would ever ask.
    ///   B  A plus `build_round_memory_hint` on the query the engine composes
    ///      after a tool round (tool name + failure line + open goal titles,
    ///      minus the keys A already placed).
    ///
    /// The assertions are the regression gate: every episode must be recovered
    /// once the step note runs, and at least one must be missed without it — a
    /// fixture the turn-start hint already answers has stopped testing the step
    /// path. Add an episode from a real trace (`.data/evolution/trace/*.json`:
    /// the failing step and the key that was injected, or should have been).
    #[test]
    fn memory_long_horizon_fixture() {
        let workspace = TempWorkspace::new("long-horizon");
        long_horizon_corpus(&workspace);

        let mut report = String::new();
        let mut at_turn_start = 0usize;
        let mut with_step = 0usize;
        for (position, episode) in LONG_HORIZON_EPISODES.iter().enumerate() {
            let start_keys = build_memory_hint(&workspace.dir, episode.instruction, true)
                .map(|hint| hint.keys)
                .unwrap_or_default();
            let start_hit = start_keys.iter().any(|key| key == episode.expected);

            // The query the engine builds after a tool round, in its own order.
            let step_query = format!("{} {} {}", episode.tool, episode.error, episode.goal);
            let note = build_round_memory_hint(&workspace.dir, &step_query, &start_keys, true);
            let mut placed = start_keys.clone();
            if let Some(note) = &note {
                assert!(
                    note.text.chars().count() <= MEMORY_HINT_BUDGET_CHARS,
                    "the note spends the same budget as the turn-start hint"
                );
                placed.extend(note.keys.iter().cloned());
            }
            let step_hit = placed.iter().any(|key| key == episode.expected);

            at_turn_start += usize::from(start_hit);
            with_step += usize::from(step_hit);
            report.push_str(&format!(
                "\n  #{position} A[{}] B[{}] {:<24} placed: {}",
                if start_hit { "hit" } else { "miss" },
                if step_hit { "hit" } else { "miss" },
                episode.expected,
                placed.join(", "),
            ));
        }
        println!(
            "long-horizon recall — turn-start {}/{} -> with step note {}/{}:{report}",
            at_turn_start,
            LONG_HORIZON_EPISODES.len(),
            with_step,
            LONG_HORIZON_EPISODES.len()
        );
        assert_eq!(
            with_step,
            LONG_HORIZON_EPISODES.len(),
            "every episode must be recovered once the step note runs{report}"
        );
        assert!(
            at_turn_start < LONG_HORIZON_EPISODES.len(),
            "the fixture is vacuous: the turn-start hint already answers every episode{report}"
        );
    }

    // ─── Audit regression tests ─────────────────────────────────────────────

    #[test]
    fn conflict_replacement_refused_by_gate_preserves_old_entry() {
        let workspace = TempWorkspace::new("conflict-gate-preserve");
        gate_corpus(&workspace);
        write_entry(
            &workspace,
            "old-fact",
            "Old replaceable fact",
            4,
            3,
            "Old body to refute.",
        );

        let result = upsert_evolution_entry_trusted(
            &workspace.dir,
            "old-fact",
            "Corrected replacement body",
            "Zulu yoke delta pipeline widget integration notes today",
            "fact",
            Some(5),
            false,
            &[],
            false,
            TrustUpdate {
                confidence: Some(5),
                conflict: true,
                note: "contradicted".to_string(),
                confirm: false,
            },
        );
        assert!(result.is_err(), "replacement should be refused by the gate");
        let entries = load_evolution_entries(&workspace.dir);
        assert!(
            entries.iter().any(|entry| entry.meta.key == "old-fact"),
            "old entry must survive when the replacement is rejected by the gate"
        );
    }

    #[test]
    fn malformed_yaml_frontmatter_does_not_leak_into_body() {
        let workspace = TempWorkspace::new("bad-yaml");
        workspace.write(
            "broken",
            "---\nformat_version: 2\nkey: broken\ntitle: unquoted: colon: here\nconfidence: [oops\n---\n\nClean body text.\n",
        );
        let parsed =
            parse_evolution_entry(&workspace.evolution().join("broken.md")).expect("parses body");
        assert_eq!(parsed.body, "Clean body text.");
        assert!(!parsed.body.contains("format_version"));
        assert!(!parsed.body.contains("confidence:"));
    }

    #[test]
    fn apply_and_restore_consolidate_all_duplicate_and_alias_copies() {
        let workspace = TempWorkspace::new("consolidate-dups-alias");
        workspace.write(
            "dup-a",
            "---\nformat_version: 2\nkey: dup-a\ntitle: Dup fact\nkind: fact\ntags: []\nimportance: 3\nconfidence: 4\nevidence: 2\naliases:\n- old-alias\n---\n\nShared duplicate body.\n",
        );
        workspace.write(
            "dup-b",
            "---\nformat_version: 2\nkey: dup-b\ntitle: Dup fact copy\nkind: fact\ntags: []\nimportance: 3\nconfidence: 3\nevidence: 1\n---\n\nShared duplicate body.\n",
        );

        let skill_md = archive_skill_md("dup-skill", &["old-alias"]);
        let report = apply_consolidation(&workspace.dir, &skill_md, &["old-alias".to_string()])
            .expect("apply should succeed via alias");
        assert!(report.contains("Archived 2 entries"), "{report}");
        assert!(
            load_evolution_entries(&workspace.dir).is_empty(),
            "both duplicate-body files must leave hot memory"
        );

        let restored = restore_consolidation(&workspace.dir, "dup-skill").expect("restore alias");
        assert!(restored.contains("Restored 1 entries"), "{restored}");
        assert!(
            load_evolution_entries(&workspace.dir)
                .iter()
                .any(|entry| entry.meta.key == "dup-a"),
            "restoring by alias must bring back dup-a.md"
        );
    }

    #[test]
    fn evolution_add_persists_aliases_and_matches_bilingual_queries() {
        let workspace = TempWorkspace::new("evo-aliases");
        let outcome = upsert_evolution_entry_trusted_with_aliases(
            &workspace.dir,
            "acrylic-vibrancy",
            "Use Windows Acrylic backdrop.",
            "Acrylic window backdrop",
            "fact",
            Some(3),
            false,
            &[],
            &["毛玻璃".to_string(), "云母".to_string()],
            false,
            TrustUpdate::confirming(),
        )
        .unwrap();
        assert_eq!(outcome.entry.meta.aliases, vec!["毛玻璃", "云母"]);

        let hint = build_memory_hint(&workspace.dir, "毛玻璃", true).expect("alias hits");
        assert_eq!(hint.keys, vec!["acrylic-vibrancy"]);
    }

    #[test]
    fn auto_conclusion_uses_clean_slug_without_ellipsis_and_low_confidence() {
        let workspace = TempWorkspace::new("auto-clean");
        // Transient plans / status updates are skipped completely.
        assert!(record_auto_conclusion(
            &workspace.dir,
            "s1",
            "## 计划：`memory.rs` 的搜索排序改造，包含至少四十个字符的说明以便触发长度下限检查。"
        )
        .is_none());

        let key = record_auto_conclusion(
            &workspace.dir,
            "s1",
            "Rust `memory.rs` stores YAML front matter with confidence calibrated per confirmation and keeps verified facts dense across sessions.",
        )
        .expect("substantive fact is recorded");
        assert!(!key.contains('…'), "key must never contain ellipsis: {key}");

        let entry = load_evolution_entries(&workspace.dir)
            .into_iter()
            .find(|e| e.meta.key == key)
            .expect("entry written");
        assert_eq!(entry.meta.source, "auto");
        assert_eq!(entry.meta.confidence, 2, "auto notes stay below hint threshold");
        assert!(
            !entry.meta.title.ends_with("`memory."),
            "title must not split inside filename dot: {}",
            entry.meta.title
        );
    }

    #[test]
    fn single_bilingual_word_does_not_trigger_phrase_or_bypass_body_credibility() {
        // 1) A single bilingual word must not trigger `phrase_match`.
        let raw_query = tokenize_raw_multi("build");
        let raw_title = tokenize_raw_multi("tauri build script");
        assert!(!phrase_match(&raw_title, &raw_query));
        let real_query = tokenize_raw_multi("memory recall");
        let real_title = tokenize_raw_multi("memory recall scoring");
        assert!(phrase_match(&real_title, &real_query));

        // 2) One concept appearing in BOTH languages inside a body must count
        // as 1 hit (not 2), so it cannot bypass the body-only credibility gate.
        let workspace = TempWorkspace::new("single-concept-body");
        write_entry(
            &workspace,
            "unrelated-slug",
            "Unrelated heading",
            4,
            3,
            "This prose mentions config and 配置 side by side.",
        );
        assert!(
            build_memory_hint(&workspace.dir, "配置", true).is_none(),
            "a single concept repeated in EN+ZH inside body must stay non-credible"
        );
    }

    #[test]
    fn two_letter_tool_tokens_like_rg_and_gh_are_indexed() {
        let tokens = tokenize("rg 找不到，用 gh 看 pr");
        for word in ["rg", "gh", "pr"] {
            assert!(
                tokens.contains(&word.to_string()),
                "expected `{word}` in {tokens:?}"
            );
        }
        // `configuration` and `config` map to the same concept as `配置`.
        assert_eq!(tokenize("configuration"), tokenize("config"));
        assert_eq!(tokenize("configuration"), tokenize("配置"));
    }

    #[test]
    fn noise_sweep_still_flags_obvious_auto_progress_notes_even_with_uses() {
        let workspace = TempWorkspace::new("auto-noise-uses");
        workspace.write(
            "auto-release-done",
            "---\nformat_version: 2\nkey: auto-release-done\ntitle: Release run #115 已完成\nkind: fact\ntags: []\nimportance: 2\nconfidence: 3\nevidence: 1\nuses: 14\nsource: auto\n---\n\nRelease run #115 已完成。\n",
        );
        let keys: Vec<String> = noise_candidates(&workspace.dir)
            .into_iter()
            .map(|c| c.key)
            .collect();
        assert!(
            keys.contains(&"auto-release-done".to_string()),
            "auto progress notes must not be shielded by inflated uses: {keys:?}"
        );
    }

    #[test]
    fn scope_note_supports_optional_title_and_full_width_metadata() {
        let workspace = TempWorkspace::new("scope-note-title");
        let repo = crate::workspace::memory_root(&workspace.dir).join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(
            repo.join("sub-workspace-hash-anchor.md"),
            "# sub-workspace-hash-anchor\n\ntitle：子工作区 `#` 锚点规则\n\nBody text about anchors.\naliases：子工作区, 锚点\n",
        )
        .unwrap();

        let note = read_scope_note(&repo.join("sub-workspace-hash-anchor.md")).unwrap();
        assert_eq!(note.title.as_deref(), Some("子工作区 `#` 锚点规则"));
        assert_eq!(note.aliases, vec!["子工作区", "锚点"]);
        assert_eq!(note.body, "Body text about anchors.");

        let hint = build_memory_hint(&workspace.dir, "锚点", true).expect("matches alias");
        assert!(
            hint.text.contains("子工作区 `#` 锚点规则"),
            "hint should render note title when present: {}",
            hint.text
        );
    }

    #[test]
    fn review_queue_removes_only_processed_items() {
        let workspace = TempWorkspace::new("review-partial");
        for i in 1..=3 {
            enqueue_review(
                &workspace.dir,
                &ReviewItem {
                    session_id: "s".to_string(),
                    turn_id: format!("t{i}"),
                    queued_at: "2026-12-26T00:00:00Z".to_string(),
                    reason: "failed".to_string(),
                    failed_steps: 1,
                    injected: vec![],
                    user_text: format!("task {i}"),
                },
            );
        }
        let removed = remove_reviews(
            &workspace.dir,
            &[("s".to_string(), "t2".to_string())],
        );
        assert_eq!(removed, 1);
        let remaining: Vec<String> = pending_reviews(&workspace.dir)
            .into_iter()
            .map(|item| item.turn_id)
            .collect();
        assert_eq!(remaining, vec!["t1", "t3"]);
    }
}
