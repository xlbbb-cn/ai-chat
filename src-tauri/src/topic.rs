//! The topic grammar both in-app buses speak.
//!
//! Two buses carry messages inside this app: the mission bus (`agents/mbus.rs`,
//! planner ↔ sub-agents) and the plugin bus (`plugins/bus.rs`, host ↔ plugin
//! instance). Each grew its own copy of this grammar — `plugins/bus.rs` even
//! documents "Same semantics as the mission bus (`agents/mbus.rs`), because two
//! different wildcard grammars in one app would be a trap" — and compiling both
//! copies side by side showed the claim was false in four places:
//!
//! | input | mission copy | plugin copy |
//! |---|---|---|
//! | filter `Build/Web`, topic `build/web` | no match | match |
//! | filter `a/#/b`, topic `a/x/b` | match | no match |
//! | `*` / `all` | `broadcast` | rejected / literal |
//! | `/build/` | rejected | `build` |
//!
//! The first row was a live bug: a sub-agent that published to `Build/Web`
//! never reached one that subscribed `build/web`, while the same pair worked on
//! the plugin bus. So the grammar lives in one place and both buses call it.
//!
//! The rules, and why they are these rules:
//!
//! - **Matching is case-insensitive.** Topic text is written by a model or by a
//!   manifest author; a capital letter is not a meaningful distinction between
//!   two channels. `levels` therefore lowercases, so one logical topic has one
//!   spelling in history, in the audit ring and in the database.
//! - **`+` matches exactly one level; a terminal `#` matches the rest**,
//!   including nothing (`build/#` matches `build`). A `#` anywhere else is
//!   refused by `levels` and treated as literal text by `matches`.
//! - **Leading and trailing `/` are trimmed** rather than refused: `/build` and
//!   `build/` address the same channel, and refusing cost a model a whole round
//!   for a typo it could not see.
//! - **Which characters a level may hold is the caller's rule**, not the
//!   grammar's: the mission bus accepts model prose, the plugin bus restricts a
//!   level to `[A-Za-z0-9._-]`.

/// Longest accepted topic. Long enough for `plugin-id/event/kind/detail`, short
/// enough that a runaway generation cannot fill the ring with one string.
pub(crate) const MAX_TOPIC_LEN: usize = 120;

/// Validate the shape every topic shares and return its levels, lowercased.
///
/// Shape only — empty, whitespace, over-long, empty level, and a wildcard that
/// is not a whole level or not in final position. Character policy and any
/// vocabulary aliases stay with the caller.
pub(crate) fn levels(raw: &str, allow_wildcards: bool) -> Result<Vec<String>, String> {
    let topic = raw.trim().trim_matches('/');
    if topic.is_empty() {
        return Err("topic cannot be empty".to_string());
    }
    if topic.len() > MAX_TOPIC_LEN {
        return Err(format!(
            "topic is too long ({} chars, max {MAX_TOPIC_LEN})",
            topic.len()
        ));
    }
    let parts: Vec<&str> = topic.split('/').collect();
    let last = parts.len() - 1;
    let mut levels = Vec::with_capacity(parts.len());
    for (index, part) in parts.iter().enumerate() {
        match *part {
            "" => return Err("topic segments cannot be empty".to_string()),
            "#" => {
                if !allow_wildcards {
                    return Err("'#' is only valid in a subscription filter".to_string());
                }
                if index != last {
                    return Err("'#' must be the last subscription segment".to_string());
                }
                levels.push("#".to_string());
            }
            "+" => {
                if !allow_wildcards {
                    return Err("'+' is only valid in a subscription filter".to_string());
                }
                levels.push("+".to_string());
            }
            literal if literal.contains('#') || literal.contains('+') => {
                return Err("wildcards must occupy a whole topic segment".to_string());
            }
            literal => levels.push(literal.to_ascii_lowercase()),
        }
    }
    Ok(levels)
}

/// MQTT-style match: `+` = one level, a terminal `#` = the remaining levels.
///
/// Case-insensitive, and tolerant of the wrapping slashes `levels` trims — a
/// filter read back from a store and a topic typed by a model reach this
/// function in whatever spelling they were written in.
pub(crate) fn matches(filter: &str, topic: &str) -> bool {
    let filter = filter.trim().trim_matches('/');
    let topic = topic.trim().trim_matches('/');
    let filter_levels: Vec<&str> = filter.split('/').collect();
    let topic_levels: Vec<&str> = topic.split('/').collect();
    let mut index = 0;
    for (position, level) in filter_levels.iter().enumerate() {
        if *level == "#" {
            // Terminal by rule; a stray one matches nothing beyond the levels
            // it already walked.
            return position + 1 == filter_levels.len();
        }
        let Some(candidate) = topic_levels.get(index) else {
            return false;
        };
        if *level != "+" && !level.eq_ignore_ascii_case(candidate) {
            return false;
        }
        index += 1;
    }
    index == topic_levels.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_follows_the_mqtt_rules() {
        assert!(matches("broadcast", "broadcast"));
        assert!(matches("build/+", "build/web"));
        assert!(!matches("build/+", "build/web/x"));
        assert!(!matches("build/+", "build"));
        assert!(matches("build/#", "build/web/x"));
        assert!(matches("build/#", "build"));
        assert!(!matches("build/#", "other/web"));
        assert!(!matches("build/web", "build"));
        assert!(matches("#", "anything/at/all"));
        assert!(!matches("clock/tick", "clock/tock"));
    }

    /// The four rows of the table in the module docs — every one of them used to
    /// answer differently on the two copies of this grammar.
    #[test]
    fn the_two_old_copies_agree_now() {
        // Case: a publisher and a subscriber that spell a topic differently are
        // on the same channel. This is the divergence that was a live bug.
        assert!(matches("Build/Web", "build/web"));
        assert!(matches("build/web", "Build/Web"));
        assert_eq!(levels("Build/Web", false).unwrap().join("/"), "build/web");

        // A non-terminal `#` is literal text, not a greedy wildcard.
        assert!(!matches("a/#/b", "a/x/b"));

        // `/build/` trims instead of failing. (`all` / `*` are the mission bus's
        // own vocabulary and stay in `agents::mbus` — not grammar.)
        assert_eq!(levels("/build/", false).unwrap().join("/"), "build");
        assert_eq!(levels("  build/web  ", false).unwrap().join("/"), "build/web");
    }

    #[test]
    fn levels_reject_what_cannot_address_anything() {
        assert!(levels("", false).is_err());
        assert!(levels("   ", false).is_err());
        assert!(levels("build//web", false).is_err());
        // Wildcards belong in a filter, and must be a whole level.
        assert!(levels("build/+", false).is_err());
        assert!(levels("build/#", false).is_err());
        assert!(levels("build/#x", false).is_err());
        // In a filter they are accepted — `#` only in final position.
        assert_eq!(levels("build/+", true).unwrap().join("/"), "build/+");
        assert_eq!(levels("build/#", true).unwrap().join("/"), "build/#");
        assert!(levels("build/#/web", true).is_err());
        // Over-long topics are refused rather than truncated.
        assert!(levels(&"x".repeat(MAX_TOPIC_LEN + 1), false).is_err());
        assert!(levels(&"x".repeat(MAX_TOPIC_LEN), false).is_ok());
    }
}
