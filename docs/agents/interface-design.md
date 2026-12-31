# Interface design — design system contract

> Part of the Rabbit Chat Studio developer docs. Read this when you change
> anything the user can see.
> The index for all of them is [`AGENTS.md`](../../AGENTS.md) — it also holds
> the rules that apply to every change, whatever file you ended up in.

> **This file is the source of truth for every visual change in this repository.**
> Read it before touching a `.css` file or writing JSX that carries styling.
> A UI change that breaks the rules below is a regression even if it renders
> correctly on your machine.

The system is built for a **dense, keyboard-driven, information-heavy desktop
tool**: a monochrome-plus-one palette, a 4px radius, flat surfaces and a single
motion curve. Everything below is written against this codebase — the tokens in
`src/App.css` are the implementation, this document is the contract.

---

## Non-negotiables

1. **Never hardcode a colour, radius, shadow, duration or easing.** Use the tokens
   declared in `src/App.css`. A literal hex outside `:root` / `[data-theme="dark"]`
   / the palette blocks is a bug.
2. **One accent colour.** The accent (`--c-accent` — sky-blue `#3B82F6` in the
   default palette, sumi ink in Muji Bone) marks the primary action of a view. Never use it
   decoratively and never add a second chromatic accent. A palette may re-hue
   it, but it stays the only accent of that view.
   There are three sanctioned exceptions, all **functional** and all confined
   to a mark: the semantic state hues (`--c-danger` / `--c-success` /
   `--c-warning`), the tool-kind hues (`--c-kind-*`, see *Tool-kind hues*), and
   the **Halo rim / beam** (*The Halo card*, PATCH v2.15) — a 1px gradient rim,
   a 1px bottom-travel beam and a running card's accent hairline, all mixed
   from the accent. The rim and the beam are the composer's frosted polish
   (Cult UI HaloInput / BorderBeamInput), and the rest rim (`--halo-rim-card`)
   is also the edge of the two Halo dialog sheets (plan review, plugin page);
   the turning rim and the full-strength beam are worn only while something is
   *running*. None of them may fill a surface, tint a row or paint a label.
3. **No elevation.** `--shadow-*` resolve to `none`. Layering is z-index, opacity
   and the frosted `--glass-backdrop` surface — nothing else. There are exactly **four** exceptions and none of them lifts a surface:
   the functional scroll-edge shade (`--shadow-scroll-top` /
   `--shadow-scroll-bottom`): it never lifts a surface, it only says “the
   transcript continues past this bar”, and it is toggled by scroll position. The other is the specular inner edge (`--glass-edge`): a 1px highlight along the **window's** top edge that casts nothing outward; a band tucked under another band gets none, because there it reads as a stray rule. A drop shadow, a glow or a second ring is still a bug.
   The third is the menu shade (`--shadow-menu`, `--c-menu-shade`): a titlebar
   popup hangs off the frosted bar and ends in mid air over the transcript, so
   its lower edge is the only edge the hairlines do not draw — the shade states
   that edge and nothing more (same hand as `--shadow-side`, no glow, no ring).
   Only `.titlebar-menu` may use it.
   The fourth is the particle bleed inside `DotMatrix` (*Dot-matrix icon*):
   light that never leaves the icon's own canvas, drawn once by the renderer and
   copied by nothing.
4. **4px radius on interactive elements.** No pills, no large radii, no circles
   (except the deliberate dot/spinner indicators). One explicit user-mock
   exception is scoped to the voice capsule window and its controls
   (`--r-voice-pill`, see *Window chrome → Voice input capsule*).
5. **One motion curve.** `--t-dur` + `--t-ease` for every state change. Colour and
   border transitions only — no `scale`, no `translate` on hover. The **one** spring in the system is the side panel's entrance (`SIDEBAR_SPRING` in `src/App.tsx`): a 20px glide at stiffness 320 / damping 32, because a fixed curve cannot give a 400px panel its settle. It is disabled under `prefers-reduced-motion`.
   (Both docks use it — the right one mirrors the travel, `x: 20`.)
6. **Hairlines separate, not boxes.** 1px `--c-border` for structure, 1px
   `--c-border-i` for interactive outlines.
7. **Reuse the shared primitives.** `.close-btn`, `.btn-primary`, `.btn-secondary`,
   `.inline-edit-btn`, `.field-title-row` are defined **once** in `src/App.css`.
   Never re-declare them in a component stylesheet.
8. **Sentence case everywhere.** No `text-transform: uppercase` in UI chrome.
9. **Both themes, always.** Every new surface must be checked in light *and* dark.
10. **Density over decoration.** When in doubt, remove padding, remove a border, or
    remove a colour — do not add one.

---

## Two dimensions: mode and palette

The interface has **two independent colour dimensions**, both set on `<html>`:

| Attribute | Values | Meaning |
|---|---|---|
| `data-theme` | `light` / `dark` | Light vs. dark resolution. `auto` follows the OS and resolves to one of the two. |
| `data-palette` | `default` / `cream` / `macaron` | The colour scheme: which hues the surfaces, the accent and the semantic states wear. |

Both are written by `applyTheme()` in `src/App.tsx` from `config.theme` and
`config.palette`. Every palette therefore needs a **light *and* a dark token
set** — the two dimensions are orthogonal, so `cream` + `dark` must look as
finished as `cream` + `light`, and the same goes for `macaron`.

| Palette | Light | Dark | Character |
|---|---|---|---|
| `default` | Snow `#FAFBFC` canvas, white surfaces, cloud `#E8ECF1` alternate surface, Deep Slate `#0F172A` ink over Steel Gray `#334155` body, slate `#94A3B8` placeholders, sky-blue accent `#2563EB` (the `#3B82F6` seed one step down so it carries a white label) | navy night `#0B1220` canvas, `#131C2B` panels, `#1B2638` alternate surface, `#E8ECF1` ink, `#94A3B8` muted, the same `#2563EB` fill with `#4F9BEF` as the ink | The monochrome-plus-one baseline (the Tech scheme). The fill takes a light label (`--c-on-accent: #FFFFFF`, 5.1:1 on `#2563EB`), and the ink is a separate, legible form: `--c-accent-text` is the deep blue `#173E9B` in light (9.2:1 on the canvas) and `#4F9BEF` on dark. |
| `cream` (乳白) | The adjacent warm-white group — 蚌肉白 `#F9F1DB` canvas, 乳白 `#F9F4DC` panels, 奶油白 `#FFF8E7` alternate surface, 粉白 `#FBF2E3` secondary — washed with oklab gradients instead of flat fills | Deep umber canvas `#1E1A14`, `#262119` panels, the same tones as warm greys; the accent drops one step to `#4C6BE4` so its white label clears 4.5:1 | Paper. The accent stays Electric Blue (`#3E6AE1` light): this palette is about the neutrals. |
| `macaron` (无印骨 / Muji Bone) | 骨白 off-white `#F8F6F1` canvas, `#FDFCF9` panels, 麻布 linen `#E6E1D4` alternate surface and code, 石灰 stone `#9B9285` placeholders, 墨 sumi `#1A1A1A` ink — flat paper | 墨 sumi `#1A1A1A` canvas, `#232220` panels, `#2C2A26` alternate surface, 骨白 `#F8F6F1` ink; the accent flips to 麻布 linen `#E6E1D4` with a sumi label | Paper. 墨 sumi `#1A1A1A` is this palette's one accent — a black CTA on bone, the achromatic counterpart to Sky. The id is still `macaron`, so stored configs keep selecting it. |

### Rules for a palette block

- A palette block defines the **complete** token set. It never inherits from
  another palette, and it never inherits a token it forgot — otherwise a missing
  line leaks the neighbouring scheme's colour into the UI.
- `[data-palette="x"]` holds the light set; `[data-theme="dark"][data-palette="x"]`
  overrides it for dark mode. Both blocks sit **after** `[data-theme="dark"]` in
  `src/App.css`, so the dark+palette selector (specificity 0-2-0) wins.
- An accent fill cannot carry a label in the same hue when it is light. That is
  what `--c-accent-text` is for: the same hue in its legible form, used for
  **text, icons, hairlines and focus rings**. Fills (buttons, chips, toggles)
  keep `--c-accent` and take `--c-on-accent` as their label colour.
- The Cream palette is the sanctioned place for gradients on a surface: its
  `--c-bg-image` / `--c-code-image` / `--c-reason-image` are oklab washes of its
  own adjacent group. The second sanctioned one is the transcript's
  `--chat-bg-wash`, which is the frame's own `--glass-faux` sheen rather than a
  new gradient (see "Chat background"): the boot veil and the reading column are
  one material. Everywhere else, surfaces stay flat. Inside a mark (never on a
  surface), the home empty-state face's `sculpted` volume shading is the one
  internal-shading exception (see *Empty-state nap face*): gradients and rim
  arcs clipped inside the head ellipse, casting nothing outside it.
- The Macaron palette (无印骨 / Muji Bone) is the sanctioned place for a
  non-blue accent: 墨 sumi `#1A1A1A` is still the view's *one* accent (never a
  second chromatic accent), and on dark the fill flips to 麻布 linen `#E6E1D4`
  so it does not vanish into the sumi ground. Default carries sky-blue; Cream
  keeps Electric Blue.
- **An accent fill takes a light foreground.** `--c-on-accent` is white on the
  default and Cream fills; where the fill itself is light — 墨 sumi's dark half
  flips the accent to 麻布 linen — the label is the dark ink (墨), because white
  on linen is unreadable. `--c-knob` takes the same value, because the toggle's
  knob sits on that fill.
- The default accent fill is `#2563EB`, one step below the `#3B82F6` seed: white
  on the seed is 3.7:1, white on the step-down is 5.1:1. The seed hue stays in
  `--c-accent-soft` and in the swatch. Cream's dark half makes the same move:
  its lifted Electric Blue `#5B7EF0` carried a white label at only 3.69:1, so
  the fill is `#4C6BE4` (4.64:1) and the ink twin `#7E9BF3` is untouched.

---

## Chat background

What sits behind the messages is decided by one optional piece of user state,
the photo. **With no photo** the transcript paints `--chat-bg-wash`, which is
`--glass-faux`: the same two-stop sheet the boot veil shows at launch
(`src/components/StartScreen.css`), from `--glass-sheen-top` (the palette
surface) to `--glass-sheen-bottom` (the surface mixed with 5% ink on light, 2%
on dark). The reading column and the launch veil are therefore one material,
and no palette block is involved — both stops resolve per theme and palette on
their own, at the values they were measured for (`--c-muted` ≥ 4.70
everywhere; the worst case is light Cream's foot, at 4.83:1). It is a *sheen*, not a
fill: `background-color` stays `--glass-transcript`, and the block that turns
the transcript into glass under a window backdrop sets `--chat-bg-wash: none`,
so the desktop still shows behind the column.

**With a photo** the picture is an optional layer **behind the messages only** —
the toolbar, composer and sidebars keep their normal fills, and the photo stack
replaces the wash. The backend copies the
chosen file into `<app data>/backgrounds/chat-background-<id>.<ext>` and stores
only that app-data-relative path in `config.chat_background`, so a backup and
MSIX's redirected app data carry the photo together with the config. The
frontend reads the bytes over IPC and paints a Blob URL; it never stores a
multi-megabyte data URL in a CSS custom property. The "Use default wallpaper"
button installs the image embedded from `docs/wallpaper.png` as
`backgrounds/chat-background-default.png` — the same path shape as a picked
photo, so it rides along in backups and needs no file picker.

| Token | Light | Dark | Role |
|---|---|---|---|
| `--chat-bg-photo` | `none` | `none` | Replaced by `url("blob:…")` when a photo is configured |
| `--chat-bg-scrim` | `color-mix(in srgb, var(--c-bg) 86%, transparent)` | `color-mix(in srgb, var(--c-bg) 92%, transparent)` | Fixed veil between the photo and the text, derived from the active palette's canvas |
| `--chat-bg-wash` | `var(--glass-faux)` | `var(--glass-faux)` | The no-photo fill of the transcript: the frame's own sheen. `none` under `data-vibrancy` / `data-glass-fallback` |

`html[data-chat-bg] .messages` paints three image layers — scrim, photo, then
the existing `--glass-transcript-image` wash. `background-color` stays
`--glass-transcript`, so the translucent floor under window vibrancy is never
replaced by the picture. The photo uses `cover` and stays put while the
conversation scrolls. There is no intensity control: the scrim is one measured
value, denser on dark canvases, not a second chromatic accent.

---

## Design tokens

All tokens live in `src/App.css`. Nothing else may define colour/radius/motion.

> **Known exception:** none. `UpdatePanel.css` used to carry its own literal
> `--t-*` palette; it now aliases the global tokens like every other panel, so
> it follows the active palette.

### Surfaces

| Token | Light | Dark | Role |
|---|---|---|---|
| `--c-bg` | `#FAFBFC` | `#0B1220` | Page canvas — snow on light, the navy night on dark; everything else sits on it |
| `--c-surface` | `#FFFFFF` | `#131C2B` | Panels, popups, cards, inputs — one step lighter than the canvas, so a card reads as a card with no shadow |
| `--c-surface-2` | `#E8ECF1` | `#1B2638` | Alternate surface: user turn, code, reasoning |
| `--c-hover` | `rgba(15,23,42,.04)` | `rgba(232,236,241,.06)` | Hover fill |
| `--c-active` | `rgba(15,23,42,.07)` | `rgba(232,236,241,.10)` | Pressed fill |
| `--c-toolbar` | `rgba(255,255,255,.62)` | `rgba(11,18,32,.62)` | Frosted bars: toolbar and input area |

#### Frosted glass (`--glass-*`)

The blur is a third, independent dimension, next to `data-theme` and
`data-palette` (see “Theming” below). Every surface that samples what is behind
it reads the same tokens, so the strength is one global setting instead of a
per-component decision.

**`off` is the default.** `:root` carries it, so the first paint before the
config arrives is already the cheap one — and it is a designed look, not an
absence: the *faux glass* sheet. A band at `off` is opaque and declares no
filter at all (nothing is composited), and it still reads as a layered surface
because `--glass-faux` is an opaque two-stop sheen mixed from the palette's own
surface and ink. The three translucent levels restore exactly what the app
showed while glass was the default: the 0.62-alpha `--c-toolbar` fill, the 180%
saturation lift, the blur, and — through `data-vibrancy` — the desktop behind
the window. `lib.rs` stamps `standard` into a config that predates this
default, so an existing profile keeps its glass; only a fresh one starts at
`off`.

| Token | `off` (default) | `subtle` / `standard` / `strong` | Role |
|---|---|---|---|
| `--glass-blur` | `0px` | `12px` / `20px` / `32px` | Blur of the frosted bars: titlebar, toolbar, input area, start-screen veil |
| `--glass-blur-scrim` | `0px` | `6px` / `8px` / `14px` | Blur of modal backdrops — a smaller radius keeps a full-window scrim cheap |
| `--glass-saturate` | `100%` | `180%` | Saturation lift paired with the blur, so a tinted band lifts the colour behind it instead of greying it out |
| `--glass-filter` | `none` | `blur(var(--glass-blur)) saturate(var(--glass-saturate))` | The complete filter list for a frame band |
| `--glass-scrim-filter` | `none` | `blur(var(--glass-blur-scrim))` | The complete filter list for a modal scrim |
| `--glass-backdrop` | `var(--glass-faux)` | `var(--c-toolbar)` | The fill the glass sits on |
| `--glass-sheen-top` / `--glass-sheen-bottom` | `var(--c-surface)` / 5% ink (dark: 2% ink / `var(--c-surface)`) | — | The faux sheet's two stops |
| `--glass-faux` | opaque 2-stop gradient | — | The faux-glass fill (below) |
| `--glass-transcript` | `var(--c-bg)` | `var(--c-bg)` | Fill of the reading column. The canvas at every glass level — a translucent sheet over the canvas it already is cannot be seen, it can only flatten Cream's wash — and `color-mix(in srgb, var(--c-bg) 94%, transparent)` under `data-vibrancy`, where the desktop is behind it |
| `--glass-transcript-image` | `var(--c-bg-image)` | `var(--c-bg-image)` | The palette wash at the bottom of the photo stack (`html[data-chat-bg] .messages`); `none` while the sheet is translucent. With no photo the transcript paints `--chat-bg-wash` instead |
| `--glass-canvas` | `transparent` | `transparent` | Canvas of a panel mounted in the sidebar: the opaque shell is the fill, a panel never brings its own |
| `--glass-edge` | `inset 0 1px 0 rgba(255,255,255,.55)` | same | The specular 1px inner highlight, window top edge only (dark: `.07`) — kept at `off`, an opaque band has an edge too |
| `--c-window` | — | `color-mix(in srgb, var(--c-surface) 40%, transparent)` | Window-frame tint, only defined under `html[data-vibrancy]` (see *Window vibrancy*) |

The level lives in `AppConfig.glass_effect`, is written to `<html>` as
`data-glass` (`applyGlassEffect()` in `src/utils/theme.ts`) and selects a block
in `App.css` placed **after** the palette blocks (same specificity as `:root`,
later wins):

| `data-glass` | `--glass-blur` | `--glass-blur-scrim` | Note |
|---|---|---|---|
| `off` | `0px` | `0px` | **Default.** Opaque `--glass-faux`, `--glass-filter` / `--glass-scrim-filter: none`, saturate `100%` — no `backdrop-filter` layer exists at this level |
| `subtle` | `12px` | `6px` | |
| `standard` | `20px` | `8px` | The design's own blur; the level a config that predates the `off` default was stamped with |
| `strong` | `32px` | `14px` | |

**The faux glass (`--glass-faux`).** One opaque gradient in two stops,
`linear-gradient(180deg, var(--glass-sheen-top) 0%, var(--glass-sheen-bottom) 100%)`.
Light runs `--c-surface` → `color-mix(in srgb, var(--c-surface) 95%, var(--c-text))`
(top lit, foot settling toward the ink); dark runs the other way, a 2% ink rim
over the bare surface, because a lit top is what glass shows on a dark ground
too. Those percentages are the ceiling, measured: the densest foot keeps
`--c-muted` at 4.81:1 (light Cream) and the densest rim at 5.75:1 (dark Muji Bone)
against the 4.5 floor. It reads only `--c-surface` and `--c-text`, so every
palette and both themes follow without a block of their own — and it is a
paint-time gradient, not a filter: nothing recomputes per frame.

**One band, one ramp.** A gradient is laid over the box of the element that
declares it, so two stacked bars would each run the ramp from their own top:
the titlebar would end on the foot colour and the bar under it would jump back
to the lit top — measured at 10/255 on light default and 8/255 on light Cream, a
rule where the design has none. The ramp is therefore `--top-band-h`
(`--titlebar-h` + `--toolbar-h` = 32 + 49) tall and every band that starts
under the chrome takes the slice at its own offset: `.titlebar` the first
`--titlebar-h`, then `.toolbar`, `.markdown-editor-header` and the boot veil the
rest, settling on the foot at the toolbar's bottom edge (a band that runs past
the ramp — the veil fills the window — continues in the foot colour). The three
translucent levels read one flat tint in both bars, so they have no restart to
stitch; the rule is `[data-glass="off"]`-only, and `index.html` stamps that
level on `<html>` so it holds for the first paint (the boot veil's own frame)
as well.

**The filter is a token, never the functions.** Every call site writes
`backdrop-filter: var(--glass-filter)` (bands) or
`backdrop-filter: var(--glass-scrim-filter)` (scrims) — never
`blur(var(--glass-blur)) saturate(...)`. `blur(0px) saturate(100%)` is an
identity list, but it still allocates a backdrop layer: measured on the
software-rendering path (`.data/scripts/glass-perf-probe.ps1`, `-Mode sw`), a
full-window scrim over a scrolling transcript holds 30 fps while `blur(0px)` is
declared and 60 fps only once it is `none`. On the GPU path every level holds
60 fps (same probe, `-Mode gpu`, 2560×1440 @175%), so the gain is on the
machines with no hardware compositing, plus the Acrylic the default no longer
asks for (see *Window vibrancy*). Because `backdrop-filter` also creates a
containing block for absolutely positioned descendants, a surface that loses
its filter at `off` has to carry `position: relative` itself: `.input-area`
does, for `.usage-panel` and `.composer-drop`.

The ladder scales the **frame bands** only. The side panel and the page sheets
carry no blur at any level — they are opaque (see *Control fills*), so there is
nothing behind them for a radius to work on.

The transcript is the one surface that does **not** follow this ladder. Its
backdrop is either the canvas it already paints or — under `data-vibrancy` — the
desktop, so a level-scaled tint would be invisible in the first case and cost
the palette its canvas in the second (see *Chat transcript*). Its fill follows
`data-vibrancy` only.

#### Window vibrancy (`data-vibrancy`)

A webview can only blur its own pixels, so the desktop seen **through** the
window is blurred by the compositor's **Acrylic** backdrop (`window-vibrancy`,
applied by `apply_window_backdrop` in `src-tauri/src/platform/`): the Windows 11
system backdrop `DWMSBT_TRANSIENTWINDOW` on 11, the v1809 accent blur on
Windows 10. Acrylic, not Mica, on purpose — Mica only samples the wallpaper, so
against a plain background the frame reads as the flat pane it was before,
while Acrylic blurs what is actually behind the window. `apply_mica` still runs
first for its side effect: it is the only call that sets
`DWMWA_USE_IMMERSIVE_DARK_MODE`, so the backdrop follows the *app* theme and
not the system one; the Acrylic call then replaces the Mica backdrop.

macOS gets the same effect from AppKit instead of DWM: `apply_window_backdrop`
adds an `NSVisualEffectView` sheet below the webview (`window-vibrancy`'s
`apply_vibrancy`) with the `UnderWindowBackground` material — that is the one
that blurs whatever is behind the window, *including* other windows, where
`WindowBackground` only reads as a lighter window fill and `HUDWindow` forces
its own dark tone — in `FollowsWindowActiveState` (an inactive app greys out the
way the system's own glass does), rounded to `--r-window`. The sheet is visible
only because the frame is transparent, and on macOS that needs
`macos-private-api` (wry turns WKWebView's `drawsBackground` off, the piece
AppKit calls private API): the `tauri` feature in `src-tauri/Cargo.toml` and
`app.macOSPrivateApi` in `tauri.conf.json` are both on. The App Store is the one
distribution channel that would refuse a build using it, and GitHub releases
with ad-hoc signing are how this app ships. The material takes its tone from the
*app appearance* rather than from the app's own light/dark switch, so the same
function pins `window.set_theme`: to the resolved theme when `config.theme` is
an explicit `light` / `dark`, and back to unset under `auto` — because the
webview's `prefers-color-scheme` inherits from the appearance and the OS-follow
listener in `src/App.tsx` reads that query, so a pinned appearance would freeze
the app at the value it was pinned with. (AppKit's appearance is app-wide;
`DWMWA_USE_IMMERSIVE_DARK_MODE` above only re-tints the backdrop.) Both
surfaces clear before they apply, so a level slider drag never stacks sheets.

The same `glass_effect` level drives it — `set_window_vibrancy` runs once at
startup and again from Settings → Appearance, and writes
`<html data-vibrancy="acrylic|mica|vibrancy">` **only** when the native call
succeeded.
Without the attribute every vibrancy rule is inert and the app keeps its opaque
canvas, because a transparent window with no backdrop would show a raw,
unblurred desktop. `off` clears the backdrop.

The frame is the thinnest glass: `html[data-vibrancy]` points `--glass-backdrop`
at `--c-window`, so the titlebar, toolbar and input area let the desktop
through, while `.chat-area` drops its canvas. The side panel and the page
sheets do not follow it — they are opaque at every level (*Control fills*).
The transcript is glass too, but it cannot take `--c-window`: it holds a wall of 13px text over
whatever the user has on their desktop, so it takes a floor of its own —
`--glass-transcript: color-mix(in srgb, var(--c-bg) 94%, transparent)`, the
densest translucent fill in the app — and no `backdrop-filter`, because the
compositor has already blurred what is behind it. Measured over the worst
backdrops (black behind the light palettes, white behind the dark ones), 94%
keeps `--c-text` ≥ 9.3:1, `--c-body` ≥ 7.2:1 and `--c-muted` ≥ 4.5:1 across all
six palette × theme pairs; at 90% `--c-muted` already falls to 4.0:1 on the dark
palettes. The alpha does not follow the level ladder — it is a readability
floor, not decoration.

| `data-glass` | `--c-window` | Note |
|---|---|---|
| `subtle` | `color-mix(in srgb, var(--c-surface) 24%, transparent)` | Thin tint, the desktop reads clearly |
| `standard` | `color-mix(in srgb, var(--c-surface) 40%, transparent)` | The value on `html[data-vibrancy]` itself |
| `strong` | `color-mix(in srgb, var(--c-surface) 58%, transparent)` | Densest tint; the desktop is a hint |

The alphas stay **well under** the opaque `--c-toolbar` (`.62`): the backdrop
already blurs, so a tint as dense as the old bar fill composites back to the
same flat pane and the glass looks switched off. The native backdrop only adds
the blur (the Windows 11 system backdrop is tinted by the OS, the Windows 10
path gets a low-alpha tint), so the density per level lives entirely in
`--c-window` and both backdrops land on the same contrast.

#### Control fills (`--c-field` / `--c-btn` / `--c-sheet` / `--c-panel` / `--c-popup`)

A control painted `--c-surface` on a translucent band is a solid block on
glass. These five tokens are the fix, and they are opaque by default, so every
platform without a backdrop keeps the opaque look:

| Token | Opaque | Under `data-vibrancy` | Used by |
|---|---|---|---|
| `--c-field` | `var(--c-surface)` | `var(--c-window)` | inputs, textareas, selects, segmented and palette options, timer / injection chips |
| `--c-btn` | `var(--c-surface-2)` | `color-mix(in srgb, var(--c-surface) 55%, transparent)` | tonal buttons, list rows, nav items, inner confirmation cards |
| `--c-sheet` | `var(--c-surface)` | `var(--c-surface)` | page canvas that replaces the transcript (Settings) — opaque at every level |
| `--c-panel` | `var(--c-bg)` | `var(--c-bg)` | the side panel shell, its headers and the bands mounted inside it — opaque at every level |
| `--c-popup` | `var(--c-surface)` | `var(--c-surface)` | floating cards over readable text (model picker, `@` popup, confirmation panel) — opaque at every level |

`--c-field` resolving to the band tint is deliberate: a field then reads as part
of the glass and only its hairline defines it — the same relationship the opaque
design already had, where a field was filled with the page colour. `--c-btn`
stays one step denser than the band, so a tonal fill still reads as a patch
rather than as a hairline. Popups take neither a tint nor a
`backdrop-filter`: a picker carries a wall of 13px model names over the
transcript, and at 84% the conversation behind it read through the list as a
grey haze — the same floor the large surfaces below are held to — so
`--c-popup` is `--c-surface` at every level. Hover fills on a glass surface use `--c-active`, which is
alpha-based in both themes and therefore never turns into a solid block.

The three text surfaces sit in the opposite lane: they are opaque on every
platform, at every `data-glass` level and under every backdrop, and the vibrancy
block does not re-point them the way it re-points `--c-field` / `--c-btn`. They
carry a wall of 13px text — the Settings page replaces the transcript, the side
panel floats over the reading column, a picker hangs over both — and a glyph of
the conversation under any of them is a readability failure, not a tint. Partial
densities were tried and measured first (66.667%, 95%, 94%, and 84% for the
pickers): at 6% read-through a `--c-muted` session title still drops to 4.6–6.0:1
over a blurred glyph of the transcript and 1.9–3.1:1 at two thirds, and the
pickers' 16% let the transcript's glyphs show through the model list as a grey
haze, so the whole scale sat on or under the 4.5:1 floor the palettes promise.
The floor that holds is "nothing behind reads".

`--c-sheet` is `--c-surface`: the page replaces the transcript and labels every
row at 13px, so it takes the same fill its own cards use — the page *is* the
surface. `--c-panel` is `--c-bg`, the palette's canvas: the side panel is the
second page of the window and keeps the canvas the transcript already painted,
which leaves a card inside it (opaque `--c-surface`) still a shade above the
shell. In Cream both surfaces paint `--c-bg-image` as well, laid out at viewport
width, so the palette's wash runs continuously out of the titlebar beside them.

Opaque also means no `backdrop-filter`: a blur behind an opaque fill is paint
that cannot show. `.sidebar`, `.panel-header` and `.settings-page` therefore
carry none at any level, and the panel's old `--glass-blur-panel` /
`--glass-saturate-panel` pair is gone with them. (The prompt editor is no
longer a full-screen page: it is a masked Halo card sheet with the same scrim
filter as the plan review overlay.)

Never write a blur radius, a `saturate()` or a `--c-toolbar` fill at a call site.
The whole material is these four declarations and nothing else:

```css
background: var(--glass-backdrop);   /* or --c-window under data-vibrancy */
-webkit-backdrop-filter: blur(var(--glass-blur)) saturate(var(--glass-saturate));
backdrop-filter: blur(var(--glass-blur)) saturate(var(--glass-saturate));
box-shadow: var(--glass-edge);
```

The two page surfaces are the exception and paint no filter, so the recipe above
describes the frame and the floating cards only.

A panel that lives in the sidebar (`.skills-panel`, `.tools-panel`,
`.mcp-panel`, `.history-panel`, `.agents-panel`) still paints `--glass-canvas`
and not a canvas colour: the shell's single opaque fill is what shows through,
and a second fill for the same colour would only mean a palette change has to
land twice. Cards inside the panel keep `--c-surface`, so a card still reads one
step above the shell.

#### Window-less backdrop (`data-glass-fallback`)

A window backdrop is the one part of the material the app cannot ask for
itself: `window-vibrancy` has Windows (DWM) and macOS (`NSVisualEffectView`)
backends, and on Linux the blur behind a window belongs to the WM — KWin and
Hyprland each have their own, GNOME/Mutter has none at all. So Linux fell back
to the opaque canvas: the frame
bands still ran `backdrop-filter`, but the only thing behind them was a flat
`--c-bg`, and blurring a flat colour is a no-op. The wash below is what turns
those bands into glass without a desktop: it gives the filter something to work
on. The side panel is not part of it — it is an opaque sheet, so no platform
ever blurs anything behind it (*Control fills*).

`applyWindowVibrancy()` writes `<html data-glass-fallback>` when
`set_window_vibrancy` reports no backdrop (Linux, a Windows build without
Mica/Acrylic). The attribute is **not** a second material: it matches the same
tint block as `data-vibrancy`, so `--c-window`, `--c-field`, `--c-btn`,
`--c-sheet`, `--c-panel`, `--c-popup`, `--glass-transcript` and the level ladder
are identical. Only the origin of the backdrop changes — the app paints it:

| Token | Light | Dark | Role |
|---|---|---|---|
| `--glass-ambient` | `none` | `none` | The wash itself; only `[data-glass-fallback]` fills it |
| `--c-ambient` | `color-mix(in srgb, var(--c-text) 10%, transparent)` | `color-mix(in srgb, var(--c-text) 6%, transparent)` | The ink the wash is built from |

The wash is two oversized radial blobs whose peaks sit **inside** the frame
bands — top-right behind the toolbar, bottom-left behind the input area — and
fade out before they reach the middle of the reading column. `--glass-ambient`
is painted on `body::before` (`position: fixed`, `inset: 0`, `z-index: -1`), so
it is pinned to the window, above the canvas colour and below every in-flow
surface. Strength is where this had to be measured rather than chosen:

| | Rendered band at the blob peak (vs the flat canvas) | `--c-muted` on the band |
|---|---|---|
| light, 10% ink | `255 → 243` (12/255 darker) | 5.8 Default · 4.7 Cream |
| dark, 6% ink | `26 → 36` (10/255 lighter — a 40% lift on a dark band) | 4.7 Default · 6.2 Cream |

That ceiling is the honest limit of a *painted* backdrop: the bands carry
`--c-muted` labels, and the ink can only move the canvas as far as `--c-muted`
can afford — Cream's light and the default dark are within 0.2 of the 4.5 floor
at these alphas, so 10% / 6% is the end of the runway. What it deliberately
does *not* buy: the reading column stays flat (10% of the ink behind the 94%
fill is ~1/255, which is the whole point of the transcript floor), and the bands
blur the wash, never text. A backdrop that reads as strongly as Windows' Acrylic
over a photo wallpaper is not reachable this way — it needs content behind the
bands (the transcript scrolls *inside* the column, not beneath the bars).

Rules that follow:

- **The window stays opaque.** `html` / `body` keep their `--c-bg`; only
  `[data-vibrancy]` may drop the page background, because only then is there a
  desktop behind it. `.chat-area` drops its canvas in both cases, so the wash is
  what the transcript's tint sits on (`.messages` still paints
  `--glass-transcript`).
- **Neutral only.** `--c-ambient` is mixed from `--c-text`, so each palette
  washes its own ink over its own canvas and no palette block declares a colour.
  Never build the wash from `--c-accent`: the accent is for the primary action,
  never for decoration.
- **`off` is excluded** (`:not([data-glass="off"])`) — no blur means no glass,
  and a backdrop nothing sits on is dead paint.
- **Contrast is kept.** Measured over the densest blob, across all six palette ×
  theme pairs: `--c-text` 10.5–17.2:1, `--c-body` 8.2–12:1 and `--c-muted`
  5.1–7:1 on the transcript; `--c-text` 10.2–15.5:1 and `--c-muted` 4.7–6.2:1 on
  a `--c-window` band. The `--c-muted` floor (4.5:1) holds everywhere, so the
  fallback never weakens a palette's guarantee.
- The page sheet (`--c-sheet`: Settings) and the pickers (`--c-popup`:
  `.file-mention-popup`, `.dropdown-popup`) are opaque at every level, so none
  of them takes a `backdrop-filter` — a blur behind an opaque fill is paint
  that cannot show.
- **The blur stays honest.** The bands blur the wash, never text: the transcript
  scrolls inside `.messages`, not under the toolbar, so the frame's glass is

### Text hierarchy

| Token | Light | Dark | Role |
|---|---|---|---|
| `--c-text` | `#0F172A` | `#E8ECF1` | Headings, nav, item names |
| `--c-body` | `#334155` | `#C7D2E0` | Body copy, secondary buttons |
| `--c-muted` | `#52627A` | `#94A3B8` | Meta, descriptions, icons at rest (≥ 4.5:1 on every surface, `--c-surface-2` included) |
| `--c-placeholder` | `#94A3B8` | `#64748B` | Placeholders, disabled text |

### Hairlines

| Token | Light | Dark | Role |
|---|---|---|---|
| `--c-border` | `#E8ECF1` | `rgba(148,163,184,.18)` | Structural separators (header/footer rules, section rules) |
| `--c-border-i` | `#CBD5E1` | `rgba(148,163,184,.32)` | Input, card and row outlines |
| `--c-border-s` | `#F1F4F8` | `rgba(148,163,184,.10)` | Faintest hairline: code blocks, table cell internals |

### Accent and semantic states

| Token | Light | Dark | Role |
|---|---|---|---|
| `--c-accent` | `#2563EB` | `#2563EB` | **Primary CTA only** — the fill of the primary action |
| `--c-accent-hover` | `#1D4ED8` | `#3B82F6` | Primary CTA hover |
| `--c-accent-soft` | `rgba(59,130,246,.12)` | `rgba(96,165,250,.16)` | Focus ring, selected/active tint |
| `--c-accent-text` | `#173E9B` | `#4F9BEF` | The accent as **text / icon / hairline / focus ring**. The fill blue cannot carry a label, or a 1px line, on a light surface, so this palette splits it: the deep blue is 9.2:1 on the canvas and stays 0.064 OKLab away from `--c-kind-read`; on dark the ink lifts to `#4F9BEF` (5.9:1 on the card surface, 0.071 away from `--c-kind-agent`). |
| `--c-on-accent` | `#FFFFFF` | `#FFFFFF` | The label colour that sits **on** an accent fill — white on `#2563EB` is 5.1:1 |
| `--c-danger` / `--c-danger-soft` | `#B3311F` / `rgba(179,49,31,.10)` | `#E5655C` / `rgba(229,101,92,.14)` | Errors, destructive actions |
| `--c-success` / `--c-success-soft` | `#16702D` / `rgba(22,112,45,.10)` | `#3BB55C` / `rgba(59,181,92,.14)` | Success, running/done state |
| `--c-success-text` | `#14682B` | = `--c-success` | The success hue as **text**: the darker twin an 11px state label needs on `--c-success-soft` (5.3:1 on the wash over the darkest light canvas; the fill alone is 4.8:1) |
| `--c-warning` / `--c-warning-soft` | `#B07500` / `rgba(176,117,0,.10)` | `#E0A33C` / `rgba(224,163,60,.14)` | Warnings, elevated risk |
| `--c-warning-text` | `#7A5000` | = `--c-warning` | The warning hue as **text**: `#B07500` is 3.5:1 on its own wash, this twin is 6.3:1 |

Semantic colours are functional (status, risk level, attachment kind) and are the
first of the two sanctioned exceptions to "one accent". Never use them
decoratively.

> **Split rule:** a rule that paints an accent **fill** uses `--c-accent`; a rule
> that paints an accent **line or label** uses `--c-accent-text`. Mixing them up
> is what makes a pastel palette unreadable.

> **The same split applies to success:** a green **dot, rule or fill** uses
> `--c-success`; a green **label** uses `--c-success-text`. The History panel's
> running badge (`.history-running-badge`) is the reference case.

#### Tool-kind hues — `--c-kind-*`

A transcript tool row answers two questions on two channels: the **glyph on the
left** says *what ran*, the **mark on the right** says *how it ended*. The mark
keeps the semantic tokens above; the glyph takes a kind hue. A kind hue is
functional in exactly the sense the semantic set is — it encodes a category, not
decoration — and it is confined to that glyph (`.tool-kind--*`, 10–12px): it
never fills a row, tints a surface, or paints a label or a line.

| Token | Light | Dark | Kind |
|---|---|---|---|
| `--c-kind-read` | `#254CBA` | `#A9C4FC` | Reading: `file_actions read` / `list` / `diff` |
| `--c-kind-write` | `#931A77` | `#F8A5DD` | Mutating: `file_actions write` / `patch` / `delete` / `move` / `mkdir` |
| `--c-kind-search` | `#0B7F7F` | `#25C2C2` | Looking something up: `file_actions search` |
| `--c-kind-exec` | `#6D540A` | `#E4C062` | Processes: `run_shell`, `serve`, `background_task` |
| `--c-kind-knowledge` | `#6A34AB` | `#B699EB` | The assistant's own stores: `memory`, `use_skill`, `skill_read` |
| `--c-kind-plan` | `#0A6650` | `#78DCA9` | Its own bookkeeping: `todos`, `timer_*`, `calculator` |
| `--c-kind-agent` | `#2F62D8` | `#86A8F7` | Work handed to someone else: `call_subagent`, the task tools, the planner |

`external` — MCP / plugin, work done outside the workspace — keeps a glyph and a
label of its own but no hue: it is a sub-family of `exec` (both leave the app's
own state) and shares that ink. An unknown tool falls back to `--c-muted`.

`agent` is a token of its own rather than the obvious reuse of `--c-accent-text`,
because a palette may re-hue the accent: macaron's rose accent `#D6346B` once
landed on `--c-kind-write` at ΔE 0.021 — the sub-agent row would have read as a
file write. A category colour must not move with the palette.

