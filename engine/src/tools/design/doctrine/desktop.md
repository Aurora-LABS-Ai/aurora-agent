# Desktop app UI

For surfaces used to get work done with a pointer and keyboard: desktop apps (Tauri, Electron, native), web apps, dashboards, editors, admin panels, tool panes. Read `foundation.md` first: component behavior is defined there and is the same here as in a browser or phone app. This file covers only what a pointer, a keyboard, and a large window change: density, sizes, shell layout, and desktop-native conventions. The numbers are proven defaults for a dense, calm, native-feeling app; an existing system wins.

## 1. Density

Desktop apps are denser than websites. Body text is smaller, rows are tighter, and nothing is decorated.

| Role | Size / line height | Weight |
|---|---|---|
| Meta, badges | 11px / 1.33 | 400–590 |
| Menus, dense rows | 12px / 1.43 | 400 |
| Control labels | 13px / 18px, tracking −0.08px | 510 |
| Tooltip | 13px | 430 |
| Body, editor, composer | 14px / 1.5 | 400 |
| Emphasis | 16px | 510–600 |
| Headings sm / md / lg / page | 18 / 20 / 24 / 28px | 600, tight tracking |

- Use the OS UI font by default (`-apple-system, "Segoe UI", system-ui`), let users override it, and keep a separate mono and optional long-form content font.
- Variable in-between weights (430, 510, 590) give fine hierarchy without jumps.

## 2. One control size ladder

Buttons, inputs, selects, and segmented controls share one ladder, so anything placed in a row lines up.

| Size | Height | Side padding | Font | Icon | Radius |
|---|---|---|---|---|---|
| 3xs | 20 | 6 | 12 | 14 | 6 |
| 2xs | 22 | 6 | 12 | 14 | 6 |
| xs | 24 | 8 | 14 | 16 | 6 |
| sm | 26 | 8 | 14 | 16 | 6 |
| **md (default)** | **28** | **10** | **14** | **18** | **6** |
| lg | 32 | 12 | 16 | 18 | 8 |
| xl | 36 | 12 | 14 | 18 | 8 |
| 2xl | 40 | 14 | 14 | 18 | 10 |
| 3xl | 44 | 14 | 14 | 20 | 12 |
| 4xl | 48 | 16 | 16 | 20 | 12 |

- Pill variants scale side padding by 1.33.
- Icon-only buttons are square: width equals height, no side padding.
- Icons pull 1–2px toward the edge when paired with a label so the label looks centered.
- **Optical alignment:** a ghost button at the start or end of a row shifts outward by its own padding so its label or icon lines up with the text above it, not its invisible box.
- Desktop pointer targets can be 20–28px because pointers are precise, but never below 24×24px of hit area (pad the hit area if the visual is smaller).

## 3. App shell

- **Title bar** ~44px; toolbars 46px, 36px compact, 40px for panes. Drag regions on empty chrome only; every button inside is marked no-drag.
- **Sidebar** resizable, default ~275px, clamped between 240px and `min(520px, 100vw − 320px)`. Recessed surface (darker in dark mode, tinted in light), separated by a hairline or surface step, not a heavy border.
- **Side panes** resizable, minimum ~200px, maximum ~60% of the window.
- **Reading column** for chat or documents: max ~800px, gutters 16–20px.
- Respect OS differences: window controls position, title bar height, and font rendering differ on Windows and macOS. Test on the platforms you ship.
- Pin controls that leave a view (back, close) so they never scroll away.

## 4. Surfaces

| Surface | Treatment (dark reference) |
|---|---|
| Window | base surface `#181818` |
| Sidebar | recessed, `#141414` |
| Panel | raised, `#232323` |
| Editor | slightly raised, `#282828` |
| Menu, select list | elevated `#2d2d2d`, 0.5px hairline in the border color, shadow 400, inset subtle edge |
| Popover | elevated at 96% opacity |
| Tooltip | inverted on light (`#1a1c1f` with white text), raised gray on dark |

Light mode mirrors this: window white, sidebar `#f6f6f6`, menus white with shadow and hairline.

## 5. Menus

- Container: radius 16px, padding 4px, min width `min(300px, available)`, max height `min(available, 1200px)`, scrolls inside, collision-aware placement.
- Rows: 12px text, padding 5×8px, icon-label gap 6px, radius 12px (nested radius rule).
- **Desktop menus open instantly,** like native menus. Animate only purpose-built pickers.
- Highlight: one `::before` pill shared by hover and keyboard, settles `scale(.98 → 1)` over 150ms; pressing pushes it back to .98.
- Keyboard: arrows move, typeahead jumps, Enter or Space selects, Esc closes, → opens a submenu, ← closes it. Focus returns to the trigger.
- Danger rows use the danger text color and a danger-tinted highlight, and come last.
- Disabled rows: 50% opacity, no highlight.
- Descriptive variant (a description line per row): rows ≥ 44px, 13px text, radius 20px.
- An inline action inside a row dims the row highlight to 40% while hovered.
- The trigger's chevron goes from 75% to full opacity while its menu is open; the trigger keeps a 60% highlight.

