//! The surface doctrine payload: Alvan's `surface-philosophy` skill, word for
//! word.
//!
//! The seven files under `doctrine/` are byte-for-byte copies of the skill
//! (`SKILL.md` plus `references/foundation.md`, `web.md`, `desktop.md`,
//! `mobile.md`, `writing.md`, `audit.md`), compiled in with `include_str!`.
//! Until 2026-11-14 this file held a rewritten, shorter adaptation (about a
//! quarter of its sentences matched the skill), and an agent told to load the
//! skill as well read the same rules twice in two wordings (25 chats did).
//! Alvan's call: the built-in IS the skill's text, nothing reworded.
//!
//! **To update:** copy the skill's files over the ones in `doctrine/` and
//! rebuild. Do not edit them here; edit the skill and copy.
//!
//! ## How it is split
//!
//! The skill is a router: a core, a shared foundation, one file per platform,
//! and a writing and an audit file. The tool IS that router (`mod.rs`):
//! [`core`] (SKILL.md) leads every answer, the foundation and the files the
//! topic and `platform` name follow. The skill keeps search, filters and
//! catalogs as section 8 of `web.md` and tells every platform to read it;
//! [`search`] is that section cut out of `web.md` unchanged.
//!
//! The short always-on half is NOT here. It lives beside the prompt builder in
//! `src/apps/agent/services/skills/surface-doctrine.ts` (mirrored byte for byte
//! in `agent_runtime/turn_build/prompts/surface-doctrine.md`).

/// `SKILL.md` as copied, metadata header included.
const SKILL_FILE: &str = include_str!("doctrine/SKILL.md");
pub const FOUNDATION: &str = include_str!("doctrine/foundation.md");
pub const WEB: &str = include_str!("doctrine/web.md");
pub const DESKTOP: &str = include_str!("doctrine/desktop.md");
pub const MOBILE: &str = include_str!("doctrine/mobile.md");
pub const WRITING: &str = include_str!("doctrine/writing.md");
pub const AUDIT: &str = include_str!("doctrine/audit.md");

/// The heading that opens the search section in `web.md`, and the one after it.
const SEARCH_START: &str = "## 8. Search, filtering, and catalogs";
const SEARCH_END: &str = "\n## 9. ";

/// `SKILL.md` without its metadata header (`---` … `---`: name, description,
/// version). That header tells a skill loader what the file is; the agent
/// reading the doctrine gets the doctrine. Everything after it is unchanged.
pub fn core() -> &'static str {
    strip_front_matter(SKILL_FILE)
}

fn strip_front_matter(text: &'static str) -> &'static str {
    let Some(rest) = text.strip_prefix("---") else { return text };
    match rest.find("\n---") {
        Some(end) => rest[end + "\n---".len()..].trim_start_matches(['\r', '\n']),
        None => text,
    }
}

/// Section 8 of `web.md`, unchanged: search, filtering, and catalogs. The
/// skill says to read it for search on any platform.
pub fn search() -> &'static str {
    let Some(start) = WEB.find(SEARCH_START) else { return "" };
    let rest = &WEB[start..];
    match rest.find(SEARCH_END) {
        Some(end) => rest[..end].trim_end(),
        None => rest.trim_end(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_core_is_the_skill_without_its_metadata_header() {
        let core = core();
        assert!(core.starts_with("# Surface Philosophy"), "{}", &core[..80.min(core.len())]);
        assert!(!core.contains("name: surface-philosophy"));
        assert!(SKILL_FILE.ends_with(core), "nothing after the header is changed");
    }

    #[test]
    fn search_is_section_8_of_web_unchanged() {
        let search = search();
        assert!(search.starts_with(SEARCH_START));
        assert!(!search.contains("## 9."));
        assert!(WEB.contains(search), "cut out of web.md, not rewritten");
        assert!(search.len() > 500, "the section was found: {} chars", search.len());
    }

    /// The files are copies, not adaptations: each opens with the skill's own
    /// title and none carries an Aurora rewrite marker.
    #[test]
    fn every_file_is_the_skills_own() {
        for (file, title) in [
            (FOUNDATION, "# Foundation"),
            (WEB, "# Web pages"),
            (DESKTOP, "# Desktop app UI"),
            (MOBILE, "# Mobile app UI"),
            (WRITING, "# Surface writing"),
            (AUDIT, "# Audit and ship gates"),
        ] {
            assert!(file.starts_with(title), "{title}");
        }
    }
}