**Nine kinds, seven hues.** The hue groups the family, the glyph names the tool,
and that is a measured limit rather than a preference: eight independent hues on
these card fills put the closest pair at OKLab ΔE 0.04, which is one colour at
12px. The tightest pair in use is `agent` vs `read` at 0.073 — visible only as
different glyphs, which is why a kind mark must never be the only signal. The
mapping and the numbers live in `docs/tool-call-icons-plan.md` §2.2.

Rules for a new kind:

- Run `python scripts/kind-ink-check.py` (`src/App.css` by default) **before**
  adding a value. It composites `--c-card-tool` over `--c-bg` for all six
  theme × palette combinations and fails when a kind ink drops under 3:1
  contrast, two kind inks land under OKLab ΔE 0.06, or a kind ink lands under
  0.05 of a status ink (`--c-danger` / `--c-warning` / `--c-success` /
  `--c-muted` / `--c-card-tool-rule`).
- Declare the values in `:root` and `[data-theme="dark"]` **only**. A palette
  never re-hues a kind: these seven were measured against all three palettes' card
  fills (worst case 4.14:1 light, 5.47:1 dark), so an override would be a
  regression, not a fix.
- A kind mark is never the only signal. The row's status mark and its words carry
  the outcome, so a reader who cannot separate two hues still gets both facts.
- A kind glyph holds a fixed slot, never its natural width: 13px in a transcript
  row, 14px in the Tools panel, plus the row's own gap. The icons do not share an
  aspect ratio (the folder is 512×512, the open folder 640×512), so the slot is
  what puts the text beside a glyph on one x — and it is what lets the collapsed
  tool card's dimmed third line be indented by exactly slot + gap, so its two
  preview lines start on the same left edge (`.tool-call-group-preview` →
  `--preview-indent`).

**The desktop notification card's title** (`.notify-card-title`, the `notify`
window) carries one of four semantic kinds: `done` stays plain `--c-text`,
`error` takes `--c-danger`, `ask` (a `todos ask` question waiting for an
answer) takes `--c-accent-text` — the accent as a label — and `confirm` (a
risk approval waiting for the user) takes `--c-warning`. The card body is
`--c-body`, not the muted step: the card's colour blocks lower the local
background contrast on every form of the material — the wash at the `off` level
and under `data-glass-fallback`, the tinted composite under `data-vibrancy`
(measured: `--c-muted` fell to 3.2:1 at the card's darkest corner, which is why
the body never uses it; `--c-body` holds ≥ 4.66:1 and the title ≥ 5.55:1 across
all three palettes, both themes and all four glass levels, over a deliberately
dark desktop) — and size plus weight still separate title and body. No other
surface may reuse these kind classes.

### Terminal palette — `--c-ansi-*`

A `run_shell` result carries the colouring the terminal would have shown: SGR
escape sequences (`ESC [ 7 m`, `ESC [ 32;1 m` …). `src/utils/ansi.ts` reads them
and `AnsiText` paints them (PATCH v2.16), so the inspector's output section and
the transcript row's expanded head read as the console read — never as `[7m`
standing in the words. A terminal's sixteen colours are a family of their own,
the way syntax highlighting is: they do not mean "error" or "exec", are confined
to the spans they colour, and must never be read as an app state.

| Token | Light | Dark | SGR |
|---|---|---|---|
| `--c-ansi-black` | `#0F172A` | `#7C8BA1` | `30` |
| `--c-ansi-red` | `#B3311F` | `#E5655C` | `31` |
| `--c-ansi-green` | `#14682B` | `#3BB55C` | `32` |
| `--c-ansi-yellow` | `#7A5000` | `#E0A33C` | `33` |
| `--c-ansi-blue` | `#173E9B` | `#4F9BEF` | `34` |
| `--c-ansi-magenta` | `#931A77` | `#F8A5DD` | `35` |
| `--c-ansi-cyan` | `#0B7373` | `#25C2C2` | `36` |
| `--c-ansi-white` | `#334155` | `#C7D2E0` | `37` |
| `--c-ansi-bright-black` | `#52627A` | `#94A3B8` | `90` |
| `--c-ansi-bright-red` | `#BF3823` | `#FF8A82` | `91` |
| `--c-ansi-bright-green` | `#1A7A33` | `#5FD37C` | `92` |
| `--c-ansi-bright-yellow` | `#8F6100` | `#F2C56A` | `93` |
| `--c-ansi-bright-blue` | `#254CBA` | `#7FB8FF` | `94` |
| `--c-ansi-bright-magenta` | `#A82487` | `#FFC2EC` | `95` |
| `--c-ansi-bright-cyan` | `#0A7676` | `#5EDBDB` | `96` |
| `--c-ansi-bright-white` | `#0F172A` | `#E8ECF1` | `97` |

The values borrow the ink each hue already wears in this palette (text, danger,
success-text, warning-text, accent-text, the kind hues, body, muted) because
those were measured on these canvases; black and white are the ink ramp, not a
literal black and white, which would not read on a light sheet. Declared in
`:root` and `[data-theme="dark"]` **only** — a palette never re-hues a terminal
colour. Measured on all six theme × palette canvases: light worst 4.82:1
(`--c-ansi-bright-cyan` on Cream's `#F9F1DB`), dark worst 5.00:1
(`--c-ansi-black` on Cream dark's `#1E1A14`).

The classes live in `src/components/AnsiText.css`: `.ansi-fg-{name}` /
`.ansi-fg-bright-{name}` and `.ansi-bg-{name}` / `.ansi-bg-bright-{name}` name a
token; `.ansi-fg-ink` / `.ansi-fg-canvas` and `.ansi-bg-ink` / `.ansi-bg-canvas`
are `--c-text` / `--c-bg` and serve reverse video — SGR 7 swaps ink and fill, so
a lone `ESC [ 7 m` is `--c-text` behind the word with `--c-bg` as its text (the
`Select-String` match highlight). `.ansi-on-fill` puts the text on `--c-bg` when
a fill was named with no colour of its own. `.ansi-dim` is `--c-muted` and only
wins when the run named no colour (dimming a colour would drop it under the
4.5:1 floor). `.ansi-bold` is 600, `.ansi-italic`, `.ansi-underline`.

### Surface washes

| Token | Default | Role |
|---|---|---|
| `--c-bg-image` | `none` | Optional wash over the canvas (`body`, `.chat-area`, `.messages`) |
| `--c-code-image` | `none` | Optional wash over code blocks |
| `--c-reason-image` | `none` | Optional wash over reasoning / quote surfaces |
| `--glass-ambient` | `none` | Stand-in backdrop painted on `body::before` where no window backdrop exists (`data-glass-fallback`) |

`none` everywhere but in the Cream palette, which fills them with the oklab
gradients of its adjacent group. A rule that uses them must set
`background-color` first and `background-image` after — the `background`
shorthand resets the image.

### Code and reasoning surfaces

`--c-code` and `--c-reason` both resolve to the alternate surface (`#F1F5F9` /
`rgba(255,255,255,.06)` / `.04`); `--c-reason-b` is the matching border
(`#E8ECF1` on the default light palette).

### Elevation — deliberately absent

```css
--shadow-sm: none;
--shadow-md: none;
--shadow-lg: none;
--shadow-panel: none;
```

The names are kept as no-ops so legacy rules still parse.

**Scroll-edge shade — the one sanctioned shadow.** Two extra tokens exist beside
the no-ops, for the transcript's top and bottom boundary only:

```css
--c-scroll-shade: rgba(0, 0, 0, 0.18);            /* light; dark: 0.55 black */
--shadow-scroll-top: 0 12px 18px -12px var(--c-scroll-shade);
--shadow-scroll-bottom: 0 -12px 18px -12px var(--c-scroll-shade);
```

They are applied by `.toolbar.is-scrolled` / `.input-area.is-scrolled`, toggled
from the transcript's scroll handler whenever content is hidden past that bar —
the shade is a scroll cue, not depth. Never reuse them on anything else, and
never give a panel or popup a shadow of its own.

> **Gotcha:** `box-shadow: 0 1px 3px rgba(...), var(--shadow-sm)` is **invalid CSS**
> once the token is `none` — the whole declaration is dropped silently. Never mix a
> literal shadow with a `--shadow-*` token. Focus rings are written as a single
> ring: `box-shadow: 0 0 0 3px var(--c-accent-soft)`.

### Radii

```css
--r-sm: 4px;  --r-md: 4px;  --r-lg: 4px;  --r-xl: 4px;  --r-pill: 4px;
--r-toast: 8px;  --r-window: 4px;
--r-voice-pill: 28px; /* only the voice capsule silhouette and its controls */
```

`--r-voice-pill` is not an in-app control radius: it belongs to the shrunk
main-window voice capsule (see *Window chrome → Voice input capsule*), never
to cards, chips, inputs or buttons in the normal frame.

`--r-pill` is a **historical name**, not a pill — it is 4px so old chip styles
square off with everything else. New code should write `4px` or `var(--r-sm)`.

The remaining two are not in-app radii: they are the two *windows'* own
corners, set at the window and never at a surface inside it.

**`--r-window: 4px` — the main frame.** The window is frameless on every
platform, and a frameless window has no OS-drawn corner: Windows leaves an
undecorated window square (DWM rounds only the toast), and on Linux the corner
belongs to the WM, which knows nothing about this app's frame. So the webview
paints it —
`html[data-window="frame"] { clip-path: inset(0 round var(--r-window)); }` in
`App.css`, keyed off the `data-window` attribute `index.html` carries — and one
clip is enough because every layer that reaches the edge (the fixed titlebar,
the start screen, the glass wash on `body::before`) lives inside the root. The
page's own fill is the exception: a background on `html` / `body` propagates to
the canvas, which the *viewport* paints, so no clip on the root can reach it.
It is therefore painted one level in, on `body::after` inside the clip, and the
canvas is left empty for the window's own transparency (`transparent(true)` in
`src-tauri/src/lib.rs`) to show through. A `border-radius` cannot stand in for
any of this: a parent's rounded corner does not clip a child's background.
macOS is the one platform where a
*native* surface carries a corner too — the vibrancy sheet behind the webview —
and it is given the same value (`FRAME_CORNER_RADIUS` in
`src-tauri/src/lib.rs`), so its arc cannot show past the painted one.

**`--r-toast: 8px` — the desktop notification card.** The card (the `notify`
window, see `src-tauri/src/notify.rs` and `.notify-*` in `App.css`) is the only
*surface* allowed a larger radius, and it is not an in-app surface: it floats
over the *desktop*, next to the system's own toast cards. The value is not
chosen freely — it is the corner the OS gives that window: 8px is
`DWMWCP_ROUND` on Windows (`round_window` in `notify.rs`) and the same radius on
macOS's popover sheet (`WINDOW_CORNER_RADIUS`), so the card's painted corner,
its backdrop and its silhouette share one corner. There is no round-avatar
frame inside it any more — the left-hand figure is the app's own rabbit face,
which is its own shape. Never propagate either value to in-app chrome — inside
the window, 4px stays the rule.

### Motion

```css
--t-dur: 0.18s;
--t-ease: cubic-bezier(0.25, 1, 0.5, 1);
```

Use as `transition: background-color var(--t-dur) var(--t-ease)`. 180ms is the top
of the 120–200ms band the interaction spec asks for; anything longer reads as lag
in a keyboard-driven tool. The curve is a fast-out / slow-in ease (Out Quad). The
only sanctioned deviation is `box-shadow 0.25s var(--t-ease)` on the inset
focus/active ring of primary buttons.

### Legacy aliases that must stay

`--c-text-secondary` (→ the muted ink), `--c-bg-secondary` (→ alternate surface). They are
referenced by `ModelSelect.css`; removing them silently
breaks those rules.

---

## Typography

- **Family:** two bundled faces behind two tokens. `--font-sans` on `:root`:
  `"Inter"` for Latin, digits and punctuation, then `"MiSans"` for Chinese, then
  the system CJK stack (`Segoe UI` / `Microsoft YaHei` / `PingFang SC`) as the
  last resort. Everything inherits it; code, ids and counters switch to
  `--font-mono` (`Cascadia Code` → `Consolas`, with MiSans/YaHei carrying the
  Chinese inside code). **A family list written at a call site is a bug** — that
  is what five copied stacks were before the pair moved into tokens.
- **Why a pair and not one face:** Inter ships no CJK glyphs, so the browser
  resolves each character on its own — Latin from Inter, Chinese from MiSans,
  emoji and rare ideographs from the OS. Nothing is ever a tofu box, and no
  `:lang()` switch is needed (the old `.message-content :lang(zh)` rule was
  removed for exactly that reason; it forced YaHei over MiSans).
- **Every file is a generated subset**, built by `scripts/build-fonts.py` into
  `src/assets/fonts/` with the licence notes beside them: Inter's Latin subset
  (68 KB + 74 KB italic, all weights and `opsz`), and MiSans' variable Chinese
  subset (`wght` 150–700, 10 416 glyphs = GB2312 ∪ Big5 level 1 ∪ every
  character the three i18n catalogues contain) cut into two `unicode-range`
  slices — a ~716 KB core carrying the characters the app's own text uses, and
  a ~2.8 MB tail for the rest. Same outlines, same axis, one character per
  slice: an all-English session reads neither, a Chinese one reads the core for
  its chrome and defers the tail to the first rare glyph. The rules are
  generated into `misans-slices.css`, so never hand-edit the ranges or the
  files; the MiSans notice explains the licensing boundary.
- **Base size:** `14px` on `:root`.
- **Letter-spacing: `normal` everywhere.** No negative tracking, no tracking on
  labels. This is the single most visible departure from typical "tech brand"
  typography and it is intentional.
- **Weights: `400` and `500` only.** No `600`, no `700`, no `300`.

| Role | Size | Weight | Line height |
|---|---|---|---|
| Empty-state headline | 17px | 500 | 1.4 |
| Panel / dialog / section title | 15–17px | 500 | 1.3 |
| Nav, toolbar, buttons, field labels, item names | 14px | 500 | 1.2 |
| Chat body, prose | 14px | 400 | 1.65 |
| Settings controls & labels (compact zone) | 13px | 400 / 500 | 1.5 |
| Descriptions, meta, hints, badges | 12px | 400 | 1.5 |
| Code | 13px | 400 | 1.6 |

---

## Components

### Primary CTA — the only place the accent is allowed

`.send-btn`, `.btn-primary`, `.settings-btn-primary`

```css
background: var(--c-accent);
color: #FFFFFF;
border: 3px solid transparent;   /* reserves the ring's space */
border-radius: 4px;
font-weight: 500;
transition: background-color var(--t-dur) var(--t-ease),
            border-color var(--t-dur) var(--t-ease),
            box-shadow 0.25s var(--t-ease);
```

- Hover → `--c-accent-hover`. Nothing else moves.
- Active / `:focus-visible` → `box-shadow: rgba(0,0,0,.2) 0 0 0 2px inset`.
- Disabled → `opacity: .4–.5`, `cursor: not-allowed`, no shadow — **except**
  the composer's `send-btn`, whose empty state is "nothing to send" rather than
  "this action is unavailable": it swaps the accent fill for the neighbours' own
  surface (`--c-field`) and hairline and keeps `--c-muted` ink, so the corner of
  an empty composer holds a quiet third field instead of a large pale blue slab
  (measured: mean ink chroma 61 → 4.6).
  That hairline is an **outline at `-1px`**, never an inset shadow: an inset
  shadow is clipped to the padding box, so with the CTA's 3px transparent border
  it drew a 66×28 frame 3px inside the 72×34 box and the empty button looked
  smaller than the filled one. The outline lands on the outermost pixel of the
  same box, so toggling states changes colour only — never size.
- Heights: 34px in the chat input row and Settings, 36px in sidebar panels.
- One primary CTA per view. If two actions compete, one becomes secondary.

### Secondary button

White fill, `--c-body` label, 1px `--c-border-i` outline, 4px radius. Hover →
`--c-surface-2` fill and `--c-muted` outline.

### Tinted action

`.settings-btn-tinted` — the secondary action that reloads state (fetching the
model list). `--c-accent-soft` fill, `--c-accent-text` label, no outline. Hover
→ `--c-accent` fill and `--c-on-accent` label. The soft tint never replaces the
primary CTA; both may not appear in the same row.

### Nav / toolbar button

Transparent, 14px/500, `--c-text`, 4px radius, `min-height: 32px`, `padding: 4px 12px`.
Hover uses `--c-hover`. The open sidebar panel is a *fill*, never a colour change
or an underline: the sliding `.toolbar-selection` wash is `--c-accent-soft` — the
same active-row fill every list in the app uses — and the active button carries a
4px `--c-accent` dot under its label, so the state still reads once the label is
gone.

The row is three clusters separated by hairlines (`.toolbar-sep`: a 5px box with a
1px `--c-border-i` line down its middle — the structural `--c-border` is invisible
on the glass band — so its measured width is the box and the gap math stays a
plain sum): fixed navigation on the left (`.toolbar-lead`: New Chat), the tools in
`.toolbar-actions`, History / Settings at the right. The capability panels (Sub
Agents, Skills, MCP, Tools) travel as one bare `.toolbar-group` (gap 2px, no
fill); the dynamic group — the plugin menus and the `⋯` trigger — is
`.toolbar-group.toolbar-group--plugins` on the `--c-hover` wash, and a hovered
button inside it deepens to `--c-active` so the wash still reads. Every button
inside `.toolbar-actions` — the four in the cluster, plugin menus, History and
Settings alike — is inset `4px 8px`, so the visible gap between two labels is one
18px pitch wherever the pair sits (8 + 2 + 8); the buttons still end on the
toolbar's own 12px padding, in line with the window controls above. The group is
deliberately **not** positioned — every button's `offsetLeft` has to keep
resolving against `.toolbar-actions`, which is the coordinate space the sliding
`.toolbar-selection` fill is measured in.

The row re-plans itself from its own width (`ResizeObserver` on `.toolbar-actions`,
never the window size; `toolbarLayout.ts` is the DOM-free decision): whole entries
fold in order — plugin menus, then Tools, MCP, Skills, Agents — while the labels
stay. The labels (`.is-compact` hides `.toolbar-btn-label`, the counts and
`.plugin-menu-label`) only go once the bare icon row already fills
`COMPACT_AT_RATIO` (80%) of the available width; below that the row folds entries
into the "more" card instead of dropping the words.
Plugin menus are capped at three in the row regardless of width
(`splitRowPluginMenus`, `pluginMenus.ts`); the rest are folded from the start.
History and Settings never fold, and New Chat keeps its label at every tier. A
folded entry is never hidden without a way back: while anything is folded the
`⋯` button (`ToolbarMoreMenu`) appears at the end of the plugin group, and its
card lists exactly what was
folded — the folded built-in tools and the folded plugin menus, grouped — not a
complete index: entries still in the row are not repeated, and History / Settings
never appear there. A multi-item plugin menu carries a `⌄` caret
(`.toolbar-btn-caret`, 9px `--c-placeholder`); nothing else does, because only a
menu opens a dropdown. Widths come from an off-screen mirror (`.toolbar-measure`)
rendering each foldable entry in both forms; it sits outside `.toolbar-actions` so
the compact rule cannot shrink a measurement.

A panel count (`.toolbar-btn-count`) is a figure, not a state: it sits in the
button's own label flow as an 11px/400 `--c-placeholder` number with tabular
figures and no fill of its own, and follows the button to `--c-text` on
hover/active. Against the 14px/500 label it reads as a quantity hanging off the
word rather than a second word.
Four accent badges would decorate four panels instead of marking anything, and
the accent is spent on the view's one primary action. The one exception is
`.toolbar-btn-count--waiting` — a conversation blocked on the user — which
keeps `--c-warning-text`, because that one *is* a state.

### Icon button

`.close-btn` and the panel action buttons: transparent, `--c-muted` glyph,
4px radius. Hover → `--c-hover` fill + `--c-text`. Destructive variant →
`--c-danger-soft` fill + `--c-danger` glyph.

A glyph may also carry a **state**, which outranks the hover repaint: the MCP
panel's test bolt is `--c-success` while the backend's own check accepts that
server and `--c-danger` while it rejects it, and it stays that ink under the
pointer — the colour is the answer, and a hover that erased it would hide the
one thing the icon is for. "Not checked yet" stays `--c-muted`: an unresolved
question is not a failure. This is the only reason a glyph leaves the muted
ink; merely being clickable never does.

### Text action

`.text-btn` — a word that behaves like a control ("More settings", "Show all").
Transparent with **no frame at rest**: the `--c-accent-text` label at 12px/500,
4px radius, `padding: 1px 6px` (plus a 6px gap before a trailing glyph), is the
whole affordance. Because the accent is doing the work here, a text action never
shares its row with a second accent. Hover → `--c-accent-soft` fill and nothing
else: the label keeps `--c-accent-text`, which is that hue's legible form
(the deep blue `#173E9B` is 9.6:1 on white, against 3.7:1 for its `#3B82F6` fill twin). Focus →
1px `--c-accent-text` outline at a 1px offset. A glyph inside it takes
`currentColor`, never `--c-muted`. One line tall (~21px) — that is what makes it
usable inside a 13px settings row.

### Disclosure row

`.section-toggle` is the full-panel fold: a full-width transparent button with a
14px/500 `--c-text` label on the left and an 11px `--c-muted` chevron on the
right, plus `aria-expanded` and a 1px `--c-accent-text` focus outline. The body
is rendered only while expanded. A collapsed section must never hide its master
control — the primary switch of the section stays outside the fold, so the
collapsed state still tells the user whether the feature is on.

When the fold belongs to a *single settings row* rather than to the whole panel
(Sub Agents → orchestration settings), the trigger is the inline variant: the
borderless `.text-btn` reading "More settings", placed directly after the row's
13px label, carrying an 11px chevron in `currentColor` so it matches the accent
label, plus `aria-expanded` / `aria-controls`; the row's master switch keeps the
far right end. The folded body renders below the row.

### Inputs, textareas, selects

```css
height: 34px;                    /* textarea: 6.5px 11px padding, 34px exactly */
border: 1px solid var(--c-border-i);
border-radius: 4px;
background: var(--c-surface);
font-size: 14px;                 /* 13px in the compact Settings zone */
transition: border-color var(--t-dur) var(--t-ease);
```

The composer field is the exception: it is **borderless and transparent** — the
frame is `.composer-frame`'s Halo card (*The Halo card*), so the textarea
carries no border, no fill and no radius of its own, and the focus ring is the
card's.

Focus is a **border-colour change to `--c-accent-text`** — no glow, no ring, no shadow.
Placeholder uses `--c-placeholder`; the composer's own hint is a step lighter
(`color-mix(in srgb, var(--c-placeholder) 78%, transparent)`) because it is a
long line of policy text ("@ file, / skill, Enter") that would otherwise weigh
as much as the empty field's border.

The composer field's padding is `6.5px 11px`, not 6px: with the field
borderless, 6.5 + the 21px line (14px × 1.5) + 6.5 is exactly the 34px compact
line the pickers and the send button sit on, so the
placeholder shares their centre line. (While the field still carried its own
1px border the same 34px came from 5.5 + border + line + 5.5 + border.)

The composer is **one Halo card** (Cult UI Prompt Composer / HaloInput /
BorderBeamInput, PATCH v2.15). The row (`.input-row`) holds the card
(`.composer-frame`) — no mode switch: the per-conversation modes are switched
with the built-in `/plan` / `/research` commands typed in the field (see
"Message-tail document row"). The card is `--c-field` fill, 1px
`--c-border-i`, 4px radius,
`0 5px` side inset at rest and 6px padding when expanded; the composer band
takes the transcript's 980px measure, so the row lines up with the reading
column above it. The textarea is borderless and transparent inside the card,
and its line count decides only how tall the card is. One line: a single 34px
row — field, model picker, optional thinking-depth selector, primary
`send-btn`. More than one line: the **row itself becomes the card** — border,
radius, fill and 6px padding move to `.input-row.composer-multiline` and
`.composer-frame` steps out of the box tree with `display: contents`, so the
composer's own grammar strip and the controls group sit on the second line,
controls right-aligned. Focus is a border-colour change plus the rim
(`:focus-within`) — one ring for the whole card, not one per control. Inside
the card the pickers drop their own field box
(`.composer-controls .dropdown-trigger`: transparent border and fill,
`--c-hover` on hover, accent border on focus/open), because the card is the
only frame the row should draw. No elevation; the mention popups keep anchoring
above the row in both states.


#### Composer trigger strip (`.composer-tool`)

The expanded composer's second line starts with `@` file, `/` capability and
`#` folder. Each tool is a quiet text button: 12px `--c-muted` label, the character
itself as `--c-accent-text` ink at 13px/600, `min-height: 34px`,
`padding: 4px 8px`, 4px radius, transparent at rest. Hover → `--c-hover` fill and
a `--c-text` label; focus → a 1px `--c-accent-text` outline at a 1px offset.
The accent sits on the character only, so the row still carries exactly one
accent *control* — the `send-btn`. Below 560px the words drop and the glyphs
carry the row.

A button writes the character typing would have written and then hands over to
the same `sync*` function (`insertComposerTrigger` in `App.tsx`), so the popup
query, the caret reset and the acceptance rules stay in one place. There is no
`+` button: a sub-agent role is picked from the `/` capability list. `#`
follows its popup's own gate and is absent once a turn exists (it also
disappears once the conversation carries a frozen sub-workspace).

**The strip exists only in the expanded state.** The single-line layout has a
measured reference width (`row.offsetWidth − 12 − controls group − 6`; the 12
is the card's chrome at rest — 1px frame + 5px inset a
side — carried in `measureComposer` as a constant, and the width is the row's
border box, which the band fixes in both layouts; `clientWidth` or the row's
computed padding would let the frame, and the expanded state's 6px padding,
into the measurement and the wrap decision would oscillate);
an extra inline element there would narrow the live field while the twin still
measures the old width, and the composer could never return to one line.
`composerControlsWidth` counts the controls group's children; in the expanded
layout CSS `order` pulls the full-width textarea to the first line and sends
the strip and the controls group to the second. The resting field stays
exactly as it was, and the placeholder teaches
the same three
characters — in a new conversation only. `#` (and the `/` picker's agent rows)
are frozen by the first send, so a continuing conversation reads the shorter
hint (`app.inputPlaceholder`, without them) and the fresh composer reads
`app.inputPlaceholderNew`.

#### Primary button while a turn runs (`send-btn`)

The composer's send is the shared primary CTA reduced to its glyph
(`.send-btn--icon`, PATCH v2.15): a 34×34 accent square at the card's right
end, `padding: 0`, an inline Font Awesome icon, and the label it used to print
carried as `aria-label` and `title` — an icon-only button still needs a name.
The plain `.send-btn` keeps its text layout for the Markdown editor's Save and
the plan review's Submit.

The glyph has three states (and `faSpinner` while a stop-with-summary runs); a
busy turn picks between the last two by what the composer holds:

| Composer | Glyph | Accessible name | Action |
| --- | --- | --- | --- |
| idle | `faArrowUp` | `app.send` | start a new turn |
| busy, box empty | `faStop` | `app.stop` | stop the running turn |
| busy, box has text | `faArrowUp` | `app.append` | join the running turn |

Appending is `appendComposer()` in `App.tsx` — the same function Enter calls, so
the button and the keyboard cannot drift apart, including the background-driver
case that injects straight into its own stream. The `title` spells out the one
asymmetry: stopping while the box holds text has no button (clear it first),
because a button that says it will add the message must never discard it.

The resting row's 1px frame is the *same* border the expanded state draws — it
was reserved as a transparent border before PATCH v2.15, so painting it changed
no layout — and the switch to two lines only re-insets it: padding, the
textarea's height and the controls' travel, all on `--t-dur` / `--t-ease` — the
one place a size change animates, and `prefers-reduced-motion` keeps only the
colour transition.
The line count is measured on a hidden twin of the textarea at a fixed width,
so the live field never resets to `height: auto` mid-measurement and the
transition stays continuous. The controls group keeps its content width in
both states and slides between rows with framer-motion's `layout` (same
`--t-dur` / `--t-ease` values, disabled under reduced motion), so the switch
reads as one continuous movement rather than a reflow snap.

#### The Halo card — rim and beam (PATCH v2.15)

Cult UI's Halo kit, as far as this app allows it: **one 1px rim, one 1px beam,
one pace**, all mixed from the active palette's own tokens (`--halo-rim-idle`,
`--halo-rim-card`, `--halo-rim-quiet`, `--halo-beam`, `--halo-line`,
`--t-halo-rim: 7s`, `--t-halo-beam: 5s`, `--t-halo-scan: 1.8s`; `--voice-*`
alias them, so the voice capsule's CSS did not change).

- **The composer, always** (`.composer-frame` collapsed,
  `.input-row.composer-multiline` expanded): two 1px layers.
  - the **rim** (`::before`, Cult UI HaloInput) — a gradient ring cut out with
    `mask-composite` at `inset: -1px` + `padding: 1px`, so it sits on the
    card's own border and never bleeds through a translucent `--c-field`
    (glass). Rest: `--halo-rim-card` (palette borders + a touch of the accent
    at the light corner). Focus: the same gradient with the accent mixed to
    58%. A running turn (`.is-busy`): a conic accent rim that turns at
    `--t-halo-rim`, composed on the ring itself because `--halo-rim-angle` is
    a registered `@property` and only the animating element sees it turn (the
    same trick `VoiceInputBar.css` uses).
  - the **beam** (`::after`, Cult UI BorderBeamInput, `beamSize="line"`) — a
    1px accent band travelling the card's own bottom edge (`bottom: -1px`, the
    border row, not the floor inside it). Rest: `--halo-beam` at
    `--t-halo-beam` (half strength, slow). A running turn: `--halo-line` at
    `--t-halo-scan`.
  - In the expanded layout the card is the row, so the ring and the beam are
    the row's `::before` / `::after` and `.composer-frame`'s own pseudos are
    switched off — `display: contents` gives it no box to cut a ring out of.
- **A running tool round** (`.tool-call-group--running`): its 1px hairline
  takes `--halo-rim-quiet` (the accent mixed into `--c-border`), and the same
  1px band scans the card's bottom edge. Static border, moving line.
- **A hairline, never a surface**: the rim and the beam are 1px marks — never a
  fill, never a glow, never a second accent. A new consumer takes the
  `--halo-*` tokens rather than re-deriving the gradients, and `--voice-fill`
  stays capsule-only.
- `prefers-reduced-motion: reduce` stops every animation: the turning rim
  stays where it is and the beam parks mid-card (`background-position: 40% 0`).

A `<select>` is never a native one. The list it opens is drawn by the platform —
GTK on Linux, a menu on macOS, its own popup on Windows — so the OS, not this
document, would author the control's loudest state. Every picker goes through
`components/Dropdown.tsx` instead; the platform-drawn `option` pair left `App.css`
with the last native select.

### Dropdowns

One primitive: a field-shaped trigger plus a `Portal`-mounted listbox, classes
only in `App.css` (`.dropdown-trigger*`, `.dropdown-chevron`, `.dropdown-popup`,
`.dropdown-list`, `.dropdown-option*`, `.dropdown-scrollbar*`). A component sheet
may add a width cap, a leading glyph or a row's own badges — never a frame.

| Part | Spec |
|---|---|
| Trigger | The field anatomy above: 34px, 1px `--c-border-i`, 4px radius, `--c-field` fill, 13px in the compact zone. **No hover fill** — a closed dropdown is a field, not a button |
| Trigger, focus / open | `border-color: var(--c-accent-text)`. No ring, no glow, no elevation; `aria-expanded` carries the same tint |
| Arrow | `.dropdown-chevron`: 10×6 masked glyph tinted by `currentColor` — `--c-muted` at rest, `--c-text` when the trigger is hovered, `--c-accent-text` while open or keyboard-focused. It flips 180° on `--t-dur`/`--t-ease` and holds still under `prefers-reduced-motion` |
| Popup | `--c-popup` surface, 1px `--c-border-i`, 4px, 4px inner padding, 6px gap to the trigger, 12px viewport margin, and it flips upwards when the room below is short |
| Row | `min-height: 28px`, `padding: 4px 8px`, 4px radius, 13px. One active fill: `--c-accent-soft` — the pointer and the keyboard move the *same* row |
| Row, selected | `--c-accent-text` label at `font-weight: 500`, never 600 |
| Scroll | The native bar is hidden and a 2px `--c-muted` indicator at 45% opacity is drawn in the DOM (WebKit ignores `::-webkit-scrollbar`); it turns `--c-accent-text` while the popup is hovered |

A trigger is exactly as wide as its call site says and no wider: it shows the
field's value, so it never grows at the expense of a neighbouring input. A list
whose values run long — absolute paths, model ids — gets a **width floor on the
popup** instead (`minPopupWidth`, as the model picker does for long ids); the
popup is clamped to the viewport and grows towards the room.

The titlebar workspace indicator is the one picker that is **not** this
primitive: its trigger is the label that marks the active workspace (12px, red
hairline), and replacing it with a 34px field would turn the window's identity
line into a form control. The list it opens is therefore a **menu** — the app
menu's frame and rows — not a field's listbox. Both are single-select popups
with one active fill; what changes is the chrome they hang from.

The arrow is a **mask, not a picture**. `--icon-chevron` holds the shape only —
10×6, a shallow 35° chevron, 1.25px stroke, butt caps, miter join — so the token
carries no ink and one definition serves every theme, palette and glass level;
the primitive paints it with `currentColor`. A painted data URI would freeze a
grey into the token, need a second definition per theme, and still lose the
hover/open tint — which is why the shape sits at `linecap: butt` next to the
field's 1px hairline rather than shouting over it.

### Toggle switch

36×20 track, `border-radius: 4px`; 14×14 knob, `border-radius: 2px`,
`translateX(16px)` when checked. Off → `--c-border-i`. On → `--c-accent`.
Square corners are deliberate: a switch is a precision control here, not a pill.

### Cards, rows, list items

```css
background: var(--c-surface);
border: 1px solid var(--c-border-i);
border-radius: 4px;
padding: 10px 12px;
```

Hover deepens the outline to `--c-muted`. **No shadow, no lift, no scale.** A
disabled row is `opacity: .55`.

#### Side-panel list rows

The five sidebar lists (`.history-list`, `.skills-list`, `.tools-list`,
`.mcp-list`, `.agents-list`) share one flat row language. The panel's own sheet
is the surface, so a sidebar row is *not* a card — the rule above describes
cards elsewhere (popups, mission rows, forms):

```css
/* the list */
padding: 4px 8px 10px;
display: flex;
flex-direction: column;

/* a row */
position: relative;
padding: 9px 10px;
border-radius: var(--r-sm);
background: transparent;

/* the separator: one inset hairline between neighbours */
.history-item + .history-item::before {
  content: "";
  position: absolute;
  top: 0;
  left: 10px;
  right: 10px;
  height: 1px;
  background: var(--c-border-s);
}
```

- Hover and keyboard focus fill the row with `--c-hover`; there is no outline,
  no lift and no scale. The hairline stays — it is the list's structure, not a
  hover state.
- Titles are 14px/500 `--c-text`; metadata is 12px `--c-muted` (timestamps in
  `--c-placeholder`, tabular numerals). No negative tracking.
- A switched-off row is `opacity: .55`; its switch and actions stay reachable.
- The only accent in a list is the current History session: `.history-selection`
  (`--c-accent-soft` fill + 2px `--c-accent` leading rule) is drawn once behind
  the rows so it travels between sessions instead of blinking on each row. The
  History filter tabs use the same travelling-fill idea, and the selected
  auto-accept row in the Tools footer uses `--c-accent-soft`.
- `.toggle-switch` (36×20, `--c-knob`) is the only switch in a row; a panel
  stylesheet must not declare a local toggle.
- Row actions are 24×24 transparent icon buttons in `--c-muted`; hover →
  `--c-hover` + `--c-text`, destructive → `--c-danger-soft` + `--c-danger`.

### Provenance badge

A hairline marker that records where a row came from — e.g. an MCP server the
assistant built itself in self-evolution mode (`.mcp-self-badge`):

```css
display: inline-block;
margin-left: 6px;
padding: 0 4px;
border: 1px solid var(--c-border);
border-radius: 4px;
font-size: 11px;
font-weight: 400;
line-height: 15px;
color: var(--c-muted);
```

Metadata is neutral by construction: never a pill, never a fill, never the
accent colour. A badge that is not a state must not compete with the one accent.

### Dot-matrix icon

`src/components/DotMatrix.tsx` (the React seat) over
`src/utils/dotMatrixPainter.ts` (the renderer) — a 9×9 lattice of lit and dark
particles drawn on one canvas. It is used when the state *is* the picture: a thinking indicator
that is visibly working, a done / failed mark with the same box as the mark it
replaces, or an arbitrary drawing handed over as nine strings of nine
characters. The second entry point is a figure card, which builds its DOM
imperatively and cannot hold a React node: a figure that is not drawn yet
breathes in `breathe` until its drawing lands.

| Property | Value |
|---|---|
| Geometry | 81 dots on a fixed grid; the canvas is `size × size` CSS px over a DPR backing store. Nothing is measured, so every state is the same box |
| Dot | Lit `0.27 cell` radius, dark `0.19 cell` — the dark dot is smaller, or a dense picture turns into a solid field |
| Lit ink | `--c-dot-lit`, the accent by default. A caller that means done / failed re-points it at `--c-success` / `--c-danger`; it never writes a colour |
| Dark ink | `--c-dot-dim` — the ambient field's cool grey, thinned. An unlit lattice has to read as the same object as a lit one |
| Picture | `mask`: nine rows of nine characters (`#` lit, `.` dark) or a `DOT_ICONS` name — `check`, `cross`, `ellipsis`, `sparkle`, `plus`, `arrowUp`, `pause`, `wrench` |
| Patterns | `thinking` (random flicker, `density` lit, 2/3 by default), `static`, `breathe`, `scan`, `orbit`, `ripple`, `blink` |
| Bleed | `glow` 0–2: each lit dot casts a halo under the lattice and neighbouring halos overlap in the gaps |

**The light between the particles is the one sanctioned glow.** It is not
elevation and not a shadow: the halo is painted inside the icon's own canvas,
never reaches past the square, and is the reason a matrix reads as particles
instead of a scatter of dots. It is composited source-over at a third of the
dot's alpha — additive light cannot tint a white canvas, it only disappears —
and once more additively at 1.45 cells, which is what a dark canvas gains.
Nothing outside the painter may copy either pass: `DotMatrix.tsx` and
`figureCard.ts` both call `mountDotMatrix`, and neither knows how a dot is lit.

Motion follows the ambient-field exception rather than the interaction tokens:
the flicker runs on its own clock (`--t-dur` would read as lag), a dot ramps
fully on / fully off in 60 ms so it is never half-lit and the lit share stays
the share that was asked for, and a `static` mask, a `paused` icon and
`prefers-reduced-motion: reduce` each paint one frame and never start a loop. A
running loop also stops while the document is hidden.

`aria-hidden` by default; pass `label` only when the icon is the sole carrier of
the state. Dev gallery: `dot-matrix.html` (served by `vite dev`, not a build
input).

**Where it is used.** The lattice has two jobs, and neither of them is
decoration.

**1. A live status — a lit lattice means *working*.** Only these surfaces may
wear one; everything settled or blocked stays a dot or a glyph:

