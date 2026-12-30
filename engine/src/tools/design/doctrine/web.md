# Web pages

For pages people read to be persuaded or informed: marketing, product, pricing, docs, portfolio, storefront. Read `foundation.md` first: component behavior, tokens, focus, and motion are defined there and do not change here. This file covers only what is specific to pages. §8 (search, filtering, catalogs) applies on every platform.

## 1. Pick an archetype

- **Systematic SaaS:** precise, product-led, restrained, evidence-heavy.
- **Dark technical SaaS:** near-black surfaces, technical fluency, live product and code proof.
- **Cinematic brand:** photography-led, atmospheric.
- **Playful editorial:** authored illustration, expressive composition, controlled per-section color.
- **Premium commerce:** product reality, strong imagery, clear buying facts, trust signals.
- **Calm-tech:** quiet interface, soft atmosphere, little visual noise.
- **Dark portfolio:** atmosphere first, minimal controls, strong display type; does not push conversion.
- **Art-object:** experimental, GPU-rendered storytelling. Only when the loss of accessibility and SEO is an accepted trade.

Do not mix archetypes casually. Existing brand direction wins.

**Using references.** Collect a reference per problem (hero, proof, navigation, pricing), extract the structural idea, combine only what serves this product, reduce it back to a wireframe, then apply the product's own identity. The result should feel like one product, not a collage. The common premium grammar (pill eyebrow, two-line headline, two-line subcopy, CTA pair, floating nav, big-number stats) is table stakes now; identity comes from assets, type pairing, and specific proof.

## 2. Page structure

- **Hero:** optional announcement bar (one line, ends in a link) → eyebrow that carries real news or category → one headline → one or two lines of subcopy → primary action plus at most one secondary → real product proof.
- A short risk reducer under the primary action helps when true ("No credit card required").
- Headlines can carry hierarchy with color alone: one phrase at full ink, the rest at secondary ink, same size.
- **Navigation:** the primary action stays visible at every width, including when links collapse into a menu. Mega-menus: category labels, then items; an icon and one-line description per item only when the items are not self-explanatory. Label-only columns plus one promo card are equally valid.
- **Section rhythm:** one vertical padding value for every section (for example 96px desktop, 64px mobile). Do not vary it per section.
- **Section identity:** an audience shift can be a theme shift (a dark developer band inside a light site). Per-section tints can act as navigation memory. Use one rule and repeat it.
- Avoid generic template sequencing: hero, three feature cards, logo strip, testimonials, pricing, FAQ, in that order with identical blocks, says "template".

## 3. Proof and trust

- Put proof next to the claim it supports: customer metric lines with the customer's name in bold, real logos, ratings near the product identity, certifications near the decision.
- Legal and compliance text can be elegant (footnote markers, a quiet pinned notice) but never buried.
- Logo strips sit in bordered grid cells or a quiet row; real logos only.
- Stats as large numerals with a short muted label, only from real numbers with context ("459 of 1,557", not "459").
- A dismissed offer collapses to a small recoverable tab instead of vanishing.

## 4. Product proof

- Do not shrink a full dashboard into a thumbnail to prove it exists. Use focused crops, one meaningful interaction, or a live rebuild of the UI in HTML at readable scale (crisp at any density, and the type stays real text).
- Show the real product. A screenshot in a browser-chrome frame is fine; a stock photo of a laptop is not.

## 5. Assets and imagery

- Choose assets before decorative styling. Photography direction or a custom object set is usually what a template cannot copy.
- **An image either identifies or sells.** A 56px thumbnail says "there is a bowl of something"; wanting it takes real size. When imagery is the reason to visit (food, products, places), give it the space, even if fewer items fit above the fold. Everybody scrolls; what matters is whether the first view is worth continuing.
- **Text off the picture** in repeated cards. Names, prices, and numbers sit under the image so every card reads the same whatever was uploaded. Only an action like save sits on the photo, one per corner at most.
- When UI must sit over media, it stays readable on dark, bright, busy, and simple images: use a stable surface behind it.
- Catalog images work alone, beside others, and across the whole set. Consistency beats one beautiful image.
- Custom icon sets carry personality; stock icon sets (the same house, shop, bag, person every app uses) read as default.
- Gradients are jewelry, not paint: a hairline strip, a contained glow behind one CTA. Never a background wash by default.
- Grain, glass, or texture only as a system (the same material on the primary button and floating panels).
- Use real logos and assets when they exist. Keep one icon family, weight, and style.

## 6. Dark marketing pages

- One weight step lighter for display and labels than the same design in light.
- Hairlines can be faintly cool-tinted; pure white alpha reads flat.
- Background can be pure black; build depth with surface steps.
- Primary buttons on dark may invert fully on hover (light fill, dark text). That is a fill change, allowed; a glow ring around it is not.

## 7. Commerce pages

Product identity, price, and trust are findable early.

