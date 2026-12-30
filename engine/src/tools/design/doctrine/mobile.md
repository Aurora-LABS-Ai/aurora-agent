# Mobile app UI

For surfaces used with a thumb on a phone: native and cross-platform apps (Flutter, React Native, SwiftUI, Compose) and phone-first web apps. Read `foundation.md` first: component behavior is defined there and a button here gives the same feedback as on desktop or the web. This file covers only what a small screen and a finger change: size, navigation, sheets, gestures, and which actions are on screen. For catalogs, search, and filters also read `web.md` §8.

## 1. Bigger, not smaller

The instinct is to shrink the desktop design. That is wrong. iOS body text is 17pt; macOS is 13pt. Type and spacing stay the same as desktop or grow on a phone.

- Body 16–17, secondary 14–15, captions ≥ 12. Nothing below 12.
- Touch targets ≥ 44pt (iOS) / 48dp (Android), including the padding around a small icon.
- Support system text scaling to at least 200% without clipping.
- The consequence: where a desktop dashboard showed five things at once, a phone screen has room for roughly one. **Cut content before shrinking anything.**

## 2. Navigation

**Bottom tab bar, three to five destinations.** Five is the ceiling; three or four is better.

- The active tab gets a filled pill behind icon and label; resting tabs are icon and label only, no container.
- When the active item expands, it hugs its content and the resting items share the remaining space. The naive version (active item `flex: 1`) leaves a hole and bunches the rest.
- The pill's position, the item widths, the label reveal, and the color change are driven by one animation value, or they drift.
- A floating pill bar is optional. The app's main action can break out of it as its own round button: "create" for an app where people make things, "search" for a shop.
- Use the product's own glyphs where identity matters; the stock house, shop, bag, and person icons read as every other app.

**When there are too many destinations for a bar,** the desktop sidebar becomes the home page: recent items as a horizontal row at the top, the destinations as a list with counts or badges on the right so it does not look lopsided, and the bottom freed for a large search field and one action.

**Top bar actions are contextual.** Each screen chooses its own (notifications and more on an overview; share and more on a detail screen, with a round back button). There is no single fixed top bar.

**Scroll behavior (quick return):** scrolling down collapses the header (the logo row goes, search pins with the cart or main action) and hides the tab bar; any small pull up brings them back. On results, a small pull brings back the filter chips first.

A detail screen belongs to the tab it was reached from, whatever opened it.

## 3. Layout: one direction per section

A desktop dashboard runs in two directions at once (columns and rows). On a phone, each section picks one: stack vertically, or scroll horizontally off the edge. Never both in one section.

- A horizontal row signals "more" by letting the next card bleed off the right edge.
- A grid that is also a carousel breaks the rule.

## 4. Building blocks

Apart from floating bars and buttons, an app is made of four things: **cards, text and links, images, and inputs.** Cards group content where desktop would use whitespace.

- **Never nest a card inside a card.** It stacks padding on padding and cramps everything. Inside one card, group with whitespace and hairline dividers.
- Not everything is a card. A page made of nothing but white cards on grey reads as a kit, not a product. Identity the user earned or chose (a membership tier, a profile) belongs on the surface itself, such as the header, not in one more card.

## 5. One screen does one thing

The home screen is the exception. Otherwise settings is settings, and the editor is the editor. No "recent" or "suggested" strip above the thing the screen exists for. A new task gets a new page or a sheet, not a rearranged version of the current one.

## 6. Bottom sheets keep people in context

When a task belongs to the current screen but there is no room for it, use a sheet instead of navigating away: pickers (variant, quantity, address), sort, filter, share, sign-in prompts, confirmations.

- Title, optional search, the options, and only two actions (close and confirm), or none when picking applies immediately.
- Any height; dismiss by dragging down or tapping the scrim. While the sheet is up, the screen behind can scale down slightly and dim.
- The rest of the screen's chrome (tab bar, floating actions) gives way while the sheet is up.
- A message bar raised from inside a sheet draws behind the sheet. Show the confirmation in the sheet, on the row that changed.
- One centered dialog only for a decision that must interrupt (destructive confirmation). Everything else is a sheet.

