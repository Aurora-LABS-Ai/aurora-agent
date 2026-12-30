# Foundation

The core of the skill, shared by every platform. Read `SKILL.md` first. Values here are defaults for projects without their own system; an existing token set always wins, and the job is then to map onto it consistently.

## 0. One behavior on every platform

A component is defined by its behavior, not by where it renders. The same button, field, menu, or message behaves identically in a browser page, a web app, a desktop window, and a phone app, and reads the same tokens.

| Component | Behavior that never changes between platforms |
|---|---|
| Button | rest → hover (pointer only) → pressed → loading (label kept or replaced by a spinner at the same width, repeat taps blocked) → success or error stated in place; disabled looks and behaves disabled |
| Text field | visible label, placeholder only as an example, focus shown on the field itself, validation next to the field after the user leaves it, input kept after an error |
| Toggle, checkbox, radio | the state change is instant and visible; nothing else needed to confirm it |
| Menu, select, sheet | opens from its trigger, one highlight for pointer and keyboard, Esc or swipe closes, focus returns to the trigger |
| Save, add, follow | confirmed by the control changing state (filled icon, new label, new count), not by a separate toast |
| Error message | what happened and what to do next, worded by real cause, never blaming the user for the product's fault |
| Empty state | why it is empty and one way forward |

What platforms may change:

- **Size and density:** desktop controls are 24–28px with 12–14px text; phones use 44–48px targets and 16–17px text; web pages sit between.
- **Input method:** hover exists only with a pointer. On touch, the pressed state carries the feedback, and nothing important hides behind hover.
- **Navigation shape:** sidebar on desktop, tab bar on phones, page navigation on the web.
- **Container for secondary tasks:** popover or menu on desktop, bottom sheet on phones, the same content inside.

If the same feature exists in two front ends (a website and an app), they print the same numbers in the same format, use the same words, and confirm the same way.

## 1. Tokens before values

- Every color, size, radius, shadow, duration, and curve comes from a named token. No one-off literals in components.
- Use three layers, each referencing only the one below:
  1. **Raw ramps:** fixed steps (`gray-0…1000`, `blue-25…1000`, status hues).
  2. **Theme inputs and derived values:** computed from a few inputs (see §2).
  3. **Semantic tokens:** what components read (`text`, `text-secondary`, `surface`, `surface-elevated`, `border`, `ring`, `background-{role}-{variant}-{state}`).
- Components never read raw ramps directly.
- A semantic variant grid prevents token sprawl: `{background|text|border}-{primary|secondary|info|warning|danger|success}-{solid|soft|outline|ghost}[-hover|-active]`. A new component should almost never need a new token.

## 2. Color

**Derive, don't hand-pick.** A theme can be generated from four inputs: `surface` (window background), `ink` (foreground), `accent` (focus, links, selection), and `contrast` (0–100). Two operations do nearly all the work:

- **Ink at low alpha** for borders, hovers, secondary text, and icons. It adapts to whatever sits underneath.
- **Opaque mix of surface toward ink, white, or black** for surfaces that content scrolls under (sidebar, panels, menus, editor).

**Hierarchy comes from alpha, not new grays.** Starting values that work:

| Role | Light | Dark |
|---|---|---|
| Text secondary | ink 65% | ink 65% |
| Text tertiary | ink ~50% | ink ~50% |
| Border subtle / default / strong | ink 5% / 8% / 12% | ink 4% / 8% / 16% |
| Row or ghost hover | ink ~5% | ink ~8% |
| Row or ghost pressed | ink ~12% | ink ~16% |

Reference dark stack: window `#181818`, sidebar `#141414` (darker), panel `#232323`, menu `#2d2d2d`, text `#dfdfdf` (one step off pure white). Light: window `#ffffff`, sidebar `#f6f6f6`, text `#1a1c1f`.

Rules:

- **Dark sinks, light lifts.** In dark themes, recessed areas move toward black and raised areas toward ink. Light themes invert this.
- **One accent.** Focus, links, selection, and accent fills all derive from it. Status hues never mark focus.
- **Semantic colors keep one meaning** everywhere (danger, success, warning, info, diff added/removed).
- **Never use color as the only carrier** of state; pair it with text, icon, shape, or position.
- **Quiet defaults leave room for emphasis.** In repeated rows, chips, and values, keep the ordinary state restrained so the changed or exceptional one can stand out.
- Text on an accent fill: choose black or white by luminance (threshold ≈ 0.18), and check the arithmetic. A mid-value accent (orange, yellow, light green) usually needs dark text, and used as type on a light background it usually fails, so it needs a second, darker `accent-ink` value. Recheck whenever the brand color changes.
- **One job per token.** If a token serves two purposes (text on the accent, and text on a dark selected fill), it breaks the day one of them changes. Split it.
- Translucent floating surfaces sit at ~96% opacity: enough to hint at depth without hurting legibility. Anything content scrolls beneath stays opaque.

