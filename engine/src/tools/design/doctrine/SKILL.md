---
name: surface-philosophy
description: Design, build, write, and audit user-facing surfaces with professional, real-world judgment. Use for websites (landing, product, pricing, commerce, portfolio), desktop and web apps (Tauri, Electron, dashboards, editors, admin panels), mobile apps (Flutter, React Native, native), components, forms, settings, onboarding, search and filters, design tokens and themes, UI copy, motion, accessibility, and UI review or QA. One shared behavior core plus short platform files for web, desktop, and mobile.
compatibility: Agent Skills-compatible design and coding agents working with frontend code, screenshots, design systems, UX writing, and user flows.
metadata:
  author: alvanworld
  version: "6.0.0"
---

# Surface Philosophy

A surface is the visible, verbal, and interactive expression of a product. Design for the real product, real content, real states, and the full journey, not for one attractive screenshot.

The aim is professional judgment as it is practiced on shipped products, not a checklist. Every rule here comes with its reason so it can be applied to cases it does not name.

**One product behaves one way everywhere.** A button gives the same feedback in a browser page, a web app, an Electron or Tauri window, and a phone app: the same states, the same order of feedback, the same words, the same tokens. What changes between platforms is only what the hardware forces: size and density, pointer versus finger (hover exists or it does not), keyboard availability, and navigation shape. The core lives in `references/foundation.md`; the platform files describe only those differences.

## 1. Load what the task needs

Every build, redesign, or review starts with `foundation.md`. Then add the file for where the surface lives. A product can span several platforms; the shared behavior must match across them.

- **Web page:** read to be persuaded or informed. Marketing, product, pricing, docs, portfolio, storefront pages.
- **Desktop app UI:** used to get work done with a pointer and keyboard. Desktop apps (Tauri, Electron, native), web apps, dashboards, editors, admin panels, tool panels.
- **Mobile app UI:** used with a thumb on a phone. Native or cross-platform apps (Flutter, React Native, SwiftUI, Compose) and phone-first web apps.