| Surface | Size | Pattern | Lit ink |
|---|---|---|---|
| `BackgroundTaskGroup` header | 14px | `ripple` | `--c-success` |
| `BackgroundTaskGroup` serve row | 12px | `breathe` — a long-lived process is steady work, not a burst | `--c-success` |
| Empty state, evolution maintenance | 22px | `thinking` | `--c-accent` (no state of its own) |
| Start screen, `.start-face` | 48px | `breathe` while the shell arrives, `thinking` while the launch-time database pass works | `--c-accent` (no state of its own) |

The start screen is the one place a lattice is large enough to be a *picture*
as well as a status: at 48px the app's own mark (the empty state's rabbit) is
legible, so the veil shows the product waking up rather than a spinner. The
pattern is still the status — it only starts `thinking` when the database is
actually being rewritten — and it is the only mark on that surface, so the
screen still says one thing at a time.

The tool card is the exception, and it is deliberate: its rows carry a
*traffic light*, one 6px lamp per state — green blinking while the call works
(fast once a tool executes, slow while the model is still reasoning), red for a
failure, a dim dot for a skipped step, a hollow ring for queued or waiting, and
no light for success. Five states share one 12px column, so each has to be a
dot of the same size; a lattice in that column would read as a second status
system instead of the same one in another state.

**2. The assistant flow's step state, on the activity rail.** PATCH v2.17 moved
the interaction blocks (thinking, plan/todos, the plan file, a tool round,
background work) onto one activity panel per run; PATCH v2.18 aligned the panel
with the demo `assistant-info.html`. Each block is a `.step` in the panel's
`<ol class="steps">`: its mark is the rail glyph in the 24px `step-rail` column
(`ActivityRail.tsx`, 14px, on the 22px title row). The glyph is shared across
kinds — the title in `--c-text` names the block — and only the state changes
its ink (keyed off the step's `data-status`): a spinning arc (stroke 2.2,
`dasharray .22 .78`, 1.8s) in `--c-accent-text` while the step works, a check
in `--c-success` once it settled, an x in `--c-danger` on a failed round, a
hollow ring in `--c-placeholder` while a round or plan only waits, the
ring-with-dash in `--c-muted` when calls were refused / cancelled / skipped.
Background work's arc wears `--c-success` (`data-tone="success"`), because it
stays alive after its turn. Before v2.17 the thinking block and the tool round
opened with a DotMatrix lattice at the head of the title; those two marks left
with the card washes. `DotMatrix` in the transcript now appears only on
background entries (`breathe`, 12px) — v2.18's serve row takes the demo's
ripple SVG instead.

| Step | State shown | Glyph |
|---|---|---|
| thinking (`ThinkingBlock`) | `message.streaming` → working, else done | arc / check |
| todo list (`TodoList`) | an item `in_progress` → working, only pending → waiting | arc / ring |
| tool round (`ToolCallGroup`) | any active call → working (all of them `waiting` → waiting); else any `error` → error; else blocked / cancelled / skipped → skipped; else done | arc / ring / x / ring-dash / check |
| background (`BackgroundTaskGroup`) | always working, `data-tone="success"` | arc in `--c-success` |
| plan file step (plan mode) | done | check |

The panel's own head (`ActivityHead`, the demo's `.activity-head`) carries
three states on `.activity[data-status]`: the spinning arc in `--c-accent-text`
while working, a check in `--c-success` when done, an x in `--c-danger` when
the turn ended in error.

That list is the whole scope. A lattice is not a loading spinner: `done`,
`failed`, `queued`, `waiting`, `blocked` and `skipped` keep their documented
marks, and no feature surface borrows the icon for decoration. The renderer
owns a lattice's motion, so a `prefers-reduced-motion` or hidden-document stop
is one behaviour rather than two; a lamp that blinks instead keeps its own
keyframe, which the same media query switches off.

### Overlays and popups

- Modal backdrop: `rgba(128,128,128,.65)` + `backdrop-filter: blur(var(--glass-blur-scrim))`.
- Popup / dialog surface: `--c-surface` + 1px `--c-border-i` + 4px radius, **no shadow**,
  opaque at every `data-glass` level and no `backdrop-filter`.
  A popup that floats *inside* the composer uses `--c-bg-secondary` instead, so it
  separates from the frosted input bar without elevation.
- Frosted bars: `background: var(--glass-backdrop)` + `backdrop-filter: blur(var(--glass-blur))`
  (`saturate(var(--glass-saturate))` added where the header tints its backdrop).
  Both tokens follow Settings → Appearance → Frosted glass.
- A popup never lives inside an ancestor that clips (`overflow: hidden`) or
  isolates a stacking context: it mounts through `Portal` into `document.body`
  and is placed `fixed` against the viewport. The plugin toolbar menus are the
  case that set the rule — the toolbar row re-plans its own widths, so a panel
  absolutely positioned inside it would be at the mercy of whatever clips next
  (the row, a scrolled section). The panels carry `.titlebar-menu--floating` and
  take their box from `placeToolbarMenu` (`pluginMenus.ts`): right-aligned with
  the button, 6px gap, 12px viewport margin, two-thirds-of-the-window height cap,
  flipped up when the room below is short; the `⋯` more panel passes its own
  420px min-width so the clamp keeps its left edge on screen too.

#### Composer mention popups (`@file`, `/` capabilities, `#folder`)

One surface, three triggers, one behaviour. `components/FileMentionPopup.css`
owns the frame — header, rows, active fill, empty state, badge box — and
`components/FileMentionPopup.tsx` (`@file`, with a per-row outcome badge),
`components/SlashMentionPopup.tsx` and `components/SubWorkspacePopup.tsx`
render those `.file-mention-*` classes.
`SlashMentionPopup.css` may only add the capability glyph colour
(`--c-accent-text`), the agent emoji box and the left-to-right description
row, and `SubWorkspacePopup.css` the folder glyph colour, the right-to-left
path and the bolder name of the "new folder" row; none may restate the frame.

- Sits `bottom: calc(100% + 6px)` inside `.input-row`, full input width,
  `max-height: 240px` with its own scroll.
- **Never takes focus.** A row accepts on `mousedown` + `preventDefault`, so the
  caret stays in the textarea and the popup is drivable by keyboard alone.
- Keyboard contract, identical for all three: `↑` / `↓` move, `Enter` / `Tab`
  accept, `Esc` dismisses. Only the active row wears the `--c-accent-soft` fill.
- Row: 4px radius, transparent at rest, `--c-hover` on hover; name `--c-text`
  500, meta (path or description) `--c-muted` 11px, truncated, `margin-left: auto`.
- The `/` picker's rows additionally wear their kind as the shared badge
  (`.file-mention-badge`, 10px `--c-muted`, 1px hairline) right after the name:
  `agent`, `skill` or `tool` — one list mixes all three, so each row says what
  it is.
- **At most one popup is open** — the token grammars are mutually exclusive
  (`@` needs a word boundary and stops at whitespace/`@`/`#`; `/` needs a word
  boundary and no whitespace/`@`/`#`; `#` opens only at the draft's first
  character or right after the line's `+agent` head — only after `+agent`
  words, so a second `#` is an ordinary character — and takes no space after
  the trigger (`#` takes no second `#` either), which is what keeps a Markdown
  heading, `C#`, the `#12` of an `@file` line range and a token inside prose
  out), so no stacking rule is needed. `+` opens no popup of its own any more:
  an `agent` row accepted from `/` writes `+token` at the draft's head (or
  right after its existing `#folder` / `+agent` head — `placeAgentToken`) and
  `hasAgentToken` reads it there.
- **`@` has one token and three outcomes, decided on send.** The list is every
  expressible path, not only what the model can read: the send step attaches
  the bytes, converts the container to Markdown, or hands the assistant the path
  and lets it parse the file with a tool (the token is rewritten to a lead-in
  plus that path on send — `pathOnlyMentions`). Each row previews
  which, with a `text` or `path` badge — the badge is the only place the popup
  promises something about the future, which is why it follows the converter
  registry rather than a hardcoded extension list. The `/` picker is the one
  capability list: a `skill` row leaves a plain `/skill-name` token in the body
  for the model to resolve with `use_skill`; an `agent` row leaves a
  `+agent-token` at the draft's head which the backend resolves into a
  session-scoped system-prompt snapshot (agent rows only in a conversation with
  no history yet); a `tool` row is a built-in command and runs at once. The `#`
  picker leaves a `#folder` token that the backend freezes into the session's
  sub-workspace — the folder this conversation's file tools and `@` list are
  confined to — and it too is offered only before the first send, because the
  folder can never change afterwards.
- **All three close while a reply streams.** The composer is then an injection
  channel, and an injected token promises an attachment, a skill load or a role
  snapshot that injected text cannot carry.

#### Chat notices (warning / error)

Warnings and errors never enter the transcript. A bar inside the message flow
pushed the conversation around as it appeared and then stayed on screen until the
next request; they now float over the chat window instead. `components/ChatNotice.tsx`
renders the `.chat-notice` rules from `src/App.css` inside `.chat-notices` — a
zero-height anchor strip in `App.tsx` directly above the transcript (below the
toolbar and its optional bars), so a notice needs no measured offset and
reserves no space.

- **Placement:** absolute, `top: 8px; left: 16px; right: 16px` — **the full
  width of the reading column**, echoing `.messages`' 16px gutters, so a long
  failure reads as one band across the conversation instead of a card parked in
  a corner. It starts below the toolbar, so it never covers its controls, and
  the strip sits at `z-index: 9` — one step under the toolbar's 10 — so its
  travel (below) passes behind that band instead of across its buttons.
- **Surface:** `--c-popup` (the floating-card fill) washed with the notice's own
  tone — `color-mix(in srgb, var(--notice-tone) 10%, var(--c-popup))`, deepening
  to 17% on hover — plus a 1px hairline mixed 34% from that same tone and a 3px
  solid rule on the left; 4px radius, **no shadow** (elevation is a z-index
  concern in this system). `--notice-tone` is declared once on `.chat-notice`
  (`--c-danger`) and re-pointed by `[data-tone="warning"]` (`--c-warning`); the
  fill, the borders, the glyph and the action button all read from it. A plain
  `--c-surface` card was invisible here: under vibrancy it sat on a translucent
  transcript of the same colour, and the Cream palettes give surface and canvas
  the same cream. Body is `--c-body` 13px / 1.55.
- **One dismiss target:** `.chat-notice-body` (glyph + text) is the `<button>` —
  click, `Enter` or `Space` closes the notice. Long text clamps to three lines
  with an ellipsis; the full message rides along as the accessible name and in
  `title`.
- **Motion:** a slide, not a fade in place. `chat-notice-in` brings the bar down
  from `translateY(calc(-100% - 8px))` — its own height above the strip, i.e. out
  of the toolbar band — into place, and `chat-notice-out` reverses it, both on
  `--t-dur` / `--t-ease`. The exit animation runs `forwards` and unmounts after
  `EXIT_MS` (200 ms in `ChatNotice.tsx`, mirroring `--t-dur`).
- **Timing:** leaves on click and on its own after **20 s**, action or not: a bar
  that waits for a manual dismissal is the thing this component replaced. One
  notice at a time; a new one replaces the old and restarts the dwell.
  `prefers-reduced-motion` drops the travel — the bar arrives in place and goes
  out in one frame; the disappearance itself is never removed.
- **At most one action**, as a compact `.inline-edit-btn` at the end of the bar
  (today: "Continue" for a turn that died half-way). Pressing it runs the action
  and dismisses the bar on the same exit.
- Nothing about a failure is rendered in the transcript: no error row, no
  failure bubble. The turn stays on disk with its `status: "error"` for history
  and for the retry path, but the user-facing report is the notice alone.

#### Image viewer (`components/ImageLightbox.tsx`)

The whole picture behind a capped one in the transcript (see *Chat transcript*).
One layer, opened by a click or by `Enter`/`Space` on the picture's tab stop:

- **Scrim and sheet:** the modal recipe above — `rgba(128,128,128,.65)` +
  `blur(var(--glass-blur-scrim))`, then a `--c-surface` card with 1px
  `--c-border-i` and a 4px radius. **No shadow**, and opacity is the only
  motion (no scale, no travel); `prefers-reduced-motion` removes the fade.
- **The picture fits the window,** never the reverse:
  `max-width: calc(100vw - 96px)`, `max-height: calc(100vh - 128px)`, aspect
  ratio preserved. The card stays centred and inside the viewport at every
  breakpoint, and the bar under the picture keeps 24px for the close control.
- **Closes on `Esc`, the scrim and `×`.** Focus moves to the `×` when the layer
  opens (a picture is not focusable content) and back to the picture on close.
  The `Esc` listener is registered in the capture phase and stops there, so the
  composer's `Esc` (clear) cannot also fire underneath a modal — the same
  discipline `TurnGate` applies to clicks.
- **A workspace image adds "Show in folder"** (the `.file-path-token` action,
  `openWorkspaceTarget(path, "reveal")`); a remote or inline one shows only the
  close control. A local picture whose sandbox read has not answered yet is a
  1×1 placeholder and refuses to open (`data-hydrated`), and the alt text is
  what names the dialog.

#### Turn gate — approval and question (`components/TurnGate.tsx`)

Every blocking ask — a risky-command approval and a `todos ask` form — is the
same card in the same layer. `TurnGate` owns the frame; `ConfirmGate` and
`TodoAskPanel` only fill its body and footer.

- **Layer:** absolutely positioned inside `.chat-area` (never a portal), so the
  scrim covers the conversation window alone and leaves the sidebar and the
  toolbar's History button usable — switching conversation is the documented
  way to reach a background ask. `inset: var(--panel-header-h) 0 0 0`,
  `z-index: 8`: under `.chat-notice` (9) and `.toolbar` (10), so a live error
  stays readable above the scrim.
- **Scrim:** the modal recipe — `rgba(128,128,128,.65)` +
  `blur(var(--glass-blur-scrim))`, fading in over `--t-dur`. Clicking it closes
  nothing: both gates are *answered*, never dismissed by accident.
- **Sheet:** scrim and card retract as one sheet, so the transcript the gate is
  asking about becomes readable while the turn stays blocked. The header's
  chevron folds it to a 30px strip: the header in one line
  (`min(600px, 100%)`, bottom corners only), flush under the toolbar, while the
  scrim goes to `opacity: 0` without its frost. The card is never unmounted, so
  typed answers survive. Clicking the strip, or `Esc`, restores it.
  Collapsed, the layer and scrim take `pointer-events: none` and the card
  `visibility: hidden`, which leaves the Tab cycle; a capture-phase `click`
  swallow on `.chat-area` keeps the transcript non-operable: a blocked turn is
  read, not driven. Reading is the one thing the folded state owes the user, so
  scrolling is guaranteed rather than inherited — a wheel anywhere on the chat
  area (the strip, the gutters, the composer bar) is forwarded to `.messages`,
  and the arrow / page / home / end keys do the same from the layer's own
  focus. One variable,
  `--gate-sheet` (0 → 1), holds the whole resting state and every animated
  property keys off it; there is no drag gesture, so a press is never half-way
  between the two states.
- **Card:** `--c-popup` + 1px `--c-border-i` + 4px radius, no shadow,
  `width: min(600px, 100%)`, `max-height: min(640px, 100%)` with the body
  scrolling; header (glyph + title + optional figure + tone chip), body, and a
  footer above a 1px `--c-border` rule at the 34px compact height. The header
  glyph carries the tone: `--c-warning` for an approval, `--c-accent-text` for a
  question — one accent per card, as everywhere else.
- **Body:** the scrim hides the transcript, so a body that asks *about* the
  conversation may open with one read-only context block above its own content
  — today the question form's message quote (see below). A quote, never a
  second card, and never more than one.
- **Session routing:** the pending record carries the `session_id` of the turn it
  blocks, and the card renders only in that conversation's window. A blocked
  *background* conversation shows nothing but a `.history-waiting-badge`
  ("approval" / "answer", which outranks the running badge — a blocked turn is
  not progressing) plus one desktop notification, and the card appears the
  moment the user switches to it. The state is app-level and survives the
  handoff from a foreground turn to a background driver untouched.
- **Keyboard:** focus moves into the card on mount and returns on unmount, Tab
  cycles inside it, `role="alertdialog"` + `aria-modal`. `Esc` dismisses a
  question (same as "Dismiss", reported to the backend as cancelled) and does
  nothing on an approval — leaving an approval is a decision, not an escape.
  A collapsed sheet takes `Esc` back first: focus leaves the card when it
  retracts, so dismissal must never be one keystroke away from a form that is
  out of sight.
- **Restore:** both gates come back after a webview reload
  (`get_pending_confirm` / `get_pending_todo_ask`); a reloaded window must never
  leave a turn waiting behind a card nobody can see.