## 3. Typography

- Each family has exactly one job, and the boundaries never blur: UI family, optional display family, mono for code, optional content family for long-form reading. More than two families is fine when every one has a distinct job.
- Use size, weight, line height, and color before adding a family.
- Variable fonts allow in-between weights (430, 510, 590). Use them for fine hierarchy in dense UI instead of jumping 400 → 600.
- **Light on dark reads heavier.** On dark surfaces, display and label weights usually step down one notch; body text stays the same.
- Tracking is family- and size-specific. Large display text usually tightens (−1% for serifs to −5% for some grotesks). Small uppercase labels and very light weights loosen slightly.
- Sentence case is the default. All-caps only for short labels with extra tracking, never for primary actions unless the brand requires it.
- Body line height ~1.5; headings tighter (1.0–1.3).

## 4. Spacing, radius, elevation

**Spacing.** Base unit 4px; every value is a multiple. Default scale: `4 8 12 16 24 32 48 64 96 128`. Group with whitespace before adding containers. Keep repeated gaps identical.

**Radius.** One scale, ideally multiplied by a single `corner-radius-scale` so the product can be made rounder or squarer in one place: `2 4 6 8 10 12 16 20 24 full`.

- **Nested radius rule:** inner radius = outer radius − padding between them. A 16px menu with 4px padding gets 12px rows. Corners stay concentric.
- Pill shapes widen horizontal padding by about 1.33×.

**Elevation.** Shadow is geometry plus a neutral black alpha; never tinted.

| Level | Geometry | Light α | Dark α |
|---|---|---|---|
| 100 | `0 1px 2px -1px` | .08 | .20 |
| 200 | `0 2px 4px -1px` | .08 | .20 |
| 300 | `0 4px 8px -2px` | .10 | .36 |
| 400 | `0 8px 16px -4px` | .12 | .30 |

