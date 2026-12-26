---
name: Shelltown
description: A pixel art office (high in a New York skyscraper) where each coding agent is a colleague at their desk; the interface is black and white like the logo, near-black plates on true black, laid over the world, both drawn from one master palette.
colors:
  stage-black: "#000000"
  well: "#000000"
  plate: "#0f0f11"
  plate-raised: "#18181b"
  plate-selected: "#222226"
  text: "#e4e4e7"
  text-dim: "#b8b8bf"
  text-faint: "#8b8b93"
  white: "#ffffff"
  on-white: "#000000"
  work-jade: "#74e29f"
  rest-steel: "#7498d9"
  wait-vermilion: "#f46842"
  alert-taxi: "#f6d94f"
  solid-ok: "#067d6e"
  solid-info: "#456689"
  solid-danger: "#af3e30"
  diff-add: "#74e29f"
  diff-del: "#f46842"
typography:
  hud:
    fontFamily: "ui-rounded, 'SF Pro Rounded', -apple-system, 'Avenir Next', system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 500
    lineHeight: 1.35
  hud-label:
    fontFamily: "ui-rounded, 'SF Pro Rounded', -apple-system, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 600
  hud-title:
    fontFamily: "ui-rounded, 'SF Pro Rounded', -apple-system, system-ui, sans-serif"
    fontSize: "16px"
    fontWeight: 750
  panel-body:
    fontFamily: "-apple-system, 'SF Pro Text', system-ui, 'Helvetica Neue', sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.45
  code:
    fontFamily: "ui-monospace, 'SF Mono', Menlo, monospace"
    fontSize: "13px"
  terminal:
    fontFamily: "ui-monospace, 'SF Mono', Menlo, monospace"
    fontSize: "12.5px"
    lineHeight: 1.15
rounded:
  none: "0px"
borders:
  pixel: "2px"
  ring: "2px frame outside a plate, one-pixel notch at each corner"
  rim: "1px inside a control"
spacing:
  hairline: "4px"
  tight: "8px"
  base: "12px"
  loose: "16px"
components:
  button:
    backgroundColor: "{colors.plate}"
    textColor: "{colors.ivory}"
    typography: "{typography.hud-label}"
    rounded: "{rounded.none}"
    height: "32px"
    padding: "0 12px"
  button-primary:
    backgroundColor: "{colors.brass}"
    textColor: "{colors.on-brass}"
  button-hover:
    backgroundColor: "{colors.plate-raised}"
  panel:
    backgroundColor: "{colors.plate}"
    textColor: "{colors.ivory}"
    rounded: "{rounded.none}"
    padding: "10px"
---

# Design System: Shelltown

The design system, written from the code (`web/src/styles/tokens.css`, `ui.css`, `web/src/conversation/conversation.css`,
`web/src/conversation/frame.css`). Numbers such as "issue #80" or "decision 0012" are records of the private repository Shelltown was
developed in until version 1.1.1; they are not published, and the text beside them says what matters.

## Overview