## 7. Gestures

Swipes are everywhere and people rely on them once taught. Every gesture also needs a visible control, because a gesture nobody discovers is a feature nobody has.

- **Swipe back:** the incoming screen slides over while the previous one moves left by about 35% (parallax), and reverses on the way back.
- **Long press is the right-click:** blur or dim the rest of the screen, slightly scale the pressed item, show its actions next to it. The destructive action is last and in the danger color. A live preview is the richer version.
- **Pull to search** at the top of a list, and pull to refresh where data changes.
- Motion values (the parallax, sheet springs) live in the motion tokens, not in a screen.

## 8. Actions come and go

There is not enough room for every action all the time.

- Opening an editor hides the tab bar and brings in that task's actions (formatting at the bottom, share at the top).
- A detail or product screen swaps the tab bar for a bottom action bar (price and the main action).
- After adding to the cart, the buy bar turns into the line's quantity stepper and "Go to cart" in the same place, instead of a separate toast or corner button.
- A sheet reduces everything to close and confirm.
- Each step of a flow shows only that step's action.
- How actions animate in and out is half of how the app feels.

## 9. Empty states

The designed screen is full of content; the first-time user sees none. Two kinds of empty need different treatment:

- **First use (nothing exists yet):** one full-screen state that points at the main action, plus at most one small dismissible tip. Not an empty card per section, which gives three competing invitations.
- **No results:** a plain acknowledgement of the query, a correction when the backend can offer one, and an action that leads out (clear, broaden, browse).
- **Empty cart, list, or inbox:** one sentence and one way forward. Never a dead end with only the back arrow.
- One shared empty-state component, extended per screen, not one-off versions.

## 10. Feedback and accounts

- **Confirm in place:** the heart fills, the chip turns active, the count changes, the button label states the new state. A message only when there is something to decide or something failed.
- A signed-out action that needs an account opens a **sign-in sheet over the page**. After signing in, **complete the interrupted action and return to the same place**, filters and scroll intact. Carry guest choices (cart, address, region) into the account.
- Sign-up: email and name first, password as its own step with the rule shown before typing, the legal line next to the committing button. Errors are announced to screen readers and focus moves to the first invalid field.
- Two entry points with different names must lead to different places.

## 11. Forms on a phone

- Group a form's fields in one surface with hairline dividers, not one boxed input after another on a grey page.
- The whole row is the tap target, not just the text line.
- Right keyboard type per field (email, phone, number), autofill hints, and a sensible return key. Submitting closes the keyboard.
- Prefill what the app already knows (remembered from the last order, or from the account), and say so only if it is true.
- Peers look like peers: options of the same kind (delivery, payment, address) use one pattern.
- Unavailable options never own the top of the screen; the total sits next to the action that commits to it.
- Follow the order people decide in. In checkout, ask first (or follow the owner's order) before laying out the steps.

## 12. Platform and system

- Respect safe areas. Content that scrolls under the status bar needs a surface behind it.
- Follow platform conventions where people expect them: back behavior, sheet grabbers, haptics on commit, system share sheet, system date pickers.
- Name every input and control in the accessibility tree; check the tree, not only the pixels. A field wrapped in a label widget may still be announced as "edit box" until label, field, and help line are merged into one node.
- Contact actions (mail, phone, links) need a fallback when no handler exists (copy and say so).
- Keep 60/120fps: animate transform and opacity, size images to their display size, avoid layout work during scroll.

## 13. Verify

- On a real device or emulator, against the live API, never against mock data.
- At a small phone (~360dp), a large phone (~430dp), and a tablet if supported; at 200% text size; in light and dark.
- Screenshot every transient state (loading covers, sheets mid-open, confirmation moments) while it is up.
- Tap the edges of every control, not only the middle.