- **Price block:** price, then the old price struck with the saving, then the price after what the shopper already has (points, automatic promotion) in the benefit color with a "Price details" link. The figure comes from the backend, never computed on the client.
- **Delivery as a promise with dates** under the price ("Est. delivery Mon, Oct 19 – Fri, Oct 30").
- **A problem with the purchase in one sentence with its fix inline,** right above the actions ("Does not ship to X. Change").
- **A promotion that applies comes as a card with one button,** not a code field.
- **Bad news sits next to its reassurance** (no returns, next to the guarantee).
- Specs as a two-column table; long descriptions behind one link to their own page.
- Social proof as a bold short phrase plus a plain fact, only from real counts ("This one's trending. 7,716 sold").
- Stock as a range ("More than 10 available") unless scarcity is real ("Last one").
- One primary buy action, filled; secondary actions outlined. Quantity and buy action are visually one decision group.
- Sticky buy bar when people decide after reading further down.
- Recommendations go below the content the page exists for, never above the buy controls. Do not repeat the same rail twice.

**Product card in a list:**

- Only the save action on the photo. A status ("Last one", "Sale") sits under the photo, above the title, as a small pill.
- Read order: status → title → condition or variant → price (old price struck on the same line) → one short line per fact that applies → nothing for facts that do not. Cards in a row can differ in height below the price.
- Color is semantic and sparing: benefit color (free delivery, the real price) and problem color (scarcity, does not ship); everything else secondary.
- Not every tile needs a button. An add button only where adding from the list is a real action.
- Keep quantity out of the title when it is adjustable. Drop redundant labels ("Price:" next to an obvious price).

## 8. Search, filtering, and catalogs

Applies on every platform. A filter is how people discover what they want; requirements are softer than they sound ("three bedrooms" becomes two if three leaves nothing).

**Results header**

- A result count with context ("640 places", "1,700+ results").
- A row of Filter, Sort, and the most useful facet chips, always visible above results. "Filter (2)" counts active filters. An applied facet becomes its own chip ("Brand (1) ▾") that opens straight on that facet.
- One-tap popular values ("Bose", "USB-C") that update as filters change.
- A layout switch (large cards vs compact list) when there is no right default for everyone: large cards create desire, a list allows comparison.
- The search placeholder says what search can find ("Search places, dishes, or cuisines"), and only what it really covers.

**The filter surface**

- **One surface over the results** (a sheet on mobile, a side panel or popover on desktop), all filters in one scroll. Never one page per filter: that hides earlier choices, costs taps, and breaks connected decisions. Results stay visible behind it.
- **The apply button states the outcome:** "Show 41 homes", updating live, reading "Searching…" while it counts. Never a bare "Apply". Never an invented count.
- **Per-option counts** before picking, counted against all other active filters. A zero option stays visible, disabled, with its zero, so people learn the combination does not exist.
- **Match control to intent:**
  - visible options for a small known set ("Studio, 1+, 2+, 3+, 4+")
  - a slider for rough exploration, with min/max fields for exact values; the slider writes the fields live; a histogram behind it shows where the inventory is
  - steppers only for nudging a number you already have (basket quantity), never for picking a value you already know
  - search inside a long facet; "Popular" first, then A–Z with letter headings
- **Labels match behavior:** "3+" means at least three; "Exactly 3" and "2–4" are different choices.
- Context helps when reliable: "459 of 1,557 homes fit", the median for the current selection, a budget helper that converts what people know (deposit, monthly payment) into what the filter needs. Add a detail only when you can name the decision it helps; the most informed version is also the busiest.
- "Reset" or "Clear all" in the surface header, always reachable. Closing without applying discards the draft.
- A facet with a value moves up the list; the last-touched facet chip can move first.

**Sort**

- A short list of options in a sheet or menu; tapping one applies and closes. No Apply button, no toast: the confirmation is the active chip, its new label, and the new count.
- Sort by what the buyer pays (price including delivery) when delivery varies.

**Search input**

- Suggestions bold what they add and keep the typed part regular, so the eye goes to the difference.
- An arrow on each row copies the suggestion into the field to keep refining.
- Category-scoped suggestions first ("headphones in Portable Audio").
- Zero results: acknowledge the query, suggest a correction only if the backend supplies one, and give a way out (clear, broaden, browse a category).

**Feedback**

- Confirm by changing the thing in place: filled heart, active chip, new count, button label ("Added to Watchlist"). A message only when there is something to decide or something failed.

## 9. Responsive

- Check at 390, 768, 1024, 1440, and the largest supported width.
- Recompose; do not shrink. Two-column sections become one direction. Type stays readable (body ≥ 16px on phones).
- Primary action reachable at every width; menus usable; touch targets ≥ 44px on touch.
- No page-level horizontal scroll. Reserve the scrollbar gutter (`scrollbar-gutter: stable`) so navigation does not shift the page; headless browsers use overlay scrollbars and will not show the shift.
- Hover-only content has a tap and focus equivalent.

## 10. Motion on web pages

- Section media: scroll-gated playback (only the visible one plays), `muted playsinline`, a matched poster image, and a pause control when it loops longer than 5 seconds.
- Marquees: duration scales with content, pause on hover and focus, an edge fade mask so items do not hard-clip, `aria-hidden` or a static alternative.
- Entrance reveals are small (a few pixels of rise plus fade), happen once, and are off under reduced motion.
- Inline glossary terms can be real buttons with a dotted underline that open a definition, keeping jargon out of the way without breaking the sentence.