**North star: "The black plate in the open space"** (black and white since 15 November 2026, like the logo). The world is a pixel
art diorama, drawn by code, lit according to the real time; the interface is a *plate* laid over it: near-black, a quiet frame, a
hard offset shadow, on the true black of an OLED screen around the office. It
is opaque and sober to stay legible on a bright backdrop as well as at night. Its corners are drawn in pixels, like the world it sits on
(angular, a one-pixel notch, hard shadows: "Corners and borders" below, decision 0037); its text is
not: the UI font stays SF Pro, the world carries the play, the plate carries the work. **Operate** mode: legibility, consistency and macOS
conventions come before expression; the brand lives in the details (the white actions, the stepped corners, the small pixel pictograms in the world's bubbles).

What the system refuses: a web dashboard laid over a game set; glass effects; neon; decorative gradients; a second visual
world (no `bolder`, `overdrive` or redesign without agreement, issue #19). The pixel art and its proportions (decision 0010) do not change.

## Pixel world floor (issues #28 and #48, decision 0033)

One floor material and one rug per room, no tile grid (`web/src/pixel/directions.ts`, drawn by `bakePlan` via `mat()`; the floor is baked
once). The rooms form one block inside a ring of circulation: the elevator spine on the west, a corridor of the same width (3 u) on
the east, a walkway along the bay window (3 u, so the sill and radiators stay clear of the first row's back wall) and the corridor at
the bottom (2 u). Every pair of neighbouring rooms in a row has a 2 u corridor of honey oak boards between their separate side walls,
including the break room, the Hot desks and meetings. These passages join the 2 u aisles in front of the doors and the
ring; the elevator lobby keeps its 3 u spine beside the rooms. At 32 internal pixels across, a side passage reads as a walkway while
keeping the floor compact. A tall plant ends each outer side corridor; the new passages stay empty. No open space, no other
free-standing furniture in circulation. Every row runs from the west spine to the east corridor; the camera and mini-map frame
the resulting floor bounds, whose height ends after the last room and its 2 u door aisle.

Inside a **project room**, each top-level conversation (the manager) owns a compact 3.5 × 3.5 u office: one desk and monitor, its
chair and personal desk objects, a 1.5 u door. The room grows **towards a square on screen** (16 px a unit across, 12 deep:
the conversation takes the right of the window, so a studio should take height rather
than width). The first office lines the back wall, centred on it, 0.5 u from the next, behind a 2 u access aisle; a 1 u back strip
clears the project plaque and the memory cabinet. Each next office takes the wall that keeps the room closest to a square: the
**right wall** below the back aisle on a near tie, then the back wall, then the left wall; side offices face the open space across
a 2 u aisle, one against the next (they share one glass partition, never a double band). One to six offices make rooms of 6 × 6.5,
8 × 11.5, 10 × 11.5, 10 × 15, 14 × 15 and 14 × 18.5 u (before: 6 × 6.5, 10 × 6.5, 14 × 6.5, 14 × 11.5, 15 × 11.5, 15 × 15, every
office on the back wall up to three); eleven get four at the back, five on the right and two on the left. An office keeps its wall
when another arrives: the offices are taken in the order the conversations started, and the walls of n offices are those of n - 1
and one more. The wall an office lines depends on the number of managers
only: an assistant starting or finishing never sends it elsewhere. There is never a grid of interior glass boxes, and an office's
interior holds no corner plant. Ownership and desk objects survive breaks and completed turns.

The **open space** is the rest of the room, between the offices: **continuous double-sided computer benches**. Each computer has a
2 u wide desk section joined end to end, with monitors back to back at the centre seam and chairs facing each other on both sides.
A normal bench has two to four computers per side, in as few rows as that allows, plus one more row while that makes the room narrower and squarer (two offices and six assistants: two benches of two, not one of three); one assistant gets a short two-seat bench. Only required opposing pairs are
drawn: three assistants get four seats, six get six, and none means no bench. A bench row, chairs and its approach aisle need 5 u
of depth. The benches stand just under the back aisle, at the median door of the managers whose assistants are running, held
between the side offices' aisles; each assistant claims the nearest free seat to its own manager's door. A rug in another muted hue
than the room's (`meet`, `work`, `lib` or `pause`, drawn from the room's id) lies under the benches and their chairs and sizes the
open space to them. Capacity follows those running assistants, including removing unused rows immediately when they finish or are
hidden; the floor is laid out again when a pair of desks comes or goes, or a manager gets its first assistant or loses its last,
not for each assistant of a burst. Every bench approach and office door must be reachable from inside the project's door, with the entire path remaining
inside that room. Screens and occupants use the existing animation; office partitions, chairs and thresholds stay static.

**Decorations.** Each project room gets two to four things by its size (under 100 u², 100 to 220, larger), as its space allows: a
plant first (tall, snake or bush), then others drawn in turn from a bookshelf, a whiteboard, a floor lamp, a printer, a small coffee
corner (an oak counter, a black steel machine, two mugs), a low sideboard and the other plants. What a room has is drawn from its id
(`decorate`, `web/src/pixel/plan.ts`): the same room at every launch, rarely the same as its neighbour; where each thing stands
follows the room's current plan. A thing stands with its back or a side against the room's own wall (a plant or a lamp may also
stand by furniture), a corner first, 3 u at least from the next one (4 u when one stands behind the other). It never stands in an
office, against its glass, just in front of or behind it, on a seat, beside one or just in front of it, in the back strip, or where
it would narrow a way from the room's door to a seat or an office door to less than a cell on its side: every goal stays reachable
with the thing widened by one cell. Drawn by code in the palette below, static: each is one cached picture, like the partitions,
and the rug is baked with the floor. No framed art on the walls: the partitions are glass.

**Filled rows, content-sized depth.** Packing tries large rooms first by depth and by width, preferring full rows over the old
persisted sequence (that sequence breaks ties). Offices and bench rows are sized before the floor is packed. Every row reaches
the same right edge, with only the 2 u passages between neighbours: an underfilled row is rejected. A row's small width remainder is
shared between its rooms, bounded per room by the larger of 3 u and 25% of its content width; neither depth nor desk count grows to
fill the window. Wider project margins give the offices and the shared benches clear circulation, while bench counts stay
limited to the running assistants and their final opposing seat.

Shallower rooms keep their own walls and doors; the next row starts after the deepest room and its 2 u aisle. The packing score
balances floor proportions, crisp camera fit and unused circulation, avoiding a bare right half or bottom shelf. Break rooms keep
their lounge furniture and 6 u base depth (10 u base width for up to six people), meetings their 10 × 6 u table-room base, and
the Hot desks their compact opposing desk pairs (8 × 6 u base for four desks), a row of pairs more while that makes the room narrower and squarer, like a studio (eight desks: 8 × 11 u, where one row made 10 × 6; sixteen: 10 × 11, where it made 20 × 6). They accept the same small width
adjustment but never borrow a project room's height or gain cabins. All partitions, chairs and special-room furniture use the
existing static-object cache, a room's or an office's partitions as two pictures (its back wall behind whoever is inside, its side
walls and front before them); contact shadows and brass thresholds are baked with the floor. The walking grid blocks cabin walls
and opens only the doors.

- **Floor under everything** (spine, corridors): `floor.circ`, type `boards`, oak boards 9 px wide, a seam every 9 px barely darker than the board, an end joint every 96 px at most, two tones drawn per board. Honey oak (`oak` 4 softened with `paleOak` 2), lighter honey in the sun (`oak` 5 softened with `paleOak` 3). The existing 96 px staggered end joints keep a long-plank rhythm. No brass, no tile.
- **Rugs** (every room): type `felt`, a flat colour with a 1 px darker edge and a few threads. Muted olive (`main`), dusty rust (`lib`), slate navy (`work`), warm greige (`meet`), oatmeal (`pause`, the break room), warm taupe (`hotdesks`, the Hot desks), all mixed from the master ramps. The reserved `mingle` material repeats the olive. A rug marks a zone by a quiet but recognisable hue, never by lines. The break room's lounge corner keeps the patterned `rug`: olive, bottle-green edging and light oak threads.
- **Furniture and walls**: light oak desk and meeting-table tops on open black metal legs, graphite monitors and desk chairs, a cognac leather sofa and bottle-green meeting chairs. A few bronze lamps, brass fittings, brown planters and green plants bring warmth. Concrete coping and brushed-metal elevator doors stay neutral. The outer walls and the low back apron of each named room expose red-brown brick; the front apron is warm limestone. Partitions have thin black steel mullions and graphite highlights, two-pixel black edges when seen from the side, and clear glass (8% fill, 28% reflections) rather than pale grey panels. Character clothing and skin ramps are unchanged.
- A new room, a seam or a pattern must keep fewer than one visible line per 48 px of floor.

The measured contrasts (CIEDE2000, four ambiences, in shade and in sun) are in the PR of #28; the office materials were revised on
12 November 2026; those CIEDE2000 measurements do not describe the new rugs. `palette.test.ts` checks ink silhouettes and black frames against the
flat floor and desk surfaces (at least 3:1), and brass text against its ink plate (at least 4.5:1), including the beam veil or night
wash. Brass agent markers have a one-pixel ink keyline for pale backgrounds. Night derives from golden hour (`nightDirection()` in
`directions.ts`): the same room under a cool wash, its sky and city sunk into the night ramp. Real-app rendering and screenshots of
this revision are **not tested**.

## Zoom and window fill (issues #50 and #48, decision 0035)

You land on the fitted floor. One step out shows the **whole office**, one device pixel smaller and centred, with the stage's dark band
all around; the next one an **overview of the studio**, about half the fit (a whole number of device pixels, so the pixel art stays
crisp), small in the middle of the window and still the office (its agents stay clickable, a conversation open does not stop it):
the last rest before Manhattan, and the first one on the way back. A floor already at one or two device pixels has one rest only. Every zoom input goes through one entry point; one step below that rest is Manhattan, the lock screen (next
section). Packing chooses
full rows of rooms with bounded width adjustments, without stretching their depth or adding desks to fill the window. The camera uses the largest crisp
scale that fits; broad unused strips are removed by repacking rather than by enlarging the floor. A reflow dissolves over 180 ms (skipped with reduced motion). A room whose last conversation is archived goes as soon as its character has walked out of it (the engine removes it at once; the page keeps it drawn while someone is still inside, 8 s at most); one a conversation only moved out of stays a minute.

**The office is centred**: at the fit, at the two rests out of it, in full screen and after any zoom step that lands on one of them,
the office (the elevator's lobby, the rooms, the corridors) sits in the middle of the space it is seen in, 24 px from the sides and
12 px from the HUD's bands, as for the office in full screen below. At the fit that space spans the window's width (a panel lies over
the fitted office and moves nothing, across reflows too); at the rests below the fit it is the stage between the open panels. The
whole floor stays in the window where it fits: when centring the office would push the sky out over the top, the floor stays whole,
as near the middle as that allows. Closer in than the fit, the view stays where the zoom put it, and nothing pins the top of the office
to the top of the window.

**Every zoom glides** (issue #80): whatever asks for a new scale (the buttons, `+` and `-`,
the wheel, the pinch, the office in full screen, a reflow), the camera goes there in 300 ms with a strong ease-out (`1 - (1 - t)^4`),
a longer trip (out to Manhattan and back) up to 600 ms. The picture moves as one around the point both ends share: the
pointer for the wheel and the pinch, the middle of the stage (the space the panels leave) for the buttons and the keys; the fit and
the rests below it stay centred. A step asked on the way starts from the picture as it is, and a pan asked on the way eases over a fresh
glide; the camera lands exactly on its whole-device-pixel scale, crisp. Pans alone keep their spring. With reduced motion the camera cuts to its scale through a 180 ms dissolve from the last picture.

The zoom box's first button, always there (and the 0 key), shows the **whole office in full screen** (issue #80): all of the
floor where the agents walk and work (the elevator's lobby and its doors, the rooms, the corridors), whole, in the space it is seen
in, the stage between the open panels. It takes the largest whole-device-pixel scale (between the overview and the closest zoom: only
a space too small for the overview cuts it) that leaves it 24 px to that space's edges and 12 px to the HUD's two bands (at the top, where you are, who waits and the corner's
commands; at the bottom, the toolbar and the zoom, measured when it frames), and is centred in what remains: nothing of it lies under
the HUD, and the sky, the building's margins or the stage's dark show around it. A panel that opens, closes or is resized (its edge
dragged) frames it again, with the same glide. It holds across reflows until the person zooms or pans; a view the person framed is
never moved by a panel.

## Manhattan, the lock screen (issues #50 and #135)

One zoom step out of the office's overview is **Manhattan seen from above, the whole island, as the person's lock screen**. There are no
other levels and no floors: the office is the only place, and the lock screen is about the person's own agents only.

- **The way there and back.** The office shrinks a quarter while it dissolves into the island, which settles from a little larger
  (`CITY_STEP`, `city/frame.ts`); with reduced motion the picture cuts and dissolves. A click anywhere, Enter, Escape or a zoom in
  goes back (a click, Enter and Escape to the fit, a zoom in to the overview). Out of reach while a conversation is open.
- **The lock screen** (`city/lock.ts`, pure parts in `lock-model.ts`), in the middle of the stage, over the city behind a veil
  (`--lock-veil`): a large clock in Shelltown's own pixel digits (5 × 9 texels with a high waist, like the office's shop-sign
  capitals; 10 CSS px a texel, 6 in a narrow stage), white with a one-texel black shadow, 24-hour or 12-hour as the Mac says
  (the host's `clock` event), the period beside it in the interface's language; the date under it; the weather, when the person
  turned it on; then a plate "Your agents" with three counts, each with a pixel picture: a screen at work (jade), a cup on break
  (steel), the waiting diamond with "!" (vermilion), counted exactly as the sidebar's counters. Nothing suggests other people. The
  clock is drawn again once a minute; nothing else moves unless the weather does. No Apple look-alike beyond the idea.
- **The weather** (`city/weather.ts`): off until the person turns it on in Settings › Office and types a city; the native host
  alone asks (the city's name to Apple's geocoder, a position rounded to about 11 km to MET Norway, at most every 30 minutes and
  only while the lock screen shows; `WeatherPolicy.swift`). The page shows the host's reading if it is fresh (three hours), with a
  pixel picture of the sky (sun or moon, clouds, fog, rain, sleet, snow, a storm), the temperature in the Mac's unit, the place, and
  "Data from MET Norway". Off, its line is not there. Over the city: a veil for fog, clouds and storms, and rain or snow in pixels at
  the animation tick (8 a second), still with reduced motion. The demo shows a fixed snowy New York, never from the network.
- **Top-down, never a side view.** North up, the map turned by 2.3° so the avenues run on clean one-across, two-up pixel steps.
  One raster, 1 CSS px per pixel, painted off the rendering thread once per ambience and window size, then only blitted.
- **The office's palettes only** (`directions.ts`, the master ramps): the city follows the ambience (morning, afternoon, golden hour,
  night). City material roles live in `directions.ts` under `city`, separate from the office roles but drawn from the same master
  palette. Water is deep blue-green steel, so the land reads against it; the blocks are stone, brick and slate with dark streets and
  light avenues; parks are the plants' jade quietened by the ground; the facing shores are dark ground that melts into the stage's
  ink (no grey halo); lights come from the window colour. Night: everything sinks towards the onyx and the night ramp; streets,
  bridge necklaces and reflections are lit in honey.
- **Calm edges**: the raster's border dissolves into the stage's ink by an ordered dither and the far shores fade out the same way,
  so Manhattan is the subject. No noise: ordered dithers and seeded patterns only. No landmark, no brand, no lettering.

**Through the office windows** (`nyc.ts`): each seeded building picks a material, rather than every depth layer having one colour.
Red and brown brick, limestone beige, sandstone and Art Deco cream alternate with dark steel and blue-green glazed towers.
Stepped crowns include green copper; rooftop water towers keep the original warm wooden ramp, independent of the pale office oak.
Distant facades mix towards the ambience's haze; morning and afternoon light opposite sides, golden hour cools the backlit bodies
and warms their rims. Night cools the bodies, roofs, copper and wood; warm windows rise from 5% by day to 30% at golden hour and
55% at night (the landmark uses 7%, 35% and 60%). Yellow cabs stay visible in the avenue. All geometry and material choices are
original, drawn by code, with no logo or external art.

## Seasonal events

A calendar of events (`web/src/sim/events.ts`, local dates, inclusive): Christmas
(1 to 26 December), New Year (31 December and 1 January), Lunar New Year (two days either side of its date, from a table that ends in
2035), Valentine's Day, Easter (three days either side, computed), Independence Day (4 July), Halloween (24 to 31 October),
Thanksgiving (the fourth Thursday of November and the Friday) and Snow (December to February). Each one can be unticked in
Settings › Office ("Choose the events…"), under one switch for them all; all are on by default (`ui.seasonal`,
`ui.seasonalOff`). The world reads today's date each minute and when a setting changes; the floor is laid out again only when the
active events change. Where two events want the same place, the higher one wins (New Year over Christmas, Lunar New Year over
Valentine's Day); the sky takes them all.

What an event puts where (`web/src/pixel/seasonal.ts`, drawn by code in the master palette, original):

- **The lobby**: one centrepiece in the walkway's corner beside the lift, against the bay window, the rest of the walkway (1.5 u)
  left free: a generous decorated fir with its star, tinsel, baubles, bulbs and presents; gold or red-white-blue balloons; a potted
  mandarin tree with red envelopes; heart balloons; an egg basket and spring flowers; pumpkins on a straw bale; a harvest of
  pumpkins and a sheaf of corn.
- **The break room**: a smaller one against its back wall, as near the fountain as it stands without hiding the room's plate;
  the room's touch when the larger one does not fit.
- **Each project room**: one small touch at most (a potted tree or presents, a pumpkin, balloons…), chosen and placed from the
  room's id after its own decorations, by the same rules (against a wall or furniture, never on a way, a door or a seat); a room
  too full for it has none.
- **The bay window**: a swag under its head in each pane (a garland with bulbs, orange and purple lights, hearts, bunting, gold and
  silver streamers, autumn leaves, or red lanterns hanging), and a few things on its sill every other pane (pumpkins, eggs and
  flowers, harvest), never beside the lift.
- **Outside**: snow on every roof, ledge and water tower and piled at the foot of the panes, flakes falling in three layers;
  fireworks and bats (under a full moon) at dusk and at night only. All of it stays behind the mullions.

Everything is baked with the floor or a still picture except what moves: the falling snow (three layers painted once and slid),
fireworks and bats, brought up to date in the baked floor at the animation tick (never per frame) and still with reduced motion;
and the bulbs, which blink slowly (four phases, about once a second) like the screens, whatever the motion setting. Seasonal pieces
cast no footprint shadow: each stands on its own base. Settings shows each event's vignette (a slice of the window and its city,
the centrepiece, the sill), drawn once by the same functions and shown at whole device pixels. The test build can force the date:
`window.__shelltown.world.eventsDate = new Date('2026-12-20')` (`null` goes back to today); the final build always reads the clock.

## Office life (issue #82)

Small scenes of the office's life. Each one tells
something true, from what the model or the page knows (`web/src/sim/office-life.ts`, pure and tested), and adds no text, setting
or free-standing object:

- **The cat knows who needs you** (P11): once an agent has waited for the person for 3 minutes (the wait's own start), the office
  cat walks over and sits beside its chair, facing the room, until the wait ends; then its life goes on. With several waits, the
  longest. It sits one unit to the side: never on the agent, its bubble or its badge. With reduced motion it is simply there.
- **Long commands: lean back and watch** (P2): a tool running for 20 s or more, from the tool's own start (`currentTool.startedAt`):
  the agent leans back at its desk, hands behind its head (seen from behind) or arms crossed (facing us), its screen scrolling
  slowly with no typing line, and types again when the tool returns. A still pose.
- **The wear of a long session** (P5): after two hours of work (working or a tool) without a break, an empty mug on the front edge
  of the desk, one more an hour later, three at most, drawn with the desk. Counted from what the page saw: at first sight, the
  current work state's own start; then the time between two looks while the state stays work. A wait or a turn just ended neither
  counts nor clears it; a break (the agent goes to the break room), leaving, a new session, or a gap with no look long enough to
  hide a break clears it.
- **Pet the cat** (P12): a click on the cat, or E or Space with the avatar beside it when no agent is near: a small pixel heart
  rises over it while it rolls on its back, for under two seconds; woken from a nap, it flattens its ears and puffs instead.
  Silent. The heart and the puff move at the animation tick (8 a second), and stay still with reduced motion.

## Colors

Revised on 12 November 2026: a warm, sober loft office in honey oak, exposed brick and black steel. The more colourful Manhattan
skyline, interface and status colours are preserved. A single theme, dark. **One master palette, "Shelltown"**, for the world, the interface and the terminal alike: the materials of a New York Art Deco tower, laid out as a
pixel artist's ramps. Since 15 November 2026 the interface is **black and white**, like the logo, from the neutral **graphite** ramp:
true black around the office, near-black plates, white text. Colour lives in the world; on a plate it is spent on meaning only.

**The master palette** (`web/src/pixel/palette.ts`, 77 colours). Thirteen ramps, dark to light, each **hue-shifted** (shadows lean cool,
towards blue-green; lights lean warm, towards yellow; saturation peaks in the midtones), written in sRGB. Original:
no published palette was copied.

| Ramp | Steps (0 → light) | The world | The interface |
|---|---|---|---|
| Graphite | `#000000` `#08080a` `#0f0f11` `#18181b` `#222226` `#36363c` `#8b8b93` `#b8b8bf` `#e4e4e7` `#ffffff` | the stage around the levels | the whole interface since 15 November 2026: stage, well, plates, text, accent, terminal greys |
| Onyx | `#060f10` `#081515` `#0c1d1b` `#132420` `#1a2c26` `#2b3d33` | the ink, the stage around the levels | stage, well, plate, raised, selected; terminal black |
| Stone | `#515b56` `#7b8379` `#a3a699` `#c3c2b0` `#e0dbc5` `#f5eeda` | stone, coping, mortar, paper, cream | text-3, text-2, ivory text; signs |
| Brass | `#462c18` `#744b20` `#a2702b` `#d4a64c` `#f6d94f` `#f8f0be` | fittings, mullion caps, plates, taxis | accent (3), alert (4, taxi yellow), caution fill (1) |
| Brick | `#4b1d1d` `#7b2d29` `#af3e30` `#d94e30` `#f46842` `#f2c7a8` | character clothing, warm code and light tints | waiting and error (4, vermilion), danger fill (2), deletions |
| Oak | `#412a1e` `#6a4630` `#956541` `#b98656` `#d7ab78` `#eecfa1` | honey oak floors, cognac leather, wooden water towers, skin tones and hair | warm tints, the Claude Code mark |
| Jade | `#073235` `#025653` `#067d6e` `#37a88a` `#74e29f` `#c4f0ba` | plants, copper roofs, parks | work (4), OK fill (2), additions |
| Steel | `#1e293a` `#32465f` `#456689` `#5b84ae` `#7498d9` `#97bfe6` `#bbe2f0` | screens, clothing, the day sky | rest (4), info fill (2), paths, cool tints |
| Mineral | `#262e32` `#485153` `#737c7a` `#a4aba6` `#d4d6cb` `#f2efe5` | office graphite, black frames, concrete, chalk and greige textiles; city asphalt | world only |
| PaleOak | `#62594e` `#9c9483` `#cbc3ae` `#e8dfc9` | light oak desks, softened honey boards and warm taupe textiles | world only |
| Masonry | `#433237` `#704740` `#a45e45` `#c1875e` `#e5c9a0` | brown and red city brick, exposed office brick, sandstone, limestone and rust felt | world only |
| Glazing | `#203840` `#315966` `#518385` `#9ab9b5` | city blue steel, blue-green glass and sky reflections | world only |
| Night | `#0a181e` `#10252c` `#17353c` `#22494f` `#336064` | night skies and water, the cool shade | world only |

The original eight ramps (48 colours) are unchanged: interface plates, terminal, status colours, characters and their brass labels
keep their values. The four added ramps supply 19 world colours, every step used by a material. This office revision adds no colours:
it reuses the honey oak, masonry, brass, onyx and jade steps alongside the four world ramps. Rugs mix these steps into olive, rust,
slate navy and warm neutrals. The skyline's material values and rendering stay unchanged from the preceding revision.

- **One source per side.** The interface's values are `web/src/styles/tokens.css`, nothing hard-coded elsewhere; every colour there is a
  step of the master palette (test `tokens.test.ts`, which also measures the contrasts and the colour-blind distances, and compares
  `native/Notch/Palette.swift`). The world picks ramp steps in `web/src/pixel/directions.ts`.
- **Surfaces** (graphite): true black for the stage around the office and for the terminal's well; then near-black greys a step at a
  time for depth: `plate` (HUD, conversation, panels, the sidebar and the top bar), `plate-raised` (controls, fields, hover),
  `plate-selected` (selection, bubbles, menus). No colour cast, no gradient, no glow.
- **Whites, by role**: a softened white for running text, a readable grey for descriptions, a fainter grey for captions and
  timestamps (all ≥ 4.5:1 on each surface), and the brightest white kept for what is selected, focused or acted on.
- **White** is the accent: a button with words is a white tile with black text (icon buttons, ghosts and pressed toggles stay
  dark), the selection's rim, the focus ring. **Borders stay quiet**: the plates' ring is white at 16 % over the plate, 34 % on
  dialogs and windows; a control's rim is 10 % at rest and comes up (36 %) when hovered, selected or focused. With macOS "Increase
  contrast" the borders and frames come up; the colours stay.
- **States** (always doubled by a shape or a text): jade = work (disc), steel blue = rest (ring), vermilion = waiting and error
  (diamond), taxi yellow = alert (triangle). ΔE ≥ 25 between two states in protanopia, deuteranopia and tritanopia (measured: 26.5 at
  the closest, work and rest in tritanopia).
- **Solid fills with white text** for decisions and the notch (jade, steel, bronze, brick, night); **tool tints** (7), **branch
  pennants** (8) and **agent colours** (7, the characters' shirts, the same steps) are categories: never a state's own step, mostly
  the pale ends of the ramps, so a tinted chip never competes with a state.
- **The terminal** is the same object as the plate: the well is onyx, the 16 ANSI colours are ramp steps (the midtones, and the light
  end of the same ramps for the bright ones; oak stands in for magenta and jade for cyan), each ≥ 4.5:1 on the well; the cursor and
  the selection are white.
- Rule: shades are computed with `color-mix` from the tokens; no `#hex`, `rgb()` or `hsl()` outside `tokens.css`.

Why: the former "night violets, brass, cream" family came from a generated mock-up, and a violet surface with warm cream and coral
reads as generic. Onyx, brass and ivory are the tower's own lobby; the same ramps under the world's four lights make the interface,
the terminal and the pixel art one object.

## Typography

Two voices, no display font: **SF Pro Rounded** (`--font`) for the HUD, the conversation window, their labels and their titles;
**SF Pro Text** (`--sans`) for the panels of the isolated frame (raw log, Changes, deliverables, pull requests); **SF Mono** for code, paths,
logs. Scale without half-points (#19, batch 4): 10 (very small labels) / 11 (meta, timestamps) / 12 (secondary) / 13 (HUD default, button
labels) / 14 (card titles) / 16 (panel titles), weights 500 (text), 600 (label), 700–750 (value, title). Tabular figures for counters and
durations. Pixel is reserved for drawing the world (signs, bubbles): no interface text in a pixel font. 12.5 became 13 everywhere (buttons 4%
wider), except the terminal: the CLI's screen is Maple Mono (SF Mono when the Mac lacks it) at 12.5 px, drawn by xterm.js, and its text is the CLI's, never restyled.

## Layout

4 px grid; edge margins of 12 px. The window has a **frame** around the office (after a desktop app's): a **top bar** 38 px high (`--top`; an empty unified-compact toolbar centres the window buttons in it) with the sidebar's button and the demo banner in its middle, and on the right the conversation's button, one button per tool of the dock and the quotas' gauge beside the Terminal button; a **sidebar** on the left, 264 px (`--side`, `web/src/ui/sidebar.ts`), folded with its button or ⌘B and kept so across launches (`ui.sidebar`): New session and search on top, the places (dashboard, every terminal, meeting when there is one, archives), the counters as filters of its list, the list (who needs you first, the oldest wait first, then each room's conversations, the newest first, a room's name framing that room), and at its foot the help and "More"; it folds away while the terminals' view shows. The office is the **stage**: the window less the top bar, the sidebar, the left tools' panel and the right docks (`web/src/core/stage.ts`). The HUD keeps to the stage: toolbar at the bottom centre while a tool is in use, mini-map (224 × 112) at the bottom left only while the view shows part of the floor, zoom (38 px per button) at the bottom right, its first button the whole office in full screen. The HUD reads the stage's width, not the window's (container queries on `.hud`): under 900 px the mini-map goes. You land directly in the office; zooming out goes to Manhattan, the lock screen (issue #135). Held and moved anywhere in the office, the pointer drags the view like a game map (the view keeps over the floor, showing at most a quarter of itself beyond its edges); a click on an agent still opens it.

The conversation opens in a **panel on the right of the window, laid over the office**, which does not move (it neither floats next to the agent nor pushes the office aside). The office stays alive and clickable beside it: another agent clicked shows its conversation in the panel. The HUD's controls keep to the rest of the window, within reach: its box ends where the panel begins (`--dock`, `web/src/core/stage.ts`). Opening a conversation frames its room (where its agent sits, else its home room): the camera glides until the room, its walls and its plate fill the stage the panels leave, the toolbar's band kept clear (framing `room`, `frameBox` in `web/src/pixel/world.ts`). Folding or closing the panel gives the whole office back (framing `fill`). A zoom or a pan of the person's (`free`) is kept until the next room is framed. It slides in from the window's edge, its own edge with it (300 ms), and leaves the same way, faster (220 ms); a slide turned back halfway leaves from where it is, and reduced motion fades it instead (240 ms in, 180 ms out: long enough to read as a fade, not a jump). The tools' panel on the left does the same from its edge ("Motion" below). Reduced motion is the app's setting (Settings › Office › Animations), which by default follows macOS's Reduce motion. The top bar's conversation button folds the panel away to the window's edge, as does a click on an empty spot of the office (not the click that only closes an open menu): the conversation goes on, the office has the keys back, and the same button brings it back, as does another agent clicked. The person drags the panel's left edge, or moves it with the arrow keys (Shift: four times as far), between 420 px and the window less 360 px; the width is kept across launches (`ui.dockWidth`) and a double-click on the edge goes back to the default (45 % of the room it shares with the stage, at least 520 px while the stage keeps its share, 760 px at most). "Enlarge" lays the panel over the whole window; a window too narrow to share (under 780 px) gets the panel over it. "Pop out" (the button beside Enlarge, the owner's request of 15 November 2026) makes it a window floating over the office instead, its ring all around: dragged by its header and resized by its edges and corners anywhere under the top bar, at least 420 × 260 px (`web/src/ui/float.ts`, shared with the tools' floating terminal); the stage keeps the whole window, a click on the office no longer folds it, and conversations open popped out, where it was left, until it is docked again (`ui.convFloat`, `ui.convRect`). Its regions, top to bottom: the header (portrait, title, one line: project, branch and the agent's task list), the status strip (one line per thing to act on, zero height when there is none), the body (the CLI's own terminal, or a placard: a title, one sentence, one button, the rest behind "Details") and a 26 px status bar (the CLI's state, model and context, one hint until it is used, and at its end the microphone: while it listens, or holds a text that waits for the CLI's input box, its line takes the place of the bar's facts: a pulsing red dot, a five-step level meter, the last words heard, Insert and ×); right before the microphone, the dictation's language as a short code ("FR", the Mac's own until one is chosen) opens the same language menu as a right-click on the microphone, and follows Settings › Conversations; before them, "Aa" opens the terminals' font: each font the Mac has named in its own face, then the size, applied at once to every terminal (`web/src/conversation/term-font.ts`). One line of information per region, nothing said twice. Labels must fit in German and Japanese: `text-overflow`, two lines
at most in small cells; the conversation header's line never truncates a badge, it drops the last ones entirely. Nothing in that header overlaps (issue #51): when the title would get less than 200 px, the tools move to their own row, right-aligned; the header shows at most five tools (Changes, Deliverables, Open in… when there is somewhere to open it, handover, Archive, also the last row of the menu) and every other one is a named row of its "More" menu; a handover link too long ends in "…", its whole text in the tooltip. No responsive mobile layout: a Mac window, with a minimum of 640 × 400.

**Every terminal at once** (`web/src/conversation/wall.ts`; the top bar's Office | Terminals switch, which counts the terminals
running, or ⌘T): a layer over the stage and the panels, beside the sidebar and under the top bar, with a bar (the title, how many
terminals, a notice of a pane, the pages ‹ 2 / 3 ›, the count per page 1 to 8, kept across launches; close) and the panes of the
page in a grid that fills it: side by side up to three, then two rows, each column split in two; with several pages, every page
keeps the grid of a full one, and the next page slides in from the side it comes from (260 ms; reduced motion: it fades in). The
arrow keys and Page Up/Down turn the pages while no terminal has the keys. Only the page shown holds subscriptions. A pane is one
line of header (the state's pixel shape, the conversation's name, its project and branch, "Open in the panel") over the CLI's own
terminal, the same view as the panel's; the pane that has the keyboard wears the brass edge. A conversation is never in the wall
and in the panel at once: opening the wall closes the panel,
opening a conversation (from a pane, the office or the notch) closes the wall. Escape closes it from its bar (in a terminal,
Shift+Escape first leaves the terminal, as in the panel).

**The tools' dock** (`web/src/ui/tooldock.ts`) sits at the window's right edge, beside the conversation panel (`--dock-tool`): one
tool at a time, from its button in the top bar (terminal, browser, simulator, artifacts), drawn like the panels (a header with its
name, its own controls and close, then its body); 28 % of the window, 380 to 560 px, never leaving the stage less than 360 px; it
slides like them, and Escape closes it. The terminal's tabs are shells of the person's own (`shell.open`); the browser's page and the
simulator's screen are native views the host lays over the room the page keeps for them, hidden while anything of the page covers
the dock (a dialog, the search, the tour) or while it slides.

The tools open in a **panel on the left of the window**, the mirror of the conversation's (they no longer float in the corner): the memories, the capabilities, the project knowledge and the projects dashboard (`web/src/ui/side-panel.ts`). One tool at a time, another one takes its place; it is not a modal (the office and the conversation stay usable beside it, the keyboard is never held in it) and Escape, its close button or a click on an empty spot of the office close it. It is drawn like the conversation's panel (the brass edge, a raised header, pixel tiles) and slides in from the left edge the same way (`web/src/ui/slide.ts`, one helper for both), with the same `open` and `close` cues. Its width is a third of the window, 340 to 460 px (`--dock-left`): the HUD's top-left corner, the mini-map and the centred bars keep to the stage between the two panels, and the container queries read the stage without it. What it lists scrolls without a scroll bar: a fade at an edge says there is more. A memory reads as a title on its own line, its kind and a short date under it, two lines of summary; opened, its text in full in the interface's font, in the panel's own scroll. The projects dashboard has a card per project, then the conversations no card lists, so that every conversation is there: one group per room that holds some (the Hot desks first, then the meeting room), under a rule and the room's name as its plate reads, with the same rows as a card's agents, always unfolded; a row opens the conversation.

**What can be clicked shows.** What is painted and can be clicked is a hotspot (`.hotspot`, ui.css): pointed at, it wears a brass ring of interface pixels and its name. The memory cabinet: its name above it, and a badge over it that gives its count and beats softly for a memory written since the person last opened that project's memories. A project room's painted **plate**: its name, how many agents it has and how many wait, under it; a click opens that project's card in the tools' panel (its agents listed, its deliverables, a way back to every project). A special room's plate (the Hot desks, the break room, a meeting) only says, pointed at, its name and what it holds in one line; nothing to click. The interface writes no room name of its own any more: the white label it laid under the hovered room's plate doubled the painted one and covered the agents' heads (removed on 11 November 2026). Holding Option (outside a text field and the terminal) shows everything that can be clicked at once: every agent's brass marker, the cabinets and the plates with their names (the legend says so).

**An agent's desk.** One to three small objects drawn by code (plant, photo, mug, lamp, books, cactus) stand on each agent's desk, drawn from its seed like its look (`deskDraw`): the same desk at every launch, rarely the same as the neighbour's. "Customize the agent" › Desk turns them on and off, three at most; everything off is a bare desk that stays bare, and "Back to the original" brings the draw back. They take the place of the room's sparse decor (a lamp, a mug, books, paper), which stays on an unreserved free desk and under a subagent; a cabin keeps its owner's objects while the owner is away; on a desk facing its screen, the third stands right of the monitor, clear of the branch pennant that flies left of the agent's head.

**An agent and its assistants.** Each top-level conversation is the manager: in a project it works alone in its own glass office.
The person talks to the manager only. A running subagent answers its
manager's requests at a real desk in the open-plan part of that same project, typing, and leaves when finished; one that ended
while Shelltown was closed stays finished, never brought back by its history. **Where it sits**: the free open desk nearest the
centre of its manager's office door, by distance to the seat, the lower desk index on a tie. Cabin desks are always reserved for
their owners. Every visible running assistant gets a desk, including beyond eight per manager; capacity follows the running
assistants, rounded to desk pairs, and an arrival waits for the rebuild when all desks are taken. Empty project rows disappear
when those assistants finish. There are no stools. On load, an assistant at work is already at its desk, like its manager; one that
starts later comes up by the elevator and walks in through the room's door. A manager on break or done goes to the break room as before, retaining its
cabin while its assistants keep working. In rooms without cabins, assistants use the free desk nearest
their agent's desk.

**Running to the desk** (#153). A character with work away from its desk (a turn, a tool running, a question waiting, an
assistant's task) runs there, and so does one coming up by the elevator to its desk (a new conversation, an archive undone, a
conversation resumed or taken over: its CLI starts, or waits for a first task): a quicker step (12 pictures a second against
the walk's 8), the body leaning into the way, the arms pumping, both feet off the floor between two strides, drawn by code like the
walk (`runLegs`, `web/src/pixel/nyc.ts`). The way takes about 2 s, at 5 to 32 units a second (the walk: 2; the way from the
elevator is 15 to 70 units), so a new conversation's agent sits within a couple of seconds and a desk close by is no jump; a run
goes on to the chair when a short turn ends on the way (`liveAgents`, `web/src/pixel/cast.ts`). Every other walk keeps its calm
pace: an idle agent already in the office, the break room and its refills, a character walking out. With reduced motion it does
not run: it is simply at its desk.

An assistant is drawn **three quarters** of an agent's size (`assistantSprite`, `web/src/pixel/nyc.ts`): fixed rows and columns are
left out of the grid, keeping the head, eyes, arms and feet crisp, seated on its own chair. Its light **"Assistant" label** uses the
world's pixel letters on a finer grid (half a world pixel up close, never under 1.5 CSS px, always whole device pixels), stone on a
slim ink plate without brass. Japanese, Chinese and Korean keep their 7-row glyphs. The label sits above its head, clear of screens:
every assistant wears it from 2 CSS px per world pixel; farther out only the team pointed at or whose conversation is open does,
and Option shows them all. Labels that would touch another label, a "+N" or a manager's head are omitted, never stacked; faded
assistants wear none. The manager keeps its brass **"+N" plate** for running assistants (its marker takes its place while shown).
Pointing at any member or opening the manager's conversation marks the whole team. **An assistant is never spoken to**: clicking
it still opens its manager's conversation, with the manager's portrait. Its hover card names its manager, role and task, read-only,
without "Write"; the avatar's "Talk" never offers an assistant. Settings › Office › "Show assistants" hides them and frees their
desks, keeping the manager's "+N" and the project card's count. The counters and "Agents (N)" count conversations, never assistants.

## Elevation & Depth

Single material: solid plate + **brass frame** + **hard offset shadow** (no blur, like the world's bubbles). Three shadows in `tokens.css`:
`--drop` (a control on its plate: one pixel), `--lift` (a plate on the scene: one pixel under its ring), `--float` (a window, a popup, a
menu above everything: two pixels). Depth is read through **tint** (well < plate < raised < selection) as much as through shadow. A very soft
onyx vignette covers the screen.

## Corners and borders

Issue #51, decision 0037. **No smooth radius anywhere in the page**: `border-radius` is 0 or
absent, and `web/src/styles/corners.test.ts` (run by `npm test`) fails on any other value, on a round `clip-path`, on a shadow with a blur (a
token is followed to its value) and on a rounded rectangle drawn from TypeScript. The language lives in the tokens (`web/src/styles/tokens.css`, "Corners and borders"); one interface pixel is `--px` (2 CSS px).

- **Plates** (what stands on the scene or floats over it: the conversation window and the terminal's frame, dialogs, panels, popups, the hover
  card, menus, tooltips, notices, the toolbar, the counters, the corner buttons, the mini-map, the zoom, the help, the dashboard, search) wear the
  **ring**: four bars one pixel thick laid outside the box, side by side, so each corner loses exactly one pixel. `--ring` (brass at 26 %
  over the plate, opaque), `--ring-strong` (58 %: dialogs, windows, search, quick message), `--ring-wait` (vermilion: lost connection, a failed
  action). Then `--lift` or `--float`.
- **Controls inside a plate** (buttons, fields, selects, chips, badges, counters, rows, tabs, keys) are **square tiles**: a 1 px rim inside
  (`--edge`, `--line`), and on what you press the **pixel bevel** `--bevel` (light top edge, dark 2 px bottom edge); what is filled with brass
  (the primary button, the decision buttons, a checked box, the slider's handle) has `--bevel-fill`. Former capsules (badges, chips) are small rectangles.
- **Form controls are drawn in pixels**, not by the system: a square checkbox with a six-square pixel check, a square radio with a square dot, a
  menu's chevron as a two-step pixel triangle, a slider with a square handle. The native menu still opens on click.
- **Clip-path notches**, for what cannot wear a ring: `--px-notch` (the portrait frames), `--px-notch-bottom`
  (the demo banner, the notch in the legend).
- **State dots** are pixel shapes: `--px-disc` (work: an 8 px disc in 1 px steps; hollow for rest), `--px-diamond` (waiting, error),
  `--px-triangle` (alert). Agent colours are square swatches.
- **Focus rings** are square: an outline, 2 px, 2 px away (ivory on the HUD, brass in the conversation window).
- **World bubbles** keep their pixel material: square, 2 px border, hard shadow; the waiting bubble's glow is a one-pixel vermilion halo.
- **What stays as it is**: the terminal's content (xterm.js draws its own screen; its frame is a plate), the pictograms (20 grid, 1.5 stroke,
  round caps, `web/src/ui/glyphs.ts`), the system's overlay scrollbars, the native menus that open from a select, the macOS window corners.
  Native: the Settings window keeps AppKit's controls; the notch keeps its silhouette, the hardware notch's curve it extends, while its tags,
  its field and its Accept / Refuse buttons are square (0037).

Icons: 20 grid, 1.5 stroke, `web/src/ui/glyphs.ts`; pixel pictograms in the world, and in the conversation panel (`web/src/ui/pixel-glyphs.ts`).

## Motion

Beautiful, fluid and light animations. One
small vocabulary, in `web/src/ui/slide.ts` (the panels, the toolbar, a dialog's exit) and in the "Motion" block of `web/src/styles/ui.css`
(everything shown and hidden with `hidden`); its tokens are in `tokens.css`: `--t-in` 180 ms, `--t-out` 120 ms, `--rise` 4 px,
`--shift` 24 px.

| What | Comes in | Leaves | Curve |
|---|---|---|---|
| A panel: the conversation (right), the tools' panel (left: dashboard, memories, capabilities, knowledge) | slides from its edge, 300 ms | the same way, 220 ms | `EASE_PANEL`, `cubic-bezier(0.2, 0, 0, 1)` |
| A plate over the scene: a popup or menu (the corner's "More", the tools' and archive sheets, quotas, meeting), the hover card, the quick message, a notice (the welcome card), the undo line, the conversation's menus | fades in with a 4 px rise, 180 ms | fades back, 120 ms | `--ease-out`, `cubic-bezier(0.23, 1, 0.32, 1)` |
| A dialog (welcome, settings, new session, handover…) and the ⌘K search | the shade fades in, the card rises 4 px, 180 ms | 120 ms, then it is removed | `--ease-out` |
| The help (right) | fades in from 24 px on its side, 180–220 ms | 120 ms | `--ease-out` |
| The demo banner | fades in with a 4 px drop from the top edge | 120 ms | `--ease-out` |
| The toolbar | fades in with a 4 px rise, 200 ms; its new shape settles so when it folds or unfolds | 160 ms | `--ease-out` |
| Over the terminal: the journal, the review, the search, the persona; a new line of the status strip | fades in place, 180 ms | 120 ms (a strip line leaves at once: it holds space) | `--ease-out` |
| A press | one pixel down (buttons, counters, slots), or 0.97 on a chip | within 120 ms | |

- **Light.** Only `opacity` and `transform` / `translate` move, which WebKit runs on the compositor: never a width, a height, a `top` or
  a `left`. A change of layout (the toolbar folding, a strip line) happens at once, and the fade is drawn over it.
- **Interruptible.** A plate shown again on its way out turns back from where it is (a CSS transition); a panel asked back halfway
  leaves from where it is (`slide.ts`). Exits are faster than entries.
- **Never in the way.** What leaves is hidden at once (`hidden`, a dialog also `inert`): it takes no click, no key and no focus while
  it fades; a dialog that takes another's place replaces it at once (one shade, never two).
- **Nothing at rest.** No move loops or waits; a finished animation is dropped. The world's frame governor (`core/idle.ts`) is
  untouched: these moves neither wake the world's loop nor wait for it.
- **A panel starts on a short ramp.** WebKit runs a slide on the compositor from the start of the frame that first lays the panel
  out, so the screen first shows it one to four frames in: 16 ms when warm, up to 65 ms on a first open (the panel and its terminal
  laid out and painted). With the strong `--ease-out` (23 % of the way in the first frame, 44 % in two) the conversation panel
  reached the screen 37 to 74 % of the way in and then crept the last pixels: it read as appearing, not sliding, as if there were no
  animation. `EASE_PANEL` shows it 4 to 16 % in, then slides and settles over some fifteen frames, and a panel leaving shows 3 to 11 %
  gone instead of 33 to 51 % (measured frame by frame on a screen recording, 12 November 2026). Holding the panel at its edge and starting the clock one or two frames later does not help in
  WebKit (the resumed slide still lands two frames in), nor does a delay.
- **Sound.** The panels' `open` and `close` cues ("Sound") go with their slide; no other move has a sound.
- **Reduced motion** (Settings › Office › Animations, which follows macOS's Reduce motion by default): nothing moves. `--rise` and
  `--shift` are 0, so the plates keep their fade in place; the panels fade (240 ms in, 180 ms out); keyframes are brought to their end
  and every other transition is cut.

## Components

- **Button** (`.btn`): 32 px (26 in `small`), a square tile: plate + rim + pixel bevel, `primary` in solid brass with a dark bottom edge, `ghost` with no
  background; in the top-right corner, on the scene, the buttons are plates (ring). States: hover (raised plate, strong rim, only with a fine
  pointer), active (1 px down), disabled (45%), focus (2 px ivory ring, square).
- **Tooltip** (`.tip`, `web/src/ui/tooltip.ts`): every control pointed at says briefly what it does, and its shortcut, in a small plate of
  the interface (surface 4, ring, 12 px semibold), under it or above it near the bottom, kept inside the window; 450 ms after the pointer
  rests, then at once from control to control for 700 ms; a press, a key or the wheel hides it. Its words are the control's own (`title`,
  moved aside while the tip shows so that WebKit's slow system tooltip never doubles it; else the name of an icon button); a labelled
  button that says it all has none.
- **Status plate** (top left): the counters (`.pill`: work, rest, waiting; "waiting" turns vermilion and gently pulses when someone
  is waiting). Each counter, at 0 too, is a button named by its number and state (issue #74). A click shows
  what was clicked for: it opens the projects dashboard in the left panel showing **only its agents**, in the cards (and the
  groups of conversations without a card) that hold some, unfolded, each card's counts and branches about those agents alone (one line says when nobody is in that state), its
  title naming the state; the counter stays pressed (`aria-pressed`, a brass inset ring) and the rows under the counters follow it
  ("waiting" keeps those waiting, "on break" those that finished, "working" none). The same counter again, or "Show
  everyone" at the top of the panel, shows every project and releases it; another counter switches the filter; Escape closes; ⌘D
  opens the dashboard unfiltered. On a narrow
  stage it keeps its shape and number, still a button. Then, on the same plate, one row per agent waiting for the person (vermilion diamond, the longest wait first) and one per
  agent that finished a turn since the person last looked at it (steel ring, the rest counter's, the latest first): the AI's pictogram, the title, how long
  ago; a row opens the conversation, six rows at most and "N more". The rows exist only while someone needs the person.
- **Toolbar** (`.slot`): 72 px cells, tinted pictogram + 2-line label + counter; goes dark after 3.6 s of inactivity. The bar shows
  only while a slot does (a tool in use or one fading out) and goes away entirely otherwise, "All tools" with it (issue #76): no empty
  text. It leaves and comes back in 160/200 ms, a fade with a 4 px rise (reduced motion: the fade alone), settles the same way when it folds or unfolds, and stays while its sheet is
  open or the pointer or the focus is on it. Away, it keeps its box: the HUD's bottom band does not change, so the office in full
  screen is not reframed as tools come and go. "All tools" is also under the corner's "More" once a tool was used; from there its
  sheet opens under the corner.
- **Hover card / popup / search**: a plate with the ring and `--float`; it comes and goes as "Motion" says. The agent card says the title, the
  state and the agent, the branch (and how many agents share it), since when, and one action (Write); nothing the room already says.
- **Help** (`web/src/ui/help-panel.ts`, its content in `help-model.ts`, issue #75): one "?" glyph in the corner's system group,
  beside "More" (no longer under it); `?` opens and closes it outside a text field, Escape closes it and the focus goes back to the
  button. A panel on the right (340 px, the legend's place and drawing), six folded sections each read in a few seconds: Shelltown in
  one minute (a name and one line per item, "Show" in brass where there is a zone to point at: a corner button rings for a moment,
  or the office shows what can be clicked as with Option; nothing opens or runs), what
  the signs mean (the legend, its groups as they were), the terminal of Claude Code, the terminal of Codex, Shelltown's keys (the
  legend's keyboard), the introduction. A terminal tip is its keys (`kbd`) or command (`code`) then its name on one line, one or two
  lines under them (90 characters at most in every language); each is checked on a CLI version and hidden when the installed CLI
  (`setup.get`) is older, unreadable or absent; a CLI without tips has no section. Each terminal section ends on where its CLI says
  more (`/help`, Codex's `?`): never a copy of the CLI's own help. A section opened low in the panel scrolls up to its title.
  Under the sections, always in view, a foot holds "Send feedback…" (a small button with the mail pictogram) and one line on
  what it does; the same entry is the last row of "More", under a line. Only in the app: a browser tab has neither.
- **Guided tour of the demo** (`web/src/ui/tour.ts`, its steps and placement in `tour-model.ts`, issue #69): "Try the demo" on the
  welcome card starts it once the demo's office is drawn and framed whole. One zone at a time wears the pointed-at ring
  (`--ring-brass`) and the rest of the window lies under the scrim (a hard spread, no blur); a caption plate (`--ring-strong`,
  `--float`) sits under the zone, else above, else beside it (beside a walking agent's room, not the agent): the zone's name,
  "n / total", one line, then Skip (ghost), Back and Next (brass). The ring follows a zone that moves; the plate stays where the
  step placed it once the camera rests, so its buttons stay under the pointer. A zone not on screen has no step. The terminals'
  font step opens the conversation of the agent framed before it and frames "Aa" on its status bar; the top bar's cup (screen
  kept awake) and text size have a step each. The last step frames the demo's banner and offers Leave the demo (brass); "Keep exploring" and Escape
  leave the tour and keep the demo. The layer keeps the pointer and the keys while it shows (arrows move through it, Tab stays
  on its buttons); the frame glides 200 ms between zones, jumps with reduced motion. Seen or left, it does not come back by
  itself; the help's introduction section and Help › Replay the Demo Tour play it again (starting the demo, never over real
  sessions).
- **Demo banner**: the brass plate hanging from the top edge (`--px-notch-bottom`) names the demo and holds its way out, in
  a small tile of its own: "Leave the demo" (an onyx rim). The label gives way
  first on a narrow stage.
- **Help behind "?"** (`web/src/ui/help.ts`): an explanation sits behind a small ghost "?" at the end of its heading, hidden until
  asked. **Options** in a dialog (`details.mdl-more`): what most people leave as it is; a disclosure always opens on the pixel
  chevron, never the system's triangle.
- **Conversation panel** (`web/src/conversation/`): a plate over the right of the window, drawn in pixel art like the office: a stepped edge of three interface pixels (dark, brass, lit), a raised header plate, square pixel tiles for the tools and pixel
  pictograms (9 × 9 grids, `web/src/ui/pixel-glyphs.ts`); the text stays SF Pro, the terminal the CLI's. Its edge is a 10 px handle (three
  brass pixels, a brass line on hover, focus or drag) that sets the width ("Enlarge" lays it over the window). Top to bottom: the header (the 52 px portrait, the title, one line: project, branch and the agent's
  task list; up to five tools, the rest under "More"), the status strip, the body, the status bar. The body is the CLI's own terminal on the `well`,
  framed and never restyled, or the placard. Nothing in it is a chat: no message bubble, no composer, no reading column. The title is
  renamed in place: a double-click, Enter or F2 on it (Tab reaches it; a screen reader hears "Rename" and its name) or More › Rename turn
  it into a field; Enter keeps the name, Escape gives the old one back, both return the focus to the title or to "More".
- **Status strip**: one line per thing to act on, its shape first: a vermilion diamond waits for the person or failed, a yellow
  triangle is a warning, a neutral square is a fact. In this order: the session (a permission waiting on the notch, with Show; the
  engine's warnings, which can be closed), the outbox (a queued message, or a count with See; a pasted one awaiting confirmation; a
  failed one with Send again, or "may already have been delivered" with Send again anyway; Discard on each), the notices, the outcome
  of a gesture. A notice fades after 8 s (a warning stays until closed), a gesture's outcome after 5 s (9 s for a failure); an outbox
  line stays as long as the message is held. Actions are small buttons at the end of the line, the main one in brass. A line is one
  plain line of text, the whole of it on hover. Empty, the strip takes no height.
- **Placard** (a conversation with no terminal here): on the well, a title in `ivory` at 700 (the state in words), one sentence in
  `stone-dim`, one primary button (Resume, Continue in Shelltown or Continue here now), and "Details" for
  where it runs and the engine's own reason. The card takes the keyboard, never its button.
- **A conversation follows the person from one application to another**: one live Claude
  Code per conversation, never two (two writers fork the transcript), but no "close it there first". Open in another application while
  the person looks at it here, it continues here by itself as soon as that application lets it go. "Continue here now" closes it there
  (a first click says so, a second within six seconds does it): `session.stop terminate` ends that application's Claude Code, only a
  real one of this user. Opened in another application while Shelltown hosts it, Shelltown's CLI steps aside at its next empty prompt,
  never in the middle of a turn, and takes it back the same way. Claude only: a Codex thread has no process Shelltown can see, and a
  conversation never moves between Claude and Codex (that is the handover, a new conversation with a note).
- **Status bar** (under a live terminal): 26 px on the well, 12 px text in `stone-dim`, a few short facts: what the CLI's screen
  says as a shape and a word (jade disc: Working; steel ring: Ready, Typing; vermilion diamond: Waiting for an answer, when the CLI
  shows a dialog), the mode the CLI runs in as one word in its own terms (Claude Code: Ask, Accept edits, Plan, Auto, Bypass;
  Codex: Read only, Default, Full access; Bypass and Full access, which ask nothing, in `alert-taxi`, a colour no state uses there),
  the model and the context when known (the cost in the tooltip), and one hint in `stone-faint` that goes once used ("Shift+Esc
  leaves the terminal", then "Drop an image to attach it" for Claude Code). In the hint's place, while the CLI runs in its cautious
  mode although the default of Settings is a permissive one (issue 152), a few words say why: "Repository not approved" with
  "Approve…" (the approval itself is on the notch), then "Approved: for new conversations"; outside the approved folder; a
  discussion, a handover or a meeting, which never take the default. Gone once the person leaves that mode in the terminal.
- **Notch** (native): black `--notch`, ivory text, square solid fills for Accept / Refuse and square tags; values in `native/Notch/Palette.swift`. By default it opens on every connected screen at once, one panel per screen with the same request, at the hardware notch where there is one, otherwise top-centre under the menu bar (0031). It is as tall as what it shows (the header, every line of the text, the buttons) and no taller than 282 pt for a simple request, 410 pt with every detail (plus the camera housing's band) and 40 % of the screen's height; the text scrolls beyond, and Details is offered only where it would enlarge the panel. A decision on any of them closes them all, and each panel's Accept counts only what that panel has shown. A question Codex asks in its terminal (an approval, its question tool) opens it too, tagged "Terminal required": Accept and Refuse stay inactive, Open the terminal leads to it, and the answer given there closes it (issue 151). Settings › Alerts › Show the notch on keeps it on one screen instead: Shelltown's (the one that shows its window), the main display or the built-in one. With no request waiting, a pointer resting on the notch of a screen the setting covers (its hardware notch; on a screen without one, an invisible strip as wide and 4 pt tall along the top edge at the centre, where a pointer pushed up stops) opens a summary on that screen: the player when something plays on the Mac (a turntable drawn by code, 24 × 24 pixels at two points each, whose record turns while it plays; title, artist, a brass progress line; previous, play or pause, next as pixel glyphs on neutral squares; never a cover), then the latest decisions. It closes when the pointer leaves it.
- **Settings** (native): AppKit system colors and controls, deliberately. Eight panes, by what the person wants to do: General,
  Office, Alerts, Claude Code, Codex, Conversations, Advanced, Environment; bold headings (the `section` row) group the rows inside a
  pane. The window keeps one height for every pane (560 pt, less on a screen with less room) and the rows scroll under its title and
  tab bar, which stay in place; a pane drawn again after a change keeps its place. Nothing that changes nothing: a row whose feature no screen reaches is removed,
  not greyed. Each CLI's pane says where it was found, takes a path of the person's, and has its starting mode in its own words:
  "Claude Code starts in" (Ask, Accept edits, Plan, Auto, Bypass permissions) and "Codex starts in" (Read only, Default, Full
  access), one help line under each. A choice that asks nothing more of the agent is confirmed once on the notch (a "Mode" badge,
  one sentence on what it lets the agent do, Confirm); the picker keeps the mode in place until then, and Settings comes back to the
  pane once the notch answers. The new conversation dialog offers the same list for one conversation, preselected on the default,
  and says in one line when a repository not yet approved starts in the cautious mode instead (any permissive default but
  Claude Code's Auto), with "Review repository approval…" beside it: approved on the notch, the default comes back in the dialog.

## Do's and Don'ts

**Do**
- Use a token, never a color; a shape or a text with each state; motion from the vocabulary of "Motion" (its tokens, its two curves).
- Keep it sparse: one line of information per region, help text behind "?", never the same fact twice on screen. Let hierarchy (three
  text levels, brass for the one main action) do the work words would do; before adding anything, ask what can be removed or quietened.
- Spend colour on meaning: a chip is a state, not decoration. Colour lives in the world; the plates stay onyx, brass and ivory.
- Keep controls identical from one screen to another (same button, same cell, same focus).
- Respect `prefers-reduced-motion` and the "reduce animations" setting; route texts through `strings.ts` / `page-strings.ts` / `i18n.ts`.
- Say "unknown" when we do not know.

**Don't**
- No new font, frosted glass, text gradient, thick side border, card within a card.
- No `border-radius` other than 0, no capsule, no blurred shadow on the chrome: the corner tokens (`corners.test.ts`).
- No animation that does not convey a state; no rendering cost added to the floor for decoration. The one exception is a short
  reply to the person's own gesture (a pat on the cat, "Office life"); ambient decoration is still not allowed.
- No chat in the conversation window: no message bubble, composer, reading column or second view of
  the CLI's conversation; what Shelltown adds goes in the strip or the status bar, never inside the terminal.
- No pure black (except the notch), no pure white (except text on a solid fill), no colour picked outside the master palette (light and shade
  mixed from its steps are fine).
- Do not touch the protocol.

## Sound

**Brass Night, heard quietly:** six original, deterministic struck-bar cues. A soft fundamental with two quickly decaying,
inharmonic partials suggests a small brass object on a wooden desk. No sampled instrument, brand melody, city loop, typing,
random pitch or decorative room-building noise. The entire bank (notes, partials, envelope, gain and rate limits) is
[`shared/sounds.json`](shared/sounds.json). At the default 40% master volume its peaks are below −30 dBFS; all cues last 140–440 ms.
The master starts **off**; once it is on, Needs you, Finished and Interface are all on, each with its own switch.

| Moment | Cue / visual equivalent | Reason and rule |
|---|---|---|
| New permission or question delivered to the notch | `request`: E5 → A5, 440 ms; notch text, buttons, waiting badge and VoiceOver announcement | The only automatic cue allowed in the background. Silent while Shelltown is frontmost or the pointer is already over the notch. Never repeated on hover, unlock, queue advancement or reconnect. |
| Agent turn reaches `done` | `success`: C5 → E5, 380 ms; the existing done state and conversation reply | Foreground only, outside the selected conversation. |
| Agent enters `error` | `failure`: C5 → A4, 380 ms; existing error state and reason | Same rule as success; falling instead of rising, without a loud alarm. |
| The conversation panel slides in (opened, unfolded) or away (folded, closed) | `open`: G5 → B5 → D6, 340 ms; `close`: D6 → B5 → G5, 300 ms; the panel's own slide | Interface category. Only for the person's gesture: another agent shown in the open panel and a panel already folded away stay silent. |
| Arrive by elevator; notch Accept/Refuse acknowledged | `interface`: one soft G5 tap, 140 ms; decision reaction | Interface category. The acknowledgement confirms the visible action, never grants authority. |
| Send a message, hand over, start a conversation, pat the cat, ordinary buttons | None; existing sent/queued state, new conversation | The person just acted and already sees the result. No extra confirmation noise. |
| Hover, walk, type, tool activity, room growth, initial snapshot, catch-up | None; existing world and text | Decoration and history must not interrupt work. |

The native app has **one player**, in the notch helper: page `sound.play` → engine → `decision.sound`, alongside the existing
`decision.settings.sound` and `decision.request` path. Browser development renders the same bank through Web Audio, after a gesture.
Both adapters use a 1.5 s global gap and a 5 s gap for Needs you / Finished; Interface has 400 ms and answers the person's own
gesture, so it neither waits for the global gap nor holds another cue back.
Suppressed cues are discarded, never queued. A burst of 100 completions makes at most one cue. Native page cues and notch requests
share the same limiter. These are conservative attention rules, not eye tracking: the selected conversation and the foreground app
are the available evidence.

Settings › Alerts has master mute, volume, one switch per category and a list of the cues with one Preview button, described once in
`settings-native.ts` and translated in all eight UI catalogs. A preview replaces the current cue and bypasses category, attention
and rate suppression; it still obeys master mute, zero volume and native system mute. The helper follows system sound-effects mute,
output mute and **Focus when its public shared status is already authorized and available** (`INFocusStatusCenter`); it never requests
Focus access or reads private preferences. Focus without shared status, and Focus in a browser, cannot be detected here.
Every cue reinforces an existing visual state: sound is never the only way to know or act.

Listening, native settings interaction, real-app rendering, screenshots, Focus and audio-device behavior are **not tested** in the
sandbox for issue #49. Loudness, timbre and fatigue are judged by listening; sample analysis is not an auditory review.