- **Closing:** the backend owns the wait, so it also ends the card — `confirm-closed`
  (a click, a second window's answer, the 15-minute ceiling, a cancelled turn) and
  `todo-ask-closed` clear it, and the owning turn settling clears what is left.

#### Question form (`todos ask`)

The `todos` tool's `ask` action opens an interactive form while the assistant's
tool call is blocked waiting for the answers. It is the shared gate card of the
section above — one tab per question, the active question's card underneath, one
submit button for the whole form. Nothing is rendered into the transcript: the
tool-call group already carries the `Asking the user …` row, so the question has
exactly one home and can never hide behind a scrolled-away bubble.

- **Surface:** `TurnGate`'s frame (see above). The form adds no border, radius or
  height of its own: its tabs and card sit in the gate body, the gate footer
  holds the hint and the two buttons.
- **Context** (the message quote): a question is only answerable next to the
  reply that introduced it, and the scrim covers the transcript — so the body
  opens with the **visible text of the assistant message that owns the blocked
  call** (`content` alone; the reasoning is not repeated — the form is not
  asking about the thought), found in the frontend transcript by the blocked
  call's id. One block for the whole form, not one per tab: it belongs to the
  call, not to a question. It quotes the transcript's own bubble text, so it is
  a quote and not a surface: no fill, a 2px `--c-border-i` leading rule (the
  divider weight `--c-border` disappears at reading scale). The label
  ("Message") is 12px/500 `--c-muted`, the text 12px `--c-body` / 1.55,
  `pre-wrap`, `user-select: text`. Capped at 160px with its own scroll and opened
  at its end (the last line of the reply belongs to the first question), trimmed
  to the last 2000 characters. Absent — not an empty box — whenever the owning
  message cannot be identified (a sub-agent's call, a reload whose partial row
  was never persisted) or has no visible text: another message's text would be
  worse than none.
- **Tabs** (shown from two questions on): compact 12px buttons, transparent at
  rest, `--c-hover` on hover. The active tab is the selection state the History
  filter tabs use — `--c-accent-soft` fill, `--c-accent-text` label — and it is
  the only accent in the header. The tab glyph carries the answered state by
  shape (`faCircle` → `faCircleCheck`), in the tab's own colour: metadata stays
  neutral, the progress counter (`{answered}/{total}`, tabular numerals) does
  the counting.
- **Card:** `--c-btn` + 1px `--c-border-i` + 4px radius. Question 14px/500
  `--c-text`, description 12px `--c-body`. Options are full-width rows —
  transparent at rest, `--c-hover` on hover, selected `--c-accent-soft` +
  `--c-accent-text`; the row glyph is `--c-placeholder` when unselected and
  inherits when selected. The manual input (`allow_custom`, or a question with
  no options) is a textarea on `--c-field`, 4px radius, `--c-accent-text`
  focus border — the credentials input's recipe, two rows tall.
- **Actions:** the footer hint is 12px `--c-muted` ("answer every question…" →
  "ready to submit"); "Dismiss" is `.btn-secondary`, "Submit answers" is
  `.btn-primary` and the form's single accent, disabled (40% opacity) until
  every question carries an answer. Both buttons reuse the shared primitives
  at the confirm panel's `34px` minimum height — this is the compact zone.
- **Typing clears the chosen option and choosing an option clears the text** —
  one answer per question, never a mix. Submitting sends one `{id, value}` pair
  per question; the backend validates them against the options it offered.
- **Lifecycle:** the form belongs to the turn that opened it *and to that turn's
  conversation*: it renders only in the window showing that session (anywhere
  else, a History badge plus one notification — see the turn gate). It is
  restored after a webview reload from `get_pending_todo_ask`, and removed on
  the backend's `todo-ask-closed` (timeout, or an answer from another window), on
  Stop, and when the owning session's turn settles — a stale form must never
  keep asking.

#### Empty-state nap face (evolution maintenance)

The smiley above the empty state is an action while
`self_evolution_mode` is on. It is a real `<button>` around the same SVG; the
decorative hint/bubble layers sit beside it and are `aria-hidden`, while the
button's `aria-label` carries the action. When the mode is off the same face is
rendered as a plain decorative `<div>`: no hint, no hover treatment, no click
handler and no focus target. The face never travels or tilts — its only
motions are the blink, a **glance**, a **random look** and a **smile on a
moment** (`hooks/useRabbitIdle.ts`, table in `utils/rabbitIdle.ts`). The
**glance**: the two eyes slide as one group (`RABBIT_LOOK_MAX_X` 5.2 / `_Y`
2.8 of the 64-unit viewBox, ~8×4px on the 96px face), reach full deflection
168px away, and re-centre when the pointer leaves the window. **Every gaze
change tweens from the position last written to the DOM (`pos`), never from
`(0, 0)`**: a left-to-right switch crosses the face in one continuous motion
instead of snapping back to the centre first, and interruptions (pointer move,
window leave, blur) glide from wherever the eyes currently are. One
self-stopping rAF loop in the hook advances the position tween, the look phase
machine and the smile cross-fade together. The **random looks**: one is rolled
per 4.6s blink cadence and played one or two cadences later (4.6s / 9.2s apart)
— four equal-weight directions, left / right / up / down (the eye pair
translated 0.9 of the glance clamp on one axis) — travelling from the current
position over a distance-scaled **200–440ms** on an ease-in-out cubic
(`rabbitGazeDurationMs` / `rabbitGazeAt` in `utils/rabbitIdle.ts`), holding
`RABBIT_LOOK_HOLD_MS` 800ms, and travelling back to the resting gaze on the
same kind of tween. A pointer retarget jumps **180–300ms ease-in-out** when it
moves the eyes more than `RABBIT_POINTER_JUMP_UNITS` (2.5) units and runs
**100–180ms ease-out** for small tracking steps (`rabbitPointerGazePlan`), so
large switches show travel time while hand tracking never stalls on curve
restarts; window leave and blur glide back to centre on the distance-scaled
tween, and only unmount / face-swap cleanup resets position immediately. The
**smile** is never rolled — it answers one of three moments, and has *no
mouth*: the two tall eyes cross-fade into upward arcs (`rabbit-hop-eye-smile`,
quadratic `^`-arcs 2.9 wide and 3.4 high, stroked 2.2 in `--c-bg` like the
eyes), held 1200ms (`RABBIT_SMILE_HOLD_MS`) with its own 240ms rise / 300ms
fall (re-triggering mid-smile extends the hold from the current opacity
without dipping, and interrupting a look glides the eyes home rather than
snapping):

- **a conversation state change or notification** — `turn-state` (a turn
  starting or settling), `confirm-required` and `todo-ask` (a gate needs the
  user); on the menu bar icon the same moments arrive as `tray_smile()` from
  `note_turn_state` / `note_gates` (only on a real change of the running or
  waiting count) and from `notify::show_notify_card`;
- **the window regaining focus** — `window` `focus` on the homepage face, the
  `WindowEvent::Focused(true)` branch in `lib.rs` (which also clears the
  notify cards) for the menu bar icon;
- **the pointer arriving on the menu bar icon** — `TrayIconEvent::Enter`
  (`tray-icon`'s macOS tracking area), a moment only the icon has.

A trigger interrupts a look in flight (the eye pair returns to the pointer's
place first) and plays regardless of the pointer — the smile does not move the
pair; a second trigger while it is already smiling restarts the hold. The face
stays featureless — same head, no new colour. The pointer outranks a look: a
pointer move cancels one in flight and hands the eyes back to the glance, and
a look is not started while the pointer moved within 2.5s or sits inside the
window.

All of it writes onto the group's `transform` attribute and the eyes' inline
`opacity` rather than into state — the pointer fires far too often and an
action runs per frame; both would re-render the tree — and the nodes are
re-resolved on every write, because the `<div>` → `<button>` swap when
`self_evolution_mode` settles remounts the SVG and a cached node would keep
receiving a perfectly clamped glance that nothing draws. `prefers-reduced-
motion: reduce` stops the glance, the looks and the smile along with the
blink. The menu bar icon (`platform/macos/status_bar.rs`) plays the same table
on the same cadence, pre-rendered as extra frames, and smiles on the same
moments plus the pointer arriving on it.

- **Idle:** hovering or focusing shows a 12px speech bubble — `--c-surface`,
  1px `--c-border-i`, 4px radius and a rotated 8px square tail pointing at the
  face — "点击让我小憩一下", fading in on `--t-dur` / `--t-ease` (opacity only,
  no movement). The face stays still, keeps blinking, and wears the actionable
  ink (see *State ink* below).
- **Running (the `rabbit-hop--sleeping` modifier):** the face stays in place,
  the stillness becomes a slow `scale` breathing loop and each eye squashes to
  `scaleY(0.12)` — a closed line. The hint bubble moves above the nap bubble
  and reads "正在小憩，整理技能与记忆… · 双击可终止（不建议）".
- **Status block:** while the pass runs, the idle tip bubble is replaced by a
  two-line live status: a 17px/500 `--c-text` title ("正在整理技能与记忆…")
  and a 14px `--c-muted` detail ("Dreaming Scene N/M", where N is the current
  round and M the executed tool-call count). The phase from
  `evolution-maintenance-state` (`inventory` / `files` / `skills` / `memory` /
  `wrap_up`) is kept as the detail line's `title` tooltip. Round and tool-call
  counts use tabular figures so changing numbers never shift the line.
- **Result bubble:** a completed pass replaces the idle tip bubble with a
  clickable speech bubble in the same slot: `--c-surface`, 1px `--c-border-i`, 4px
  radius, a rotated 8px tail pointing up at the face, 13px `--c-body` text
  (the model's report, `pre-wrap`), a 13px/500 `--c-text` title and an 11px
  `--c-muted` "点击关闭" line. It is capped at 420px wide / `min(260px, 45vh)`
  tall with its own scroll area (the tail sits on the outer wrapper so scrolling
  cannot clip it). Clicking anywhere in the bubble dismisses it and restores the
  idle tip bubble; starting a new pass also clears it. It fades in on `--t-dur` /
  `--t-ease` (opacity only) and is static under `prefers-reduced-motion`. No
  extra colours, no elevation.
- **Bubble:** 100×46px, `--c-surface` + 1px `--c-border-i`, 4px radius, no
  shadow; a rotated 8px square forms the tail. Inside, one horizontal row of
  random glyphs (`--c-muted`, 12px) scrolls left on a 4.2s linear loop; the
  glyph list is rendered twice and the track translates `-50%`, so the loop is
  seamless. Three `z` glyphs (13/11/9px) drift up to the right of the bubble.
- **Cancel:** two clicks inside a 320ms window on the napping face stop the
  pass; a keyboard activation (`detail === 0`) stops it immediately. A
  double-click on the idle face only starts the pass (the first click's start is
  deliberately not treated as a cancel).
- **Done / stopped / error:** the terminal event removes the bubble and
  restores the idle blinking face. An error also surfaces through the normal
  `ChatNotice` warning. Nothing is added to the transcript.
- **State ink:** the head is one `fill: currentColor`, so a state is one
  `color` on `.rabbit-hop` and nothing else moves — only the colour transitions,
  on `--t-dur` / `--t-ease`. Four states, four inks:

| State | Ink | Why |
|---|---|---|
| decoration (`self_evolution_mode` off) | `--c-muted` | nothing can be done with the face, so it carries no meaning |
| actionable (`--actionable`) | `--c-accent-text` | the face is the one action of an otherwise empty view, taken as *ink* (the token table sanctions the accent for an icon) |
| hover / keyboard focus | `color-mix(in srgb, var(--c-accent-text) 80%, var(--c-text))` | the same ink one step deeper: mixing toward `--c-text` raises contrast in either theme, where a token swap would be a no-op — the default palette ships `--c-accent-text` as `var(--c-accent)` |
| a pass is running (`--sleeping`) | `--c-success` | the live ink every other in-flight marker uses; it wins over the hover step because while a pass runs, the pass — not the affordance — is what the face has to say |

- **Tokens only:** eyes `--c-bg`, bubble/hint `--c-surface` with
  `--c-border-i`; no literal hex, no elevation, and the accent appears as *ink*
  on the actionable face only — never as a fill, a wash or a glow. The home
  face's 3D cue is **internal volume only** (`<RabbitFace sculpted />`): one
  `--rabbit-vol-*` radial wash (lit upper-left, shaded lower-right) plus two
  soft rim arcs (top-left highlight, bottom-right shade), all clipped inside
  the head ellipse and painted **under** the eyes, with `useId()`-unique
  gradient ids. It changes neither silhouette nor position, casts no drop
  shadow or glow outside the head, and adds no hue — `currentColor` still
  carries all four state inks and the eye holes stay `--c-bg`. The notify card
  renders `RabbitFace` without `sculpted`, so the shared mark stays flat there.
- **`prefers-reduced-motion: reduce`:** every loop stops — the face is still and
  breathing-less, eyes stay closed, the ticker is static and the `z`s are
  visible at their offset positions.

#### Empty-state feature tips

While the chat is idle (empty transcript, no maintenance pass and no result
bubble) the empty state is just the still, blinking face plus one small feature bubble
underneath, which switches to a different random tip every 7s. It quietly
teaches the discovery-level features a new user may never find on their own —
Memory consolidation, creating skills and MCP servers, sub-agents, the script
library, model and thinking-depth controls, `@` file mentions, figure cards,
workspace switching, the nap face, timers / background tasks and backup export.
There is no separate "Start a conversation" headline or hint line in this idle
state — the face and its one caption line below it are the whole screen.

- **Surface:** transparent — no surface, radius, outline, tail, shadow or
  accent; `min(420px, calc(100vw - 48px))` wide, centred directly below the
  face, so the glass and chat background show through. Tip text is 13px
  `--c-muted` / 1.55 with `overflow-wrap: anywhere`.
- **Layout stability:** the bubble reserves two lines of height
  (`min-height: calc(3.1em + 16px)`) and centres its text in that box. Whether a
  tip wraps to one line or two, the empty state keeps the same height, so the
  face's blink never shifts. New tips are written to fit two lines in every
  language; a longer string would grow the box and move the face.
- **Interaction:** none. There is no hover or focus state, no click handler and
  no pointer-driven reveal — the bubble only changes when the timer fires.
- **Motion:** the timed rotation slides the current tip **down and out**
  (`translateY(0 → 14px)`, opacity 1 → 0), then mounts the new tip keyed on its
  index so it slides **in from above** (`translateY(-14px → 0)`, opacity 0 → 1).
  Both use `--t-dur` / `--t-ease`; there is no hover transform, no scale and no
  elevation. Under `prefers-reduced-motion: reduce` both animations are removed
  and the tip stays at full opacity while its text swaps. Rotation is paused —
  not merely hidden — while a nap runs or a result bubble is being read, and the
  bubble is absent entirely once a conversation starts.
- **i18n:** every tip is an `app.tip.*` message in en / zh-CN; the key
  list lives beside `DREAM_PHASE_KEYS` in `App.tsx`. Adding a tip means adding
  its string to all three catalogues and one key to that list.

### Desktop notification card (the `notify` window)

The one surface that lives outside the app window, so its geometry is a
contract with `src-tauri/src/notify.rs` (`CARD_WIDTH` / `CARD_HEIGHT` /
`CARD_HEIGHT_ACTIONS`) rather
than with the layout around it. 348×82 logical px: 56px of content (the
artwork and the text column measure the same) plus 2×12 padding plus 2×1
hairline. **Both the artwork and the text set that 56 on purpose** — a one-line
body and a two-line body must produce the same card, because the toast has a
fixed window size and the painted surface has to cover it completely. That is
also why the body clamps at **two** lines (12px / 1.5) and the title is one
line of 13px / 17px: 17 + 3 + 2×18 = 56, so a full card reads as one band and
a short card is centred inside it. Never give a short body its own smaller
card — the window would show its unpainted corners.

**The stack, not a single card.** The window holds up to three cards
(`MAX_CARDS`) stacked bottom-up with an 8px gap (`CARD_GAP`, `.notify-root`'s
`gap`); it is sized to `stack_height` — the cards' own heights plus the gaps —
before every emit, and hides when the stack is empty. A fourth card drops the
oldest **toast**: a gate card stays, because its answer row is the only one the
user can see while the wait is open. Every card carries an id, so a dismissal
names exactly the card it means and one card leaving never takes the others
with it. The stack is the backend's (`CARDS` in `notify.rs`): the card webview
renders the list `notify-show` hands it, fades a card out on its own timer,
answer or closed gate, and tells the backend `dismiss_notify_card` once the
last frame is off. The main window gaining focus clears the whole stack — a
card belongs to a background moment, and the moment the user looks at the app
the in-app surfaces take over.

**The rabbit, not an avatar.** The card's left-hand figure is the app's own
face — `components/RabbitFace.tsx`, the same `.rabbit-hop` SVG the empty state
shows — in the 56px box the card arithmetic gives it. Its `viewBox` is cropped
to the head there (`10 10 44 44`), which puts the head at the old avatar's
visual weight without a disc or a mask. It also omits `sculpted`, keeping the
flat mark even as the home face gains internal volume. The face keeps the shared ink
(`--c-muted`) and its blink (`prefers-reduced-motion` stops it); its eye holes
take the card's surface (`--c-surface`) instead of `--c-bg`, because what sits
behind the face on this window is the frosted card, not the page canvas. The
kind-coloured title still comes from *Accent and semantic states*, and the
card's only motion is the opacity fade.

**The card's material is the palette's frosted glass — the one wash in the
interface.** It floats over the desktop next to the system's own toast
materials, so it is the one surface allowed a wash: two oversized radial blobs
of the palette's own accent over the two-stop sheen the frame paints at `off`,
composed into one `--glass-card-blocks` token (`--glass-card-glow` on its own:
accent 16% off the top-right corner and 9% at the foot on light, 11% and 7% on
dark; plus `--glass-faux` wherever the card is opaque). **Accent-led, and only
accent**: the semantic hues are fixed across palettes, so the warm / rose /
violet / cool quartet that used to sit here painted the same rainbow on every
scheme. Derived from `--c-accent` alone, a palette with nothing to give — 无印骨's
sumi ink — needs no override at all: its accent is ink and the glow goes neutral
by itself. The layers are gradients only: no `backdrop-filter`, no `filter`, so
the card costs the same on every machine.

**The fill has two forms, decided by `--glass-card-fill` alone** (a token of its
own because `--glass-backdrop` is a gradient at `off` and a colour at the others
and cannot be a `background-color`). Which form applies is decided by whether
anything behind the card window can be blurred at all.

*Under `data-vibrancy` the card wears the frame's glass, with a floor.* The
acrylic / vibrancy sheet behind the window has already blurred the desktop, so
the card only colours it: `color-mix(in srgb, var(--c-window) 62%,
var(--c-surface))`. That is the frame's own tint — the subtle 24 / standard 40 /
strong 58% ladder — mixed with opaque surface, which keeps **the card's
transparency following the glass level** (53 / 63 / 74% of the surface, one
visible step per level) while the desktop still reads through it: measured on a
screenshot, a card's pixels move by Δ18–19 RGB across the desktop behind it,
against Δ2 for an opaque card. The floor is not decoration. At the frame's raw
24% Cream's body ink fell to 3.3:1 over a dark desktop, and the card carries
12px text, so it takes the same kind of floor as the transcript's 94%:
measured worst case **4.66:1** for `--c-body` (Cream, light, subtle) and
**5.55:1** for the title, over a deliberately dark desktop.

*At `off` and under `data-glass-fallback` there is no blur to show, so the card
is opaque and simulates it.* Its fill is the faux sheet's lit stop
(`--glass-sheen-top`) and the wash carries `--glass-faux` on top of the glow —
the same simulated frost the frame's bands paint at `off`. An alpha here would
only leak a sharp, unblurred desktop under 12px text (the card window is
transparent on every platform). Measured: 9.4:1 for the body and 16.2:1 for the
title at `off` (Tech, light), and the desktop behind the card is provably
hidden — the probe's hard black bar at the card's left edge is invisible.

In all three states the card wears the frame's one hairline, the specular
`--glass-edge` top highlight, and `--r-toast` for its silhouette. No other
surface may copy the wash — dialogs, cards and bands stay flat.

**The document paints nothing itself.** `notify.html` stamps
`<html data-window="card" data-glass="off">`: the card window is transparent
and the card covers it corner to corner, so `html[data-window="card"] body`
keeps `background: transparent` (the frame's `body::after` canvas treatment and
the `--glass-ambient` fallback wash are scoped to `data-window="frame"`). Without
it the body painted `--c-bg` as an opaque rectangle the size of the window and a
card wearing the same near-white faux tint vanished into it — the blank white
window a plain `done` toast showed.

**The card follows the main window's theme, not the config's raw value.**
`applyCardTheme()` paints `data-theme` / `data-palette` / `data-glass` from the
config before every show through the same two helpers the main window uses
(`normalizePalette` / `normalizeGlass` in `src/utils/theme.ts`) — a palette id
this build does not ship, or an unset glass level, can never select a token
block that does not exist. The native backdrop tint is a flag rather than a
token, so the card sends the theme it *resolved* (`auto` included) to
`refresh_notify_backdrop`; the backend's own `config.theme == "dark"` guess is
only the fallback for callers with no webview to ask (the plugin bridge).

**An action row.** A card may carry buttons (`.notify-card-actions`, `actions`
on the payload — `{id, label, tone}`, labels localised by the main window so
the card never looks a string up). Three kinds of card use it today: the
blocked gate (an approval's allow/deny; a single-question `todos ask`'s
options, `kind` `confirm` / `ask`, whose `NotifyGate` is then only the wait's
identity — `request_id` and `question_id`), the failed turn (`kind` `error`,
one `retry` action handed to `notify_turn_action`, which brings the window back
and tells the webview to re-run the failed turn's user message), and the fired
timer (`kind` `timer`, one `snooze:<timer id>` action that puts the same prompt
back on the clock ten minutes out — the timer already resumed its conversation,
the card is the announcement). A card with an
action row is the card's one other size: the same 56px band plus an 8px gap and
a 24px button row = **348×114** (`CARD_HEIGHT_ACTIONS`), chosen by *whether
there is an action row at all*, never by text length — the same rule the
two-line band states. The condition is one: `actions` is non-empty, on both
sides (the Rust `card_height`, the CSS `[data-actions]` height). When it holds,
the row is the card's whole top band in `.notify-card-main` and the buttons sit
under it in display order; a card with no actions is byte-for-byte the 82px
toast it was.

- **Buttons are secondary buttons at message density**: 24px tall (the
  `.inline-edit-btn` height), `--c-surface` fill, 12px/500 `--c-body` label, one
  `--c-border-i` hairline, 4px radius; hover is the secondary recipe's
  (`--c-surface-2` fill, `--c-muted` outline); a `danger` action (the deny)
  takes `--c-danger` ink and its hover is the destructive variant —
  `--c-danger-soft` fill + `--c-danger` outline. Focus is the 1px
  `--c-accent-text` outline at a 1px offset. **No accent fill on this card**:
  the accent is spent on a view's one primary action, and a toast is not a
  view. Labels ellipsise inside the row rather than wrapping it.
- **The whole window is the click target.** `restoreWindow` sits on
  `.notify-root` (the window's own box); a click no card took — the 8px gap of
  a stack, the rounded corners a card's hit area leaves out — restores the
  main window with no conversation to open (`focus_main_from_notify` with
  `sessionId: null`), and the handler skips anything inside `.notify-card`, so
  the card's own click keeps its job: open *that* conversation. A button click
  stops propagating, so an answer never also raises the main window.
  `.notify-root` carries `cursor: pointer` so the pointer says "clickable"
  everywhere, not only over a card. While a reply is in flight every button is
  disabled; the gate is one answer, not a vote.
- **No 6 s timer.** The wait it announces is still open, so the card stays
  until the wait closes (`confirm-closed` / `todo-ask-closed`), the answer
  lands, or the backend's 2-minute hard cap fires — the 30 s toast cap cannot
  apply to a card whose gate lives for 15 minutes, and a card whose webview
  died must still not sit on screen forever.
- **A card with a button dwells 15 s, a plain toast 6 s.** A button is worth
  nothing if the card is gone before the user reaches it, so a card with an
  action (`error`'s Retry, the timer alarm's snooze) gets `ACTION_DISMISS_MS`
  (still under the toast's 30 s backend cap); hover pauses every toast on the
  stack and leaving re-arms a fresh dwell, as the single card did. A plain
  `done` card keeps its 6 s, and a gate card runs no timer at all.

### Chat transcript

This is the one place with a deliberate asymmetry:

- **The transcript is the frame's sheen, and glass under the desktop.**
  `.messages` paints `background-color: var(--glass-transcript)` then
  `background-image: var(--chat-bg-wash)` — the frame's own `--glass-faux`
  sheen, so the reading column is the same material the boot veil shows at
  launch, at every glass level and in every palette (Cream's canvas wash still
  runs on `.chat-area`, behind the frosted bars). Under `data-vibrancy` the
  wash is `none` and the fill becomes a 94% sheet of the canvas, which lets the
  desktop tint the column. The longhands are required: the `background`
  shorthand resets the image. The transcript draws it *itself* rather than
  inheriting it from `.chat-area`, which is what keeps the column solid where
  that one drops its canvas. A configured photo replaces the wash with its own
  stack (see "Chat background").
- **One reading column.** `.messages` takes
  `padding-inline: max(16px, calc((100% - var(--chat-measure)) / 2))` — 980px of
  measure centred in the transcript, the 16px gutter below that. A percentage in
  padding resolves against the region's width, so the column re-centres on
  resize with no script. While the right dock is open the column re-centres in
  the width left of it (`.transcript-region:has(> .right-panel) .messages`
  reads `--dock-w`, which `App.tsx` writes inline on the region); a browser
  without `:has()` keeps the plain centred column. The composer band takes the
  same measure (`.input-area > …`, *Layout and density*), so the card lines up
  with the reading column above it.
- **Assistant turn is transparent.** Its text sits directly on the canvas and is
  separated by whitespace — not boxed. This is the closest analogue to the
  product-copy-on-white discipline of the source language.
- **One reply may arrive as several bubbles.** A person sends three short lines,
  not one wall, so the voice layer lets the model end a bubble with a line
  containing only `¶`. `splitBubbles` (`src/bubbles.ts`) cuts the reply there —
  never inside a code fence, three blocks at most, the overflow merged back into
  the last — and `ChatMessage` wraps each block in `.reply-bubble`, so the whole
  reply is still one `innerHTML` write (the reveal, the figure slots and the PDF
  clone are unchanged). The gap between two bubbles is **14px**: larger than a
  paragraph break (0.5em), smaller than the space between two turns — that
  difference is what makes them read as messages sent one after another instead
  of paragraphs of one message. No card, no avatar, no timestamp appears with
  them: the assistant stays transparent, and that stays true per bubble.
- **User turn is the only card**: `--c-surface-2` fill, 4px radius,
  `padding: 10px 12px`, right-aligned, `max-width: 80%`.
- **A reply's action row waits to be asked for.** The assistant's
  `.message-action-btn` buttons are `opacity: 0; pointer-events: none` at rest
  and come back on `.chat-message-shell.assistant:hover` or `:focus-within`
  (keyboard) — the transcript reads as prose until the message is pointed at.
  The usage figure (`.message-usage-meta`) is not a control and never fades.
  The row starts with **Copy reply** (`faClone`, `chat.copyTitle`): it copies
  the visible prose (`replyPlainText` clones each `.message-content`, strips
  the code-block toolbar and figure chrome, and reads `innerText` in an
  offscreen host) and reports via `common.copied`.
- **A picture in a reply is capped before it is opened.** `.message-image` is
  `max-width: 100%` + `max-height: 420px` — the figure card's own ceiling — so a
  long screenshot shrinks by its aspect ratio instead of pushing its turn out of
  view, and nothing is cropped. The whole image is one click (or `Enter`/`Space`
  on its tab stop) away in the viewer above. An image attachment in a user turn
  is a `button` with the same behaviour, never a link: `target="_blank"` on a
  `data:` URL is not a picture, it is a stray window.
- **A link in a reply is an anchor without `href`.** `[text](http(s)…)` and
  `[text](file:…)` render as `.message-link`: `--c-accent-text` ink, a 1px
  underline at a 2px offset, `cursor: pointer`, and the standard 1px
  `--c-accent-text` focus ring. Any other destination (`javascript:`, `mailto:`,
  a relative path, a bare URL) stays the literal text the model wrote. The
  anchor carries `role="link"` + `tabindex="0"` and its destination in
  `data-link-kind` / `data-link-url|path`, never an `href` — the webview cannot
  navigate on its own (middle click, drag), and the delegated click (or
  `Enter`/`Space`) asks the Rust opener: http(s) to the browser, `file:`
  through `open_workspace_target("open")` with a fallback to `"reveal"` for a
  type outside the displayable list, and a failure as a warning notice
  (`chat.linkOpenFailed` / `chat.fileLinkOpenFailed`). Both the reply body and
  the open thinking trace (`ThinkingBlock`) answer it.
- Code blocks and tables use `--c-surface-2` with 4px radius and `--c-border-s`
  internals. The interaction blocks — thinking, plan/todos, the plan file, tool
  rounds and the background panel — stand on **one activity panel per run**
  (PATCH v2.17; aligned with the demo `assistant-info.html` in PATCH v2.18). The
  turn's first panel opens with one `.activity-head` line (`ActivityHead`): the
  24px state glyph box, the label 「正在思考」→「思考了 N 秒」, the summary 「3 次工具
  调用 · 5/5 待办 · 1 个后台运行」, the live wall-clock timer (fades once done) and
  the chevron that folds the panel into its 26px inline form. Adjacent blocks
  share a single `--c-surface` fill with the 1px `--c-border` hairline and the
  4px radius, and each block is a `.step` in an `<ol class="steps">`: a 24px
  `step-rail` (state glyph on the 22px `.step-title-row`, 1px connector down to
  the next step) and the `.step-body`. A tool round's 22px title row is its own
  fold toggle (PATCH v2.20; folded by default in v2.25): every round rests
  collapsed — a call in flight included — and only a click on that row opens
  it; every other step (thinking, todos, background) still has no disclosure,
  and the panel head folds the whole run. Prose between runs stays bare on the
  canvas; the
  `--c-card-*` washes are no longer painted by the flow (their tokens stay for
  `kind-ink-check.py`).
- **Mid-turn injections fold at three lines.** What the user pushed into a
  running turn renders under the reply (`.message-injection`); anything past
  three lines is clamped with a `Show more` / `Show less` action built from the
  `.inline-edit-btn` primitive at message density (24px). The fold is *measured*
  after paint (`scrollHeight > clientHeight`), so a note that fits never shows a
  dead toggle.
- **System notices are a footnote card, not prose.** The backend's
  `[System] …` paragraphs (context compression, output-token continuation,
  todo suspension) and the app's own stop marker (`app.generationStopped`,
  written into the reply when the user presses Stop — recognised in *every*
  locale, because a stored turn may be read back in another language) are
  lifted out of the reply body and rendered as one flat
  card at the end of the assistant turn — `.message-system-notes`, placed
  directly after `.message-content`. Recipe: `--c-surface-2` fill, 1px
  `--c-border-s`, `--r-md` radius, `padding: 10px 12px`, a 12px/500
  `--c-muted` heading with the info glyph, and 13px/1.55 `--c-text-secondary`
  note lines. No accent, no shadow and no motion: it is an informational
  footnote, not a state, and it stays out of the PDF export (the export clones
  `.message-content` only). The stop line goes last, and `.message-content`
  hides itself when empty so a turn that never produced a token is just its
  card.
- **Turn cost sits to the right of the reply's action buttons.** A settled turn
  shows one muted line (`.message-usage-meta`): duration, total tokens, and —
  only when the provider reported prompt caching — the turn's hit rate,
  separated by ` · `. 12px `--c-muted`, tabular numerals, no fill, no border,
  no badge: it is a figure, not a state. A turn whose endpoint reported no
  usage shows nothing at all rather than inventing a zero.
- **What a turn runs with is stated in the composer's status bar only
  (`components/TurnContextStrip.tsx`).** The composer's directives — `#folder`
  (sub-workspace), `+agent` (embedded roles) and `/skill` (invoked skills) —
  are instructions to the model, not prose: the user bubble **hides their
  tokens** (`.composer-directive`, `display: none`; wrapped rather than
  deleted, so a copy still carries what was sent). A message that is nothing
  but a `/skill` token has no prose left to show, so its bubble prints the
  skill's own name instead (`/code-review` → `code-review`,
  `composerDirectives::directiveOnlySkillText`; a `#folder`- or `+agent`-only
  message stays blank as before), and the composer's status
  bar states the same choices as **one quiet line** (`.turn-context`) — the
  draft's choices before the first reply, the frozen ones afterwards (see
  *Composer status bar* under Layout and density). The reply no longer prints
  the line; it was removed from `ChatMessage`. `#` and `+` are frozen for the
  conversation by its first send; `/name` is per turn, read off the message
  that asked for it. The line is three inline
  groups, `glyph + values`
  with **no noun on screen**, values joined by ` · ` (the `.message-usage-meta`
  separator): `📁 project   🤖 代码审查员 · 架构师   ✨ code-plan` — groups
  16px apart, wrapping only when the row is too narrow. Past three names a
  group folds the rest into `+N`, and the group's tooltip carries the whole
  list; a long folder name cuts with an ellipsis (24em cap) rather than pushing
  the line. The noun (子工作区 / 角色 / 技能) is never printed: it is the group
  tooltip's prefix and a visually hidden label — 1px, `clip-path: inset(50%)` —
  so a screen reader still hears it. Never a stacked
  row-plus-bulleted-list per group: that cost up to six lines before every
  answer and read as prose to be read past.
  Recipe: no fill, no border, no radius — the `.message-usage-meta` idiom, not a
  card — with a 14px mark column and 8px gap. The marks are the pickers' own
  glyphs (`faFolderOpen`, `faRobot`, `faWandMagicSparkles`, 11px,
  `--c-placeholder`); the values (the folder name, each role and each skill)
  take `--c-text` at 500, and `+N` takes `--c-muted`. No motion, no accent —
  nothing here is an action.
  The same rule names the history list: a derived session title drops `+role`
  words at its head and the session's own `#folder`, never a `#123` in prose.
- Streaming states may animate a gradient sweep across a label, but must respect
  `prefers-reduced-motion`.

### Figures

The assistant can draw. A reply may carry a 2D figure (an inline `<svg>`) or a
3D one (a `<carve>` scene), and both arrive in the transcript as the same card:

- **One frame for both kinds**: `--c-surface-2` fill, `1px --c-border-s`, 4px
  radius, no elevation — the recipe a code block and a table already use. A
  figure is content, not a floating panel.
- **Two surfaces, one step.** The drawing sits on `--c-surface` (the sheet) and
  the caption bar on the tinted `--c-surface-2`; the colour step *is* the
  separator, so the card carries no second hairline. The same sheet colour is
  what a saved PNG and a 3D canvas are filled with, so the file matches the
  screen.
- **The drawing owns the width.** The viewport is full-bleed inside the frame
  with 10px padding; a 2D drawing scales by its `viewBox`, a 3D canvas keeps a
  16:10 viewport. Neither scrolls sideways.
- **A drawing is capped, never stretched.** A 2D figure taller than `420px`
  letterboxes inside the viewport (`preserveAspectRatio` centres it), so a
  hand-written `viewBox` with an extreme aspect ratio cannot grow the card to
  millions of pixels; the 3D canvas keeps its fixed 16:10 and needs no cap.
- **The caption bar** holds the title at 12px `--c-muted` (ellipsised) and the
  save action. Actions are revealed on hover *and* on `:focus-within` — the
  code-block toolbar rule, so the card is usable without a pointer.
- **Saving is a state, not a toast**: `--c-success` text with the
  workspace-relative path when the file lands (and that line is the way to the
  folder), `--c-danger` when it fails, and the button itself reads `Saving…`.
- **Colour comes from tokens, never from the payload.** A `<carve>` scene names
  `accent` / `success` / `warning` / `danger` / `text` / `muted`; the renderer
  resolves them from the live element, so a palette switch repaints the figure.
  A 2D figure is written in `var(--c-*)` and `currentColor` and keeps them.
- **A figure that cannot be drawn shows its source** in the code surface instead
  of an empty frame.
- **A figure that is not drawn yet holds its box**, and the box breathes.
  Whether the source is still streaming (`Drawing…`) or the renderer behind it
  has not run (`Rendering…` — three.js, dagre and Mermaid are lazy chunks, and a
  frame is a whole document), the card shows one `breathe` matrix from
  `DotMatrix`'s painter plus that line, at the height the drawing is expected to
  want. The height is reserved from the first commit, so the transcript never
  opens a hole and pushes the page down when the picture lands; the dots then
  fade out over the drawing. A `loading` render gets a 150 ms grace (a second
  figure of a kind draws from a warm chunk, and a 40 ms flash of `Rendering…` is
  worse than nothing) and, once shown, a 240 ms dwell, so the card cannot blink.
  The breath is keyed by *slot*, not by element: a pending card is rebuilt on
  every streamed token, and each rebuild resumes the phase instead of
  restarting the inhale. The painter lives once, in
  `src/utils/dotMatrixPainter.ts`, because the card is imperative DOM and the
  status lights are React — two entry points, one renderer, no copy.
- **Motion**: no auto-rotation. Orbiting is pointer-driven only, so a reply is
  static unless the user touches it.

#### Dynamic figures (`html-fig`)

A drawing that has to *move* — a physics sketch that animates, a plot the user
can drag, a canvas loop — is a small document rather than a picture. A reply may
carry one as a fenced `html-fig` block or an inline `<html-fig>…</html-fig>`,
and it is the same card as the other two kinds. What differs is where it runs:
the fragment never touches the transcript's own document. It is assembled into a
complete page (`src/utils/htmlFigure.ts`) and handed to a sandboxed frame.

- **The frame is a separate origin.** `sandbox="allow-scripts"` *without*
  `allow-same-origin`: the origin is opaque, so `parent.document` throws,
  `localStorage` throws, no app cookie is readable, and the frame cannot
  navigate the window. `allow-scripts` is the only permission — no popups, no
  forms, no modals, no top navigation.
- **The network is shut by policy — except navigation.** The wrapper carries
  `default-src 'none'`, with inline `style` / `script` open (that *is* what a
  dynamic figure is) and `img-src data: blob:`. Measured on WebKitGTK, fourteen
  channels tried (`fetch`, `XHR`, beacon, `WebSocket`, `EventSource`, `img`,
  `script`, stylesheet, `@import`, `@font-face`, `url()`, media, child frame):
  zero requests reached a listening server, and a saved file still works offline.
  The app document itself ships without a CSP, so this is the second wall rather
  than a copy of the first. `navigate-to` never shipped, though, so a fragment
  that assigns `location` *does* get a request out — the URL is the payload. The
  sandbox still applies to the document that arrives; the card counts the frame's
  loads and closes the figure on the second one instead of drawing an outside
  page inside a reply.
- **Execution is tiered by what the fragment can do, consented for script.**
  Markup, CSS and SVG animation cannot block the thread they share with the
  transcript, so a script-less fragment starts on the settle commit and the
  reader sees the animation without a click. A fragment that *could* run script
  (`<script>`, an `on…` attribute, a `javascript:` URL — `htmlFigure.hasInlineScript`)
  waits behind a poster (`Play dynamic figure` / `Contains script · runs
  sandboxed · no network`), because a sandboxed frame shares the web process
  with the transcript in **both** engines: one `while (true) {}` freezes the
  whole window, and no watchdog can end it because the watchdog runs on the
  frozen thread (measured — a 2 s loop left a 2041 ms hole in the parent's
  50 ms timer on WebKitGTK and 2022 ms on Chromium). The poster offers a second
  button, `Play automatically this session`: it records consent in
  `sessionStorage` — surviving a reload, dying with the app, unreadable and
  unwritable by the frame (opaque origin) — and every gate that is still up
  lifts at that reply's next rebuild. Never auto-run script without that record,
  and never "improve" the tiers into autoplay for everything.
- **The wrapper is authored here, the fragment is not.** The fragment is parsed
  once and its nodes are *imported* into the wrapper, never concatenated into a
  template string — a `</style>` inside the model's CSS would reopen the
  wrapper's markup. `base` / `link` / `meta` / `title` from the fragment's head
  are dropped; its scripts move into the body, after the reporter, so one that
  throws cannot cost the card its height.
- **Tokens cross the boundary as a message.** Custom properties do not inherit
  through a frame element, so the sheet is baked into the frame's `:root` when
  it is built and *re-sent* on a theme or palette switch: the animation keeps its
  place instead of restarting.
- **The card measures the frame, not the reverse.** The viewport is
  `padding: 0` — the frame *is* the sheet — and a reporter inside the wrapper
  measures `body`'s border box and posts it; the card clamps it to `120–560px`.
  Measuring `documentElement` would echo the height the card just set and the
  message would be a loop.
- **It plays when the reply settles.** Chromium reloads a frame whenever the
  element is re-inserted, and a commit replaces the transcript subtree, so a
  frame mounted mid-stream would restart on every token. The card waits for the
  commit nothing follows; until then it reads `Plays when the reply finishes` in
  `--c-muted` with the accent glyph, never an empty box.
- **Saving writes `.html`, not PNG.** An animation has no single frame and a
  cross-origin frame cannot be captured, so the save writes a self-contained
  document to `<workspace>/figures/<slug>.html` with the tokens baked in — the
  figure opens by double-clicking it.
- **A fragment over the cap shows its source** (`htmlTooLarge` in the status
  line) instead of running, exactly as an undrawable `svg` does.

#### Link cards (`webbrowse` / `webfile`)

Some replies hand something over instead of drawing it: "here is the page",
"here is the file". A fence whose body is one address becomes the same
`.chat-figure` card, with the destination as its content — the viewport *is* the
button.

- **Nothing opens on its own.** The address was written by the model while the
  user was reading, so the click is the consent; an auto-opened tab would be a
  navigation the user never asked for. The card is a button, not a link, and it
  does not render one while the reply is streaming — a half-written URL has
  nothing to open yet.
- **The scheme is a whitelist on both sides.** `utils/linkTarget.ts` decides
  whether a card can be drawn; `src-tauri/src/open_target.rs` decides whether the
  OS is asked. Both want `http(s)` only, at most 2048 characters, no whitespace
  or control characters, a host, and no credentials
  (`https://github.com@evil.example` reads as one host and opens another).
- **The host leads, the path follows.** The headline is the host in `--c-text`,
  the path sits under it in `--c-muted` and wraps: a tracking tail cannot hide
  behind a familiar domain. The caption falls back to the host when the model
  gave no title.
- **A file is opened only when the OS *displays* it.** `open_workspace_target`
  resolves the path through the same sandbox every workspace write uses, then
  either opens it (documents, images, media, pages — `OPENABLE_EXTENSIONS`) or
  refuses and offers `Show in folder`. `.exe`, `.bat`, `.ps1`, `.lnk`, `.vbs` and
  `.jar` are absent on purpose: starting a program is a decision the user makes
  in Explorer, not one a model makes in a fence.
- **The status line reports the click, it is not a way to a folder.** On a
  drawing the green status line opens `figures/`; a link card has no folder, so
  `createCardFrame` attaches that handler only to the kinds that save.
- **There is nothing to save.** `save()` returns false — so "save all figures"
  steps over it — and `png()` throws, the contract `showUnrenderable` already
  uses. In a PDF export the card prints as the text it is.

#### Mermaid diagrams

`enhanced_figures` (Settings → Advanced & Run) decides whether a drawing block is
injected at all: with it on, the enhanced manual lists `mermaid` first as the
cheap option, so a diagram that only needs structure never turns into
hand-written `svg` / `carve` / `html-fig`; with it off the prompt carries no
drawing instructions and the assistant does not draw. Rendering is independent
of the toggle — a `mermaid` fence anywhere in a reply, a pasted one included,
still becomes the same card.

- **Same frame, same save action.** The card is `.chat-figure` *plus*
  `.chat-mermaid`, built through `createCardFrame`: frame, caption bar, status
  line, undrawn placeholder, invalid state and the save button are the figure
  card's, so the two never drift apart. The button writes a PNG of the rendered
  SVG at its `viewBox` resolution (`svgToPngBase64`, 2×, background
  `--c-surface`) and stays disabled until the first render lands — a diagram
  that failed has nothing to save and says so through the same status line. It
  is the fourth kind to share `savePngAs`, and the diagram registers with
  `registerFigureSave`, so a reply's "save all figures" button covers diagrams
  as well.
- **Mermaid bakes its colours into the SVG**, so it is themed where it is
  rendered: `themeVariables` come from the live element's tokens and the card
  re-renders on a theme or palette switch. CSS cannot repaint it.
- **A graph over ~2.5× the card width keeps its natural width** and the card
  scrolls sideways; below that it scales like a drawn figure. Squeezing a
  15-node flow into the card turned it into a 14px strip.
- **The SVG is pruned before insertion** (`pruneMermaidSvg`): `script`,
  `foreignObject`, `on*` handlers and external references go. Mermaid's own
  `<style>` stays — it is scoped to that diagram's generated id.
- **The export re-renders in the print palette; a save does not.** The PDF/HTML
  export inlines the drawn SVG, and since the colours are baked, exporting a
  dark transcript would otherwise put dark blocks on a white page — so the
  export renders each diagram again with the print tokens. A save has the
  opposite job: it rasterises the SVG on screen, so the PNG matches the palette
  the card was drawn in.

### Markdown editor

Titlebar `⋯` → "Markdown edit…" opens a full-screen overlay over the chat with
the shared single-pane rich-text editor (`components/RichMarkdownEditor.tsx`,
the same one the plan review overlay mounts): the document is rendered and
edited in place, the formatting toolbar on top. `.markdown-editor-body` frames
the editor as a `--c-surface` card (1px `--c-border-i`, 4px radius).

- **Header actions are secondary.** `toolbar-btn`, right-aligned before
  Cancel; the accent stays on "Save" (`send-btn`) alone. "Export PDF" leads
  the group and carries an icon — it is a different kind of action from the two
  text buttons beside it.
- **A PDF leaves the app as a file, and it is always light.** The editor document
  is cloned and printed in the print palette (`--c-text` on `#ffffff`, hairlines,
  A4 with 16 mm margins), never in the screen's colours — a dark transcript
  must not become a dark sheet. Bars and scrollbars the editor shows on screen
  (the table's horizontal scroll, for one) become plain page flow.
- **The file manager is the confirmation.** A finished export reveals the file
  in Explorer/Finder; floating notices stay reserved for warnings and errors, so
  a success never borrows their colour. A cancelled save dialog does nothing at
  all. The transcript's export button takes the same route (`utils/pdfExport`),
  so a reply also leaves as a file — same dialog, same palette, same reveal.

### Plan review overlay (plan mode)

The masked modal that opens from the `打开计划` button in the document row at the tail of the newest assistant message (`components/PlanReviewModal.tsx` + `PlanReviewModal.css`): a **Halo card sheet** — scrim
`rgba(128,128,128,.65)` + `--glass-scrim-filter` below the titlebar, a sheet of
`88vw` × `88vh` (capped by the overlay box; 88vh ≤ that box from the 500px
minimum window height up, so it is exactly 88% at every legal window size), a
`--c-bg` shell with the 1px `--halo-rim-card` gradient ring (cut into the
border box: a transparent 1px border + a dual background, the fill above the
rim clipped to padding-box), `--r-sm`, no shadow — with a single pane: a
one-line formatting toolbar over the editable document
(`components/RichMarkdownEditor.tsx`). No Markdown source column and no
preview: the plan is edited in place as rich text.

- **The editor is a card inside the sheet.** `.plan-review-body` is a 10px mat
  around `.plan-rt`, which becomes a `--c-surface` panel with its own 1px
  `--c-border-i` hairline and `--r-sm` corners — the framing the titlebar
  Markdown editor gives the same editor (`.markdown-editor-body > .plan-rt`).
  The base `.plan-rt` rules are untouched.
- **The busy beam.** While a save is in flight (`working` — submit or
  implement) the sheet carries `.is-busy`: a 1px `--halo-line` band scans the
  bottom edge through the padding box (`left/right: 10px; bottom: 0`) at
  `--t-halo-scan`, parked at `background-position: 40% 0` under reduced
  motion. At rest: rim only.

- **The editor is the rendered plan.** `.plan-rt-doc` carries the `.md-preview`
  prose rules from `MarkdownPreview.css` (only the left padding is overridden —
  `.plan-rt-doc.md-preview`, 14px); it is a `contentEditable` document rendered
  once by the editor's own markdown-it (`utils/planEditorMarkdown.ts` — no
  highlight.js, no KaTeX; links, images and `mermaid` fences render — see
  *Rich text editor: links, images and mermaid*, PATCH v2.21). Its focus ring
  is a 2px `--c-accent-text` inset rule on the left edge.
- **Toolbar**: `.plan-rt-toolbar` (hairline bottom border, groups split by a
  1px `--c-border` rule). `.plan-rt-btn` is a 26px quiet button (`--c-muted`
  ink, hover `--c-hover`); a pressed toggle (`aria-pressed="true"` — bold,
  italic, strikethrough, the two lists) tints ink with `--c-accent-text` on
  `--c-accent-soft`, never the accent fill. 正文 / H1 / H2 / H3 and the code
  block's ` ``` ` button are `.plan-rt-btn-text`; the rest are icons.
- **Diff paint** (`utils/planDiffMarks.ts`): the opened plan is compared with its
  previous revision and painted in place — added text `.plan-rt-add`
  (`--c-success-soft` fill, `--c-success-text` ink); deleted text `.plan-rt-del`
  (`--c-danger` ink + `line-through`, `--c-danger-soft` fill,
  `contenteditable="false"`); a whole added block `.plan-rt-block-add`
  (`--c-success-soft` wash + 3px `--c-success` inset rule, negative margin like
  `.plan-md-block` so no text reflows); a deleted block an uneditable ghost
  `.plan-rt-del-block` (red wash, 3px left rule, struck through, 85% opacity);
  a markup-only change `.plan-rt-block-changed` (rule only). Every mark is keyed
  by `data-plan-diff` — the serializer strips it, so paint never reaches the
  Markdown — and the first input clears them; the footer legend
  (`app.planMode.diffLegend`) says so while they are on screen.

- **Header actions**: `关闭` (a quiet `toolbar-btn` with the × glyph), `开始实施`
  (the tinted action: `--c-accent-soft` fill, `--c-accent-text` ink), and
  `提交修改并反馈` as the dialog's one accent (`send-btn`, disabled until the
  user edited the document).
- **The footer line speaks, the modal does not.** Saving / no-change / errors are
  one 12.5px line under the body (`role="status"`), plus "still answering — wait"
  while the conversation's turn is streaming: submit and implement are disabled
  then. Esc or a scrim click with unsaved edits arms the close first and says so
  on the same line; the second press discards.

### Rich text editor: links, images and mermaid

The shared editor's markdown-it (`utils/planEditorMarkdown.ts`) renders links,
images and `mermaid` fences (PATCH v2.21) — it used to disable `link` /
`autolink` / `image`, leaving them literal text. The DOM never carries a
Markdown-written `href`: the webview must not navigate on its own, so every
destination survives in a `data-*` attribute for the serializer instead.

- **`validateLink` accepts everything on purpose.** markdown-it's gate does not
  leave a refused destination as text — it still builds the token with
  `href=''` (`rules_inline/image.mjs`), so `[x](javascript:…)` would serialize
  back as `[x]()` and lose the address. Safety is in the two render rules: no
  `href` is ever emitted.
- **Links.** `link_open` renders `<a data-link-href="…">` always; only a
  destination `parseMessageLink` accepts (`http(s)`, `file:`) gets
  `class="plan-rt-link message-link"`, `role="link"`, `tabindex="0"` and
  `data-link-kind` + `data-link-url` / `data-link-path` — the same shape the
  chat's link readback uses. Ctrl/⌘+click on it calls `openMessageLink` (the
  document's delegated `onClick`); a plain click just drops the caret in the
  text. Anything else stays plain-text-coloured
  (`.plan-rt-doc a:not(.plan-rt-link)`) and unclickable.
- **Images.** A source on the chat's `SAFE_IMAGE_SRC` list (`http(s)`,
  `data:image/(png|jpe?g|gif|webp|bmp);base64,`) renders as
  `<img class="plan-rt-image" src loading="lazy" referrerpolicy="no-referrer">`;
  a workspace path (`localImageSrc`, a raster extension) renders a placeholder
  `<img class="plan-rt-image plan-rt-image-local" src="<transparent gif>"
  data-local-src …>`, which `utils/planEditorImages.ts::hydratePlanImages`
  swaps for a data URL through the chat's cache and `readWorkspaceImage`. A
  refusal replaces it with `.plan-rt-image-missing` (alt text visible); any
  other source is `.plan-rt-image-literal` (alt text visible). All three carry
  `data-plan-image-src` (+ `data-plan-image-alt`), so the serializer writes
  `![alt](src)` back even when the picture cannot be shown.
- **Mermaid.** A fence stays a `<pre><code class="language-mermaid">` block —
  the serializer's `renderFence` already turns that back into a `mermaid`
  fence. `utils/planMermaid.ts::augmentMermaidBlocks` (scanning
  `pre > code.language-mermaid` anywhere in the document) adds
  `class="plan-rt-mermaid"` + `data-plan-mermaid` + `data-mode="diagram"`, a
  `<div data-plan-mermaid-view contenteditable="false">` that receives the
  SVG, and a `.plan-rt-mermaid-toggle` button (`源码` / `预览`) pinned to the
  block's top-right corner. `mountPlanMermaids` renders each diagram through
  the exported `mermaidDiagrams.renderMermaidSvg` (same queue, token theme and
  `pruneMermaidSvg` as a chat card), re-renders on a theme switch via
  `watchTheme` and unsubscribes with the new `figureCard.unwatchTheme`;
  clicking the toggle flips `data-mode` to `source`, where the `<code>`
  becomes editable and the view hides, and back re-renders from the edited
  source. A failed render shows the error line in `--c-danger` and leaves the
  source.
- **Serialization.** `renderInline`: `a` → `[text](dest)` from `data-link-href`;
  `img` / `span[data-plan-image-src]` → `![alt](dest)`
  (`markdownDestination` wraps a destination with whitespace or parens in
  `<…>`). `normalizeBlockHtml` re-syncs the block compare: it removes the
  mermaid view / toggle, the `plan-rt-mermaid` class + `data-plan-mermaid` +
  `data-mode` + the code's `contenteditable`, and resets a hydrated local
  image's `src` to the transparent placeholder (dropping `data-hydrated`) —
  the snapshot is taken before `augmentMermaidBlocks`, so an untouched block
  equals it and is written back byte for byte. A block whose local image
  failed to hydrate serializes from the DOM instead (the missing span writes
  the same `![alt](src)`).

### Research report overlay (research mode)

The read-only report surface (`components/ResearchReportModal.tsx` +
`ResearchReportModal.css`) that opens from the `打开调研报告` button in the
message-tail document row: the same Halo card sheet as the plan review overlay
(scrim, 88vw × 88vh sheet, `--halo-rim-card` ring untouched), laid out after
the aisdkagents "Research report" demo — a flat `--c-panel` header band, a
sticky outline on the left, and the report document on the right.

- **Header band**: `调研报告 · 第 N 版` + `date · N sources · X min read`
  (`app.research.sourcesCount` / `app.research.minutes`, plural in en), then
  `复制 Markdown` / `打印 / PDF` (`.research-head-btn`: 30px, 1px `--c-border-i`
  frame on `--c-surface`, 12.5px) and a 30×30 close (`.research-head-close`).
- **Outline** (`.research-outline`, 196px, `--c-panel`, hairline right border):
  the `Contents` label + one `.research-outline-item` per `##` / `###` section
  (level-3 indented `.rr-ol-3`) and the `Sources` item carrying the entry count
  (`.research-outline-count`, tabular). The active item is accent ink on
  `--c-accent-soft`; the scrollspy runs on the document scroller and marks the
  last heading scrolled past its top (96px band).
- **Document** (`.research-doc-scroll`, padding 18/28/48, `.research-doc`
  max-width 720px): `.rr-title` 24/600 `--c-text`, `.rr-deck` 14 `--c-muted`,
  `.rr-heading` 17/600 (`.rr-h3` 14) with `scroll-margin-top: 12px`; prose
  blocks reuse `.md-preview` (MarkdownPreview.css, left padding 0) and the
  same markdown-it pass as the transcript.
- **KPI cards** (`.rr-kpi-row`): auto-fit grid of `.rr-kpi` cards (`--c-surface`
  + 1px `--c-border`, `--r-sm`): value 22/600 tabular `--c-text`, label 12
  `--c-muted`, optional change 11 `--c-muted`.
- **Bar chart** (`.rr-chart`): optional title, `.rr-bar` rows with label +
  tabular value over a 6px `--c-surface-2` track whose `--c-accent` fill is
  `pct%` of the chart's largest value (the context-usage bar's accent rule).
- **Callouts** (`.rr-callout`): a `--c-surface` card with a 1px `--c-border`
  frame; the bold first quote line becomes `.rr-callout-title` 13/600.
- **Sources** (`.rr-source-list`, `#rr-sources`): numbered entries with the
  number in a right-aligned 18px `--c-muted` column, the title link (hairline
  underline), `site · date` 11 `--c-muted`, annotation 12.5 body; anchors
  `#rr-source-<n>`.
- **Citation chips**: `[n]` / `[1, 2]` markers in the rendered prose become
  `.rr-cite` buttons (accent ink on `--c-accent-soft`, `.72em`, superscript) by
  a DOM walk after each content revision; the article's click handler
  delegates — a chip opens `.rr-cite-card` (fixed, 320px, `--c-surface`,
  1px `--c-border-i` ring, no shadow) with `[n]` + title + `site · date` +
  annotation (4-line clamp) and `跳到来源` / `打开链接`. `跳到来源` scrolls the
  entry to centre and flashes `--c-accent-soft` (1.4 s, none under reduced
  motion); `打开链接` goes through `openWebTarget`. Esc or a click elsewhere
  closes the card first, then the overlay.
- **Copy / print**: `复制 Markdown` copies `view.content` (Tauri clipboard
  first, `navigator.clipboard` fallback); `打印 / PDF` clones the article into
  the shared `exportHtmlAsPdf` shell with the report's own print rules, the
  save dialog named after the report title. The notice is one `role="status"`
  line under the body (`.research-notice`) that clears itself.
- **Live revision**: the view prop is the freshest `get_research` snapshot
  (`research-updated` refreshes it while the overlay is open); `App.tsx` folds
  the event monotonically — a lower revision for the same path is ignored — so
  the report never rolls back to a shorter document while it is being written.

### Plugin page modal

A plugin's own settings page (`config_page`) opens in a masked modal
(`components/PluginPageModal.tsx` + `PluginPageModal.css`): the same Halo card
sheet as the plan review overlay — scrim `rgba(128,128,128,.65)` +
`--glass-scrim-filter` below the titlebar, a sheet of `88vw` × `88vh` (capped
by the overlay box), a `--c-bg` shell with the 1px `--halo-rim-card` gradient
ring, `--r-sm`, no shadow — and a flat `--c-panel` header band (plugin name,
page path, close).

- **The page is a card inside the sheet.** `.plugin-page-body` is a 10px mat
  and `.plugin-page-frame-card` is the `--c-surface` panel (1px `--c-border-i`,
  `--r-sm`, `overflow: hidden`) that holds the `iframe.plugin-page-frame`. The
  loading / failure note (`.plugin-page-note`) sits centred in the mat.
- No beam: the page loads once and then just sits there. Sandbox, theme
  resolution and postMessage stay the component's own (`utils/pluginPage`).
- **The plugin manager wears the same sheet.** `PluginManagerModal` /
  `PluginManagerPanel.css` (`.plugin-manager-overlay` /
  `.plugin-manager-modal`) is the same 88% Halo card; the list + detail split
  (`.pm-body`) sits in a `--c-surface` card with a 10px mat, and the sticky
  `.pm-save-bar` paints `--c-surface` to match the card it sits on.

### Prompt editor modal

