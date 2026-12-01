// Illustrator's paragraph styles read as Paper.js's: alignment and spacing.
//@jsx
var d = app.activeDocument;
var t = d.textFrames.areaText(d.pathItems.rectangle(-40, 40, 300, 200));
t.contents = 'One paragraph\rAnd a second one';
t.paragraphs[1].justification = Justification.CENTER;
t.paragraphs[1].spaceBefore = 6;
"ok"
//@paper
var text = project.activeLayer.lastChild;
print(text.className, text.paragraphs[0].justification, text.paragraphs[1].justification,
    text.paragraphs[1].spaceBefore);
//@expect
AreaText start center 6