| Task | Read |
|---|---|
| Any build, redesign, or styling work | `references/foundation.md` |
| Web page | `foundation.md` + `references/web.md` |
| Desktop app UI | `foundation.md` + `references/desktop.md` |
| Mobile app UI | `foundation.md` + `references/mobile.md` |
| Search, filtering, catalog, or comparison on any platform | also `references/web.md` §8 |
| Words on screen | `references/writing.md` (re-read it before writing each screen's copy) |
| Review, QA, or release check | `references/audit.md` + the platform file |

Do not claim a rule or reference was followed if it was not read or verified.

## 2. Classify before designing

- **Audience:** who actually uses or evaluates the surface.
- **Platform and surface:** web page, desktop app, or mobile app (or several); which screen, state, or flow.
- **Job:** persuade, orient, explain, compare, confirm, warn, recover, or unblock.
- **Primary outcome** and the one **primary action** that advances it.
- **Required evidence:** what the user must see to trust the claim or decision.
- **Connected decisions:** which choices affect each other and must stay comparable.
- **Constraints:** existing tokens, components, brand, content, platform, and technical limits.

## 3. Authority order

When rules compete:

1. Existing product and repository reality (its tokens, components, conventions).
2. Explicit user or brand requirements.
3. Accessibility, clarity, coherence, and truthful behavior.
4. Surface job and audience.
5. Defaults in these references.
6. Decorative treatment.

A default in these files never justifies overwriting a working product system. If the project has tokens, map to them; do not invent a parallel set.

## 4. Core rules

1. **Strategy before styling.** Understand the user problem, content, and flow before choosing a visual treatment.
2. **Design the system, not one screen.** Components must survive long and short copy, missing data, bright and dark media, loading, errors, and every supported size.
3. **One dominant element per area.** Hierarchy reduces decisions. Related information and related controls stay close.
4. **Design for retrieval.** People scan for a specific answer, object, status, or action. Make targets findable before anything has to be read in full.
5. **Make decisions easier, not screens emptier.** Keep interdependent choices together and show real consequences. Hiding relevant information is not simplification.
6. **Restraint is the default.** Add motion, gradients, glass, shadow, cards, badges, icons, or color only when they carry meaning, hierarchy, feedback, or identity.
7. **No outer interaction rings.** Never draw a detached outline, ring, halo, glow, or extra stroke outside a control on hover, focus, focus-visible, active, or selected. Keyboard focus is still mandatory and must be clearly visible, built from the component itself: its highlight layer, fill, own border color, text or icon change, or inversion. One edge signal at most; never two stacked strokes. Full spec in `foundation.md` §6.
8. **Every action gives feedback.** Design default, hover, focus, pressed, selected, disabled, loading, success, error, empty, and partial states where they apply.
9. **Stay coherent.** One name per concept, consistent repeated facts, deliberate missing-data states, no dead controls, no contradictory messages.
10. **Accessibility and performance are design requirements,** decided with the surface, not added after polish.
11. **Psychology must help the user.** Defaults, urgency, progress, and comparison only when honest.
12. **Make identity specific to the product world.** Assets, type, color, language, and proof should make the audience and context believable; a generic template stack, stock icon set, or default kit look is not identity.
13. **Take structure from references, never their palette.** A dark reference does not make a light product dark. Borrow layout, sizes, and behavior; take color, type, and depth from the product's own tokens.
14. **Never state behavior the product does not have,** and never build against mock data and call it done. A fallback that hides a failure is a failure.

## 5. Think like a senior designer

The difference between junior and senior work is rarely polish. It is which problem was solved.

- **Simpler-looking is not easier.** Showing less at once can move the work elsewhere: one page per filter looks clean and costs seven taps, hides earlier choices, and breaks decisions that depend on each other. Judge by how easy the decision is, not how empty the screen is.
- **Say what is read first.** If you cannot name the first, second, and third thing on a card, the user cannot either. One element leads, one carries weight, everything else steps back.
- **The first view does not need to hold everything.** Everybody scrolls. It needs to be worth continuing. Cramming more above the fold by shrinking images and text is a junior instinct.
- **Show the consequence before the commitment.** "Show 41 homes", a count on each option, the total next to the button. People should not have to act to find out what acting does.
- **Design for real data, not the ideal photo.** Text off the picture so any upload works; long names, missing values, zero results, the first-time user with no content.
- **When there is no right default for everyone, give the choice** (cards or list), and remember it.
- **Match the control to the intent.** Visible options for a known small set, a slider to explore, a field for an exact value, a stepper only to nudge a value you already have.
- **More information is only better while it helps the decision.** The most informed version is also the busiest. Add a detail only when you can name the decision it helps.
- **Copying a screen gets you that screen. Understanding why it works gets you every other screen.** Extract the reason from any reference before using it.

## 6. Decision order

Objective → audience and platform → content architecture → hierarchy → connected decisions, interaction model, and states → tokens and brand expression → responsive and accessibility → performance → decorative polish. Do not reverse it.

## 7. Workflow

1. **Inspect** the relevant files, existing tokens and components, neighboring screens, and the rendered UI when available.
2. **Brief internally** using §2.
3. **Load** the references from §1.
4. **Build real behavior** with real content and existing components, not a visual shell.
5. **Verify the rendered result** against real data, at the sizes the platform supports, in every relevant state including transient ones, in light and dark when supported, and with the keyboard or screen reader. Look at the kit and at least three real screens side by side: design faults usually live in the tokens and shared components, not in one screen.
6. **Audit** with `audit.md`. Fix blockers, then major issues, then polish.
7. **Report truthfully:** what changed, why, what was verified, and what was not.

## 8. Ship standard

A finished surface feels intentional because its strategy, content, hierarchy, interaction, and identity agree. It shows no builder shortcuts, placeholder thinking, copied visual habits, or decoration without a product reason.