One shared dialog (`components/PromptEditorModal.tsx` + `PromptEditorModal.css`)
is every prompt editor in the app: the skill's system prompt, the agent's
system prompt, and Settings' system message + personality definition (one
component, four call sites). It is the same Halo card sheet as the plan review
overlay — scrim `rgba(128,128,128,.65)` + `--glass-scrim-filter` below the
titlebar, a sheet of `88vw` × `88vh` (capped by the overlay box), a `--c-bg`
shell with the 1px `--halo-rim-card` gradient ring, `--r-sm`, no shadow — with
a flat `--c-panel` header band (the target's title, Cancel / Done) and the
shared rich-text editor (`components/RichMarkdownEditor.tsx`) as a
`--c-surface` card inset by the shared `.plan-rt-mat` (10px).

- **One editor, no two-column textarea + preview.** The old
  `.prompt-editor-overlay` / `.prompt-editor-shell` / `.prompt-column` /
  `.prompt-editor-textarea` / `.prompt-preview` page is gone from
  `SkillsPanel.css`, `AgentsPanel.css` and `SettingsPanel.css`; the dialog
  opens on the Markdown snapshot the caller held, and `Done` reads
  `getMarkdown()` (`utils/htmlToMarkdown.ts`).
- **Empty document.** `RichMarkdownEditor` takes `placeholder`; an empty
  document (`:empty`) shows it through `::before` in `--c-placeholder`. Text
  typed straight into an empty editor arrives as a bare text node, and
  `serializePlan` now reads those as paragraphs so a prompt written from
  scratch is not dropped on save.
- **Saving.** Settings' Save is async: `saving` disables both buttons and the
  primary reads `common.saving`; the skill and agent editors apply in place
  (the skill editor persists immediately when no rename is pending).
- No beam and no diff paint: nothing runs while a prompt is being written and
  `previous` is not passed.

### Interaction monitor

The log dialog opened from Settings → Debug. Chrome is the shared
dialog recipe — `--glass-backdrop` header with one hairline, `--c-surface` content,
4px radius, no elevation — and it carries **no literal colour**: the dark box it
used to be was the last hardcoded surface in the system.

- **Recording is opt-in, and the row follows it.** `AppConfig.log_interactions`
  (Settings → Debug, off by default) gates `save_interaction_log`
  (`db::LOG_INTERACTIONS`): with it off no `interaction_log` row is written at
  all, while `api_requests` still is. The switch also governs the *output text*
  a transcript row would keep: `outcome::for_transcript` drops
  `history.tool_calls[].outcome.preview` (the ≤ 800-character head of the
  result) and `outcome.last_line` (the one line of output the row shows),
  `planning::result_excerpt` drops a sub-agent's activity excerpt and
  `BackgroundTask::snapshot` drops a background task's one-line preview — off
  means a row keeps its numbers, its duration and the line that explains a
  failure, but nothing the tool returned. Call labels built from the *arguments*
  stay either way — they are the row's one-line identity, and the full arguments
  live in `api_requests.tool_calls` regardless. The dialog would open on an
  empty list, so it is not listed while recording is off, and the
  section says why in one line instead of offering a button onto an empty
  table. Everything recorded belongs to *one* conversation: on quit
  (`purge_orphaned_logs_at`) only the rows whose session has no `history` left
  are dropped, so deleting a conversation empties the log while reopening one
  keeps its token/context stats. The rewrite those deletes make worthwhile is
  deferred to the next launch's maintenance, never paid for on the way out.

- **A mission's calls are logged too, under the parent session.** A sub-agent's
  tools (`tools::execute_tool`) and its MCP calls (`AgentMcpSession`) never pass
  the main chat's dispatch path, so `agents::helper` records them itself
  (`db::save_agent_tool_log`): same table, same interaction types
  (`tool_output` / `tool_error` / `mcp_response` / `mcp_call`) so the session
  report's tool count, failure count and ranking include them, `actor` =
  `agent:<name>`, and metadata carrying `mission_id` / `task_id`. A blocked call
  never ran and gets no row.

- **A round stores only what it added, not the whole prompt again.** A round
  appends to the round before it — system prompt and history are byte identical
  from one round to the next, which is exactly why a provider's prefix cache can
  hit — so `db::prompt_fragment` measures this round's prompt against the
  previous one and stores just the increment, with
  `interaction_log.prompt_base` pointing at the row it continues;
  `db::prompt_text` walks the chain back to its anchor, so the detail view still
  shows the full prompt, and the Monitor list shows the increment. A chain stops
  after `PROMPT_CHAIN_MAX` (24) rounds and the next row anchors again, so a
  reader never walks further; a changed prefix (a skill block, a new summary)
  anchors immediately instead of appending to text that no longer matches.
  Nothing is lost and nothing about the request changes (the prompt is still
  rebuilt from `history` every round). Rows written before the column existed
  carry their own prompt (`prompt_base` NULL) and read back unchanged;
  `db::chain_prompt_rows` rewrites them into the same shape during the startup
  maintenance pass, which is what lets **Compact database** shrink an existing
  `chat.db` — on a 12k-round log the duplicated prompt text was 79% of the file.

- **A big payload is deflated next to the row.** `db::packed_columns` keeps the
  first 300 characters in `input_data` / `output_data` — that head is what the
  list preview (`substr(input_data,1,150)`), the chain fallback and an *older
  version of the app* read — and moves the whole text into `input_packed` /
  `output_packed` as raw deflate. `db::unpack_payload` is the only reader that
  needs to know. Rows below 2 KiB are left alone (a deflate header plus a head
  would cost more than it saves), and `pack_log_payloads` does the same to rows
  written before the columns existed. Measured on a 516 MB `chat.db`: chain +
  shrink + pack took `interaction_log` from 430 MB of payload to 64 MB and the
  file to 166 MB, with no column dropped.

- **The transcript is deflated too, but never cut.** `history.reasoning_content`
  and `history.tool_calls` are what make an assistant row big, so
  `db::pack_history_payloads` deflates them into `reasoning_packed` /
  `tool_calls_packed`, leaving the same readable head in the column. A
  transcript *is* the conversation, so unlike the log it is never truncated to
  the budget — only compressed — and `history_record_from_row` inflates it before
  the UI (and therefore before the request the UI rebuilds) sees it.
  `fork_session` copies the blobs together with the row, so a fork of a packed
  conversation keeps every character.

- **The payload window runs on every launch, not only inside a compaction.**
  `log_payload_retention_days` (default 14) used to be applied only by
  `compact_logs_at`, which is gated by the file size and skipped while a turn is
  running — so a database could keep expired prompt text for months. The purge
  itself is a bounded rewrite with no `VACUUM`, so `db::startup_maintenance` now
  runs it unconditionally, before the threshold check; the freed space comes
  back with the next compaction. Together the passes took the same `chat.db`
  from 516 MB to 112 MB.

- **Panes (2/3 of the height).** List column `35%` / `min-width: 260px` with a
  1px right hairline; the detail pane fills the rest. Rows: hover `--c-hover`,
  selected `--c-accent-soft` plus a 2px `--c-accent-text` left border.
- **Type badge is metadata, not state**: hairline `--c-border` + `--c-muted`,
  4px. Only error rows (`llm_error` / `tool_error` / `mcp_call`) borrow
  `--c-danger`. Never a filled pill.
- **Session report (`flex: 0 0 33.3333%`)** fills exactly the bottom third of
  the dialog, whatever its height (`min-height: 132px` keeps it usable on short
  windows). Seven tiles — total tokens, cache hit, cache miss, context used,
  requests, thinking per round, tool calls — each `--c-surface` + hairline:
  label 11px `--c-muted`, value 15px/500 with tabular numerals, detail 11px.
  Hit / miss / context add a 2px track (`--c-accent`, `--c-danger` from 85 %
  context) — a tile read-out, heavier than the composer's 1px edge bar. The
  ranking column beside them lists the busiest tools (≤ 8 rows, failures in
  `--c-danger`) and scrolls on its own; below 900px the report stacks under the
  tiles.
- **Data** comes from `get_session_stats` (`src-tauri/src/db.rs`), aggregated in
  SQL: tokens / cache / context from `api_requests`, tool traffic from
  `interaction_log` (`mcp_call` is the *failure* row, `mcp_response` the success
  one). The context ratio is `context_tokens / context_window`, with the window
  resolved from `config.model_context_lengths` / `config.model_metadata` for the
  newest request's model — unknown renders `—` and a hint, never a fake 0 %.
- **Thinking per round** is `reasoning_ms` — the wait from sending the request
  to the first *content* token, recorded only when the model streamed reasoning
  first (`StreamTiming` in `llm_complete.rs`). A round without a thinking phase
  stores NULL, so the average is never diluted by non-thinking models and the
  tile reads `—` instead of `0.0s`. `first_token_ms` (any first delta) is its
  detail line; both ride along in the `llm_api` interaction metadata.
- **Read after the turn, never during it.** The log is read when the dialog
  opens, again when a turn ends and on demand (`Refresh` in the controls row) —
  not on a timer: a running turn is still writing those rows, so it would read a
  half-written session while holding the writer's connection. While a turn runs
  the list pane says so in one line and the report third stays hidden. Each row
  carries a 150-character preview per side, cut in SQL (`substr`), so a
  tool-heavy session transfers kilobytes instead of its whole payload.
- **Contrast picks** (measured over all six palette × theme combinations, 11px
  text ≥ 4.5:1): the accent wash of a selected row costs ~1.5 steps from meta
  text, so `.selected` steps its badge / actor / time / preview up to
  `--c-body`; the cache chip is a *figure*, not a state, so it is neutral
  (`--c-surface-2` + `--c-border`, `--c-body`) — `--c-accent-text` on
  `--c-accent-soft` sinks to 3.1:1 in five of six combinations; the error card
  sits on `--c-surface` (not the tinted `--c-surface-2`) because `--c-danger`
  on the tint lands at 4.35:1 in cream dark; and the maintenance status keeps
  its `--c-success` tone on a dot, with the message itself in `--c-body`
  (`--c-success` as text is 5.2:1 on the light toolbars — fine, but the dot still
  carries the tone so the message can stay `--c-body`).

---

## Layout and density

**Spacing scale: 4px base** — use `2 / 4 / 6 / 8 / 10 / 12 / 14 / 16 / 18 / 20`.
Nothing in between.

| Zone | Rules |
|---|---|
| Chat transcript (`.messages`) | `padding: 18px 16px 20px`, `gap: 16px` |
| Chat input area | `padding: 10px 12px 12px`, `gap: 8px`; control row `gap: 6px` |
| Sidebar | `width: 400px`; 1px right hairline drawn by `.sidebar::after`, starting `--panel-header-h` down so it never crosses the header band; right corners rounded at `--r-sm` (4px, the in-app rule) and the left edge square against the window edge |
| Panel header | `.panel-header` (shared, `App.css`): `min-height: var(--panel-header-h)` = 49px so its hairline lands on the row where the chat toolbar's band ends, `padding: 6px 12px`, the panel's own opaque `--c-panel` + `--c-bg-image`, 1px hairline, title + one `faAnglesLeft` collapse chevron and nothing else |
| Panel row | `padding: 9px 10px`, `gap: 4px`, transparent on the panel's sheet, `--r-sm`; hover/focus-within `--c-hover` |
| Panel footer | `padding: 10px 12px`, 1px hairline |
| Panel list | `padding: 4px 8px 10px`; the rows sit flush, separated by a 1px inset hairline (no `gap`) |
| Settings nav | `180px` column, item `min-height: 28px`, `font-size: 13px` |
| Settings content | `padding: 14px 16px 20px`, `gap: 14px` |
| Settings section | `gap: 10px`, `padding-bottom: 14px`, 1px hairline |
| Settings section body | `gap: 8px`, `max-width: 760px` |

### Context-usage bar

The 1px bar pinned to the input area's top edge has two states:

- **Streaming, usage unknown** — a soft `--c-accent` gradient dash sweeps across
  the track, so a long think shows activity before the provider reports token
  usage. This is one of the two sanctioned gradients (the other is a streaming
  label sweep).
- **Usage known / idle** — the request's context ratio as a flat `--c-accent`
  fill, switching to `--c-danger` at 90 % and above.

`prefers-reduced-motion` replaces the sweep with a dim static line. The bar is
absolutely positioned over the input area's top edge — the band's border is a
transparent 1px track, so this is the only line the composer draws — and it
never causes layout shift.

### Mention progress strip

A convertible mention — a PDF (`@paper.pdf#2`) or one of the four office
containers (`@report.docx#3`) — is turned into Markdown *before* the turn
starts, so the input area grows one status row while it runs:

- one muted 12px row (`--c-muted`): spinner + "converting `paper.pdf`…", the
  unit counter in 11px `--c-placeholder` with tabular numerals — the word is the
  container's own (`page`, `paragraph`, `slide`, `sheet`), so the number always
  means what the user's `#N` means — then a 2px `--c-accent` track inside the
  row: a bar in the stack, where the composer's own context bar is the 1px line
  on the band's edge (no gradient, no fill);
- it is **in flow**, unlike the usage bar: it shares `.injection-bar`'s recipe,
  so a transient row enters and leaves the stack the same way and needs no
  reserved height;
- `prefers-reduced-motion` drops the width transition, the row is `role="status"`
  so a screen reader hears the unit change, and the composer clears it in a
  `finally` — a failed conversion never leaves it behind.

The conversion behind that row is cached, and the cache is read back. Sending
the same attachment twice converts it once: the key is the *request*
(`@report.docx#3`), the source's size and mtime, and the converter's identity —
`pdf2md_rs::VERSION` for a PDF, `CONVERTER_VERSION` for an office container, the
version a parser plugin declared for its own format — so an edited file, a
different range, or a fixed converter all miss. A filesystem
that reports no mtime never reads the cache at all; there is no way to tell an
untouched file from one replaced behind our back. The file itself is a header
(`<!-- mention {…} -->`, the numbers the second send would otherwise have to
convert to learn), then the provenance line the model reads, then the body — so
a prompt that was cut to the budget still points at the full text, and the
read-through is invisible in the transcript apart from the stage word
(`cached` instead of `reading`/`rendering`). `mention_cache.rs` owns that file
format for both roads: one reader, one writer, one set of tests, because the two
are supposed to behave the same to the user.

### Composer status bar

One quiet row directly above `.input-row` (`.composer-statusbar` in `App.css`,
drawn by `components/TurnContextStrip.tsx` + `App.tsx`), shared by the two
things the composer has to say about the turn before it is sent:

- **What the composer is set to** — the `#` folder the conversation works in,
  the `+agent` roles and the `/skill` names the draft invokes, in the pickers'
  own glyphs (`.turn-context`; the reply no longer prints this line). Before
  the first reply the values come off the draft's still-present tokens (a
  token the user deleted is no longer a choice); once the transcript has an
  answer they are the frozen pair — the pinned folder and the session roles —
  because `#` and `+` no longer travel, while `/name` is still read off the
  draft. `src/composerStatus.ts` owns that rule (`composerContextValues` /
  `hasComposerContext`) and is unit-tested in `composerStatus.test.ts`.
- **The mid-turn 追加 queue** — injections waiting for the running turn's next
  request (`.injection-bar`, `role="status"`): the label plus one chip per
  queued item, unchanged. It is the second half of the same row, not a bar of
  its own.

The row is **hidden by default**: it is only in the tree when the context has
something to state or an injection is queued, so a composer with no choices and
nothing queued keeps its old height and no space is reserved for it. Recipe: no
fill, no border, 12px, `column-gap: 16px` (the strip's own group gap),
`row-gap: 2px`, `padding-bottom: 2px`, wrapping when the window is narrow;
`.turn-context` is allowed to shrink (`min-width: 0`) so its 24em ellipsis wins
over the row's min-content width. No motion, no accent, nothing announced —
only the injection half is a live region.

### Resume strip — the unfinished plan

The half of the voice layer that writes nothing into the transcript
(`components/ResumeStrip.tsx`). When the last turn left a todo list unfinished,
or was stopped halfway, one row appears above the composer — and only while the
turn is idle:

- **Hairline only**: `padding: 4px 12px`, `border-bottom: 1px --c-border`, no
  fill, no elevation, no accent. The label is one line of 12.5px `--c-muted`,
  elided with a single `text-overflow` ellipsis. It is a footnote to the
  composer, not a card and not a status.
- **Two words on the right**, `.toolbar-btn` at compact density
  (`.resume-strip-btn`: `min-height: 24px`, `--c-body` text): `继续` queues a
  resume prompt down the same `pendingAutoPrompts` road a timer takes, `先放着`
  hides the row for *that exact list revision* — the dismissal key carries the
  list's `updated_at`, so a list that changes comes back on its own and no stale
  dismissal can hide a new plan.
- **The copy is the age of the conversation**, because that is the whole
  difference between the two reminders it serves: `上次停在 23:41 · 还有 2 件没做完`
  when the last activity is old, `还有 2 件没做完` while it is recent, and
  `上一轮停在了半路` when there is no list at all and the newest turn is stopped or
  failed.
- **Nothing animates and nothing is announced.** The row is not an alarm: the
  user asked for it by leaving work open, so it earns a hairline and two words,
  not a badge, a colour or a chime. It is drawn only while `voice.enabled`.

### Message-tail document row — plan file and research report

The two documents a conversation can hold — plan mode's plan file and
research mode's report file — live in one quiet row at the tail of the newest
assistant message, on a line of their own **after `.message-flow`** (not a
step inside the info flow, not a band above the composer). `.message-doc-actions`
holds one `.message-doc-btn` per document that exists: `打开计划`
(`app.planMode.open`) and `打开调研报告` (`app.researchMode.open`), each a
28px button with its glyph (checklist / file) and a 1px `--c-border-i` frame on
`--c-surface`, `--c-hover` on hover; the revision / line-count caption
(`计划 · 第 N 版 · L 行` / `调研报告 · 第 N 版 · L 行`) is the button's `title`
(the path sits in the modal header). The row shows whenever the conversation
has that file — also after the mode was turned off — and only under the newest
assistant message, like the todo list and the background group.

**The modes are triggered by built-in slash commands** — no composer button:
`/plan` toggles plan mode, `/research` toggles research mode
(`src/slashCommands.ts`, the pattern for every built-in trigger from now on).
Typing `/` lists the built-in commands in the `/skill` popup ahead of the
workspace skills; picking one (or typing the command as the whole draft and
pressing Enter) runs it at once and takes the token out of the draft — the
command is never sent as a message. A built-in command **shadows a skill of
the same name**: the popup shows only the command row, and the name never
counts as a `/skill` token. While a mode is on, the composer's status bar
(`TurnContextStrip`, the quiet `#` / `+` / `/skill` glyph line) states it as
one more group — glyph + `计划` / `调研` — and the runner reports the flip in
the notice slot (`{mode}模式已开启（下一条消息生效）`). The two modes are mutually
exclusive: turning one on turns the other off (plan mode's fixed read-only
tool set has no `research` tool).

### The compact zone

Settings, the chat input row, and the sidebar panels all share **34px controls**.
Settings additionally drops to **13px** text. This is what keeps the app feeling
like one instrument rather than three glued together — do not let a new form
re-introduce 40px inputs.

### Scrollbars

Only the transcript and the panel lists draw a bar, and only while they are
scrolling (`.scrolling-active`). Everything else that scrolls hides the bar:
the composer (`.chat-input`) grows to its `max-height` and then scrolls
invisibly — a bar inside a 34px field sits on top of the tail of every full
line — and the sidebar divider/scroll treatment must not re-introduce one.

### Whitespace philosophy

Whitespace is the frame, not leftover space. Prefer removing a border or a fill
over adding padding to compensate. If a region feels crowded, the fix is almost
always fewer elements, not more spacing.

---

## Window chrome

The window is frameless (`decorations: false` in `tauri.conf.json`); the titlebar
is ours. It is the only chrome above the app and it follows the same rules as
every other surface — no shadow, one hairline, one accent.

| Part | Rule |
|---|---|
| Bar | `--titlebar-h` (32px), `--glass-backdrop` + `blur(var(--glass-blur))`, **no** bottom rule (`border-bottom: none` — at `off` the band under it continues its sheen instead of restarting it, see *One band, one ramp*), `user-select: none` |
| Drag region | The bar **and** its filler carry `data-tauri-drag-region` (the attribute does not inherit); buttons never do |
| Left cluster — window mark · app title · workspace label · git branch mark | One optical line. All *text* runs read at weight 500; the 12px title and workspace label share the 12px × 1.4 = 16.8px line box, so their ink centres land within 0.06px of each other and of the bar's centre, and the 11px git branch mark keeps that same ink line because its own 1.45 leading only moves it 0.06px. A flex row centres *boxes*, so a run whose line-height is `normal` (15px at 12px type) sits ~0.9px off the one beside it — the title carries `line-height: 1.4` for exactly that reason. Every window opens with a **window mark** before the app title: its own 10px box, centred by the row the way the workspace's folder glyph is, so the title's shared line box never moves — and the mark's muted ink keeps the title the only part of the cluster with `--c-text` ink. Both roles carry one, so the wordmark starts at the same x (measured 29.5px) in either window |
| Window mark | A 10px box in `--c-muted`, leading the wordmark at a 5px gap. Primary window: `faHouse` — the one whose settings and history are the real ones. Shadow window: `faClone` — a copy of the app, a second process on a temporary config. A mark, not a control: no fill, ring or hover, and `title` / `aria-label` carry the sentence (`app.workspacePrimaryNote` / `app.workspaceShadowNote`). 10px and not the folder glyph's 11px because both glyphs' ink fills their em box — at 11px `faClone` measured 11–22px, a head over the 8.7px caps and 2px under the baseline, while at 10px both measure 11–21px: top on the cap line, 1px under the baseline, the overhang the folder glyph already has (11.67–20.67px). Both ink centres sit on the bar's centre (box 16.00px), so no nudge is needed. It *leads*, so the bar's 12px inset is where the cluster begins in every window, and it is the only thing that differs between the two roles |
| Window buttons | Windows/Linux: 34×28, 4px radius, `--c-muted` glyph at 12px; hover `--c-hover` + `--c-text`; active `--c-active`. macOS: traffic lights — 12px dots on an 8px gap, `50%` radius (the shape, not a radius token), colours fixed by the platform in `--c-traffic-close` / `--c-traffic-minimize` / `--c-traffic-maximize` with a `--c-traffic-edge` hairline; a dot carries no hover fill, no ring and no size change — `:active` is `brightness(.88)` |
| Window button glyphs, macOS | The native drawing inside the dot in `--c-traffic-glyph`: `×`, `−`, and the green dot's two solid triangles. Invisible until `.titlebar-lights:hover` or `:focus-visible` |
| Close button | Windows/Linux only: destructive variant — hover is `--c-danger-soft` fill + `--c-danger` glyph. On macOS the red dot *is* the close button |
| App menu (`⋯`) | `--c-surface`, 1px `--c-border-i`, 4px radius, `--shadow-menu` (the one exception to *No elevation*: a popup ends in mid air, so its lower edge is stated rather than drawn); rows 32px, 13px/400, hover `--c-hover` |
| Workspace indicator | An 11px solid folder glyph in the same ink, then the folder name in 12px `--c-muted`, on a 5px gap; 1px `--c-danger` underline at a 2px offset marks the active workspace. The glyph says *what* the name is (a directory, not a document or a session) — it is a mark, not a button, so it carries no ink of its own, no fill and no second colour. The folder name is what gives up space (the glyph never truncates), and the underline runs under the words only (`.titlebar-workspace-name` owns both); the git branch mark beside it truncates at its own name, never at its glyph |
| Workspace indicator, control | 22px tall, `0 6px` padding, 4px radius; hover / open / focus is a colour change only — `--c-hover` fill, `--c-text` label **and** glyph (the glyph inherits `currentColor`, so one transition covers both), no ring, no size change; the underline stays (it marks, it does not interact). 55% opacity for an inert row |
| Workspace switcher popup | The app menu's frame, shade and rows (32px, 13px), anchored left under the indicator; `min-width: 260px`, `max-width: min(480px, calc(100vw - 96px))`, `max-height: calc(100vh * 2 / 3)` — two thirds of the window and then it scrolls, so a long history can never swallow the conversation it was opened over — with the native bar hidden (it is a menu, not a panel list). A row is the **whole** folder name — the name is the identity and never truncates — then the 11px `--c-muted` parent path, which is the only part allowed to ellipsize, plus an 11px note: `--c-muted` for the current workspace, `--c-warning` for a folder that is gone. Choosing a row closes every sidebar before the swap, so no panel repaints against the workspace being replaced. Below the rows and the separator sit two actions: `新建工作区…` — a native save dialog names the folder and where to put it, and `set_workspace_dir` creates a missing folder through `prepare_workspace` — then `选择其他文件夹…`; both are disabled while a turn streams |
| Git branch mark | **Nothing at all** when the workspace is not inside a git repository — no placeholder, no reserved gap (a "no git" chip beside the folder name is noise). Otherwise the `faCodeBranch` glyph at 10px in `--c-muted`, then the branch name (or the 7-character detached commit) in 11px at weight 500 on the badge's 1.45 leading, 5px gap; the name takes the ellipsis (`.titlebar-branch-name`) and the tooltip (`app.workspaceBranchTitle` / `app.workspaceBranchDetached`) carries it whole. `HEAD` is read from `<gitdir>/HEAD` on the backend — no `git` process, so the mark is right even where Git is not installed — and refreshed on a workspace change, at both turn boundaries, on window focus and when its menu opens: the agent can `git checkout` mid-turn, so a stale name would lie about the files the next turn reads |
| Git branch mark, control | The workspace indicator's recipe: 22px tall, `0 6px` padding, 4px radius, colour-only hover / open / focus (`--c-hover` fill, `--c-text` label and glyph), active `--c-active`, no ring and no size change; 55% opacity while a `git switch` is running. It sits right of the workspace indicator and is the last mark of the left cluster (the sleep-lock mark lives at the right end of the bar); it is disabled **only** for a running switch — not for a streaming turn, which disables the rows inside the popup the way the workspace switcher does |
| Branch switcher popup | The workspace switcher's frame, rows, fold and `CLOSE_MS` — the same `.titlebar-workspace-menu` element, narrowed by `.titlebar-branch-menu`: `min-width: 200px`, `max-width: min(360px, calc(100vw - 96px))`, same `max-height` and hidden scrollbar — anchored left under the branch mark. A row is a local branch name, which takes the ellipsis (there is no parent path to give space to); the branch `HEAD` points at is inert (`disabled`) with `--c-accent-text` at weight 500 and the 11px `当前` note at the right, and it **is not dimmed** — the 55% dim marks a row that cannot be chosen (a turn is streaming, a switch is running), while the current row is a state. While a turn streams every row is disabled and the popup carries the same note as the workspace switcher. Choosing a row folds the popup and runs `git switch -- <branch>`; its refusal (a dirty working tree it would overwrite) is shown verbatim, and `HEAD` is re-read afterwards either way. Opening it closes the workspace popup and vice versa — one menu in the left cluster at a time |
| Workspace switcher motion | **Opening:** the list drops into place — `translateY(-8px)` → `0` with opacity, on the system curve (`--t-dur` / `--t-ease`), origin `top center`. **Closing:** the same 8px upward over 140 ms (`titlebar-menu-out`), so choosing a row is a fold instead of a snap; `TitleBar` keeps the element mounted for exactly that long (`CLOSE_MS`) and marks it `is-closing` — inert (no click, no focus target) while it folds. A second click on the indicator unmounts it at once rather than waiting. The app menu keeps the same frame and shade but no motion: its rows open dialogs, which replace the popup anyway. Still and instant under `prefers-reduced-motion` |
| Workspace row, remove action | 24px trailing icon button, the same hover-reveal pattern as `.history-action-btn`: invisible and out of the pointer's way until the row is hovered or focused within, then `--c-hover` fill and a `--c-danger` glyph on its own hover. Shown only on non-current rows while idle — the active workspace cannot be removed and is never offered. It removes the **list entry only**: no confirmation, no filesystem change, no data deletion; the folder can be added back with the picker |
| Sleep-lock mark | Only while sleep is blocked (`sleepLock.active`): a 22×22 square closing the drag region (`margin-left: auto`, so it sits immediately left of the `⋯` button — the bar gap apart — and never yoked to the workspace name), hairline `--c-border` + `--c-surface` + 4px radius with a centred 10px `faBolt` in `--c-success`. Icon only — the bolt is the mark; the words `已阻止休眠` / `已阻止休眠 · 本轮 mm:ss` live in `aria-label` and, joined with `app.timers.sleepLockHint`, in `title`, recomputed by the per-second `now` tick. A state badge, not a control: no hover fill, no ring, no `aria-haspopup`; `flex: 0 0 auto`, so a narrow window never shrinks it (the elastic runs stay the workspace and branch names) |
| Placement | Windows/Linux: minimize / maximize / close on the right; macOS: close / minimize / maximize on the left |

The traffic lights exist on macOS only, and they are the one place in the chrome
that is not neutral: the three dots *are* the affordance, so their hues are the
platform's and no theme, palette or glass block re-points them. Everything
around them still follows the contract — the bar stays frosted, the dots cast
nothing, and Windows/Linux keep the neutral icon-button recipe
(`.titlebar-controls` / `.titlebar-btn`), which the `⋯` menu shares.

The titlebar is `position: fixed` at `z-index: 2000`, above every overlay, so the
window controls stay reachable while Settings or the Markdown editor is open.
Fullscreen pages start at `top: var(--titlebar-h)`; the sidebar starts below it
too. True modal dialogs (9999 layer) still cover the titlebar on purpose.

The sidebar panel header (`.panel-header`) paints the panel's own opaque fill and
the chat toolbar's height, so the whole top of the window reads as one band: the
titlebar above it is frosted, the panel and its header are the sheet. The
titlebar draws no rule under itself at any glass level, and at the default `off`
it does not restart the sheen either: the ramp is painted once across it and the
band under it (*One band, one ramp*), so the chrome and the toolbar are one
sheet with no edge between them. The toolbar and the composer draw no line of
their own — they are divided from the reading column by their frosted fill
alone, and each keeps a 1px transparent border so the band still measures
`--toolbar-h`. The panel header is the one division up here, and it carries a
single hairline at the row where the toolbar's band ends (`--panel-header-h`,
which is `--toolbar-h`), so the top of the window shows one horizontal line
rather than two lines 7px apart. The header carries the title and the collapse
control and nothing else.

The 1px divider between the sidebar and the chat area is drawn by
`.sidebar::after` and starts `--panel-header-h` below the top of the panel: in
the header's own band it is deliberately absent, because a vertical line there
would cut the glass band in two right next to the chevron and make the header read as
a board glued to the left edge.

### Voice input capsule (shrunk main window, Win/macOS)

Explicit user mock (2026-12-27 screenshot) for the voice input bar: left blue
rabbit face, centre content area, right circular wave icon. The microphone
button in the titlebar's right cluster (`⋯` menu's left neighbour) renders on
Windows and macOS only.

- **The main window itself becomes the bar** — no extra window is created.
  `handleStartVoice` hands off any running turn through `clearChat()`, waits
  for a fresh `sessionId`, and `enter_voice_bar` (`src-tauri/src/voice_input.rs`)
  saves the outer position/size, maximized/fullscreen flags and glass level,
  lowers the minimum size to `200×72` logical, clears the native backdrop
  (Acrylic / Mica / `NSVisualEffectView`) and turns window shadow off, then sets
  `560×72` at the current monitor's **work-area top centre** (24px top margin).
- **Silhouette and surface.** `<html>` gets `data-voice-bar="true"`, which
  overrides the frame's `clip-path` to `inset(0 round var(--r-voice-pill))`
  (`28px`), unpins `body` / `#root` / `.app-layout` from `100vh` so the window
  height follows natural content, and hides every sibling of `.voice-bar`
  inside `.app-layout`. **Cult UI “Halo” material (2026-12-28):** the capsule
  is the one sanctioned gradient surface — a 1px gradient rim over a two-stop
  frosted-style fill. Tokens (mixed from the active palette, so every palette
  and both themes resolve without their own block): `--voice-fill`,
  `--voice-rim-idle`, `--voice-rim-card`, `--voice-line`, durations
  `--t-voice-rim: 7s` / `--t-voice-scan: 1.8s`, plus the registered
  `@property --voice-rim-angle` (`inherits: true`) that the accent rim's conic
  gradient reads on `.voice-bar` itself. The rim paints as two background
  layers — the fill on top clipped to `padding-box`, the rim beneath clipped to
  `border-box` (CSS paints the first layer on top, so the fill must come
  first) — over a transparent 1px border, so it follows `--r-voice-pill`
  without a mask. Text tokens keep their contrast on the fill (light: content
  16.4:1, muted 5.7:1; dark: 13.7:1 / 6.3:1). Still
  **no shadow, no glow**, one accent only (gradients use the accent and
  neutral tokens). The same material dresses the round wave control (Halo
  Button; the SVG ring circle is gone and CSS draws the rim from the inherited
  `--voice-rim`), the thinking card (Halo Card, `--voice-rim-card`) and the
  footer pills (`--r-sm` unchanged). A 1px Prompt Composer-style loading line
  (`.voice-bar-loading-line`, scanning `--voice-line`) runs along the row's
  bottom edge while `is-listening` or `is-working` and hides when paused.
