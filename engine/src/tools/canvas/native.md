# A canvas in this window

What you put in the Canvas looks like the thing itself. A bakery's website looks like that bakery,
a banking app looks like a banking app, a concert poster looks like a poster. Aurora's own look
does not belong in it. Only the feel is the window's: it opens at once, fills the panel, scrolls
smoothly, and nothing of a browser is around it.

## Something with its own look: `html`

Write it with the kit's pieces, one element each, and add your own HTML, `<style>` and `<script>`
where the kit is not enough. The kit is there by itself; a page needs no `<html>` or `<head>`.

```html
<k-boards>
 <k-board name="Bold" look="poster" main="#d3151c" on="main">
  <k-bar brand="Kettle &amp; Ash" links="Beans, Visit" bag="Bag"></k-bar>
  <k-hero title="Burnt on purpose" text="Roasted over beech wood in Aarhus since 1994." action="See the beans" to="Beans" art="cup"></k-hero>
  <k-cards name="Beans">
   <k-card title="Hearth" text="Molasses, walnut, smoke" price="89 kr" action="Add"></k-card>
   <k-card title="Ember" text="Burnt sugar, orange peel" price="99 kr" action="Add"></k-card>
  </k-cards>
  <k-footer name="Visit" on="ink" brand="Kettle &amp; Ash" facts="Havnegade 14, Open 7 to 18"></k-footer>
 </k-board>
 <k-board name="Quiet" look="editorial" main="#8f1a1f">…</k-board>
</k-boards>
```

Close every element (`</k-card>`); `<k-card />` does not close one.

### The board

`<k-boards>` holds several designs and draws the switch between them. `<k-board>` is one design:
`name`, `look`, `main` (its leading colour), and if you want them `paper`, `ink`, `spark` (a second
colour). The kit works out which text can be read on what.

Looks: `poster` (huge condensed capitals, hard edges), `editorial` (serif, calm), `playful` (round,
loud), `swiss` (tight grotesque, grid), `product` (software), `night` (dark), `luxury` (wide, thin,
quiet), `terminal` (monospace).

`on` says what a piece stands on: `paper`, `main`, `ink` or `tint`. On a board it is the default for
every piece. A page led by a colour has it in large areas: `on="main"` on the board or the hero.

### The pieces

- `<k-bar brand links action bag>`: the menu. A link leads to the piece with that `name`. `bag`
  counts what is added.
- `<k-hero title text action second art layout>`: `layout` is `split`, `centre`, `cover` or `plain`.
- `<k-cards title text layout>` with `<k-card title text price action art on>`; `layout="lead"` makes
  the first one large.
- `<k-list title text>` with `<k-item title text price action>`: a menu, a price list, a timetable.
- `<k-prices title>` with `<k-plan title price per has action best>`; `has` is a list with commas.
- `<k-stats title>` with `<k-stat value text>`.
- `<k-quote by>words</k-quote>`.
- `<k-form title action done>` with `<k-field label type hint options needed>`; `type="long"` for a
  large box. It checks what is needed and then says `done`.
- `<k-faq title>` with ordinary `<details><summary>`.
- `<k-tabs title>`: each child has `tab="Name"`.
- `<k-chart title type values unit>`: `type` is `bar` or `line`, `values="Mon 12, Tue 18"`.
- `<k-part title text>`: a section with anything inside. `<k-footer brand facts>`.
- `<k-row title>` puts things side by side: `<k-phone name>` and `<k-window name>` are frames whose
  children are a design of their own (same pieces; `look`, `main` and `on` if they differ).
  `<k-arrow from="#a" to="#b">words</k-arrow>` joins two of them by `id`.
- `<k-art of>`: a drawn picture, also as `art` on a hero or card: `sun`, `hills`, `sea`, `city`,
  `cup`, `beans`, `leaf`, `bread`, `bottle`, `house`, `person`, `music`, `screen`, `map`, `waves`,
  `stripes`, `shapes`. For anything else put your own `<svg>` in the hero or card; it takes the place
  of `art`. With a `viewBox` it keeps its shape at every width. Use `var(--a1)` to `var(--a4)` in it for the design's own colours.

Every section takes a `name` a link can lead to, and your own content inside it. A button says
`done` when pressed if you give it one, else it leads to the piece named in `to`, else onward.

### Your own details

Your `<style>` wins over the kit. Its values are variables on the board: `--main`, `--paper`, `--ink`,
`--display` and `--text` (typefaces), `--radius`, `--press` (corners of buttons), `--gap`, `--room`
and `--tall` (space inside a section). In a section use `var(--bg)`, `var(--fg)`, `var(--go)`.
Script that touches a piece goes in `kit.ready(function () { … })`. A press sends an `act` event with
the title and price.

Do not leave every design as the kit makes it. Change the thing that makes this one its own: a
typeface, a drawn picture, an unusual section, a detail that belongs to that business.

### What makes it good

- A colour the person named leads: "a red website" is red in its large areas, not a grey page with
  a red button.
- Real words for that business: names, prices, opening hours, a menu. Never "Lorem ipsum",
  "Feature one" or "Your title here".
- Asked for examples, make each one a different idea: another look, another order of sections,
  another mood, other words. Not the same page in another shade.
- The panel is often 400 to 700 pixels wide and can be made wider. The kit's pieces fit by
  themselves; lay your own out with grid and flex, and never let the page scroll sideways.
- Everything works: buttons answer, tabs switch, a form says thank you. Your own controls need a
  hover and a pressed look and must be reachable with the keyboard.
- There is no network: no web fonts, no libraries, no pictures from an address. Typefaces Windows
  has: Segoe UI, Bahnschrift, Georgia, Cambria, Consolas, Impact, Trebuchet MS, Palatino Linotype.
- Avoid what makes a page look generated: a purple gradient, three equal cards with an icon each,
  everything centred, emoji as icons.

A game, a tool or a drawing needs no pieces: write one complete page with its own style and script.

## An explanation or findings: `markdown`

Text where it helps and one `aurora-ui` fence, one part per line, which Aurora draws in the
reader's own colours.

- Start with what the reader wants to know. Detail comes after, in the order they would ask.
- Explain how something works with a `Diagram` of its pieces and a `Flow` of what happens, then
  one `Callout` for the thing people get wrong.
- Put things that belong together side by side with `Row`, and things only some readers need in a
  `Section` that starts closed or behind `Tabs`.
- When a figure depends on something the reader may change, use a `Slider` and formulas.
- Three good parts beat ten.

````markdown
```aurora-ui
root = Page("How a message reaches the model", [facts, path, trap])
facts = Stats([Stat("Steps", 4), Stat("Usual time", "0.8 s", "to the first word"), Stat("Retries", 3, "then it says why")])
path = Diagram("Who does what", [window, engine, outside])
window = Column("Window", [Node("Message box", "Text, files, pictures", ["Turn builder"])])
engine = Column("Engine", [Node("Turn builder", "Prompt, tools, history", ["Sender"]), Node("Sender", "Retries, limits", ["Model"], tone: "info")])
outside = Column("Provider", [Node("Model", "Streams the reply back")])
trap = Callout("A long chat costs more", "Every message sends the whole history again. Start a new chat for a new topic.", tone: "warn")
```
````

Change either kind later with small `patches`.

The language of the `aurora-ui` fence and every part follow. What is said there about a reply
holds for a canvas too.

