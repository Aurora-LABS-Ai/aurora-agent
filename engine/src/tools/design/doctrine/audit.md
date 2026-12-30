# Audit and ship gates

For review, QA, redesign validation, and release checks. The rules live in `foundation.md`, the platform file, and `writing.md`; this file says how to check them and how to report. Do not report anything as passed that was not actually checked.

## 1. How to audit

- **Audit the rendered product,** not the source alone, and against **real data**, never mock data.
- **Look at the kit and at least three real screens side by side** before judging any one screen. Most visual faults live in tokens and shared components (a gray selected state, a pill used as every button) and repeat everywhere.
- Check at the sizes the platform supports, in light and dark when supported, at 200% text size on mobile and 125–150% OS scaling on desktop.
- Walk every relevant state: default, hover, focus (keyboard), pressed, selected, disabled, loading, success, error, empty, no results, partial, long and short content, missing data, bright and dark media.
- **Capture transient states while they are up:** loading covers, sheets mid-open, the moment after a tap.
- Judge 1px edges and focus treatments at 2–3× device scale on a cropped element.
- Check the accessibility tree (names, roles, states), not only pixels.
- Tap or click the edges of controls, not only the middle.

## 2. Cross-platform consistency

When the product runs on more than one platform, compare the same feature on each:

- The same component gives the same feedback in the same order (`foundation.md` §0).
- The same words, names, number formats, and confirmations.
- The same tokens. A divergence is a defect unless the platform forces it (size, hover, navigation shape).

## 3. Blockers

Release-blocking when they affect the primary experience:

- broken primary action or flow
- misleading price, status, availability, plan, or count
- an essential interaction unreachable or inoperable by keyboard or screen reader
- keyboard focus invisible, or shown as an outer ring
- unreadable text or controls (contrast, media variation, clipping)
- contradictory states, or a stale figure next to an enabled commit action
- required content hidden or missing; dead controls presented as clickable
- a destructive action without a clear consequence
- severe responsive failure
- internal, debug, placeholder, mock, or prompt content shown to users
- a claim about behavior the product does not have
- wrong brand or product identity

## 4. What to check, and where the rule lives

| Area | Check | Rule |
|---|---|---|
| Behavior | every component follows the shared behavior contract | `foundation.md` §0, §5 |
| Focus | visible on every element, one edge signal at most, nothing outside the box, ≥3:1 change | `foundation.md` §6 |
| Hover and press | color or fill only, no lift or glow; touch has an equivalent | `foundation.md` §6 |
| Color | alpha hierarchy, one accent, semantic colors consistent, contrast arithmetic checked | `foundation.md` §2, §8 |
| Type | one job per family, platform-appropriate sizes, no shrinking to fit | `foundation.md` §3, platform file |
| Spacing and shape | one scale, one radius family, nested radius rule, consistent section rhythm | `foundation.md` §4 |
| Elevation | neutral shadows, no colored glow, edges on filled shapes | `foundation.md` §4 |
| Motion | exits shorter than enters, no first-paint animation, reduced motion per component, pause on long loops | `foundation.md` §7 |
| Hierarchy | one dominant element per area; you can name what is read first, second, third | `SKILL.md` §4–5 |
| Decisions | connected choices together, consequences shown before commit, controls match intent | `web.md` §8 |
| Imagery | sized for its job, text off the picture, works across the whole set | `web.md` §5 |
| Mobile structure | one screen one job, one direction per section, no nested cards, sheets for in-context tasks, gestures have visible controls | `mobile.md` |
| Desktop structure | control ladder respected, instant menus, keyboard path, preview then commit | `desktop.md` |
| Copy | against the hard-fail list | `writing.md` §10 |

## 5. Slop signals

Flag these when they appear without a clear product reason. They are not always wrong; they become defects when they weaken clarity, identity, or coherence.

- meaningless eyebrows; decorative section numbering
- everything in a card; cards inside cards; a page of identical white cards
- pills used for every button, chip, and label; several offer pills on one card
- a button on every tile
- gray or charcoal as the "selected" color everywhere
- seven boxed inputs on a gray page; peers (delivery, payment, address) drawn three different ways
- unavailable options owning the top of the screen; the total far from its button
- decorative gradients, glass, glow, or blobs; colored glow shadows under bright buttons
- hover lift, scale-up, or shadow growth on controls
- competing accent colors; mixed icon families; the stock icon set every app uses
- a dark palette copied from a dark reference into a light product
- stock imagery disconnected from the product; invented copy printed over real images
- oversized empty spacing; content shrunk to fit more above the fold
- generic template sequencing with repeated feature blocks
- one visual treatment copied onto unrelated surfaces
- two entry points with different names that lead to the same place

## 6. Severity

- **Blocker:** breaks the primary task, misleads, fails essential accessibility, exposes internal content, or fails at a required state or size.
- **Major:** materially weakens clarity, trust, usability, consistency, responsiveness, or performance.
- **Minor:** polish that does not block the experience.

Fix in that order.

## 7. Report

| Location | Issue | User impact | Rule | Suggested fix | Severity |
|---|---|---|---|---|---|

Then conclude with first impression, hierarchy, interaction, copy, accessibility, responsiveness, performance, visual coherence, cross-platform consistency (when relevant), and the ship decision:

- **Pass:** no blockers; coherent and ready.
- **Needs work:** usable, but major or minor issues remain.
- **Blocked:** at least one blocker.

State what was verified, at which sizes and states, and what was not checked.
