// A paragraph's style goes to Illustrator's paragraph: its alignment and its spacing.
//@paper
var text = new AreaText(new Rectangle(40, 40, 400, 200));
text.content = 'One paragraph\nAnd a second one';
text.paragraphs[1].justification = 'center';
text.paragraphs[1].spaceBefore = 6;
//@jsx
var p = app.activeDocument.textFrames[0].paragraphs[1];
[p.justification == Justification.CENTER, p.spaceBefore].join(' ')
//@expect
true 6