- In dark mode raise the alpha, not the size.
- Floating surfaces add a 0.5px hairline ring in the border color (this is the component's own resting edge, not an interaction ring).
- In dark mode floating surfaces also add `inset 0 0 0 1px border-subtle` so the edge reads against dark backgrounds.
- **No glow in the control's own color.** A wide shadow tinted with a bright button color makes the color look spilled and the button look like plastic. If you can see the color where the button is not, the shadow is wrong. Keep shadows short, dark, and neutral, with at most a 2–3px tinted stop just under the bottom edge.
- **Give filled shapes an edge, not a glow.** A flat color with rounded corners has no edge, so nothing says where the surface stops. A 1px rim (white ~35% along the top, black ~12% along the bottom) over a slight vertical fill reads as a real material.

## 5. State model

- Express state as data or ARIA attributes (`data-state="open|closed|on|off"`, `data-highlighted`, `data-selected`, `data-disabled`, `data-side`, `aria-expanded`, `aria-invalid`) and style from those. The same attribute drives color and motion.
- **One highlight for pointer and keyboard.** Hover and keyboard navigation set the same highlighted state and show the same visual. Keyboard users see exactly what mouse users see.
- Draw interactive fills on a background layer (`::before`) so the fill can fade or settle independently of the label. Labels transition only color and opacity.
- Disabled: ~50% opacity, `not-allowed` cursor, no hover or press styles, and still announced as disabled.
- Open triggers (a button whose menu is open) keep a partial highlight (~60%); selected keeps it at 100%.
- An inline action inside a highlighted row dims the row highlight (~40%) while hovered so the action reads as the target.

## 6. Focus, hover, press

### Focus: no outer rings

Forbidden on any control, in any state: an outline, ring, halo, glow, or stroke drawn **outside** the component's box, including `outline-offset` greater than 0 and spread box-shadows.

Required: every focusable element shows a clearly visible `:focus-visible` state built from the component itself. Use **one edge signal at most, plus a surface or text change**:

| Component | Focus treatment |
|---|---|
| Rows, list items, menu items, ghost buttons, segmented options | the highlight layer appears (same one hover uses), text steps up |
| Inputs, selects, text areas | existing border takes the ring color, plus a faint fill tint |
| Solid and outlined buttons, badges, chips | the component's own border (transparent at rest if needed) takes the ring color, or the fill changes |
| Sidebar and nav items | fill and text change |
| Checkbox, radio, switch | border color plus fill or thumb change |

Constraints:

- **Never stack two strokes.** An inset shadow next to a colored border renders as a heavy ring hugging the box, which is the forbidden ring drawn inside. Removing a halo and drawing a thicker stroke is not a fix.
- The `ring` token is the focus color and nothing else, and it must out-contrast the resting input border on the same surface. The focused state must differ from the unfocused state by at least **3:1** in the changed pixels (WCAG 1.4.11). Focus must not be fully hidden by sticky headers or overlays (WCAG 2.4.11).
- Show it on `:focus-visible` only; a pointer press clears it.
- Component libraries ship outer rings by default (for example shadcn's `focus-visible:ring-*`, invalid-state halos). Strip them from every primitive when adopting the library, and from every new component added later.
- A thin resting hairline that belongs to the component (dialogs, menus, avatar stacks) is not an interaction ring; leave it.
- Judge 1px edges at 2–3× device scale on a cropped element. A 1× screenshot cannot show whether a fix worked.

### Hover

- Change color, fill, or opacity. Fast (~150ms).
- The control itself never lifts, jumps, grows a shadow, or scales up. A background layer may settle from `scale(.98)` to `1` as it appears; that is the most motion hover gets.
- Hover never reveals information unavailable to touch or keyboard users. Gate hover styles with `@media (hover: hover)`.

### Press

- Switch the fill to its `-active` token. An optional press scale for the background layer: `.98`. If the whole control shrinks, scale by width so wide rows barely move: ≤80px → .96, ≤150px → .97, ≤220px → .98, >600px → .995, otherwise .985. Off by default in desktop apps.

## 7. Motion contract

Motion explains change, location, hierarchy, or feedback. It is short, decelerating, and mostly invisible.

**Curves**

| Token | Value | Use |
|---|---|---|
| `ease-enter` | `cubic-bezier(.19, 1, .22, 1)` | anything appearing |
| `ease-exit` | `cubic-bezier(.8, 0, .4, 1)` | anything leaving (accelerates away) |
| `ease-move` | `cubic-bezier(.65, 0, .35, 1)` | relocation, switch thumbs |
| `ease-enter-snappy` | `cubic-bezier(.23, 1, .32, 1)` | short reveals, cross-fades, value glides |
| `ease-basic` | `ease` | hover color and opacity |

**Durations:** 150ms basic (hover, color, small flips) · 200ms cross-fades · 300ms larger reveals · up to 600ms only for modal-scale entrances.

Rules:

- **Exits are shorter than entrances,** about half to two-thirds: menu 150 → 100, popover 350 → 200, select 300 → 200, modal 600 → 300.
- Define entrance and exit together, named as pairs by direction (`open-slide-down-fade` / `close-slide-up-fade`).
- Floating surfaces grow from their trigger: `transform-origin` is the anchor side. Typical enter: `scale(.95) → 1` plus fade.
- **Interrupted transitions continue from where they are**; they never restart.
- **No first-paint animation.** Render once with transitions off, then enable them (`data-transitions-ready`). Nothing slides in from zero height on load.
- Motion follows direction: staggers and origins flip when a surface opens upward.
- Staggers are tiny (16–60ms). Distances are a few pixels (a modal rises 20px).
- **Reduced motion is part of every component,** not a global afterthought: `@media (prefers-reduced-motion: reduce)` and a JS flag both set duration to 0.
- Looping or auto-playing media longer than 5 seconds needs a pause control (WCAG 2.2.2), and decorative media is `aria-hidden`.
- Use a small, repeated motion vocabulary. Unrelated animation tricks read as noise.
- **Things that must look like one movement come from one number.** Two animations with the same duration and curve still drift apart by a frame. Drive the moving pill, the item widths, the label reveal, and the color change from one controller's progress value.
- Every transient state (a "placing order" cover, a 1-second loader, a sheet mid-transition) is a real screen. Screenshot it during the moment it is up.

## 8. Accessibility numbers

- Text contrast ≥ 4.5:1; large text (≥24px, or ≥18.7px bold) ≥ 3:1; UI component boundaries and state indicators ≥ 3:1.
- Pointer targets ≥ 24×24px or spaced so a 24px circle fits (WCAG 2.5.8). Touch-first surfaces: 44px.
- Semantic elements: real `<button>`, `<a>`, `<input>`, labelled controls, landmark regions, headings in order.
- Full keyboard path with logical order; Esc closes the topmost layer; focus returns to the trigger.
- When a visual control cannot carry semantics (custom slider, canvas), pair it with a visually hidden real control that takes focus and announces value and position through a polite live region. The visual layer is then free to animate.
- Alt text for meaningful images; empty alt for decorative ones.
- Reserve space for media and async content to prevent layout shift.

## 9. Dark surfaces

- Dark is designed, not inverted. Build depth with surface steps (§2), not glow.
- Borders on dark can carry a faint cool tint instead of pure white alpha when the brand allows; it reads less flat.
- Background can be anywhere from pure black to ~`#181818`; pick one and step from it.
- Do not make every control glow. Glass, grain, or texture are optional materials and must be applied as a system (same texture on primary button and popovers), never one-off.