- **Exception to rule #4 (radii).** `--r-voice-pill: 28px` and the right round
  wave icon come from the user's mock; they belong to this capsule and its
  controls only. The left button is the shared `RabbitFace` (`viewBox`
  `11 11 42 42`, `sculpted`, `--rabbit-face-size: 46px`, `color: var(--c-accent)`)
  over the capsule fill. Transitions use `--t-dur` + `--t-ease`. Continuous
  capsule-scoped motion: the wave line's listening breathe (`transform:
  scaleY`), the listening rim spin (`voice-rim-spin` on `--voice-rim-angle`)
  and the loading-line scan (`voice-loading-scan`); all three are removed
  under `prefers-reduced-motion` (the accent rim and loading line stay
  static).
- **Listening.** Whichever engine `voice_input.engine` names feeds the focused
  `<textarea>` (Settings → Humanization & Voice, whose master switch `voice_input.enabled`
  also hides the titlebar microphone entry): the default `local` engine
  (`crate::asr`, SenseVoice-Small int8 + Silero VAD via the shared Python sherpa-onnx worker) writes
  its `asr-text` events into the field — only while the round is listening or
  armed for barge-in: the VAD hears silence below the noise floor and
  punctuation-only decodes are dropped. During model output the transcript
  (interim included) is written into the field and the same 2 s
  `DictationPauseWatcher` runs (`VOICE_BARGE_IN_SETTLE_MS`): more than one
  speech token (`isBargeInWorthy`, `meaningfulCharCount > 1`) followed by 2 s
  with no newer text counts as new information and is **added to the running
  turn** — `inject-input` (state untouched, same round) → `inject-text` effect
  → `onInject` → `App`'s `injectText` (`inject_user_message`, the composer's
  追加 channel; an unaccepted item falls back to `pendingAutoPrompts`). The
  answer keeps streaming; the capsule clears the field, re-arms the watcher and
  (local engine) sends one more `start_voice_dictation` so the worker round
  resets and the spoken words are not transcribed again. A one-token blip
  resets the watcher, and a round that finishes while the user is still being
  transcribed keeps the live dictation and its field text for the pause sender.
  Its `asr-error` message goes into the inline error line; a fresh local
  engine thread
  emits `asr-state` (`initializing` while Python + SenseVoice load, then
  `ready` once the microphone stream is open), and the status line shows
  “初始化中” (with the spinner) for as long as that load runs;
  `system` leaves it to OS dictation (Windows `Win+H` voice typing, macOS AppKit
  `startDictation:`), which types into the field itself. Either way the field
  shows live text at 16px and a small `--c-muted` status line. After **1.8s**
  (`VOICE_PAUSE_MS` in `utils/voiceDictation.ts`) with no non-composing text
  change — or on Enter / clicking the wave button — it stops dictation, blurs
  the field and sends via the ordinary `sendMessage(text)` path into that new
  session. Clicking the wave button with no text and failed dictation retries
  starting dictation; otherwise it exits voice mode.
  **Continuous conversation.** `voice_input.continuous` (true by default;
  Settings → Humanization & Voice checkbox right under the engine / language
  grid) seeds the capsule's `continuous` flag on `getConfig` through a
  `sync-continuous` transition — it only flips the flag, no pause and no
  `stop-dictation`. On, `turn-finished` re-enters `listening` after
  `VOICE_CONTINUOUS_RESTART_DELAY_MS`; off, it settles in `paused` with the
  finished answer kept on screen. The footer's 「连续对话：开/关」 pill keeps
  `set-continuous` (pauses while listening, resumes from paused) and writes the
  new value back to `voice_input.continuous` via `patchConfigSave`, so the
  Settings checkbox and the pill never disagree. The wave button's pause /
  resume (`wave-click` with no text) leaves `continuous` untouched, so an off
  setting stays off for every resumed round until the pill or Settings flips
  it.
- **Microphone toggle (`micOff`).** `voice_input.toggle_shortcut` (canonical
  `Ctrl+M` default, `""` = disabled, normalised in `config.rs`; Settings →
  Humanization & Voice holds a `ShortcutRecorder` — click and press the combo,
  Ctrl / Alt / Meta required, Esc cancels, Backspace clears) is matched in the
  capsule's capture-phase keydown listener (`utils/shortcut.ts`) and emits
  `mic-toggle`. `VoiceLoopState.micOff` is orthogonal to `phase`: off stops
  dictation right away through `stop-dictation` (local: `asr::stop` drops the
  capture stream and resets the worker round while the Python worker and
  SenseVoice model stay loaded; system: OS dictation off) and no transcript
  reaches the field (`onAsrText` drops events while `micOff`, the watcher is
  locked). Closing the mic carries the composer text (`mic-toggle { text }`):
  with words in the field, `listening` sends them as the turn (`submitTurn`
  with `micOff` already true, so no barge-in round is scheduled) and
  `thinking` / `responding` appends them to the running turn (`stop-dictation`
  then `inject-text`, round untouched). An empty field settles `listening` in
  `paused` and keeps the field text and the finished-turn panel; from
  `thinking` / `responding` the phase and turn clock stay put (badge `micOff`,
  barge-in disarmed, pending barge-in timers cleared). The shortcut reopens
  dictation: from `paused` → `listening`
  (`roundId + 1`, `restart-dictation { clearInput: false }`); during output it
  restarts barge-in dictation without bumping `roundId`. For the local engine
  the kept field text becomes `dictationBaseRef` and `asr-text` writes
  `base + payload.text`, so resumed dictation appends after what was already
  dictated. While muted, `submitTurn` / `external-turn` skip
  `schedule-barge-in`, `turn-finished` stays `paused` even with continuous on,
  `set-continuous` does not auto-listen, and the wave button in output
  interrupts into `paused`; start / stop commands go through one promise queue
  so a fast double-press lands in order. The footer hint adds `hintMic` while
  a shortcut is configured (paused / output placeholders use
  `micOffPlaceholder` / `micOffBargeInPlaceholder`).
- **Output expansion.** On send the lower panel opens and the window grows
  downward only (`ResizeObserver` → `resize_voice_bar`, clamped to
  `min(540, 72% of work-area height)` while staying top-centred). It shows the
  thinking tail (`reasoning_content`) folded into a two-line window (38px,
  hidden overflow, pinned to the newest lines by the scroll effect), tool-action
  rows (status dot + tool name + summary) in a fixed six-row window
  (`MAX_VOICE_TOOL_ROWS`, `.voice-bar-tools` = 6 × 22px rows + 5 × 4px gaps +
  a 14px top fade band): every row stays mounted and the scroll effect
  smooth-pins `scrollTop` to the end, so an arriving row slides the list up,
  the row leaving through the top fades out under `.has-overflow`, and each
  row fades in on mount (`prefers-reduced-motion` disables both; empty-`task_id`
  digest stubs key as `stub-${index}`), and the streaming answer text
  (`pre-wrap`), with the prompt kept
  at the top and a `max-height: 420px` internal scroll body. During output the
  right button stops generation (`.is-stopping` square, `wave-click` →
  `interrupt-turn` → `stopStreaming` → listening, field cleared, nothing sent);
  Enter in the field adds its text to the running turn exactly like a settled
  dictation (`enter-press` → `inject-input`; `interrupt-and-submit` is gone).
  Additions render at the top of the panel as `.voice-bar-injections` — the
  `app.injections.title` label plus single-line rows, merging the assistant
  row's delivered `injections` (`extractLatestTurnProcess`) with App's
  `pendingInjections` (undelivered ones carry `app.injections.queued`). A turn
  started outside the capsule (typically the auto-sent prompt of an undelivered
  injection) is adopted through `external-turn`: `streaming` true while the
  capsule is `listening`/`paused` → `thinking` with the newest user message as
  `submittedText` and `schedule-barge-in`, so the capsule never keeps listening
  over its own stream. The barge badge reads `speakToAdd` (“说话追加” /
  “Speak to add”) and the output placeholder `bargeInPlaceholder` (“开口说话即可
  追加…”). Once settled the panel stays on screen — the result remains readable
  (`turn-finished` holds `submittedText`) — while the capsule listens again,
  and only the next submit replaces it.
- **Restore.** Esc (capture phase, stops propagation) or clicking the rabbit
  face stops dictation if active, restores minimum size `800×500`, original
  outer rect, maximized/fullscreen state, shadow and native backdrop, removes
  `data-voice-bar`, restores `data-vibrancy` from the returned kind, and reveals
  the normal chat shell with the new conversation and reply intact.

---

## PATCH v1.0 — Liquid Glass material & interaction spec


An external spec ("AI 客户端界面设计与交互规范 v1.0") was folded into this
contract. It describes a macOS Liquid Glass client; this app is a Tauri desktop
tool built around a 4px hairline layout, so the patch is applied **through the
token system**: its *material* moved, its *geometry* did not. Everything below is
implemented with a token, or listed as a deliberate refusal.

### The three principles, in this codebase

| Principle | Implementation |
|---|---|
| 通透与层级 — translucency carries the hierarchy | `--glass-backdrop` + `--glass-filter` (`blur(--glass-blur) saturate(--glass-saturate)`) + `--glass-edge`, scaled globally by `data-glass`, with the DWM backdrop under `data-vibrancy`; at the default `off` the same hierarchy is carried by the opaque `--glass-faux` sheet with no filter at all. A coloured block where a tinted surface would do is a regression. |
| 克制与聚焦 — the conversation is the interface | One accent (`--c-accent`); the transcript stays the canvas `--c-bg` (it is glass only where a desktop is behind it); the chrome stays neutral. |
| 细腻的光影 — specular detail | `--glass-edge` (1px inner top highlight), `--c-border` hairlines, and the two sanctioned shades: the scroll edge and `--shadow-side`. Nothing else. |

### Material (spec §2)

| Spec says | Here |
|---|---|
| `blur(24px) saturate(180%)` | `--glass-filter` = `blur(var(--glass-blur)) saturate(var(--glass-saturate))` — `20px` standard, `12` subtle, `32` strong, `none` at the default `off` — written as that one token, never as the functions. No surface carries a second radius: the side panel and the page sheets are opaque and carry none at all (PATCH v1.9) |
| `border: 1px solid rgba(255,255,255,.4)` | `--glass-edge` inner highlight (window top edge only), on top of the `--c-border` hairline |
| `box-shadow: 0 8px 32px rgba(0,0,0,.08)` | **refused** — non-negotiable 3, no elevation. The one shading in the system is `--shadow-side`, which separates the floating side panel from the transcript it covers and casts on nothing else |
| `border-radius: 16px` panels, `24px` pills | **refused** — non-negotiable 4. The 4px geometry is what keeps the app from reading as a web page imitating macOS |
| focus glow `0.08 → 0.18` on the input pill | **refused for the composer**: it holds focus while typing, so a permanent glow would be the loudest object on screen. The glow stays on the primary CTA ring (`--c-accent-soft`, `0.10 → 0.18` on hover) |

### Interaction (spec §3–§5)

Already satisfied — no change was needed:

- **Header**: the window drag region (`--titlebar-h`), 1.5px `currentColor`
  strokes, `--c-hover` fill on `--t-dur`.
- **Composer**: `@` reference, attachments, model picker, thinking level and the
  accent send button, all on the frosted `--glass-backdrop`.
- **Reasoning** is a collapsible low-contrast block (`--c-reason`, `--c-muted`
  copy); **code** blocks carry their own surface, language label and copy button.
- **Motion**: `--t-dur` `180ms`, `--t-ease` `cubic-bezier(.25, 1, .5, 1)`, colour
  and border only.

Refused or deferred:

- **Spring physics** for anything other than the side panel — one curve is a non-negotiable. Height
  transitions use `--t-ease`, and `prefers-reduced-motion` still collapses them.
- **`scale(1.02)` on the send button** — non-negotiable 5 keeps hover to colour;
  a scaling button in a 34px row shifts the optical weight of its neighbours.
- **Liquid radii / floating pill geometry** — that is a *mode*: it would have to
  swap `--r-*` wholesale. Pills next to 4px fields is worse than neither.
- **A second chromatic accent** (Aurora Blue / Fluid Violet as a new hue) — the
  palette system already re-hues the single accent; a parallel one breaks rule 2.

---

## PATCH v1.1 — side panel (history, skills, tools, agents, MCP)

The side panel is the one surface that floats **over** the transcript, so it is
also the one place where the glass has to show something: the conversation
blurring past behind it is the effect, not an accident. **Superseded by PATCH
v1.9:** the panel is an opaque sheet today, and nothing shows through it.

| Spec says | Here |
|---|---|
| `rgba(255,255,255,.72)` light, `rgba(30,30,30,.65)` dark | `--c-panel` = `var(--c-bg)`, **opaque**: the `.72 / .65` pair became `75% / 65%`, then `66.667%` for both themes, then 95%, then 94% (6% read-through) with a `--glass-blur-panel` frost on top, and finally the sheet the panel is today (PATCH v1.9, *Control fills*). Mixed from the canvas, not the surface, so the panel's cards (opaque `--c-surface`) still sit a shade above the shell |
| `blur(28px) saturate(190%)` | `blur(var(--glass-blur)) saturate(var(--glass-saturate))` — the level scales it `12 / 20 / 32px`, so nothing hard-codes a radius. The panel carries no filter: it is opaque (PATCH v1.9) |
| `border-right: 1px solid rgba(255,255,255,.35)` | the `.sidebar::after` hairline stays the structural edge; there is no lit edge on the panel — its top is tucked under the titlebar — only the `--shadow-side` shade |
| `box-shadow: 10px 0 30px rgba(0,0,0,.04)` | `--shadow-side` = `10px 0 30px var(--c-panel-shade)` (`rgba(0,0,0,.05)` light, `.32` dark), applied **only** to `.sidebar` |
| `border-radius: 10px` rows, `rgba(var(--primary-color-rgb), .08)` fills | rows keep `--r-sm` and use `--c-accent-soft` / `--c-hover`; there is no `--primary-color-rgb`, and no second way to spell the accent |
| active row = soft fill + theme indicator | `.history-selection` is `--c-accent-soft` with a `2px --c-accent` leading bar and **no** outline. The filter tabs' travelling indicator lost its accent outline for the same reason: a box around the label read as a form field |
| card rows: `--c-surface` + 1px outline | **refused for sidebar lists** — the panel's own sheet is the surface. Rows are transparent, there is no outline and no elevation; one inset `--c-border-s` hairline separates neighbours (see *Side-panel list rows*) |
| hover `rgba(0,0,0,.03)` | `--c-hover`; the separator hairline stays, because it is the list's structure rather than a hover state. Only the two hairlines around the selected History row are hidden, so the travelling fill reads as one continuous row |
| title Medium, meta smaller / lower contrast | `.history-preview` `500` at `14px`; `.history-meta` and `.history-created` stay `400` at `12px` in `--c-muted` / `--c-placeholder` |
| gradient on the selected row | **refused** — gradients are palette-only (Cream washes); a translucent fill does the same job without a second colour system |

---

## PATCH v1.2 — panel motion: spring physics

`framer-motion` (`motion.aside` + `AnimatePresence`) drives the side panel's
entrance and exit. It is the **only** animation in the app that is not
`--t-dur` + `--t-ease`.

```ts
// src/App.tsx
const SIDEBAR_SPRING = { type: "spring", stiffness: 320, damping: 32 };
const SIDEBAR_SHOWN = { opacity: 1, x: 0, pointerEvents: "auto" };
const SIDEBAR_HIDDEN = { opacity: 0, x: -20, pointerEvents: "none" };
```

| Spec says | Here, and why |
|---|---|
| `animate={{ width: isOpen ? 280 : 0 }}` | **refused for width** — the panel keeps its fixed `400px`. Resizing a 400px column reflows every row on each frame, which is the stutter the spec's own §3 warns about, and since v1.9 it would re-sample the panel's own canvas wash too |
| `x: isOpen ? 0 : -20` | adopted verbatim as `SIDEBAR_HIDDEN.x`: a 20px glide plus the fade is what makes the spring felt without moving the whole surface |
| `stiffness: 320, damping: 32` | adopted verbatim. No second spring exists anywhere, so the app still has one motion language |
| `overflow: hidden` + `white-space: nowrap` | already true, and moot: nothing resizes, so no text can reflow mid-animation (`.sidebar { overflow: hidden }`, rows ellipsise) |
| `translateZ(0)` / `backface-visibility: hidden` | `.sidebar` carries `will-change: transform` + `backface-visibility: hidden`; the inline `transform` framer writes would overwrite a literal `translateZ(0)`. The promotion is deliberate and bounded: framer drives the glide from JS, so the compositor never promotes this layer on its own, and `AnimatePresence` unmounts the panel on close — the layer is allocated while the panel is open and released with it, never held for the session |
| a leaving panel must not eat clicks | `SIDEBAR_HIDDEN.pointerEvents: "none"` |
| `prefers-reduced-motion` | `useReducedMotion()` collapses the spring to a 0ms swap; mount and unmount still run |

`--t-dur-sidebar` and the `.sidebar-opening` / `.sidebar-closing` crossfade were
removed with it. `AnimatePresence` owns the exit, and `sidebar` state drops to
`null` the moment it closes — Escape, the window title and chat-click handling
never see a half-open panel.

---

## PATCH v1.3 — the transcript sits on the palette canvas

`.messages` carried `background: var(--c-bg)`, the shorthand, which resets
`background-image` to `none`. On the Cream palette — the one palette whose
`--c-bg-image` is an oklab wash — the toolbar and the input area read as a
gradient frosted band while the transcript underneath them went flat: the wash
was painted by `.chat-area` and then covered by its own child. The transcript
now paints the same canvas pair, colour first, image second.

| Spec says | Here, and why |
|---|---|
| the transcript is opaque | **kept.** It stays opaque: the Cream wash is built from opaque canvas colours, so neither the reading contrast nor the scroll cost moves, and `data-vibrancy` still gets a solid sheet |
| the transcript is the same canvas as the chrome | **the fix.** Two longhands on `.messages`, no new token and no new gradient — it consumes the palette's existing `--c-bg-image`, which is the sanctioned surface wash |
| the frame is glass, so the transcript should be glass too | **refused.** `--glass-backdrop` resolves to `--c-surface` at `data-glass="off"` (the transcript would become a panel) and to `--c-window` under `data-vibrancy` (the transcript would show the desktop, lose its contrast guarantee and re-composite on every scroll frame). It would cost per-level `--c-transcript` tokens and a reversal of "the transcript stays a solid sheet" |
| `.messages` could just inherit `.chat-area` | **refused.** Under `data-vibrancy` `.chat-area` is transparent, so an inherited canvas would leak the desktop into the transcript |

---

## PATCH v1.4 — the transcript is glass

v1.3 refused a glass transcript. The refusal is reversed in the one place glass
can exist — `data-vibrancy`, where the desktop is behind the column — and kept
everywhere else, because a translucent sheet over the canvas it already is
cannot be seen: it can only flatten Cream's wash, and pulling the fill toward
the bars' white would cost each palette its canvas. Glass is a *material* the
column shares; the colour it shares is the canvas.

| v1.3 said | Here, and why |
|---|---|
| `--glass-backdrop` resolves to `--c-surface` at `off`, so the transcript would become a panel | **accepted.** The transcript does not use `--glass-backdrop`. Its fill is `--glass-transcript`, which is `--c-bg` at every glass level, so `off` — and every level without a desktop behind it — is byte-identical to v1.3 |
| under vibrancy `--glass-backdrop` is `--c-window`, and the column would lose its contrast guarantee | **accepted, answered with a floor.** The column carries its own alpha: 94% of `--c-bg`, the densest translucent fill in the app. Measured over a black desktop (light palettes) and a white one (dark palettes): `--c-text` ≥ 9.3:1, `--c-body` ≥ 7.2:1, `--c-muted` ≥ 4.5:1 across all six palette × theme pairs. At 90% the dark palettes' meta text lands at 4.0:1 |
| it would re-composite on every scroll frame | **not applicable.** The column paints no `backdrop-filter`. Without vibrancy the only thing behind it is the flat canvas; under vibrancy the compositor has already blurred the desktop, so a CSS blur would filter a filtered image. A translucent fill scrolls like any other background |
| simply copy the bars' fill, which is what “adapt the message background to the toolbar” reads as | **refused.** `--glass-backdrop` is a gradient in Cream and a frosted white in the default palette: copying it turns the column into another band and buries the palette's canvas. The transcript borrows the material and the frame's tint family, not its density |
| follow the `data-glass` ladder like `--c-window` does | **refused.** The floor is a readability constraint, not decoration: 24–58% under a wall of 13px text is what v1.3 was right about. The transcript is the densest glass in the app and stays there at every level |

---

## PATCH v1.5 — the reply can draw

The transcript renders markdown with `html: false`, and that is not negotiable:
raw HTML is the injection vector the whole renderer exists to avoid. So a figure
never travels as HTML. The source is scanned *before* markdown-it runs, each
figure is cut out and replaced by an invisible slot token, and the card is
mounted into the committed subtree afterwards. Everything else follows from that
one decision.

| Tempting | Here, and why |
|---|---|
| enable raw HTML so a `<svg>` just works | **refused.** `html: false` is the only thing between a model reply and a script host. The slot-token path reaches the same result while keeping every element the model wrote out of the document until it has been sanitised |
| make `<carve>` a `<canvas>` the model draws into with script | **refused, same rule.** Executing model-authored JavaScript in the transcript is raw HTML with extra steps. `<carve>` is a declarative scene — JSON primitives, transforms, token colour names — drawn by three.js. A fragment that genuinely has to *run* is a different feature with a different boundary, not a change to `<carve>`: see PATCH v1.6, where the frame's opaque origin — not a sanitiser — is what keeps it out of the app |
| one `WebGLRenderer` per figure | **refused.** A renderer per card exhausts the browser's ~16 context limit after a few scenes, and every rebuild leaks one. One shared off-screen renderer blits each scene into the figure's own 2D canvas: unbounded figures, one context, and the canvas is already a PNG source |
| let the card rebuild with the transcript | **refused.** The subtree is replaced on every streamed token; a rebuilt card would drop its pixels and the orbit angle the user just dragged. Cards are cached by source hash and *moved* back into the new tree |
| keep `<style>` inside the sanitised SVG — drawings lean on it | **refused.** Inside an inline SVG those rules style the whole document, so a reply could restyle app UI (hide the confirm dialog's buttons, fake one) with selectors no text screen can tell apart from drawing styles. The element is dropped; drawings carry their look in presentation attributes, which is what the prompt asks for anyway. The *root's* `style` attribute is dropped too — the root is the one element that generates a CSS box, so `position: fixed` there would lift the drawing out over the window — and the viewport gets `contain: layout paint` as the belt to that braces |
| save the PNG at 1× | **refused.** A chart pasted into a document has to be sharp: 2× backing store, capped so a huge figure cannot allocate a 100-megapixel canvas, with the computed styles inlined so the file does not depend on this app's CSS variables |
| encode the PNG in Rust | **not possible here, and not needed.** There is no `resvg` dependency (the `image` crate only serves the request-side transcoding in `image_compress`) and the pixels only exist in the webview; the backend validates the payload (PNG magic, 12 MiB cap, whitelisted slug) and writes `<workspace>/figures/<slug>.png` — not `.data/`, because the file belongs to the user |

---

## PATCH v1.6 — a figure can move

v1.5 refused to execute model-authored JavaScript, and that refusal still stands
for one document: **this** document. A drawing that animates needs script, so
the escape is not a weaker parser but a stronger boundary — the fragment runs in
a frame with its own, opaque origin. "Raw HTML with extra steps" was the right
call while the only alternative was the transcript's own scope; a separate
origin is a different thing.

| Tempting | Here, and why |
|---|---|
| run the fragment inline, sanitised like an SVG | **refused.** A document-wide allowlist for arbitrary HTML + CSS is a filter, not a boundary: one missed `style` rule restyles the app, one missed attribute is a handler. The frame's origin is the boundary, and a filter cannot replace it |
| `sandbox="allow-scripts allow-same-origin"` so the parent can inject the document, read pixels, or resize cheaply | **refused, and it is the classic escape.** Those two flags together mean "same origin" — the frame could reach `parent.document`, the app's storage and its cookies, which is exactly what the sandbox exists to prevent. The frame stays opaque; communication is `postMessage` in both directions, and `event.source` is checked |
| give the frame a network-capable CSP so a fragment can load a CDN library | **refused.** `default-src 'none'` is what makes a saved file safe to open and a reply unable to exfiltrate. Charts draw with inline `<canvas>` / `<svg>`, not with a download |
| capture the frame to PNG for the save button and the PDF | **not possible.** A cross-origin frame cannot be drawn into a canvas, and an animation has no single frame worth keeping. The save writes the *document* (`<slug>.html`), tokens baked in, and the PDF keeps the frame |
| rewrite `srcdoc` on a theme switch | **refused.** A rewrite reloads the document and restarts the animation. The tokens are re-sent as one message and written to `:root` in place |
| measure `documentElement` for the height | **refused.** The root element fills the frame viewport, so it would report the height the card just set; the reporter measures `body`'s border box instead |
| mount the frame as soon as its source is complete | **refused.** Chromium reloads a frame on re-insertion and a commit replaces the subtree, so a frame in a still-streaming reply restarts on every token. It becomes *available* on the settle commit (the one nothing follows) and the card says so until then |
| start the animation on its own — the reader asked for a drawing, after all | **refused.** On WebKitGTK the frame shares the web process with the transcript: a 2 s `while` froze the parent's 50 ms timer for 2.041 s, so a `while (true) {}` would take the window down. The poster makes execution the reader's click, which needs no setting and no trust in the model — *revised by PATCH v1.7: script-less fragments auto-run; only script waits for the click* |
| let a watchdog stop a runaway fragment | **refused, it cannot work.** The watchdog runs on the thread the fragment blocks, so it fires only after the loop ends — and it never ends. A timer that fires 2 s late cannot interrupt anything; only *not starting* the script is a real boundary |
| read `default-src 'none'` as "a fragment cannot reach the network" | **half true, so stated as such.** It refuses every request the frame itself makes (fourteen channels measured, zero hits), but navigation is not a request in CSP's sense: `location = 'https://…?d=' + payload` leaves. The card counts frame loads and closes the figure on the second one |
| trust the serialiser to keep a fragment's `</style>` inside its element | **not reachable, and still guarded.** A literal closing tag ends the element during the first parse, and raw-text elements do not decode entities (`&lt;/style&gt;` stays text — checked), so no parsed text node can hold one. `defuseRawText` remains as the belt for the day this module writes text into a `<style>` itself |
| let a saved file drop the CSP because it is "just a local file" | **refused.** The file is the same fragment. It keeps the policy, so double-clicking it cannot phone home either |

PATCH v1.7 revises one of those rows — *start the animation on its own* — after
measuring both engines and splitting the question it answered too coarsely:

## PATCH v1.7 — auto-run what cannot hang the window

The v1.6 gate asked the same question of every dynamic figure, which made CSS
animation — the common case — cost a click it did not need. The measure that
decided it: a sandboxed frame shares the web process with the transcript on
WebKitGTK **and** on Chromium (a 2 s `while` in the frame left a 2 s hole in the
parent's 50 ms timer on both), so the dangerous thing is not "a dynamic figure"
but *script on that thread*. Markup, CSS and SVG animation cannot block it.

| Tempting | Here, and why |
|---|---|
| auto-run every figure, because the reader asked for a drawing | **refused, now for a precise reason.** A fragment that runs script shares the thread with the transcript in both engines; the gate stays for exactly that case |
| auto-run only the fragments that have no script (`htmlFigure.hasInlineScript` — `<script>` elements, `on…` attributes, `javascript:` URLs) | **this is the tier.** No script, no blocking: CSS animation starts on the settle commit, no click. A fragment that cannot be parsed counts as scripted and takes the gate |
| keep asking per figure, forever | **refused.** The poster's second button, `Play automatically this session`, records consent in `sessionStorage` (dies with the app, unreadable by the frame) and lifts every standing gate at that reply's next rebuild |
| keep consent in `localStorage` so it outlives the restart | **refused.** "May this app run model-authored script" is a per-session answer; `sessionStorage` asks it again every launch |
| run a script figure's code in a Web Worker to make autoplay safe | **not a transparent upgrade.** The fragment's script touches the DOM; a DOM proxy over `postMessage` is a library-sized shim the model cannot be relied on to write to. OffscreenCanvas covers only canvas figures. Revisit only as an explicit *flavour*, never as a silent rewrite |
| isolate the frame in its own process (multi-webview) | **unavailable.** Tauri's multi-webview is `unstable` and not supported on Linux, which is the engine in question; and the same thread is shared on Chromium too |
| reset a load counter only when the frame document starts | **wrong — the move also reloads.** A cached card is re-inserted on rebuild and the reload fires a load that is not the fragment navigating away, so a settled CSS figure got closed as "navigated". `beforeMount` zeroes the counter before the move, and only a card still in the `gate` state may auto-lift — a card the guard blocked stays blocked |

---

## PATCH v1.8 — the workspace indicator is the switcher

The titlebar already named the active workspace, and the only way to change it
was Settings → Workspace, behind a Save. Making the label itself the entry
point removes a round trip without adding a second place to *look* for the
workspace: the thing that names it is the thing that changes it.

| Tempting | Here, and why |
|---|---|
| swap the label for a field-shaped `Dropdown` trigger | **refused.** The trigger would become a 34px bordered control sitting next to the window title, and the one line that marks *which* workspace this window is would stop being a label. The indicator keeps its typography and hairline; only a hover / open fill distinguishes a control from a mark |
| let the list keep the "stage it, then Save" rule | **refused.** A shortcut that still needs a second confirmation is the thing it was meant to replace. Settings stays staged (it is a form) and the titlebar applies immediately — two affordances, two contracts, both labelled as such |
| apply the switch by re-sending the whole `AppConfig` from the renderer | **refused.** The popup holds no form, so it has no business writing fields it never showed; `set_workspace_dir` sets that one field on the live config |
| keep a workspace field in Settings once the titlebar owns it | **removed — two pickers for one field, and the staged one could revert a switch.** The panel is a form for everything else; `handleSave` / `handleLanguageChange` / `applyPromptEditor` take `workspace_dir` from a fresh `getConfig()` |
| switch mid-turn and let the streaming reply land wherever it lands | **refused at both layers.** A running turn resolves tool paths and writes rows through the workspace it started in; the rows disable while `turnStartedAt` is set and the command returns an error for a hand-crafted call |
| draw a thin scrollbar in a 10-row menu | **refused.** The bar is reserved for the transcript and the panel lists; a menu caps its own height and hides it |

---

## PATCH v1.9 — the page and the panel are opaque

v1.1 made the side panel a 6% read-through sheet and v1.4 gave the Settings page
94% of the surface, both to let a window backdrop or a scrolling transcript show
underneath. Both are withdrawn: `--c-sheet` and `--c-panel` are opaque at every
glass level, on every platform, and the panel's own frost pair
(`--glass-blur-panel` / `--glass-saturate-panel`) is deleted with the filters
that used it. Glass is a property of the **frame** — titlebar, toolbar, input
area, popups, and the transcript's floor under a desktop — never of a second
page.

| Tempting | Here, and why |
|---|---|
| keep 6% for the panel because the conversation behind it is the effect | **refused.** The panel carries `--c-muted` 13px session titles on a wall of them, and a blurred glyph of the transcript underneath costs the pairing 0.4–2.6 of its contrast: 4.6–6.0:1 with the 94% fill, 1.9–3.1:1 at two thirds. A palette promises 4.5:1; the sheet either keeps that promise or it does not |
| keep `--c-sheet` translucent so the chat behind Settings stays faintly visible | **refused, same rule.** The page replaces the transcript outright; a ghost of the conversation under a wall of settings labels is noise, not orientation. It also made the header band two-tone — the chat toolbar ended inside it, so its fill cut the title background in half |
| give the opaque panel `--c-surface` so it reads a shade above the canvas | **refused.** Cards inside the panel are `--c-surface`; the shell has to stay `--c-bg` or every row would dissolve into its own container. The panel is the second page of the window, so it keeps the canvas the transcript already painted |
| drop the wash with the transparency and let Cream go flat inside the panel | **refused.** The panel and `.panel-header` paint `--c-bg` + `--c-bg-image` at viewport width, the same pair `.chat-area` paints, so the palette's gradient runs continuously out of the titlebar beside it instead of restarting inside a 400px box |
| keep `backdrop-filter` on the opaque surfaces "in case" | **removed.** A blur behind an opaque fill is paint that cannot show, and the panel animates its transform, so it would be paid for on every frame of the entrance. `.sidebar`, `.panel-header`, `.settings-page` and every band that sits directly on one of them — `.monitor-header`, `.mission-monitor-header`, `.markdown-editor-header`, `.backup-export-progress` — carry no filter at any level; so does `.prompt-editor-header` (the prompt editor modal's band sits on its opaque `--c-panel`). `--glass-blur` stays reserved for the frame bands and popups, which do have a live backdrop to sample |
| keep the `data-glass` ladder reaching the panel so `off` still changes something | **refused.** The ladder now scales the frame bands only; a panel that followed it would flicker between two materials on a setting that is about the bars |
| keep the `body:has()` fade of the chat under Settings | **kept, only for the pointer.** The sheet hides the chat on its own; the rule survives because a click beside the page must not reach an app that is not on screen, and the page's own 0.2s fade-in still shows the chat for a frame |

---

## PATCH v2.0 — the start screen (boot veil)

A launch paints one more surface before the app: the start screen. It is not a
page, a splash graphic or an onboarding step — it is the **frame's own glass,
held up until the launch is finished**, so the first thing a launch shows is the
material the window is made of rather than an empty canvas that snaps into a
theme a moment later.

**What it is.** `.start-screen` (`src/components/StartScreen.css`) is one band:
`--glass-backdrop` + `blur(--glass-blur)` + `saturate(--glass-saturate)` — byte
for byte the `.titlebar` / `.toolbar` / `.input-area` recipe, which is why it
needs no tokens of its own and follows the `data-glass` ladder and the vibrancy
frame automatically.
Full window width, `inset: var(--titlebar-h) 0 0 0`: **the titlebar stays above
it** (`z-index: 1995`, between the markdown editor's 1990 and the titlebar's
2000), because a launch that is waiting on a database must still let the user
drag, minimise and close the window.

**What shows through it.** The window's backdrop, and nothing else. The titlebar
is the same material, and its glass is only legible because no app content is
laid out beneath it — so the veil has to be given that same backdrop, or it
shows the home page it is still covering. While it is up,
`body:has(.start-screen:not(.is-leaving)) .app-layout > :not(.start-screen):not(.titlebar)`
hides the shell's layers with `visibility: hidden` **and** `opacity: 0` — never
`display: none`, because every layer must keep its layout so the shell has
measured itself by the time the veil goes. The titlebar is excluded: it is the
window's chrome, not the app's content.

**Nothing else is drawn on it.** The band carries the mark and the status line
and no background of its own: a launch is the one moment where every frame
counts, so the veil spends nothing on decoration — no canvas, no animated
gradient, no second `backdrop-filter` — and the glass itself is the picture.

**It moves, and it says why.** `waiting` takes the helix's revolution from 17s to
7.5s — the same condition that switches the lattice from `breathe` to
`thinking` — so a launch that is rewriting `chat.db` looks busy in both halves of
the drawing. Colour never changes with the state.
`prefers-reduced-motion` rests the masses and lets the painter draw one settled
frame, so the band is still a drawing.

**How long it stays.** It is not a timer: the veil leaves when **both** halves
of a launch are done — the shell has applied its config (theme, palette, glass
level, so the app is shown in its real colours) **and** the launch-time
database pass has settled (`startup-maintenance`). `START_VEIL_MIN_MS` (260ms)
only keeps a fast launch from flashing it for a single frame, and
`START_VEIL_MAX_MS` (12s) is a ceiling: a database that needs longer must not
hold the window, and the pass keeps running on its own thread and connection.
Both live in `App.tsx` next to the gate that uses them.

**The handoff.** Leaving is a cross-fade on one clock: the band fades out over
`--t-dur` while the shell comes up under it over the same `--t-dur`, so the app
never snaps to full strength behind a band that is still there and never pops in
when the band goes. The home page is already behind that band, so the empty
state settles into a reveal instead of switching on a frame after the veil
unmounts.
`prefers-reduced-motion` turns both transitions off: one frame, no cross-fade.

**The first frame is not React.** `index.html` carries
`<div class="boot-veil" aria-hidden="true"></div>` and shares `.start-screen`'s
rule, so in a production build the frosted band is painted by the stylesheet
before the bundle executes; `StartScreen` removes that element in a
`useLayoutEffect`, before the browser paints its own commit, which leaves
exactly one layer and no flash of an unstyled shell. (In `vite dev` the
stylesheet arrives with the module, so that frame is unstyled and invisible —
dev only.)

**What it does not do.** It carries no product name (the titlebar beside it
already does), no progress bar (the lattice is the status), no skip button and
no spinner. Two lines exist: the lattice and, under it, one `--c-muted` 13px
sentence in the app's own voice — `start.booting` ("Starting…") or
`start.maintenance` ("Tidying the database…") — carrying `role="status"` so a
screen reader hears the launch without seeing the lattice.

---

## PATCH v2.1 — a card kind carries a rule, not a wash

Supersedes the tinted fills the `--c-card-*` tokens used to carry: **no card kind fills its
surface with a colour any more.** The transcript's four block kinds — reasoning,
tool call, plan/todo, background work — share one neutral surface
(`--c-surface`) and are told apart by a **2.5px leading rule** in their own hue
(`--c-card-*-rule`) plus the tint of the icon that heads the row. This is
non-negotiable #2's *"neither may fill a surface"* applied to the one place that
still broke it: a lavender reasoning card (`#F3F1FB`) and a cool-blue tool card
(`#EEF3FA`) were the last two tinted blocks in the system.

```css
--c-card-think:   var(--c-surface);   /* was #F3F1FB, a violet wash */
--c-card-tool:    var(--c-surface);   /* was #EEF3FA, a blue wash   */
--c-card-plan:    var(--c-surface);   /* was --c-accent-soft        */
--c-card-bg-task: var(--c-surface);   /* was --c-success-soft       */
```

Both modes changed. `cream` and `macaron` keep their own card fills: there they
are the palette's identity, not the default look.

**Writing the 2.5px rule.** Write `2.5px`. It paints as 2px at 100% scaling —
Chrome floors a fractional `border-width` to whole device pixels — so do not
"correct" the number to 2: on a 150% or 200% display the rule is the full 2.5px,
and the compensating left padding on the card rows is sized for the written
value, not the painted one.

**The canvas.** The `default` light canvas is `#FAFBFC` (snow) with `#FFFFFF`
surfaces on it and `#E8ECF1` hairlines: separation comes from a hairline plus a
one-step lightness change, never from a tinted block. Palette hues are untouched
(`cream` keeps `#F9F1DB`, `macaron` / Muji Bone keeps `#F8F6F1`), and the radii
are unchanged at 4px.

## PATCH v2.2 — the thinking card is a two-row peek, not a scrolling window

Supersedes the three-row animated preview: the collapsed reasoning card shows
**two single-line rows with fixed jobs**, so the card keeps one height while
tokens arrive and reads as a static block when you scroll back through it.

| Row | Job | Type | Ink |
| --- | --- | --- | --- |
| 1 | the focus sentence — the newest concluded unit | 12.5px / 500 / 17px | `--ts-peek-lead` (`#334155` light, `var(--c-text)` dark) |
| 2 | the line that follows it — the arriving fragment, or the evidence for row 1 | 12px / 400 / 17px | `--ts-peek-detail` (`#64748B` light, `var(--c-muted)` dark) |

Row 1 ends in an ellipsis when it overflows; row 2 fades through a `mask-image`
(72% → transparent) so the cut has no hard edge. Both rows are `nowrap`: a
preview that rewraps is a preview that moves. Fenced code is stripped before the
rows are derived — a code block is not a glance.

**Header row** (always one line, 22px): kind lattice / title (13px) / live state
word / duration / chevron. The state word (`· 推理中`, `· Reasoning`) exists only
while the turn streams; a finished card says nothing and leaves the frozen
duration to speak.

**One title bar, four card kinds.** The thinking, tool-call, plan/todo and
background-work cards share a single header spec: a 22px title row, 6px above and
below it, the card's own 1px `--c-border` hairline, a 13px title, and the
expander as the row's last cell — 10px, `--ts-silver`,
`transform 0.18s var(--t-ease)`, rotating 180° when open. That makes the visible
bar 35px in all four, so they line up when stacked in one transcript.

**The counter chip.** Where a card's title row carries a figure — the plan
card's `completed/total`, the tool card's `N steps` — it is one box, the shared
`.card-count` in `src/App.css`: 11px `--c-muted` on a 16px line, tabular
figures, a 1px `--c-border` hairline, 4px radius, 18px tall. The height is
stated, never inherited: the plan card's title row carries a 22px
`line-height`, and a chip that inherited it stood 28px tall — taller than the
22px row it sits in — beside the tool card's 19px. 18px leaves 2px of air above
and below inside the row.

**The plan card draws its progress.** Ahead of that figure, the plan card shows
the completed share as a 2px `--c-border` track (2px radius, 40px wide) filled
in the card's own `--c-card-plan-rule` — the composer's conversion bar at the
same 2px and radius, because progress is one bar in this app. The track is a
`role="progressbar"` carrying the figure as one accessible name, which is why
the chip beside it is `aria-hidden`: `1/2` read alone is punctuation. Only the
fill's width changes, on `var(--t-dur)` + `var(--t-ease)`;
`prefers-reduced-motion` drops the transition.

**The title bar closes with a hairline when there is a body.** Open, the thinking
card draws the same `1px --c-border` rule under its title bar that the tool card
draws when it opens (`[open] .message-reasoning-summary`), 6px below the row and
running the card's full inner width — edge to edge inside the 1px border, which
is what the tool card's rule does by construction: there the padding sits on the
summary, here it sits on the card, so the rule bleeds back out through a negative
margin and re-adds the same padding to keep the text where it was.

**Collapsed, no card draws that rule.** The peek stacks its two rows straight
under the title bar in the card's own padding, 6px below it, and keeps the
hairline for the open body alone — the tool card has always done this with its
preview rows, and the thinking card's peek used to be the exception: it carried
its own `border-top`, bled to the card edges through a negative margin so the
rule sat on the same axis as the open-state separator and never moved when the
card toggled. The seam is the *body*, not the preview: a preview row is a
continuation of the title bar's information, and a hairline under it made the
card read as two stacked blocks with nothing to open. So toggling now moves the
rule: it appears with the body.

Two of them used to differ. The tool-call group pinned its expander absolutely to
the card's right edge, centred on the whole summary — 18px below the title row —
and reserved a 20px right gutter for it. The plan and background cards had no
`1px` outline at all (only the leading rule), set their titles at 14px, and
swapped the icon instead of turning it. Expansion is now one control with one
motion: the chevron never changes glyph (`faChevronUp` and `faChevronRight` are
gone from the header path), it rotates.

**Motion.** While reasoning, the kind mark breathes — opacity `1 → 0.45 → 1`,
2.3s, `ease-in-out`. It stops the instant the turn ends (the lattice is paused
and the `.live` class leaves the card), so a transcript at rest holds no motion.
`prefers-reduced-motion` drops the breathing entirely.

**The duration is measured, not borrowed.** While a turn streams, the card's own
clock is accumulated per reasoning burst: each round's burst opens at its first
reasoning delta and closes at that round's first answer token or first tool
call — the same window the backend closes as a round's thinking phase, so a
tool round and the answer that follows never inflate it, and a later round's
reasoning opens a new burst instead of leaving the clock frozen. At turn end
the persisted number takes over: the backend stamps a per-request `reasoning_ms` on every `chat-usage`
(`llm_client::StreamMeter`), the webview sums it over the turn into `usage_meta`,
and `save_history` stores that blob on the row — so a reloaded conversation
prints exactly what the live card printed. A turn that never reasoned, and a row
written before this existed, carry no field; the card then shows no clock rather
than borrowing the turn duration.

## PATCH v2.3 — a second window says so

`single_instance` off means every launch after the first is a **shadow** window:
it edits a temporary copy of the config that is deleted when it closes, so a
setting saved there is gone at the next launch. That lived in `workflow.md` and
nowhere the person saving could see it, which is how "settings often fail to
save, and reopening reverts them" arrives with nothing on screen to explain it.
The chrome now says so in the two places a save is actually made.

| Surface | Mark | Why there |
| --- | --- | --- |
| Titlebar, app title | `Rabbit Chat Studio` + a window mark (10px, `--c-muted`, 5px off the word: `faHouse` primary, `faClone` shadow) | The window's *identity*: it is a different window, not a different setting. A `[shadow]` suffix rode the title's own span and never moved the 12px × 1.4 line box that lands the left cluster on the bar's centre (measured ink-centre offset 0.01px) — but as text it read as part of the app's name; the mark is a glyph in its own box before the title now (PATCH v2.4) |
| Settings header | a 6px `--t-warning` dot, then the words in `--t-body` at 12px, 3px under the subtitle | Above every field, before the first edit. The header grows 20px and the Close / Save Changes pair stays centred inside it |

**The tone rides the dot, not the words.** `--c-warning` as 12px text is 3.9:1 on
the white sheet (`#B07500`) — the same measurement that already keeps the
log-maintenance status' message in `--t-body` while its dot carries the state.
`--t-body` is 11.1:1 light / 10.5:1 dark, and a 6px dot only has to be *seen*.
`--t-warning` is the sheet's own alias of `--c-warning`, like every other `--t-*`
in that file.

**Refused: hiding `Save Changes` in a shadow window.** The window is fully
usable — its settings do take effect for the session, its workspace is real and
its history is shared. A dead button would refuse work that works; it states the
lifetime instead.

**Refused: letting a shadow write the shared config.** That is the role split
itself (`workflow.md`, *A shadow window's settings are temporary*): a shadow's
`workspace_dir` points at its own fork, so a shared write would move the other
window's workspace. If settings have to survive, the answer is the
`single_instance` switch, not a merge.

## PATCH v2.4 — every window opens with a mark, never a word

`Rabbit Chat Studio[shadow]` said the right thing in the wrong register: a
bracketed word welded to the wordmark reads as part of the app's name — the
window looked like it was *called* that. The mark is a glyph now, and it is
there in both roles: the leading slot of a titlebar is where a window says which
one it is.

| Part | Rule | Why |
| --- | --- | --- |
| Mark | A 10px box in `--c-muted` leading the wordmark at a 5px gap, `role="img"` with `title` / `aria-label`: primary window `faHouse` / `app.workspacePrimaryNote`, shadow window `faClone` / `app.workspaceShadowNote` (all three locales) | Which window you are typing into. The house is the one whose settings and history are the real ones; the copy glyph is a second process on `shadow/config-<ts>-<id>/config.json`. The glyph states the identity, the tooltip states the consequence, and neither prints words into the chrome |
| Placement | Its own box in the left cluster, centred by the row like the workspace folder glyph — not a run inside the title span. Measured at 3×: mark 12→24.5px (12.5 × 10px box), wordmark 29.5px, workspace label 168.8px; title box 16.8px / ink centre 15.99px; bar centre 16px — the same numbers in both roles, because both carry a mark | The title's 12px × 1.4 line box is what lands the cluster on the bar's centre, and a sibling box cannot move it; the mark's muted ink keeps the title the only `--c-text` run. A mark in one role only would move the wordmark 17.5px between windows (measured, in the first cut where only a shadow had one) — the app's name is not a thing that should jump because of which window you opened |
| Size | 10px, not the folder glyph's 11px | Both glyphs' ink fills its em box: at 11px `faClone` measured 11–22px — a head taller than the wordmark's 8.7px caps and 2px under the baseline. At 10px both measure 11–21px: top on the cap line, 1px under the baseline, the overhang the accepted folder glyph already has (`faFolder`'s ink is 9px, measured 11.67–20.67px). 10px is also the size at which the copy glyph's seam still reads at 1× |
| Ink line | No nudge: the box is centred by the row | Measured ink bands at 3× — mark 11–21px (centre 16.0), folder 11.67–20.67px (16.17), title 10.67–20px, bar centre 16px. A sub-pixel `top` nudge was measured at 1× and 3× and moved nothing, so it was dropped |

