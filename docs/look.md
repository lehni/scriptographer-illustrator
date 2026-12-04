# The look of the panels

Status: measurements for the panels' own widgets; nothing uses them yet.

Scriptographer's panels live among Illustrator's, so their widgets take Illustrator's look: their colours are derived while Illustrator runs, from its interface colours (`AIUIThemeSuite`: panel background, text, focus ring, edit text and its background, border; `theme.rs` reads them now), and the rest from the measurements below.

Measured on Jürg's screenshots of Illustrator 2026 (the Properties, Stroke, Color, Swatches and Artboards panels), at 2× and given here in points, at the medium dark and the lightest brightness:

| Part | Medium dark | Lightest | Size |
| --- | --- | --- | --- |
| Panel | #535353 | #f0f0f0 | |
| Inactive tab | | #dbdbdb, separated by #cccccc | |
| Tab text | | active #585858 (bold), inactive #797979 | |
| Panel divider, list row lines | #3c3c3c | #dcdcdc | 0.5 pt (dark), 1 pt (light) |
| Field | #454545, border #5f5f5f | #ffffff, border #dcdcdc | 21 pt high; border 0.5 pt (dark), 1 pt (light) |
| Field text | #ffffff | #484848 | |
| Stepper and dropdown part of a field | #4b4b4b | #fbfbfb, its chevron #484848 | |
| Disabled field | | #e6e6e6, no border, text #d2d2d2 | |
| Button | no fill, border #747474 | | 21 pt high, border 1 pt, corner radius about 1.5 pt |
| Segmented button, selected | | #bdbdbd, icon #292929 | 21 pt high |
| Segmented button, not selected | | no fill, icon #535353 | |
| Labels, section headings | #d0d0d0 | #5a5a5a | |
| List row, selected | | #c1d1ec, text #000000, row number #5a5a5a | 18 pt high, lines #dcdcdc between rows and columns |
| List frame | | #dcdcdc around the panel colour | 1 pt |
| Dropdown menu | | the panel colour, border #999999, a soft shadow | border 0.5 pt, items 22 pt apart |
| Dropdown menu item | | text #5a5a5a; the current one #3f8be4, with a tick #535353 before it | |
| Dropdown button, open | | #bcbcbc, chevron #474747 | |
| Slider (in a pop-up, as Opacity's) | | track #bdbdbd, knob #3675de | track 2 pt high, knob a 12 pt circle at the end |
| Pop-up | | the panel colour, border #8e8e8e, a soft shadow | border 0.5 pt |
| Checkbox, disabled | | border #bababa | |
| Checkbox, checked | #c7c7c7, its tick cut out in the panel colour | #6d6d6d, its tick cut out in the panel colour | 12 pt square, corner radius 2 pt |
| Checkbox, unchecked | | no fill, border #6d6d6d | 1 pt border |
| Field being edited | #ffffff, text selection #bad6fb | #ffffff | |
| Text caret | | #3378f6 | 1 pt wide |
| Focus ring | #5e9fee | #3674de | 1 pt in place of the field's border, corner radius about 1.5 pt |

In both, a field is set off from the panel by its fill, darker than the panel in the dark settings and white in the light ones, and its stepper and dropdown parts lie between the two.

What can't match: Illustrator's interface face (Adobe Clean), which we may not ship, becomes the system face at the same size (cap height about 8 pt: a 12 pt face); Illustrator's icons stay its own, and our own icons take their place. Our controls take these colours and sizes.

Still to measure: hovered menu items and buttons, and the two settings between the ones measured (their colours follow from Illustrator's).
