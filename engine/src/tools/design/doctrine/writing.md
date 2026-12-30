# Surface writing

For every word a user sees: marketing, product UI, forms, pricing, onboarding, settings, states, notifications. The same words appear on every platform the product runs on. Classify the audience, surface, and job in `SKILL.md` first.

## 1. Core rules

- Write to the actual user, never the builder or the prompt author.
- Put the most useful meaning first, and write for scanning.
- One name per concept, everywhere, on every platform.
- Be specific. Copy that could describe any competitor says nothing.
- Remove words that repeat what the interface already shows.
- **Never state behavior the product does not have.** "Checkout fills it in for you" must be true today.
- **Do not explain the business's rules to the user.** "You can review it from the order once it is delivered" is policy narration. Show the action where and when it is available, or say nothing.
- **Never invent content.** No placeholder headlines over real banners, no made-up counts, labels, or urgency. Show what the data says, and design a state for when it says nothing.
- Do not fix structural confusion with more copy. Check grouping, placement, and signifiers first.
- Keep strings localizable: no text in images, no sentences built from fragments, room for 30–40% longer translations.

## 2. By surface

**Marketing.** Lead with the user's outcome, support claims with evidence next to them, give one next step, no feature dump in the hero.

**Product UI.** Direct task language, short stable labels, no landing-page voice inside the app, no explaining what a control already makes obvious.

**Pricing and billing.** What changes between options, the billing period, the recurring cost, renewal and cancellation terms, and the consequence of each choice. No hidden fees, false scarcity, or misleading savings.

**Onboarding.** Ask only for what is needed now, and give the reason in one sentence that says what it does for the user ("Confirming helps us show products that can reach you"). Show real progress. Keep work through sign-up.

**Forms.** Visible labels, format hints only when needed, optional fields marked, rules shown before typing ("At least 8 characters, with a number or symbol"), validation next to the field, input kept after errors.

**Settings.** What each choice changes, when it takes effect, and how to undo it. Destructive or costly actions confirmed specifically ("Delete 3 projects", not "Are you sure?").

## 3. Actions

Start with a verb and name the result: `Save changes`, `Add to cart`, `Show 41 results`, `Start free trial`, `Download report`.

- Avoid `OK`, `Submit`, `Yes`, `Apply`, and `Continue` when the next step is not obvious.
- When a reliable count exists, put it in the action: `Show 41 homes`. Never invent one.
- The label states the current state when it toggles: `Added to Watchlist`.
- Links that leave the app say so ("opens in browser").
- Clear, never aggressive. No all-caps primary actions.

## 4. Labels, badges, numbers

- A badge says one thing: `20% off`, not `20% off discount`.
- Eyebrows and small labels carry real information (category, status, count, release). If removing it changes nothing, remove it.
- Numbers have context: "459 of 1,557", "3+ bedrooms", "More than 10 available".
- Filter semantics are exact: `3+` means at least three; `Exactly 3` and `2–4` are different.
- One format per value type across every front end: currency, decimals, dates, times, time zones. The website and the app print the same price the same way.
- A moved feature is announced once where it used to be ("Messages are now in the top right"), dismissible.

## 5. Titles and supporting text

- Titles identify the thing. Do not put changing values in a title.
- Supporting text helps understanding; it does not compete with the title.
- A search placeholder says what search covers ("Search products and brands"), and only what it really covers.

## 6. Proof

Put proof next to the claim or decision it supports: ratings, real customer metrics, real testimonials, certifications, usage numbers. Social proof as a bold short phrase plus a plain fact, from real counts only.

## 7. States

| State | Say | Instead of |
|---|---|---|
| Loading | what is happening: `Uploading 3 files…`, `Searching…` | `Loading…` |
| Success | what completed: `Changes saved` (or show it in place and say nothing) | `Success!` |
| Empty | why it is empty and the next useful action | `No data` |
| No results | the query, a correction if available, a way out | `Nothing found` |
| Error | what happened and what to do next | a raw code |
| Warning | the consequence, what is affected, when, and the protective action | manufactured urgency |
| Missing data | a deliberate fallback | `null`, a blank, a stray dash |

**Errors are worded by their real cause.** A network failure, a server failure, a validation problem, and the product's own crash are different messages. Do not tell people to check their connection when the product's address is wrong, and do not tell them to retry something that will fail the same way. Raw error codes only where the audience needs them (developer tools), and then next to plain words.

**Tone of empty and error states** is calm and specific. "Oops!" and "Add some!" are a casual app's voice; match the product.

## 8. Ethical psychology

- **Defaults:** safe defaults for common low-risk choices. Never preselect consent, paid extras, or harmful actions.
- **Progress:** real progress only. No invented steps or fake completion.
- **Reciprocity:** give value before asking for commitment.
- **Endowment:** keep work people made before sign-up. Never fabricate work to trap them.
- **Loss aversion and scarcity:** explain real risk only. No invented deadlines, counts, or losses.
- **Contrast:** compare like with like, without hiding cheaper options.

## 9. Redundancy

Remove copy that only repeats visible context: `Price` beside an obvious price, a tooltip repeating its label, a badge restating the paragraph below, an eyebrow duplicating the heading, two sections making one claim, a subtitle that every card would otherwise repeat (say it once at the section). Do not remove a label if that makes the interface ambiguous or inaccessible.

## 10. Hard fails

Rewrite or remove: AI self-reference, builder-facing narration, prompt residue, TODO text, lorem ipsum, fake values presented as real, invented headlines or counts, raw schema or field names, contradictory badges or statuses, dead actions rendered as controls, vague buttons, placeholder-only instructions, errors without recovery, errors that blame the wrong cause, empty states with no path, fabricated urgency, deceptive preselection, hidden cost or consequence, claims about behavior the product does not have, and generic filler that fits any product.

## 11. Tone by context

Marketing: sharp, benefit-led. Controls: concise, direct. Onboarding: warm, clear. Errors: calm, useful. Billing and settings: precise. Technical surfaces: exact. Confidence comes from specifics, not hype.

Every word should help the user understand, decide, act, or recover.