**Refused: `faWindowRestore`** (two overlapping windows — the most literal
"another window"). It is the restore button's own glyph at 12px in the same
32px strip, so a maximized window would show one shape twice with two meanings.

**Refused: the Settings note's 6px `--c-warning` dot.** The dot works there
because the sentence sits beside it; alone in the chrome it is an amber speck in
a bar whose only colour is the workspace's `--c-danger` underline. PATCH v2.3
drew that line already: the title carries *identity*, Settings carries the
lifetime — and the amber that reads as "careful" at 6px in a sheet reads as
"unread" at 6px in the chrome.

**Refused: `faCrown`, or a bare square, for the primary window.** At 10px the
crown's spikes merge into a trapezoid, and one square means nothing standing
alone in the chrome — the house is the only candidate that reads "main" as a
silhouette.

**Refused: keeping the words.** `shadow` is the internal role name
(`instance.rs`); what the person needs is *which window they are typing into*.
The mark states it in one glyph, and the tooltip spells out the consequence.

## PATCH v2.5 — a generated form still looks authored

A plugin's settings page is built from `config.schema.yaml`, so it is the one
surface where the app draws a form from *data*. It had drifted furthest from this
document: a native `<select>`, a raw checkbox, a `path` field whose picker was
never implemented, and every complaint arriving as an English sentence after a
round trip. The page now uses the primitives above and says what Settings says.

| Field kind | Control | Why that one |
| --- | --- | --- |
| `boolean` | `.toggle-switch`, label left / switch right | A settings form is a column of rows; a 16px checkbox beside a 34px field reads as a list item |
| `enum`, up to 3 options | `.pm-seg` chips (`role="radiogroup"`) | The chosen value stays visible — with two options a popup hides the only thing worth seeing |
| `enum`, 4+ | `Dropdown`, compact | The house rule: no native `<select>`, and the popup keeps its own anatomy |
| `number` + `presentation: slider` | 34px track + 88px number box + unit | Coarse and exact in one row; the box carries what the track cannot |
| `path` | field + 28px browse button, plus reveal when absolute | The picker is a button beside the field, never a second mode |
| `secret` | password field + eye + × + one stated consequence | Clearing is an act with a sentence, not an empty box that could mean "already gone" |
| `list` | `.pm-tags` frame holding the tags *and* the input | One frame, so the tag field keeps the field anatomy instead of a bordered input inside a bordered box |
| `keyvalue` | rows of two fields + ×, then a `.text-btn` "Add row" | The row is the unit; a JSON box would be a worse editor for the same data |
| `color` | 34×34 swatch + hex field | The swatch is the sample, the field is the value; either one edits |
| `json`, `code` | monospace textarea; `Format` is a `.text-btn` | A format action that is not there when it cannot apply is better than one that looks available |
| `url` | field + "open" button, disabled until it is a link | The app already knows what a valid scheme looks like |

Every affordance beside a field is 28px square (`.pm-icon-btn`), every field is
34px, the gap is 6px, and a two-column section stops at 720px — wide enough for
two fields, narrow enough to still read as a form.

**A problem is a line under the field, not a toast.** Each control is checked
against the rules the backend applies (`src/pluginForm.ts`, held to
`plugins/config.rs` by `pluginForm.test.ts`), so an out-of-range number is
`--c-danger` text under the box plus a `--c-danger` hairline on it, in the
locale's own words. The save bar carries the count (`{count} unsaved changes`),
and that count is the only thing that enables Save: a button that is always lit
says nothing about whether there is work to lose.

**The save bar is opaque, and that is the point.** It paints `var(--c-bg)`, not
`var(--glass-canvas, …)`: the glass token is `transparent` at rest, so a sticky
bar painted with it let the form scroll *through* the button row. A sticky row is
the one place the canvas has to stop being a window.

**…and it is a band, not a card.** A sticky row inset by the pane's padding leaves
a gutter beside and below itself for the form to scroll through, which is what
makes it read as a floating card. The bar bleeds back out (`margin: 16px -22px 0`)
and the pane gives up its own bottom inset, so the row lands on the strip beneath
it with no gap; only the 22px the form itself uses stays, because that is
alignment, not padding. Vertically it keeps 8px and no more: a 34px button that
touches the hairline above it reads as clipped, but the two old 10px bands were
what made a 35px row into a 55px one. The message-traffic strip below carries
none at all, because its 32px summary line *is* the top of the strip — the two
never stack into one dead band.

**The bus strip folds.** It is 116px of audit ring in a window whose form is
already taller than the viewport, so its title is a 32px summary button
(`aria-expanded`, chevron, the row count beside the word) and the choice is kept
in `localStorage["ai-chat.plugin-bus-open"]`. Inside the strip the *rows* scroll,
not the strip itself, so a folded strip is exactly one line and an open one never
grows past its old height.

**Refused: a reset affordance on `secret`.** Every other field with a `default`
gets one, and a secret's declared default is a credential in a repository file —
the backend never sends it to the window, so there is nothing to reset to.

**Refused: one `<details>` per field for the advanced ones.** Advanced fields
fold *inside* their section, beside the field they belong to; a second fold at
the same level gives a four-field page two folds and no visible field.

**Refused: chips for every enum.** Past about three options a row of chips turns
into a wall of equal-weight words. Four is where the dropdown starts.

## PATCH v2.6 — the right dock (call inspector)

The panel on the right is the left dock's mirror image, and it is the one place
where the *message area* is the frame: it shows what one tool call was asked to
do and what came back.

| Spec says | Here, and why |
|---|---|
| a panel to the right of the transcript | **a floating card inside it, not a second window edge**: the same opaque sheet as `.sidebar`, but `position: absolute` with a 12px margin off the toolbar above, the window's right edge and the input area below (`--dock-inset`), so it reads as a panel laid over the transcript. Rounded all round (`--r-sm`), one `1px --c-border` hairline all round (no `::after` clip-path), `--shadow-dock` (`0 6px 24px var(--c-panel-shade)`) all round — the same hand as `--shadow-side`. The palette wash is pinned at viewport width from the window's right edge (`background-position: calc(100% + 12px) top`), so Cream's gradient stays continuous across the margin |
| the height of the window | **refused.** It lives inside `.transcript-region` — a `position: relative` wrapper around `.messages` alone — and is `position: absolute; top/right/bottom: 0`. Its height is the message area by construction: the toolbar above and the composer below are never covered, and no banner height has to be measured |
| a second entrance animation | **refused.** The same `SIDEBAR_SPRING` and the same 20px glide, mirrored (`RIGHT_PANEL_HIDDEN` = `x: 20`); `prefers-reduced-motion` still swaps in 0ms |
| click the row to inspect it | the expanded tool row becomes a target (`cursor: pointer`, `--c-hover`, focus ring `1px --c-accent-text`); its own controls — the output expander, the cancel button — stop the click. The inspected row carries `--c-accent-soft`, the fill a selected sidebar row uses, and **no** accent bar: the row is not a selection, it is what the panel beside the transcript is describing |
| the content | the call's kind glyph, kind name and duration; its `tool · arguments` label; then, in order: a **content** section for a `file_actions` read / write / patch / diff (the file text kept in `outcome.content` — 读取内容 / 写入内容 / Patch 内容 / 差异内容, shown as the text it is, ≤8000 chars, with a note under it when clipped), the **Input** arguments JSON (`formatPayload` indents it and turns `\n` escapes into line breaks; a `write`'s `content` / a `patch`'s `patch` is dropped from it because it is the content section), and **Output** (the failure line in `--c-danger` above the head of the result; hidden for a read / diff when the content already *is* the result). `input` / `output` / `content` are recorded on every call — the interaction-recording switch does not gate them |

## PATCH v2.7 — the branch mark, and a workspace can be created

Two additions to the titlebar, both hung off the workspace indicator: the git
branch this workspace's repository has checked out (right of the folder name),
and a `新建工作区…` row in the switcher. The mark is a control, not a label —
the list of local branches hangs under it — and it does not exist at all
outside a repository.

| Tempting | Here, and why |
|---|---|
| run `git rev-parse` for the mark | **refused.** The mark is refreshed at every focus and turn boundary; spawning `git` for it costs a process (and a console window on Windows) and stops working where Git is not installed. `src-tauri/src/git.rs` reads `<gitdir>/HEAD` directly — a branch ref or a detached hash — and follows a `gitdir:` file for worktrees. Only listing and switching run `git` |
| show a "not a git repository" chip, or reserve the gap | **refused.** The folder name already says where you are; a mark that says *nothing here* would sit in the chrome permanently for every non-repo workspace, the default one included. Nothing is drawn, and no width is reserved |
| draw the branch as plain text beside the folder name | **refused.** The branch is what changes under the conversation (the agent runs `git checkout` inside turns), so the mark is the second picker in the left cluster. It keeps the indicator's 22px box and colour-only hover, at the badge's 11px so it reads one step below the window's identity |
| a bare branch glyph and no tooltip | the tooltip names what the glyph means and, for a detached HEAD, says so (`app.workspaceBranchDetached`): a 7-character hash beside a branch glyph without that sentence reads like a truncated branch name |
| dim the current branch row like a disabled workspace row | **not here.** A row that is inert because it *is* the answer (`HEAD` is there) would look unavailable. The current branch row is `disabled` without the 55% dim, carries the list's accent ink and the 当前 note; only rows that cannot be chosen (a turn streaming, a switch running) dim |
| let the mark filter a typed name like the composer's `#` popup | **refused for now.** A branch list is short and the popup inherits the workspace menu, not the composer — a filter field in a 32px-row menu is a new primitive. The rows fit the 2/3-of-window ceiling and scroll instead |
| refuse a branch switch only in the UI | **at both layers**, like `set_workspace_dir`: the rows disable while `turnStartedAt` is set and the command returns a "reply still streaming" error for a hand-crafted invoke. A turn reads the files a checkout would rewrite under it |
| run `git checkout` for the switch | **`git switch -- <branch>`** — it only ever checks out a branch, never a path, so a branch name cannot be mistaken for one and `--` keeps a ref beginning with a dash an option error. Git's own refusal is shown verbatim (a dirty tree lists what would be overwritten) |
| treat "new workspace" as a second picker flow | **one dialog.** `新建工作区…` opens the native save dialog for the folder name and where to put it; `set_workspace_dir` already creates a missing folder through `prepare_workspace`, so a new folder and an existing one take the same switch path. Below the history and the separator it sits above `选择其他文件夹…`, disabled while a turn streams |
| remember the created folder in some new state | **no new state.** A created workspace enters `workspace_history` through the same `apply_config` recording as every other switch, and the popup re-reads it on open |

The mark refreshes on a workspace change, at both turn boundaries, on window
focus and when its menu opens; a sequence counter (`headReadSeq`) keeps a slow
earlier read from overwriting a later one. Reads and `git` runs go through
`tauri::async_runtime::spawn_blocking` — an async command runs off the main
thread (`docs/agents/architecture.md`), and `git switch` on a large working
tree can take seconds.

## PATCH v2.8 — the sleep-lock mark moves to the right end, icon only

The sleep-lock badge left the title cluster and lost its words: it was a
`⚡ 已阻止休眠 · 本轮 00:12` pill behind the workspace name, and the bar's left
side is about *which window and which workspace* — not about a timer or a turn
that may still be running. The mark now closes the drag region
(`margin-left: auto`) against the `⋯` menu, and it is a 22px square carrying
the bolt alone.

| Tempting | Here, and why |
|---|---|
| move the pill with its words to the right | **refused.** At the right end the text becomes a second label beside the app menu, and its changing length (a per-second countdown while a turn streams) would shunt the `⋯` button left every second. The bolt is the mark; the words live in `title` and `aria-label` |
| drop the text but keep the old pill paddings | **refused.** A `1px 6px` shield around one 10px glyph is a squashed pill, not a badge. The box becomes 22×22 with the glyph centred — the same 22px control height the workspace and branch marks use on the left |
| put the bolt bare in `--c-success`, like the window mark | **not here.** A lone green glyph beside the app menu reads as a button; the hairline `--c-border` + `--c-surface` frame keeps it a *state badge*, and with no hover fill, no ring and no `aria-haspopup` it cannot be mistaken for a control |
| leave the badge after the branch mark (left cluster) | **refused.** Identity is the left cluster's job; a status mark there would compete with the folder name and jump whenever a workspace or branch name resizes. `margin-left: auto` on the drag region's last child pins it to the bar's right end without touching the cluster's gap or the `⋯` button's place |
| lose the countdown with the text | the state is still spoken: `aria-label` carries `已阻止休眠` / `已阻止休眠 · 本轮 00:12` (updates with `now` once per second), and `title` joins it with `app.timers.sleepLockHint`, so hover says both what the bolt means and how long the turn has run |
| let the badge shrink or truncate in a narrow window | **no.** `flex: 0 0 auto` keeps the square whole; the elastic runs remain the workspace name and the branch name in the left cluster |

Verified with a probe page at 1280 and 528 wide: the chip is the last child of
`.titlebar-drag`, 22×22 with its centre on the bar's 16px line, the bar gap
(6px) from the `⋯` button, no text node inside it, and the left cluster's
measured centres are unchanged.

## PATCH v2.9 — the assistant turn is a flow, and no step draws a box

The assistant reply used to be a stack: a boxed thinking card, a boxed tool
group carrying *every* call of the turn, a boxed background panel, a boxed
plan, then one body with the whole prose — pre-tool and post-tool text
concatenated. The user asked for the interaction area to become one reading
flow — 思维内容 → todos → 工具调用 → 正文 → 后台服务 → 工具调用 → 正文 … — with the
tool-group box gone and **工具默认折叠**. So the turn is one column
(`.message-flow`) whose items are the steps in the order they happened, and
none of them draws a fill, an outline or a radius: the kind lattice and the
title in the kind's hue head each step, whitespace and at most one hairline
separate steps, and every step starts on the reply's text axis (the 2.5px
leading rule and the 8px padding compensation are gone with the box).

