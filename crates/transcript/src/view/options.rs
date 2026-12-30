//! The saved transcript choices the view obeys (Preferences, Transcript). What
//! each one means is today's window's (`theme/appearance-prefs.ts`).

pub use crate::reveal::TextPace;

/// The library's own defaults draw work cards on the spine. A window passes
/// what the person has saved, whose defaults are today's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// The timeline spine beside the steps (`transcriptSpine`).
    pub spine: bool,
    /// Thoughts are left out (`transcriptReasoning` is "hidden").
    pub hide_reasoning: bool,
    /// A thought is open while it is being written (`transcriptReasoning` is
    /// "live"). Inside a work card a thought stays on its line either way.
    pub reasoning_live: bool,
    /// Copy, Retry and Edit always at full strength
    /// (`transcriptActionsVisible`).
    pub actions_visible: bool,
    /// Work is folded into cards (`transcriptWorkCards`). Off: every step is a
    /// row of its own, runs of three calls fold, chapters fold.
    pub work_cards: bool,
    /// Without work cards, keep the question pinned over its reply
    /// (`transcriptStickyUser`). With them it is always pinned, and slides.
    pub sticky_user: bool,
    /// A finished run of calls stays open (`transcriptToolRunsOpen`).
    pub runs_open: bool,
    /// How long a running card takes to settle on a new step
    /// (`transcriptWorkCardGlide`, `transcriptWorkCardGlideMs`). `None`: the
    /// steps jump.
    pub glide_ms: Option<u16>,
    /// When each reply started, in its footer (`transcriptTimestamps`).
    pub timestamps: bool,
    /// What each reply did, in its footer (`transcriptTurnSummary`).
    pub turn_summary: bool,
    /// Layout blocks are drawn (`transcriptReplyLayout`). Off: they are code.
    pub reply_layout: bool,
    /// A new step opens its own room instead of landing in one frame, and a
    /// finished run stays open a moment before it folds
    /// (`transcriptSmoothTools`).
    pub smooth_tools: bool,
    /// Without work cards: the run being worked on is one line that changes in
    /// place (`transcriptLiveLine`).
    pub live_line: bool,
    /// How streamed text comes on screen (`transcriptTextPace`).
    pub text_pace: TextPace,
}

/// The person's choices for every chat view there is: the chat, one beside it,
/// a sub-agent's. A window that says them once ([`use_saved_options`]) needs no
/// list of the views.
#[derive(Clone, Copy, Debug)]
pub struct SavedOptions(pub Options);

impl gpui_kit::Global for SavedOptions {}

/// Every view made from now on, and every one there is, obeys `options`.
pub fn use_saved_options(options: Options, cx: &mut gpui_kit::App) {
    cx.set_global(SavedOptions(options));
}

/// Today's default glide length.
pub const GLIDE_MS: u16 = 340;

impl Default for Options {
    fn default() -> Self {
        Self {
            spine: true,
            hide_reasoning: false,
            reasoning_live: true,
            actions_visible: false,
            work_cards: true,
            sticky_user: false,
            runs_open: false,
            glide_ms: Some(GLIDE_MS),
            timestamps: false,
            turn_summary: false,
            reply_layout: true,
            // Nothing moves until the saved choices say so.
            smooth_tools: false,
            live_line: false,
            text_pace: TextPace::Instant,
        }
    }
}