## 6. Tooltips

- 2px from the trigger, 8px collision padding.
- 13px, weight 430, padding 5×12px, radius 16px (squircle where supported), tracking −0.15px.
- Name the control or add the shortcut. Never repeat the visible label. Never hold information needed to use the control.
- A control that needs a tooltip before anyone understands it needs a label instead.

## 7. Floating surfaces

| Surface | Enter | Exit | Transform |
|---|---|---|---|
| Menu | instant (or 150ms) | instant (or 100ms) | scale .95 → 1, fade |
| Select list | 300ms `ease-enter` | 200ms `ease-exit` | scale .95 → 1, fade |
| Popover | 350ms | 200ms | scale .95 → 1, fade |
| Important picker | 320ms `ease-enter-snappy`, 30ms delay | short | scale .98 → 1, fade |
| Modal (wide window) | 600ms | 300ms | rise 20px, fade |
| Modal (narrow window) | 600ms | 300ms | becomes a bottom sheet: slide up 100%, no fade, top corners rounded, max height 92% |
| Backdrop | 600ms | 400ms | opacity; dim `rgba(0,0,0,.3)` light, `.5` dark |

- Origin is the trigger side. Interrupted transitions continue from where they are.
- Modals: centered, max width ~450px for confirmations, focus trapped, Esc closes, focus returns to the trigger.
- **An invalid action shakes the dialog** (400ms) instead of closing it or doing nothing.
- A view switch inside a panel morphs the panel height (320ms `ease-enter`) while the rows cross-fade with tiny staggers (16 / 40 / 56ms), reversed when the panel opens upward.

## 8. Controls

**Buttons**

- Variants: solid (primary action), soft, outline, ghost (toolbar actions, rows). One solid primary per area.
- The fill lives on a `::before` layer: hover fades it in, press switches to the active token. Labels only change color and opacity, 150ms.
- Selected toggles keep the fill at 100%; open triggers at 60%.
- No press shrink by default on desktop.

**Inputs and selects**

- Same height as buttons of the same size, so a field and its button align.
- Placeholder in tertiary ink, never a label. Visible label above or beside.
- Focus: border takes the ring color plus a faint fill tint (no ring outside).
- Invalid: the border or an inset 1px edge takes the danger color, with the message next to the field. Not a halo.

**Segmented controls**

- A track with the same radius rule as its options (option radius = track radius − track padding).
- The selected option is a raised thumb; unselected options are secondary ink, hover shows a half-strength highlight and emphasis ink.
- Ghost variant: no track, the selected option takes a tertiary surface.

**Switch, checkbox, radio**

- Switch: track color transitions 175ms linear with 50ms delay; the thumb travels 250ms on `ease-move`.
- Checkbox 18px, radius 4px; checked fills with ink; hover darkens the border; disabled uses a quiet surface.
- In menus, checkbox and radio indicators sit at the end of the row when the row label is the main content.

**Sliders and continuous inputs: preview, then commit**

- Dragging, hovering, or scrolling changes a preview value; only release, Enter, or click commits. Cancel or pointer leave restores the committed value.
- A press becomes a drag after ~4px of movement. Mouse wheel: one step per ~30px of accumulated delta, reset after 160ms idle or a direction change.
- Clicking a stop glides there (300ms `ease-enter-snappy`). Endpoint labels can appear after a 150ms hold.
- The thumb may grow slightly on hover or press (~1.14×) with a stiff spring; it settles with a softer one.
- **Combine settings that are really one axis** (model plus effort becomes one "power" control) instead of two dropdowns.
- Pair the visual slider with a hidden real control for keyboard and screen readers (see `foundation.md` §8).

## 9. Lists, trees, and data views

- Rows are the unit. Group with alignment, dividers, and column edges before adding cards. No cards inside cards.
- File trees: folders first, then names in locale order; load only expanded folders; keep the old entries on screen while refreshing (never blank or flicker); remember expanded folders, selection, scroll, and filter per root; reveal the active item by expanding its ancestors.
- Tables: sticky header, right-aligned numbers, tabular figures, row hover highlight, selection with keyboard.
- Loading: skeletons in the real layout's shape, or keep the previous data with a subtle progress cue. A spinner alone only for actions under a second.
- Mark figures as updating the moment an input changes, not when the request leaves. A stale total next to an enabled action is a bug.
- Streaming text reveals word by word (~700ms); stop and copy controls stay available.

## 10. Keyboard

- Every action reachable by keyboard, with shortcuts for frequent ones, shown in menus and tooltips.
- Tab order follows the visual order. Esc closes the topmost layer. Arrow keys inside composite widgets (menus, lists, segmented controls, tabs, grids), Tab between them.
- Focus is visible on every element (`foundation.md` §6) and never lost after a dialog closes or an item is deleted.

## 11. Verify

- Check at the minimum window size you support, a typical laptop width (~1280–1440), and a large monitor.
- Check light, dark, and high contrast when supported, and at 125–150% OS scaling.
- Walk the main flow with keyboard only.