**How the order is known.** While a turn streams, each new tool row is stamped
with `text_at` — the body-text characters accumulated when the round's calls
opened (`App.tsx` → `updateActiveAssistantToolCalls`, `backgroundTurns.ts` →
`setToolCalls`). `groupToolRounds` / `buildTurnFlow` (`src/utils/turnFlow.ts`)
group calls by that anchor and cut the prose there: [round's prose, its calls,
next round's prose, …]. A reloaded turn rebuilds the same interleave from the
stored `content`, `reasoning_content` and `tool_calls` JSON — the anchors ride
along inside that JSON, the backend never strips them. A row persisted before
v2.9 has no anchor: its calls draw as one round at the head of the reply, the
way they were ordered before. The thinking block stays one block at the top
(all rounds' traces, as before); the plan follows it and sits only on the
newest assistant row; the background panel closes the flow at the live edge so
it never jumps up into prose the reader has passed.

| Tempting | Here, and why |
|---|---|
| keep the tool group a card and only drop its border | **not enough.** A wash, a 2.5px rule and a header row still say "a box holding all the calls". A round is a disclosure (summary + preview rows) on the canvas, its calls drawn only while open; default **closed**, per the user's rule |
| show every call expanded, no disclosure at all | **refused** the same way: 工具默认折叠. One click opens the round; the summary line still carries count, state, kind strip and the newest row's preview |
| unbox only the tools, keep thinking / plan / background as cards | **refused.** A flow with three boxed cards between its text steps reads as a stack again. All four kinds lose their fill and outline together |
| order every round `[calls, prose]` whatever the model wrote | **no.** A round that wrote "我先看一下文件" before calling a tool said it *before* the call; the prose is cut where the anchor was stamped, so round prose precedes its calls and the next round's prose follows them |
| let the pen follow "whichever text segment last received tokens" | **refused.** That handed the live flag — the entry fade and the pen — to the settled prose *above* the tool rows whenever the new round's tail was still empty. Only the flow's last item, and only a prose item, is live |
| place a digest's calls only after the disclosure is opened | **changed.** The flow draws each round's summary unconditionally and a digest stub has neither description nor anchor, so a transcript page fetches the full call list on mount (`loadRowToolCalls`) instead of on expand |

**The writing pen always ends the body, below the newest tool rows.**
`ReplyBody` keeps the pen inline at the end of the live prose
(`writingTailHost`, the text's tail). When the flow's last item is a tool
round — or the tail prose is still empty — `FlowWritingTail` holds the same pen
(`createWritingIndicator`) on its own line at the flow's live edge
(`.message-flow-tail`, one prose line tall). So the pen never vanishes between
rounds, never appears on settled prose, and is always the last thing the
assistant turn shows while it streams.

**Still one message-content write per body.** Each prose stretch is its own
`.message-content` (`ReplyBody`), so PDF export and "save all figures" walk
every body of `flowRef` (concatenated HTML / canvases and diagrams inlined per
body); the system-notes card, injections and the action/usage footer still
close the turn. `ChatMessage.css`, `TodoList.css`, `BackgroundTaskGroup.css`
and `ToolCallGroup.css` drop their card backgrounds, borders, radii and padding
compensation; `ToolCallGroup`'s row hover keeps the shared 4px radius.

## PATCH v2.10 — thinking and tool blocks wear the theme accent

User: 「思考过程卡片和工具卡片 使用主题强调色，简约专业」. Both block headers used a
hue of their own (violet for thinking, slate for tools, tuned per theme ×
palette). They now point at the theme accent: `--c-card-think-rule` and
`--c-card-tool-rule` are `var(--c-accent-text)` in all six blocks of
`src/App.css` — which is what `.message-reasoning summary` /
`.message-reasoning-mark` and `.tool-call-group-label` / `.tool-call-group-mark`
already consume, so not one component selector changes. `--c-card-plan-rule`
was `var(--c-accent-text)` all along: thinking, tool and plan now read as one
accent family, and only background work keeps a hue of its own (`--c-success`).
The tool-kind glyphs (`.tool-kind--*`) stay in their functional hues — they
are icon ink, not block chrome.

| Tempting | Here, and why |
|---|---|
| paint the title with `--c-accent` itself | **refused.** An accent-coloured label is `--c-accent-text`'s job (see Don't below); the fill token is for fills and washes |
| hard-code the accent in the two component stylesheets | **refused.** Re-aliasing the two tokens in `App.css` keeps one place that knows the accent for every theme × palette, and `kind-ink-check.py` — which reads `--c-card-tool-rule` as a semantic ink — now measures kind glyphs against the accent as well |
| recolour the kind glyph strip to the accent too | **refused.** Kind glyphs are functional colour: the accent names the block, the glyph names the tool |

## PATCH v2.11 — the tool round's detail line keeps its contrast on dark

User (dark screenshot): 「深色工具详情对比稍弱」. The collapsed tool round's detail
line (`.tool-call-preview-sub`, e.g. `4 行 · 4.4s` under the newest row) was
`--c-placeholder` at 0.55 opacity — the light theme's quiet tint. On the night
canvas that measures ~2.0:1 (cream-night 2.15, macaron-night 2.06), under the
4.5:1 floor the palette promises for metadata (`--c-muted`). Dark now paints it
`--c-muted` at 0.85: 5.6:1 on default dark, 5.4 / 5.2 on cream / macaron — a
step quieter than the 7.3:1 main preview line above it. Light is untouched.

| Tempting | Here, and why |
|---|---|
| use `--c-muted` at full opacity in both themes | **refused.** On the light canvas it would read as loud as the main preview line; the quiet line is intended there and only the dark contrast was reported |
| raise the opacity on `--c-placeholder` instead | **refused.** `--c-placeholder` is placeholder ink, not the metadata token; at 0.85 on dark it measures 3.17:1 — still under the 4.5:1 floor |
| add a new `--c-detail` token | **refused.** `--c-muted` already is the metadata token with a documented 4.5:1 floor; the one rule lives in `ToolCallGroup.css` under `[data-theme="dark"]` |

## PATCH v2.12 — the four cards get their fills back

Supersedes PATCH v2.9's *"no step draws a box"* and PATCH v2.1's *"no card kind
fills its surface"* for the assistant flow. User: 「todos / 思维内容 / toolgroup
样式多一些底色可以让 card 区分开」. The flow keeps its order and its one column —
what comes back is the card: the four interaction block kinds (thinking, plan /
todos, tool round, background work) draw **their own fill** again, inside the
standard 1px `--c-border` hairline and the 4px `--r-sm` radius. Prose stays bare
on the transcript canvas, so the answer still reads as text and the working
material as cards.

| Token | default light | default dark | cream / macaron |
|---|---|---|---|
| `--c-card-think` | `#F3F1FB` (violet-white) | `rgba(147, 138, 246, 0.10)` | own wash (`#F6EFF3` / `#F1EDE4` light; `rgba(222,196,214,.10)` / `rgba(248,246,241,.05)` dark) |
| `--c-card-tool` | `#EEF3FA` (blue-white) | `rgba(120, 160, 230, 0.10)` | own wash (`#F1EEDF` / `#F7F4EC` light; `rgba(222,210,170,.10)` / `rgba(248,246,241,.04)` dark) |
| `--c-card-plan` | `var(--c-accent-soft)` | `var(--c-accent-soft)` | `var(--c-accent-soft)` |
| `--c-card-bg-task` | `var(--c-success-soft)` | `var(--c-success-soft)` | `var(--c-success-soft)` |

The two default washes are the pre-v2.1 values, restored; the three accent cards
therefore take **three different washes of one hue family** (violet-white / cool
blue-white / the accent's soft) and background work keeps the success wash it
always had. `cream` and `macaron` already differ per kind and keep their own
blocks. The kind's ink is unchanged: the lattice and the title still wear
`--c-card-*-rule` (PATCH v2.10) — the fill only separates the surfaces.

**Anatomy.** The container draws the fill, the hairline, the radius and
`overflow: hidden`; the **rows carry the 10px inset** (`padding: 6px 10px` on
each summary, `4px 10px` on the plan list, `6px 10px 4px` on the tool list,
`6px 10px 8px` on the background body), which is what makes a hover band and an
open hairline span the whole card instead of floating inside a padding box. The
thinking card is the exception the old code already had: its container carries
the inset (so the collapsed peek and the open body share one axis) and the open
summary gives it back with `margin: 0 -10px; padding: 0 10px 6px` to bleed the
hairline to both edges. The old `.message-turn-context` followed the new axis
at **11px** (1px hairline + 10px padding) until it was removed from the
transcript; the composer's status bar is the only glyph line left.

| Tempting | Here, and why |
|---|---|
| keep them bare and only strengthen the title | **refused — that was the ask.** The point is a surface a reader can tell from the prose while scrolling, not a louder label |
| default light gets `--c-surface` white cards on the snow canvas | **refused (the plan's option B).** A white card on `#FAFBFC` is one hairline and no colour: the four kinds would not tell each other apart. Measured fill-vs-canvas separation is 1.08–1.16:1 on light and 1.14–1.29:1 on dark, and the four fills are distinct from each other on both themes |
| restore the 2.5px leading kind rule with the fill | **refused.** The kind mark is the lattice + title (v2.10); a rule beside it would say the same thing twice and eat 2.5px of the 10px inset |
| a semantic or tool-kind hue fills a card | **refused.** Only background work carries a state hue, through `--c-success-soft`, as before; the accent cards stay washes, never the state hues (non-negotiable #2) |
| leave the plan card's progress track on `--c-border` | **refused.** On the tinted plan fill that track measured **1.001:1** — it vanished and the bar lost its length. It now rides the card's own ink: `color-mix(in srgb, var(--c-card-plan-rule) 20%, transparent)`, 1.40:1 on light / 1.38:1 on dark |

**Measured.** Every ink the cards use clears the 4.5:1 floor on its own fill:
light `--c-muted` 5.18–5.56, `--c-accent-text` 8.06–8.57, `--c-success` 5.18–5.54;
dark `--c-muted` 5.67–6.41, `--c-accent-text` 5.03–5.69, `--c-success` 5.50–6.15.
`python scripts/kind-ink-check.py` re-reads `--c-card-tool` itself and still
passes: light default tool card `#EEF3FA` (lowest kind ink 4.32, was 4.82 on
the white surface), dark default `#162034` (lowest 6.77), every ΔE unchanged.

## PATCH v2.7 — the dock resizes, the diff reads

The dock's width is no longer a constant: it is a fraction of the message area,
dragged from its own left edge, and a unified diff it shows is read line by
line.

| Spec says | Here, and why |
|---|---|
| a fixed 400px panel | **superseded.** The width is a percentage of the transcript (the panel's containing block — `.transcript-region`) between **30 and 80**, default **32** (≈ the old 400px at a 1250px transcript), remembered in `localStorage` under `ai-chat.inspector-width` and clamped on both read and write (`src/utils/inspectorWidth.ts`). `App.tsx` passes it inline as a `width` percentage; `.right-panel`'s `32%` is the fallback |
| drag the left edge | an 8px transparent strip along the panel's left edge (`role="separator"`, `aria-orientation="vertical"`, `aria-valuemin/max/now`, `tabIndex=0`). While dragging the width is written straight to the panel element (no React render per pointer move) and committed on release; ← / → nudge 2% (Shift 10%), Home / End jump to 30 / 80. It is furniture until grabbed: a 2px `--c-accent-text` line on hover / drag, the shared 1px focus outline on `:focus-visible` |
| a patch shown as text | `patch` / `diff` content is a unified diff rendered line by line: `+` adds in `--c-success`, `-` removes in `--c-danger`; `--- `/`+++ ` file headers and `@@` hunk markers read as muted structure, everything else is body ink. Colour only — the code surface keeps its canvas and hairline. `diffLines()` in `utils/payloadFormat.ts` names the lines (the sign is the whole rule, nothing is validated) |

## PATCH v2.13 — a sub-agent card opens a chat, the history names it

The sub-agent card grew a "New chat" text action on its target line, and the
history row names the sub-agent a conversation embedded.

| Spec says | Here, and why |
|---|---|
| the card is a switch | **unchanged for the switch.** The card still toggles the agent on any click; the action is a `.text-btn` (accent label, `faCommentDots` glyph + "新对话" / "New chat") at the right end of the `.agent-target` line, so the card keeps its height and the action never competes with the title row (toggle, name, type badge, edit/delete). Only agents the composer's `+agent` popup offers (enabled `llm` agents with a system prompt) show it — that roster is what carries the `+token` the new draft is seeded with |
| history rows are title + count + state column | the row's left slot reads count first, then the embedded role's name: a provenance chip in the file badge's language — 11px/400 `--c-muted` on the neutral `--c-surface-2` fill (it follows the theme and the palette: `#E8ECF1` in the light default, `#1B2638` in dark, cream and macaron take their own), 4px radius, `padding: 1px 5px 0`, line-height 14px (the box spans the same 15px the 12px text's line box does), no hairline and no state tone, `max-width: 120px` with ellipsis (a long name gives way before the message count), `margin-left: 6px`, and `vertical-align: -3px`: the label's baseline sits 3px above the box bottom (half-leading 0 + ascent 11 at 11px), so -3px drops it onto the 12px count's baseline — both glyph bottoms share one pixel row, probe-measured (the earlier `-1px`, which only aligned the box edge with the ink bottom, left the label 2.5px high). More than one role folds to `首个 +N`; the tooltip lists every name. Identity, not status: it stays while a live turn shows its elapsed time; with no count beside it (live row, file badge) it drops the margin and starts flush left (`.solo`) |

## PATCH v2.14 — the four card titles speak in neutral body ink

Supersedes the title-ink half of PATCH v2.10 and v2.12 (and v2.12's `--c-success`
title on background work). User: 「toolgroup/思考过程/todos/background 卡片标题配色在
每个主题模式下都很突兀，对比度很高，优化一下」. The four cards keep their v2.12 fills,
hairlines and geometry, but their 13px/500 titles no longer paint the accent or
the success hue: all four read in **`--c-body`**.

| Title selector | Before | Now |
|---|---|---|
| `.message-reasoning summary` (inherited by `.message-reasoning-title`) | `var(--c-card-think-rule)` = `--c-accent-text` | `var(--c-body)` |
| `.tool-call-group-label` | `var(--c-card-tool-rule)` = `--c-accent-text` | `var(--c-body)` |
| `.todo-list-title` | `var(--ts-carbon, var(--c-text))` | `var(--c-body)` |
| `.background-group-title` | `var(--c-card-bg-task-rule)` = `--c-success` | `var(--c-body)` |

`--c-card-*-rule` itself is unchanged: the thinking and tool `DotMatrix` marks,
the todo icon, the todo progress track/fill and the background status lattice
still wear their accent / success ink, and `kind-ink-check.py` keeps measuring
`--c-card-tool-rule` against `--c-card-tool`. The todo's live title shimmer also
keeps its accent sweep as a transient live cue. `--c-body` is softer than the
primary `--c-text` and chroma-free, and clears the 4.5:1 metadata floor on every
card wash. This also brings the background title back inside non-negotiable #2
(semantic state hues mark state, never paint a label).

| Tempting | Here, and why |
|---|---|
| also mute the lattice / icon / progress to `--c-muted` | **refused.** The ask was the title labels; kind and progress marks are the functional carriers that stay in the card's hue |
| re-alias `--c-card-*-rule` to `--c-body` in `App.css` | **refused.** Those tokens also feed the marks and progress; muting them there would silently drain the icons and tracks too |

## PATCH v2.16 — the shell's colours are read, not printed

`ipconfig | Select-String -Pattern 'adapter|IPv4'` on pwsh 7.7.1 wraps each
match in `ESC [ 7 m … ESC [ 0 m` (reverse video), `Write-Warning` writes
`ESC [ 33;1 m`, `Format-Hex` paints its header `ESC [ 32;1;3 m`. The result text
carries those sequences; the inspector's output section used to print them —
the ESC vanished and `[7m` stood in the words. User: 「调用检查 页面输出，格式化
解析 shell 颜色」.

| Spec says | Here, and why |
|---|---|
| the output is plain text in a `<pre>` | **superseded for the output section.** `formatPayload` still lays the JSON out; then `<AnsiText text={…} />` (`components/AnsiText.tsx`) reads the SGR sequences with `ansiRuns` (`utils/ansi.ts`) and draws each run with the terminal-palette classes (`AnsiText.css`) |
| all escape sequences are colour | **no.** Only SGR (`… m`) is a style: 0 reset, 1 bold, 2 dim, 3 italic, 4 underline, 7 reverse, 21–24 / 27 off, 30–37 / 90–97 foreground, 40–47 / 100–107 background, 39 / 49 clear, `38;5;n` / `48;5;n` for n < 16. Cursor moves, erase-line, OSC titles, `ESC ( B` and the half sequence a clip cut are dropped — furniture, not text |
| truecolour / the whole 256-palette | **refused.** An RGB literal has no token; codes past the named sixteen leave the ink they found rather than invent one. A colon-separated parameter list (`38:2::r:g:b`) is not read |
| a one-line preview | **stripped, not painted.** `stripAnsi` drops the sequences in `resultLine` / `detailFor` / the row's error line (`ToolCallGroup`) and in `BackgroundTaskGroup`'s `task.preview`: a single line has no room for a fill |
| the failure line | `stripAnsi(failure)` in the inspector too — the error text arrives with the same codes |
| the transcript row's expanded head | `<AnsiText text={output} />` — the same text, the same read |

| Tempting | Here, and why |
|---|---|
| paint the ANSI hues from `--c-danger` / `--c-kind-*` directly | **refused.** Kind hues are confined to their glyph and semantic states mean a state; a terminal colour is neither. `--c-ansi-*` is its own family, declared in `:root` and `[data-theme="dark"]` only (a palette never re-hues it), measured on all six canvases (worst 4.82:1 light, 5.00:1 dark) |
| dim by opacity | **refused.** Opacity would drop a measured ink under the 4.5:1 floor; `--c-muted` is the muted ink and only applies when the run named no colour |
| keep the raw text and let the browser hide the ESC | **refused.** That is what printed `[7m` |

**Not in this patch:** the `̫` in the same sample — pwsh 7 decoding `ipconfig`'s
GBK bytes as UTF-8 (the wrapper forces `[Console]::OutputEncoding = UTF8`) — is
an encoding question, not a colour one, and is left as it was.

## PATCH v2.17 — the assistant's working material is one activity panel per run

User: 「参考 https://www.aisdkagents.com/ai-components/thinking-state 将 助手信息 中
思维正文，工具调用，todos，service card 重新设计助手信息样式」, approved on a standalone
demo (`assistant-info.html`) and then 实施. The reference (AI SDK Agents'
thinking-state) reads as one header with an elapsed figure, then a step list
whose rows carry a state glyph and a connector; the demo mapped that structure
onto this repo's tokens instead of copying the reference's pill, rounded-2xl
and shadow.

| Part | Before (v2.12 / v2.14) | Now |
|---|---|---|
| Container | four cards, each its own `--c-card-*` wash | one `.activity` panel per run of adjacent interaction blocks: one `--c-surface` fill, 1px `--c-border`, 4px radius, padding `8px 10px`; an empty run hides via `.activity:empty` |
| Step | card header + body | `.activity-step` (position relative, `padding-left: 24px`, `padding-bottom: 10px`, 0 for the run's last step) with `.activity-rail` absolutely filling the 24px gutter from `top: 4px` to the step's bottom: 14px glyph on the 22px title row + the 1px `--c-border` connector |
| State mark | DotMatrix `thinking` 14px / wrench 16px at the head of the title | `ActivityRail` glyph (see *Dot-matrix icon* §2); the two head marks are gone |
| Card washes | `--c-card-think / tool / plan / bg-task` fills | not painted by the flow (tokens stay defined: `kind-ink-check.py` reads `--c-card-tool`, `--c-reason-image` is still used elsewhere) |
| Tool round running cue | halo border + scanning band at the card's bottom | the rail's spinning arc |
| Open hairline | bleeding both card edges | spans the step's content column to the panel's inner right edge (`margin-right: -10px`), never crossing the gutter |
| Rows | 10px card inset | the step's text axis starts after the 24px gutter; summaries and lists bleed 10px right so hover bands end on the panel's inner edge; background entries lost their box (border + fill) |

**How runs are cut.** `ChatMessage` builds its flow entries in order — thinking,
the todo list, the plan file (plan mode), each `flowView` item (prose or a tool
round), the pen's own line, background work — and groups consecutive
interaction blocks into one `.activity`; a stretch of prose or the pen breaks
the run and stays bare on the canvas (v2.9's rule is untouched). The step
order, the prose anchors (`turnFlow.ts`) and every row's inner layout are
unchanged.

| Tempting | Here, and why |
|---|---|
| put the whole turn in one panel, prose included | **refused.** Prose is the transparent answer on the canvas (v2.9); the panel only holds working material, so prose cuts the run |
| keep the four kind washes inside the panel | **refused.** One panel, one surface: four washes inside one `--c-surface` box read as nested cards again, and the rail glyph already separates the kinds by state |
| keep the DotMatrix head marks beside the rail glyph | **refused.** Two state systems side by side (lattice + arc/check) say the same thing twice; the kind is named in words by the title, and tool rows keep their kind glyphs |
| draw a fixed-height connector in each step | **refused.** An open `ThinkingBlock` or expanded tool round changes the step's height; the rail is `top: 4px; bottom: 0` inside the step, so the line follows the content without JS |
| colour the rail glyph by kind | **refused.** The glyph is state only (accent working / success done / danger error / muted waiting & skipped); kind hues stay on tool rows |
| shrink the title row to the glyph's 14px | **refused.** Every step keeps the 22px title row (the same bar the four cards had), so a panel's steps line up on one bar |

Verified on the check page (real components + real CSS, light and dark): glyph
contrast on `--c-surface` 5.17–6.47:1 dark, no shadow anywhere, 4px radius,
zero horizontal overflow; `npx tsc --noEmit`, `npx vitest run` (396 passed) and
`npx vite build` pass.

## PATCH v2.18 — the activity panel is aligned with `assistant-info.html`

User: 「继续优化UI，完全按照 @assistant-info.html 样式进行修改，更新 AGENTS.md 内相关的文件」 —
after PATCH v2.17 landed the group-and-rail skeleton, the standalone demo
(`assistant-info.html`, shipped with v2.17) was made the literal reference: the
panel head, the step markup and the four blocks' inner layouts all take the
demo's values (the demo's CSS with this repo's token names).

| Part | v2.17 | Now (the demo) |
|---|---|---|
| Panel head | none — the thinking step's head spoke for the whole run | `.activity-head` on the turn's **first** activity panel: 24px row; 24px `.activity-glyph-box` (`--c-surface-2`, 4px radius) around a 14px state glyph; `.activity-label` 13/20/500 `--c-text` (working: gradient sweep `--c-muted → --c-text → --c-muted`, 1.8s); `.activity-summary` 12 `--c-muted`; spacer; `.activity-timer` 12 tabular (`done` → `opacity 0`); `.activity-chevron` 16 `--c-muted` (rotate 180° when open). `.activity[data-status]` = `working` / `done` / `error`; `data-open="false"` folds the body into the demo's 26px inline form (`padding: 3px 10px`, 18px transparent glyph box) — a head-only panel stays visible (`.activity:not(:has(.step)):not(:has(.activity-head))` hides only truly empty runs) |
| Head copy | — | working `chat.activityWorking` 正在思考; done `chat.activityDone` 思考了 {seconds} 秒 — the whole-turn wall clock (live while streaming, `usage_meta.duration_ms` once settled, a row settled without one keeps its live measurement); a failed turn takes the `error` glyph; no clock → `chat.activityDoneNoTime` 已完成. Summary pieces: `chat.activitySummaryCalls` 「N 次工具调用」 · `chat.activitySummaryTodos` 「a/b 待办」 (reported up from `TodoList` through `onProgress`) · `chat.activitySummaryBackground` 「N 个后台运行」 |
| Step markup | `.activity-step` + absolutely positioned `.activity-rail` (`top: 4px; bottom: 0`) | the demo exactly: `<ol class="steps">` → `li.step` (`data-status`; background also `data-tone="success"`), in-flow `.step-rail` (24px, `padding-top: 3px`, 14px glyph, `.step-line` absolute `top: 20px; bottom: -2px` centred, hidden on the run's last step), `.step-body` (`gap: 6px; padding-bottom: 12px`, last 0), `.step-title-row` (`.step-title` 13/20/500 **`--c-text`** — reverses v2.14's `--c-body`; `.step-sub` 12 muted; `.step-time` 12 tabular, `margin-left: auto`) |
| Step disclosure | each block was its own `<details>` / header button with peek, preview and chevron | **none** — the demo's steps are always open; the panel head is the one fold control (a tool round gets its title-row toggle back in PATCH v2.20). `ThinkingBlock` loses its `open` state, two-row peek, chevron and `推理中` word; a sidecar-only row asks for its trace on mount (`onRequestText`). `ToolCallGroup` loses its collapsed preview / kind strip / `.card-count` / chevron (the title-row toggle returns in PATCH v2.20); `TodoList` and `BackgroundTaskGroup` lose their fold and preview too |
| Glyph set | spin stroke 2.4 / dash .24 .76; check `M4.5 12.6l5 5 10-11`; x stroke 2.4; waiting ring 2px `--c-muted`; skipped dash `M7 12h10` | demo geometry: spin `r 9`, stroke 2.2, dash `.22 .78`; check `M5 12.5 10 17.5 19 7`; x `M6 6 18 18M18 6 6 18`; waiting ring `r 8` stroke 1.8 `--c-placeholder`; skipped = the demo legend's 「取消 / 未执行」 ring-with-dash (`r 8` + `M8 12h8`) in `--c-muted`. Inks key off the step's `data-status` (`done` success / `error` danger / `waiting` placeholder / `skipped` muted / working accent, or success on `data-tone="success"`) |
| Thinking body | 14px `--ts-pewter` / 1.65 markdown | the demo's `.step-text` look: 12/18 `--c-muted`, `max-height: 108px` with its own scroll, `padding-right: 4px`; still rendered Markdown (normal white-space — the demo's `pre-wrap` is for its raw text) |
| Tool rows | `.tool-call-entry` 5-column CSS grid (kind, status, name, desc, rows 2–5 spanning) | the demo's `.tool-row` (`padding: 3px 6px`, `margin-left: -6px`, 4px radius, hover `--c-hover`, `queued` ×0.5): 16px `.tool-kind` in its hue; `.tool-text` (`gap: 1px`) with `.tool-name` 13 `--c-body` + mono `.tool-target` 12 muted and one `.tool-detail` 12 muted line (`cwd`, live detail and metrics joined with 「 · 」; an error in `--c-danger`); 16px `.tool-state` lamp slot. The lamp takes the demo's 1.4s ease-in-out pulse without the glow (`--c-success`); the app's slower "thinking behind the call" beat stays at 2.8s; the queued ring, the waiting warning ring and the blocked/cancelled glyphs stay. Output expander, cancel button, mbus line and click-to-inspect ride the same row |
| Todo block | title-row 40×2px track + `.card-count` chip + collapsed preview, FontAwesome icons, 0.5px dividers | the demo's `.todo-block`: title 「任务计划 · <title>」 (`chat.todoPlanTitle`), 3px `.todo-track` (`--c-accent-text` at 20% → `.todo-fill` accent) + `.todo-count` tabular, `.todo-items` (gap 2) with 14px SVG ring icons (done circle+check `--c-success`, in-progress dashed ring spinning `--c-accent-text`, pending ring `--c-placeholder`, cancelled ring-dash `--c-muted` + line-through); the optional item description stays as a muted second line |
| Service card | header button + bordered badges + uppercase section titles + DotMatrix breathe serve mark, 12px mono | the demo's `.svc-block`: title 「后台任务」 + `step-sub` 「N 个运行中」 (the waiting count keeps `--c-warning` through `.step-sub--waiting`), 11px normal-case `.svc-section-label`, `.svc-row` mark 16px (serve = the demo's ripple SVG in `--c-accent-text`; task = its kind glyph in its hue) / `.svc-name` 500 `--c-text` / `.svc-meta` 12 / `.svc-elapsed` 12 tabular / 20px `.svc-action`; `.svc-code` mono 11 muted with `padding-left: 24px`; `.svc-output` / `.svc-preview` mono 11 `--c-body` on `--c-surface-2`, `4px 8px`, `margin-left: 24px` (5.5em cap kept; `overflow-y: auto` + `overscroll-behavior: contain` so long output scrolls in place instead of clipping; the serve output's SGR colours come from `AnsiText`, the one-line task preview keeps `stripAnsi`) |

**What the demo has that this repo does not add.** Its source chips (`.chips`
/ `+N 个来源`) read a `sources` list a tool outcome does not carry here; its
closing 「回答已生成」 step is the transcript's own prose and writing pen (v2.9);
its demo-only `data-variant="inline"` toggle maps to the panel's folded state
(`data-open="false"`), not a second control. App-only capabilities the demo does
not show (output expander, cancel, inspect target, todo description, waiting
hue, plan-file step) stay.

| Tempting | Here, and why |
|---|---|
| keep per-step `<details>` beside the panel head | **refused**, narrowed in PATCH v2.20: a tool round's title row is now its own plain button (one chevron per round, not a second fold beside a head that stays a chevron), because a round is the one step that opens and closes with its own calls; for every other step a fold control still contradicts the demo, and one head folds the run |
| keep the `推理中` state word beside the thinking title | **refused.** The head's sweeping 「正在思考」 says it once; the step's 22px row is title + time only, as in the demo |
| mount the thinking body only while the head is open | **considered, not taken.** The step is always open now, so a sidecar-only row fetches its trace on mount; the transcript page is 8 rows (`TRANSCRIPT_PAGE_ROWS`) and the body caps at 108px — the trade is recorded here rather than hidden |
| keep the v2.14 `--c-body` step titles | **refused.** The demo's `.step-title` is `--c-text`; body ink stays on rows (tool name, todo item) |
| take `--c-placeholder` for the waiting glyph back to `--c-muted` | **refused.** The demo's footnote names placeholder as the pending ink and marks already use it (`.usage` marks); 2.5:1 light is the mark's documented floor — text never wears it |
| rename the tree to the demo's per-state show/hide (`g-spin` / `g-check` / `g-err` toggled by `data-status`) | **refused.** React renders the one glyph the state needs; the CSS keys the ink off `data-status` — same look, no hidden duplicates |
| keep the tool row's five-row grid | **refused.** The demo's row is kind / text / lamp in one flex line; the app's extras (output, cancel, mbus) live inside `.tool-text` |

Verified on the check page (real components + real CSS, light and dark):
`.activity-head` 24px, glyph box 24×24 `--c-surface-2` 4px radius, label 13/500
`--c-text`, timer `8s` at `opacity 0` when done, chevron rotated when open;
folded state 26px head / 18px transparent glyph box / 34px panel, body
unmounted, reopening restores; `.step-body` `gap 6` / `padding-bottom 12` (last
0), `.step-line` `top 20 / bottom -2`, last-step line hidden; todo track 3px,
`svc-code` / `svc-output` 11px; zero horizontal overflow, no shadow, 4px
radius; text inks ≥ 6.2:1 light and ≥ 6.67:1 dark on `--c-surface`; glyphs
6.2–9.55 light, 5.17–6.67 dark; pending ring 2.56 / 3.59 (the demo's
`--c-placeholder`); `npx tsc --noEmit`, `npx vitest run` (396 passed) and
`npx vite build` pass.

## PATCH v2.19 — research mode, the report overlay, and the document row at the message tail

User: 「参考这个页面，增加调研模式，调研报告UI参考以上页面」（the aisdkagents
"Research report" demo）+ 「计划打开按钮和调研报告打开按钮，放在助手信息尾部新行」.

- **Research mode** is the second per-conversation mode beside plan mode
  (`session_meta.research_mode`, `src-tauri/src/research.rs`,
  `ipc/research.rs`, `events::RESEARCH_UPDATED`): the built-in `research-mode`
  skill block + the `research` tool on top of the normal tool selection (the
  mode is not read-only) and the report file `.data/research/<session_id>.md`
  (`.bak.<n>` revisions, copied on fork). Both modes are triggered by
  **built-in slash commands** (`/plan`, `/research`, `src/slashCommands.ts`) —
  no composer buttons; a built-in command shadows a same-named skill, the
  composer status bar states the active mode, and the notice line reports the
  flip. The two modes are mutually exclusive.
- **The report overlay** `ResearchReportModal` renders that file after the
  aisdkagents demo — see "Research report overlay (research mode)":
  Halo sheet, header band (meta + copy Markdown / print PDF / close), sticky
  scrollspy outline, `.rr-*` document (title/deck, key findings, KPI cards,
  bar charts, callouts, tables through `.md-preview`), numbered sources with
  `.rr-cite` chips → `.rr-cite-card` preview → jump. `utils/researchReport.ts`
  parses the dialect; a plain Markdown report still renders.
- **The plan-file step is gone.** Both documents' open buttons sit in one new
  row at the tail of the newest assistant message (`.message-doc-actions` /
  `.message-doc-btn`, after `.message-flow`, on a line of their own):
  `打开计划` and `打开调研报告`, the revision / line-count caption in the
  button's `title`.

Verified: `npx tsc --noEmit` clean, `npx vitest run` (33 files / 404 passed,
incl. the new `researchReport.test.ts`), `npx vite build` OK; `cargo check`,
`cargo test --lib` (research + db + events tests) pass.

## PATCH v2.20 — a tool round folds itself, and rests folded

User: 「助手消息中，工具调用卡片，默认折叠状态」; confirmed: only the tool round
folds (the thinking body stays open), and a round is open while running and
folds on its own once it settles.

- **The round's title row is its toggle.** `ToolCallGroup` renders the 22px
  `.step-title-row` as `<button className="step-title-row tool-call-toggle"
  aria-expanded>`: the title (`toolGroup.*` — 「已完成 N 次工具调用」 / 「N 个进行中 ·
  M 个已完成」), the round's `.step-time` and a 16px `.tool-call-chevron`
  (`--c-muted`, the activity chevron's path, rotated 180° while open).
  `.tool-rows` mounts only while open (`{open && …}`) — a folded round is folded
  DOM. The button resets to the text row (`font: inherit`, `color: inherit`,
  no fill, `--r-sm` radius) and keeps the head's `:focus-visible` ring
  (`1.5px --c-accent-text`, offset 1px).
- **Folded by default** (narrowed in PATCH v2.25). `open` initialises to
  `false`: every round is one line at rest — a call in flight and a reloaded
  transcript included — and only the title-row toggle opens it (`.tool-rows`
  mounts only while open, so a folded round renders no row DOM). v2.20 had the
  round open by itself while a call was in flight and fold when it settled;
  v2.25 removed that sync — the title row (`N in progress · M completed`) and
  the rail glyph already state the run. The panel head and its `activityOpen`
  (default open) are unchanged; thinking, todos and background keep no
  disclosure of their own.
- **The v2.18 refusal is narrowed to the tool round** — the one-head rule still
  governs every other step; the round's own title row is the one place a fold
  follows the calls.

Verified: `node node_modules/typescript/bin/tsc --noEmit` clean; `node
node_modules/vitest/vitest.mjs run` 34 files / 408 passed; `node
node_modules/vite/bin/vite.js build` OK; render probe (real `ToolCallGroup` in
a `.data/tmp` page via the 1420 dev server, headless Edge over CDP): a settled
round mounts `aria-expanded="false"` with no `.tool-rows` (20px), a running /
queued round mounts `aria-expanded="true"` with both rows and the chevron
rotated (82px), a click opens (82px) and a second folds (20px), re-rendering
the same calls as `done` folds the open round on its own and re-running them
opens it again; focus lands on the toggle with the `--c-accent-text` ring.

## PATCH v2.21 — the editor reads links, images and mermaid

User: 「富文本编辑器现在不能解析 mermaid 图以及链接和图片，增加支持」.

- **The editor's markdown-it** (`utils/planEditorMarkdown.ts`) turns `link` /
  `autolink` / `image` back on; destinations live in `data-link-href` /
  `data-plan-image-src` (never an `href`), images hydrate through the chat's
  whitelist + `readWorkspaceImage` (`utils/planEditorImages.ts`), and a
  `mermaid` fence is drawn by `utils/planMermaid.ts` with a `源码` / `预览`
  toggle (`data-plan-mermaid` + `data-mode`; the serializer still reads the
  `code` child through `renderFence`). `normalizeBlockHtml` peels the chrome
  off the block compare. See *Rich text editor: links, images and mermaid*.

Verified: `node node_modules/typescript/bin/tsc --noEmit` 0; `node
node_modules/vitest/vitest.mjs run` 37 files / 433 passed; `node
node_modules/vite/bin/vite.js build` OK; `cargo check --lib --tests` OK;
render probe (headless Edge over CDP on a `.data/tmp` page served by vite dev
on 5199): DOM has no `href`, a `javascript:` link is plain text and
unclickable, the data-URL image loads (`naturalWidth` 120), a missing
workspace image becomes `.plan-rt-image-missing` with its source kept, the
mermaid block draws an `<svg>` and re-draws on a theme switch, `源码` /
`预览` toggles and re-draws from edited source, untouched blocks stay
byte-identical.

## PATCH v2.22 — a sub-agent call is a card, not a tool row

User: 「重新设计 子agent调用的时候，UI card 显示样式，参考 aisdkagents agent-list」
and 「后面要做类似会议室的能力（可以单独和每个子agent对话，子agent也可以群聊
【使用mbus实现】）」.

- **A `kind === "agent"` entry is an `AgentCallCard`** (`AgentCallCard.tsx` +
  `AgentCallCard.css`): `ToolCallGroup` branches in `entries.map` before the
  tool row, adds `tool-rows--agents` (4px gap) and takes two new props —
  `agentEmojis` (a `name → emoji` map from the roster; the robot glyph in
  `--c-kind-agent` when the name is unknown) and `onOpenAgentChat`.
- **Anatomy**: 26px mark (`--c-surface-2` box, emoji at 14px or the glyph);
  name 13px/500; `#index` in the shared `.card-count` (18px stated height — it
  never re-inherits the 22px title line); the clock (`now - started_at`) pushed
  right, then the lamp; the brief 12px `--c-muted` (plus a mono `in cwd`); the
  live line while running (`activity` or `toolGroup.waitingOutput`; `waiting`
  states itself) with `思考 N 字` at the right; the answer (`summary`, two-line
  clamp); an error block in `--c-danger`; the **voice line** (11px: arrow ←/→,
  the channel label in `--c-body` 500, the body in quotes via
  `toolGroup.agent.voiceBody`, counts tabular at the right); the foot —
  `.text-btn` 「对话」 (`openChat`), and 「会议室」 only when `onOpenRoom` and
  the entry's `bus_id` exist (P3). `skipped` dims the card to 0.55 and drops
  the foot; a count without a `last` message degrades to counts in the foot.
- **Data the card reads** (`src/types/chat.ts`, stamped by `App.tsx`):
  `ToolCallEntry.elapsed_ms` (`Date.now() - started_at` when
  `agent-task-done` / `agent-task-error` lands), `bus_id` (`agent-task-start`
  takes the current `agent-plan-start` bus id) and `ToolCallMbus.last.kind`
  (`direct` / `topic`, from `agent-mbus-message`'s `target_kind`).
- **「对话」** (`App.tsx` `handleOpenAgentChat`, stable `useCallback`): opens the
  agents side panel and bumps `agentFocus`; `AgentsPanel` takes `focusTask`,
  unfolds that task's conversation (`conversationToggles`) and scrolls
  `agent-conversation-<taskId>` into view one frame later. Until the agent
  thread (P2) lands this opens the live task conversation that already exists.
- **Later phases**: P2 agent thread (one persistent thread per agent, main-agent
  compression, no memory/skills/self-evolution), P3 meeting room read-only
  (seats + mbus topic group log + the agent thread as the private log), P4 the
  composer (private → the thread; group → the mbus topic).

Verified: `node node_modules/typescript/bin/tsc --noEmit` clean; `node
node_modules/vitest/vitest.mjs run` 37 files / 433 passed; `node
node_modules/vite/bin/vite.js build` OK.

## PATCH v2.23 — the sub-agent has a thread, and the panel reads it

P2 of the meeting-room direction. User: 「子agent的对话实现参照主agent，上下文
压缩，但是不需要具备自进化能力，每个agent 自己单独的线程空间，交流靠mbus」.

- **Backend** (`src-tauri/src/agents/thread.rs`, `PATCH v2.23` in code
  comments): one durable thread per `agent_id` in three additive tables —
  `agent_threads`, `agent_thread_messages` (the OpenAI message stored verbatim,
  so a replay needs no re-derivation; `kind` `task` / `run` / `final` / `mbus`
  / `chat`) and `agent_thread_summaries` (summary + `covered_until_id` id
  watermark, not a count). A run appends the task brief (`task`, meta
  `task_id/session_id/bus_id`), every assistant/tool message (`run`), delivered
  mbus injections (`mbus`) and the hand-off (`final`), then replays the window
  after the watermark.
- **Compression reuses the chat's pipeline**: `compress_prepare` with
  `AGENT_MIN_RECENT_MESSAGES` (12) → `ContextCompressor::summarize` (7-section
  structured summary + acceptance gate) → mechanical ledger fallback; the
  summary message uses the new `render_thread_summary_message_body` (marker +
  continuation framing, **no** `CONTEXT_SUMMARY_VERIFY_NOTE` — a thread has no
  `history_recall` and no session memory archive). Compression is gated on the
  same 0.8 ratio over the agent's context budget, or > 60 messages.
- **Isolation** is enforced in `prepare_agent_run` (`sub_agent_tool_ids`):
  `memory`, `use_skill`, `mcp_self`, `agent_admin` and `timer` are filtered at
  runtime whatever the config lists; no `SELF_EVOLUTION_REQUIRED_TOOLS`
  append, no `self_evolution_prompt`, no `SHARED MEMORY` block,
  `get_all_tools(..., false, ...)`. `agents/config.rs` v7 strips `memory` from
  saved agents, `files.rs` `DISCOVERED_DEFAULT_TOOLS` and the panel's
  `DEFAULT_LLM_TOOLS` are `["file_actions"]`, and `memory` is gone from
  `KNOWN_TOOLS`. One run per agent at a time (`lock_agent_thread`).
- **The old episodic summary is retired**: `build_mission_snapshot_prompt`
  drops its `Episodic memory:` section and the `agent_missions.episodic_summary`
  writers are gone (the column stays for old rows).
- **Panel** (`AgentsPanel.tsx`): under the live 「对话」 block each agent card
  gains a 「线程」 block in the same `agent-conversation-*` shape — a toggle
  with the row count; every open calls `get_agent_thread(agent.id, 200)`
  (refetches, so a just-settled run shows up). Body: the summary as the
  existing prompt panel (`agents.threadSummary`), then log rows (`prompt`
  panels for Task / Chat / mbus message; text entries for Reply / Final
  answer; mono `tool` entries for tool calls and tool results). With a
  summary, `.agent-thread-mark` — a 1px hairline split with 10px
  `--c-placeholder` text 「上下文已压缩 · 覆盖到 #<id>」 — sits before the first
  message past `covered_until_id`.
- **「对话」 now lands on the thread**: `focusTask`'s effect resolves the
  agent from `agentTranscripts`, opens its thread (same refetch), and scrolls
  `agent-thread-<agentId>` into view; the live transcript block still unfolds.
- **New IPC**: `get_agent_thread(agent_id, limit) → ThreadView` (read level in
  `plugins/bridge/catalog.rs`).

Verified: `cargo check --lib --tests` clean; `cargo test --lib` 1236 passed /
0 failed / 2 ignored (new: `agent_thread_roundtrips_messages_and_the_summary_watermark`,
`thread_request_puts_the_summary_ahead_of_the_window_and_the_snapshot_last`,
`a_sub_agent_holds_no_memory_skill_or_evolution_tool_or_prompt`);
`tsc --noEmit` clean; `vitest run` 37 files / 433 passed; `vite build` OK.

## PATCH v2.24 — the meeting room: seats, the bus channel, a private thread, and the composer

P3 + P4 of the meeting-room direction. User: 「可以单独和每个子agent对话，子agent
也可以群聊（使用mbus实现）」, 「私聊写线程并跑一轮；群聊 user→mbus topic」.

- **The room** (`AgentRoomPanel.tsx` + `.css`) opens as its own dialog in the
  agents panel — reuses `.mission-monitor-overlay` / `.mission-monitor-modal`.
  `AgentsPanel.roomFocus` (`{taskId, busId, seq}`) sets the bus; the card's
  「会议室」 action (`AgentCallCard.onOpenRoom(taskId, busId)` → `ToolCallGroup`
  → `ChatMessage` → `App.handleOpenAgentRoom`, a stable `useCallback`) opens
  it. Two columns: 「在座」 at the left (the room's group channel first —
  `#broadcast`, then one seat per `agent_id` with emoji / name / lamp /
  mission status, deduped from the `list_agent_missions` rows of that
  `bus_id`), the channel or the private thread at the right, the composer at
  the bottom.
- **群聊 = mbus topic log**: `list_mission_bus_messages` for the bus's mission
  → rows with `target_kind === "topic"` drawn as `.agent-room-msg` rows (22px
  mark, name, `#topic`, 11px clock, 12.5/18 body); `from_id === "user"` draws
  the `--c-accent-soft` 「你」 mark. The room polls every 2s (same cadence as
  the Missions monitor).
- **私聊 = the agent's thread**: the seat's pane is the shared
  `AgentThreadLog` (extracted from `AgentsPanel`, which now uses it too) —
  summary panel, message rows, `.agent-thread-mark` watermark divider.
- **P4 backend**:
  - `MissionBus::publish_from_user(topic, body)` +
    `publish_from_user_and_record` — a synthetic `user` sender
    (`USER_SENDER_ID` / `USER_SENDER_NAME`) with the same validation and
    routing as a peer topic post, no per-peer limit and no `sent_count`. IPC
    finds the live bus through a weak `LIVE_BUSES` registry
    (`register_live_bus` in `planning.rs`; forgotten by `close`).
  - `publish_room_message(bus_id, topic, body)` IPC (write level, catalog) —
    errors (「no peer is currently subscribed」, the bus no longer live) go to
    the composer's `.agent-room-error` line.
  - `send_agent_chat(agent_id, text, session_id)` IPC (turn level, catalog)
    spawns `thread::run_agent_chat_turn`: thread lock, the user's `chat` row,
    the same window/summary replay, the agent's own (isolated) system prompt
    and tools, no mission tools / snapshot / mbus / MCP. Tools run one at a
    time; assistant and tool rows are `run`, the closing answer is `final`.
  - The composer targets `#broadcast` (every peer is subscribed to it) for
    the room, or the selected agent for a private chat; after sending, the
    room refreshes the bus or the thread. A chat reply arrives on a later poll
    (the turn is detached; no activity-panel card is created).
- **i18n**: `room.*` (title, seats, group/private, hints, targets, empty,
  send, you, planner) in zh-CN and en.

Verified: `cargo check --lib --tests` clean; `cargo test --lib` 1237 passed /
0 failed / 2 ignored (`a_user_room_post_is_a_topic_message_without_a_registered_sender`);
`tsc --noEmit` clean; `vitest run` 37 files / 433 passed; `vite build` OK.

## PATCH v2.25 — every tool round rests folded, a running one included

User: 「优化一下，默认所有工具调用卡都是折叠状态，折叠态不渲染DOM」 — narrows
PATCH v2.20: no round opens by itself while its calls are in flight; only the
title-row toggle opens it, and a folded round renders no row DOM.

- **`open` starts at `false`.** `ToolCallGroup` no longer initialises `open`
  from `hasRunning` nor re-syncs it when `hasRunning` flips; the title row
  (`toolGroup.running`「2 个进行中 · 0 个已完成」→ a settled count, the round's
  `.step-time` once it has one, the chevron) and the rail state glyph are what
  say a round is still working. A manual toggle simply stays where the reader
  left it — nothing re-opens or re-folds on its own.
- **Folded is folded DOM.** `.tool-rows` still mounts only inside `{open && …}`:
  a folded round is one `.step-title-row` button on the rail and zero row
  nodes (`.tool-row` / `.agent-call` / output `<details>` never enter the
  document while folded). The panel head (`activityOpen`, default open) and the
  other steps are unchanged.
- **Docs**: the v2.20 「Rest folded, running open」 bullet now reads as the
  superseded behaviour; the Chat transcript paragraph and the wiki pages say
  folded by default (running round too), toggle to open, no row DOM while
  folded.

Verified: `node node_modules/typescript/bin/tsc --noEmit` clean; `node
node_modules/vitest/vitest.mjs run` 37 files / 433 passed; `node
node_modules/vite/bin/vite.js build` OK; render probe (real `ToolCallGroup` in
a `.data/tmp` page on a 5199 dev server, headless Edge over CDP): a settled
round and a `running`/`queued` round both mount `aria-expanded="false"` with
no `.tool-rows` / 0 tool-row / agent-call nodes (step 20px, title
「2 个进行中 · 0 个已完成」); a click opens (2 rows, 82px, chevron rotated) and
a second folds it again (0 row nodes, 20px); settling a running round and
running it again change nothing on their own; a round opened by hand stays
open across those status flips; focus lands on the toggle with the
`--c-accent-text` ring.

## PATCH v2.26 — the thread streams on an mbus route, not a poll

User: 「回复靠轮询呈现，为什么不适用mbus 实现流式输出呢？mbus作为一个route」.

A route is the bus's fan-out without the bus's bookkeeping: `agent-mbus-route`
(`events::AGENT_MBUS_ROUTE`) carries one `AgentMbusRoute { session_id, route,
agent_id, kind, token?, row?, error? }`, never persisted to
`agent_bus_messages` (30 messages per bus — a token stream would not fit),
never delivered to a peer's inbox, never counted against the message limits.
The route id of a thread is `thread:<agent_id>` (`mbus::thread_route`); the
meeting room and the Agents panel's thread block are the subscribers.

- **Stream layer**: `StreamOptions.route: Option<(&str, &str)>` — when set,
  `token` / `reasoning` deltas are emitted on `agent-mbus-route` instead of
  `token_event` / `reasoning_event`, and a retry rewind goes out as `rewind`
  (no `chat-retry` for a routed turn). A thread chat turn sets it
  (`emit_tokens: true`, `reasoning_event: None`); the other five
  `StreamOptions` call sites carry `route: None`.
- **Chat turn** (`thread::run_agent_chat_turn`): the `chat` row and a
  `turn-start` go out on the route at once; every appended row (chat / run /
  final / tool) is routed as a `get_agent_thread`-shaped `row`; the turn closes
  with `turn-end` (carrying the failure message when the round failed).
- **Task runs**: `append_thread_message_best_effort` and the new
  `thread::append_task_final_row` route every thread row (the `task` brief
  precedes the run and stays unrouted; `run` / `mbus` / `final` rows fan out).
- **Meeting room** (`AgentRoomPanel`): the 2s poll is gone. `agent-mbus-route`
  drives the private thread — draft from `token` / `reasoning`, rows appended
  on `row`, draft cleared on `turn-end` and when the round's assistant row
  lands; the draft entry is `.agent-room-stream`, the failure
  `.agent-room-turn-error`. `agent-mbus-message` reloads the topic log on a
  message for this bus; `agent-task-*` events reload the seats. Listeners come
  from `src/api/events.ts` (the frame-batched event envelope), not
  `@tauri-apps/api/event`.
- **Agents panel**: its thread block appends `row` route events to a loaded
  thread (tokens are ignored there — the block draws rows, not drafts).
- **i18n**: `room.streaming`, `room.thinking`, `room.turnFailed` (zh/en).

Verified: `cargo test --lib agents::thread` 1 passed（新测
`the_thread_route_id_and_row_shape`）与 `cargo test --lib agents::` 全过；全量
`cargo test --lib` 的 2 个失败在另一会话的 `event_batch::tests::*`（与本次改动
无关）；`tsc --noEmit` clean；`vitest run` 37 files / 433 passed；`vite build`
OK.

## PATCH v2.27 — opening a stored page: anchored tool stubs, batched traces, 64 KiB trace first paint

Opening a history conversation must draw its first page without pulling every
row's full tool outcomes and thinking trace in separate waves. Product shape is
unchanged from v2.18 / v2.25 (thinking steps still show their body by default;
tool rounds still rest folded and render no `.tool-rows` DOM while folded):

- **Tool rounds**: the closed title row is drawn from the page's digest stubs
  plus `tool_calls_anchors` (same counts, statuses, round keys and `text_at`
  placement as the full list). Expanding a round fetches the row's full call
  list once (`ToolCallGroup.onOpen`) to fill descriptions, summaries and
  outcomes inside the open `.tool-rows`.
- **Thinking first-paint cap**: one settled trace renders its markdown body up
  to **64 KiB** (with its existing 108px internal scroll on
  `.message-reasoning-content`). Only when `text.length > 64 KiB` does a plain
  text button `.message-reasoning-more` (`chat.reasoningShowFull` — 「显示完整思考
  （共 N KB）」 / `Show full reasoning (N KB total)`, 12px/18px in
  `--c-accent-text` / fallback `--c-accent`, no fill, underline on hover) appear
  directly below the scroll box, outside it so it never scrolls away. Clicking
  renders the full trace in place. Streaming traces are never capped.
- Traces are preloaded for the page in one batched IPC (`load_rows_reasoning`)
  and cached across session switches, rather than fetched card by card.

## Do's and Don'ts

### Do

- Reach for a token first; if none fits, **add a token** to `src/App.css` rather
  than a literal.
- Keep one accent per view and let hierarchy come from the four text greys.
- Use 1px hairlines for separation and whitespace for grouping.
- Keep every state change on `--t-dur` / `--t-ease` and limit it to colour/border.
- Square off toggles, badges and chips at 4px.
- Reuse `.btn-primary` / `.btn-secondary` / `.close-btn` instead of writing new ones.
- Check dark mode and `prefers-reduced-motion` before calling a UI change done.
- Verify with `npx tsc --noEmit && npx vite build`.

### Don't

- Don't add a box-shadow for depth. Layering is z-index, opacity, frosted glass.
- Don't introduce a gradient on a UI surface (progress bars and streaming sweeps
  are the only sanctioned uses; the Cream palette's own oklab washes, which
  live in its `--c-*-image` tokens, and the transcript's `--chat-bg-wash`,
  which reuses the frame's `--glass-faux` sheen, are the two deliberate
  exceptions).
- Don't use `scale()` / `translate()` on hover or press.
- Don't use `text-transform: uppercase` or negative letter-spacing.
- Don't use radius above 4px — the desktop notification card's `--r-toast` (8px, the OS's corner on that one window) is the exception, and neither it nor `--r-window` (the frame's own 4px) ever moves onto a surface inside the app window — and never a `border-radius: 50%` on a button.
- Don't add a second chromatic accent colour.
- Don't paint an accent-coloured label with `--c-accent` — that is `--c-accent-text`'s
  job, and a pastel accent makes it unreadable.
- Don't declare `--t-*` / `--ts-*` aliases as `var(--t-…)` of themselves — a CSS
  custom property cannot self-reference and resolves to nothing.
- Don't duplicate a primitive into a component stylesheet; that is how the panels
  drifted apart before.
- Don't ship a UI change without looking at it in both themes.

---

## File map

| File | Owns |
|---|---|
| `src/App.css` | **All tokens**, app shell, toolbar, **titlebar / window chrome**, transcript, **floating chat notices**, input row, dialogs, markdown editor, scrollbars, shared primitives (**incl. the dropdown primitive**) |
| `src/components/ChatMessage.css` | Transcript turns, the assistant flow (`.message-flow`), reasoning, the writing pen, code blocks, tables (`--ts-*` are aliases of `--c-*`) |
| `src/components/ActivityRail.tsx` + `ActivityRail.css` | The activity panel (PATCH v2.17; demo-aligned in PATCH v2.18): `.activity` + `.activity-head` (`ActivityHead`: state glyph box, label, summary, timer, chevron, folded inline form), `.steps` / `.step` / `.step-rail` / `.step-glyph` / `.step-line` / `.step-body` / `.step-title-row`, the state inks keyed off `data-status` (+ `data-tone="success"`), the spin and label-sweep keyframes |
| `src/components/TurnContextStrip.css` | The turn's `#` / `+` / `/` choices as one quiet glyph line (`.turn-context`) in the composer's status bar — no fill, no border |
| `src/components/ReplyBody.tsx` | One prose body of the assistant flow (and the user bubble): the imperative markdown writer, figure/diagram mounting, chunk entry fade, reply window, and the inline writing pen at the end of the live body |
| `src/utils/turnFlow.ts` | The assistant turn's ordered flow: `groupToolRounds` groups calls by their `text_at` anchor, `buildTurnFlow` cuts the prose at those anchors — pure, tested in `src/utils/turnFlow.test.ts` |
| `src/components/ResearchReportModal.tsx` + `ResearchReportModal.css` | The research report overlay (research mode): Halo sheet, header band (copy / print / close), sticky outline + scrollspy, `.rr-*` document (title/deck, KPI cards, bar chart, callout, sources), `.rr-cite` chips + `.rr-cite-card` preview |
| `src/utils/researchReport.ts` | The research-report Markdown dialect parser: title/deck, sections, `kpi` / `bars` fences, callouts, `## Sources`, citation markers, reading time (pure, tested in `src/utils/researchReport.test.ts`) |
| `src/utils/figures.ts` | Figure extraction (`svg` / `carve` / `html-fig` / `webbrowse` / `webfile` fences, raw tags) — slot tokens handed to the transcript |
| `src/utils/figureCard.ts` | The `.chat-figure` card: sanitised SVG, three.js canvas, sandboxed frame, link card, save action, per-source cache |
| `src/utils/linkTarget.ts` | Where a `webbrowse` / `webfile` card may send the user: `http(s)` scheme, host, credentials, workspace-relative path |
| `src/utils/htmlFigure.ts` | `<html-fig>`: the frame document (CSP, token `:root`, height reporter), its message protocol, and the standalone document a save writes |
| `src/utils/carve3d.ts` | `<carve>` scene parsing and the shared off-screen `WebGLRenderer` |
| `src/utils/figurePng.ts` | SVG / canvas → base64 PNG (computed styles inlined, 2× backing store) |
| `src/utils/svgSanitize.ts` | Element allowlist and attribute blocklist for model-authored SVG |
| `src/components/ToolCallGroup.css` | Tool rounds as steps of the activity panel: the demo's `.tool-rows` (kind / name + mono target / one detail line / lamp slot), the per-row status lamps, the round's own title-row toggle + chevron (PATCH v2.20), and the output expander / mbus / cancel bits |
| `src/components/AgentCallCard.tsx` + `AgentCallCard.css` | A sub-agent call as a card (PATCH v2.22): emoji mark, name + `#index` (`.card-count`), clock + lamp, brief, live line, answer / error, mbus voice line, and the 对话 / 会议室 foot — the seat the agent holds in the round (the meeting room reuses the same mark) |
| `src/components/StatusMark.tsx` | The trailing lamp of a call row (`done` draws nothing, a glyph for `blocked` / `cancelled`, dots for the rest) — shared by `ToolCallGroup` and `AgentCallCard` |
| `src/components/TodoList.css` | The plan step's demo `.todo-block`: the 3px progress track + tabular count, the items and their four-state ring icons (`.todo-icon`), the optional description line |
| `src/components/FileMentionPopup.css` | Composer mention popup — one surface shared by the `@file`, `/` capability and `#folder` pickers (`FileMentionPopup.tsx` also owns the per-row `text` / `path` outcome badge); `SlashMentionPopup.css` adds the capability glyph colour, the agent emoji box and the left-to-right description (its rows wear the shared `.file-mention-badge` with the row's kind: `agent` / `skill` / `tool`) |
| `src/components/{Skills,Mcp,Tools,Agents,History}Panel.css` | Panel-specific layout only — chrome comes from the shared primitives |
| `src/components/SettingsPanel.css` | Settings page (`--t-*` are aliases of `--c-*`) |
| `src/components/Dropdown.tsx` | The one select / listbox (trigger, portal, keyboard contract) — the only dropdown in the app |
| `src/components/ModelSelect.css` | Model picker: the trigger's width cap and the capability badges, on the shared dropdown primitive |
| `src/components/TitleBar.tsx` | Custom window chrome: drag region, the window mark, window controls, `⋯` app menu and the workspace switcher (styles in `App.css`) |
| `src/components/DotMatrix.tsx` | The particle icon's React seat (props, mask identity, reduced-motion subscription) — masks, patterns and the light bleed live in `src/utils/dotMatrixPainter.ts`; `DotMatrix.css` only sets the box |
| `src/components/AnsiText.tsx` / `AnsiText.css` | Shell colour: the terminal-palette classes (`.ansi-fg-*` / `.ansi-bg-*` / `.ansi-on-fill` / `.ansi-bold` …) that `src/utils/ansi.ts` names — one reader for the inspector's output section and the transcript row's expanded head |
| `src/utils/dotMatrixPainter.ts` | The 9×9 lattice itself: `mountDotMatrix(canvas, frame) → stop`, patterns, ink, halo bleed, rAF loop — shared by the status lights and the undrawn-figure placeholder |
| `src/components/StartScreen.tsx` | The boot veil: the glass band, the app's mark at 48px, the one status line, the removal of `index.html`'s pre-bundle frame (styles in `StartScreen.css`, which also owns `.boot-veil`) |
| `src/components/{Update,Monitor,AgentMission}Panel.css` | Feature surfaces, self-contained — `MonitorPanel.css` also owns the two log panes and the session-report strip |

### Theme plumbing

`data-theme` and `data-palette` on `<html>` are set by `applyTheme()` in
`src/App.tsx` from `config.theme` (`auto` / `light` / `dark`) and
`config.palette` (`default` / `cream` / `macaron`, the last one labelled
无印骨 / Muji Bone in Settings while keeping its id). A value this build no longer ships is
normalised to `default` on load (the removed `sakura` scheme), so neither the
first-paint cache in `index.html` nor the notification card can select a token
block that does not exist. Everything must work through the token layer — no
component should branch on the theme or the palette itself except where a
literal is unavoidable (none today: the toggle knob reads `--c-knob`, which
each block sets to its own accent's label colour).

The Settings picker previews a change immediately but persists it with the
form's **Save Changes**; `config.palette` rides along with `config.theme` in
the same save.

### Verification

```sh
npx tsc --noEmit && npx vite build
```

Do **not** use `npm run build` for a style check — it runs `sync-version:git-tag`
first and aborts without a git tag.

### Verifying the start screen

A fast launch closes the veil in under a second, so its two faces have a gallery
page: `start-screen.html` (served by `vite dev`, not a build input). It renders
the veil in a 460px stage with switches for theme, palette, glass level, locale
and the three states — *booting*, *maintenance*, *leaving* — which is the only
way to see the maintenance face without a database big enough to earn a rewrite.
Check all six theme/palette combinations at `off` and `strong` glass, and
`prefers-reduced-motion` (the carriers must be still, the lattice one frame).

### Verifying the UI refresh

`ui-refresh.html` (served by `vite dev`, not a build input) shows the three
surfaces of PATCH v2.15 at once: the composer in its four states (*rest*,
*expanded*, *busy*, *disabled*), a real message pair in the reading column
(hover a reply for its action row), and a running tool round. Switches cover
theme × palette × glass × locale. Check that the card lines up
with the reading column, that the rim is painted and the beam runs at rest and
that the busy card turns the rim and speeds the beam up, that the action row
appears only on hover / focus with the usage figure still visible, and that
`prefers-reduced-motion` freezes both Halo animations.

Undefined-token audit (should print nothing):

```sh
grep -rho -- '--[a-zA-Z0-9-]*:' src --include='*.css' | sed 's/:$//' | sort -u > /tmp/defined.txt
grep -rho -- 'var(--[a-zA-Z0-9-]*' src --include='*.css' | sed 's/var(//' | sort -u > /tmp/used.txt
comm -13 /tmp/defined.txt /tmp/used.txt
```
